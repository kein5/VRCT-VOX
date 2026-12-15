//! Linux OS-native overlay backends:
//! 1. **Wayland layer-shell (`zwlr_layer_shell_v1`)** in [`crate::wayland`] for wlroots-based
//!    compositors and KDE Plasma 6 / KWin.
//! 2. **X11 override-redirect + SHAPE click-through** ([`X11OverlayBackend`]) for native X11
//!    sessions and as an XWayland fallback on Wayland compositors lacking `zwlr_layer_shell_v1`
//!    (such as GNOME / Mutter).
//!
//! Both backends share [`crate::caption::CaptionRenderer`] to rasterize caption text directly into
//! the overlay window client area. On X11, pixels are uploaded via pure-Rust `x11rb` `put_image`
//! (`ImageFormat::Z_PIXMAP`) into the overlay's 32-bit ARGB window (or flattened to 24-bit BGRX
//! when the X server exposes no 32-bit TrueColor visual), avoiding any C `libxcb`/`libX11`/Cairo
//! runtime dependency.

use std::collections::BTreeMap;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shape;
use x11rb::protocol::xproto::{
    self, AtomEnum, ChangeWindowAttributesAux, ClipOrdering, ColormapAlloc, ConfigureWindowAux,
    ConnectionExt, CreateGCAux, CreateWindowAux, ImageFormat, PropMode, Rectangle, VisualClass,
    Visualid, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::caption::{CaptionRenderer, CaptionSurface};
use crate::wayland::{
    WAYLAND_LAYER_SHELL_PROTOCOL_MISSING, WaylandConnectError, WaylandOverlayBackend,
};
use crate::{
    OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayRect, OverlayWindowSpec,
    validate_spec_against_capabilities,
};

/// Explicit reason returned when Wayland layer-shell overlays are unavailable on the compositor
/// (kept as an alias for backwards compatibility).
pub const WAYLAND_LAYER_SHELL_UNSUPPORTED: &str = WAYLAND_LAYER_SHELL_PROTOCOL_MISSING;

/// Detected Linux display session type used to choose an overlay backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDisplaySession {
    /// Both `WAYLAND_DISPLAY` and `DISPLAY` are set: try native Wayland `zwlr_layer_shell_v1`
    /// first (wlroots / KDE), falling back to XWayland (`DISPLAY`) on GNOME / Mutter.
    WaylandWithX11Fallback,
    /// Pure Wayland (`WAYLAND_DISPLAY` is set without `DISPLAY`).
    WaylandOnly,
    /// Pure X11 (`DISPLAY` is set without `WAYLAND_DISPLAY`).
    X11,
    /// Neither `DISPLAY` nor `WAYLAND_DISPLAY` is set (headless).
    Headless,
}

/// Detects the active Linux display session from `DISPLAY` and `WAYLAND_DISPLAY`.
pub fn detect_display_session(
    display: Option<&str>,
    wayland_display: Option<&str>,
) -> LinuxDisplaySession {
    let has_x11 = display.is_some_and(|v| !v.trim().is_empty());
    let has_wayland = wayland_display.is_some_and(|v| !v.trim().is_empty());
    match (has_wayland, has_x11) {
        (true, true) => LinuxDisplaySession::WaylandWithX11Fallback,
        (true, false) => LinuxDisplaySession::WaylandOnly,
        (false, true) => LinuxDisplaySession::X11,
        (false, false) => LinuxDisplaySession::Headless,
    }
}

/// Converts normalized `opacity` (`0.0..=1.0`) to an X11 `_NET_WM_WINDOW_OPACITY` 32-bit cardinal.
pub fn opacity_to_cardinal(opacity: f32) -> u32 {
    let clamped = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    (f64::from(clamped) * f64::from(u32::MAX)).round() as u32
}

struct X11Atoms {
    utf8_string: xproto::Atom,
    net_wm_name: xproto::Atom,
    net_wm_window_type: xproto::Atom,
    net_wm_window_type_dock: xproto::Atom,
    net_wm_state: xproto::Atom,
    net_wm_state_above: xproto::Atom,
    net_wm_state_skip_taskbar: xproto::Atom,
    net_wm_window_opacity: xproto::Atom,
}

impl X11Atoms {
    fn intern(conn: &RustConnection) -> Result<Self, OverlayError> {
        let intern_one = |name: &[u8]| -> Result<xproto::Atom, OverlayError> {
            conn.intern_atom(false, name)
                .map_err(|e| OverlayError::Backend(format!("x11 intern_atom send: {e}")))?
                .reply()
                .map_err(|e| OverlayError::Backend(format!("x11 intern_atom reply: {e}")))
                .map(|r| r.atom)
        };
        Ok(Self {
            utf8_string: intern_one(b"UTF8_STRING")?,
            net_wm_name: intern_one(b"_NET_WM_NAME")?,
            net_wm_window_type: intern_one(b"_NET_WM_WINDOW_TYPE")?,
            net_wm_window_type_dock: intern_one(b"_NET_WM_WINDOW_TYPE_DOCK")?,
            net_wm_state: intern_one(b"_NET_WM_STATE")?,
            net_wm_state_above: intern_one(b"_NET_WM_STATE_ABOVE")?,
            net_wm_state_skip_taskbar: intern_one(b"_NET_WM_STATE_SKIP_TASKBAR")?,
            net_wm_window_opacity: intern_one(b"_NET_WM_WINDOW_OPACITY")?,
        })
    }
}

struct X11WindowEntry {
    window: Window,
    gc: xproto::Gcontext,
    depth: u8,
    visual: Visualid,
    colormap: Option<xproto::Colormap>,
    has_caption_pixmap: bool,
    spec: OverlayWindowSpec,
}

/// Real X11 override-redirect overlay backend built on `x11rb` + X11 SHAPE extension + shared
/// software caption glyph rendering.
pub struct X11OverlayBackend {
    conn: RustConnection,
    screen_num: usize,
    argb_visual: Option<Visualid>,
    capabilities: OverlayCapabilities,
    atoms: X11Atoms,
    renderer: CaptionRenderer,
    windows: BTreeMap<OverlayKind, X11WindowEntry>,
}

impl X11OverlayBackend {
    /// Connects to the default X11 display (`DISPLAY`) and probes 32-bit ARGB visual and SHAPE
    /// extension availability.
    pub fn connect() -> Result<Self, OverlayError> {
        let (conn, screen_num) = x11rb::connect(None)
            .map_err(|err| OverlayError::Backend(format!("x11 connect failed: {err}")))?;
        Self::from_connection(conn, screen_num)
    }

    /// Initializes an [`X11OverlayBackend`] over an existing [`RustConnection`] (used by
    /// [`Self::connect`] and by in-process mock X11 protocol tests).
    pub(crate) fn from_connection(
        conn: RustConnection,
        screen_num: usize,
    ) -> Result<Self, OverlayError> {
        let screen = &conn.setup().roots[screen_num];
        let argb_visual = find_argb_visual(screen);
        let has_shape = conn
            .extension_information(shape::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some();
        let atoms = X11Atoms::intern(&conn)?;

        let capabilities = OverlayCapabilities {
            always_on_top: true,
            frameless: true,
            transparent: argb_visual.is_some(),
            click_through: has_shape,
            skip_taskbar: true,
            programmatic_placement: true,
        };

        Ok(Self {
            conn,
            screen_num,
            argb_visual,
            capabilities,
            atoms,
            renderer: CaptionRenderer::new(),
            windows: BTreeMap::new(),
        })
    }

    fn apply_properties(
        &self,
        win: Window,
        spec: &OverlayWindowSpec,
    ) -> Result<(), OverlayError> {
        self.conn
            .change_property8(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_name,
                self.atoms.utf8_string,
                spec.title.as_bytes(),
            )
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_NAME send: {e}")))?
            .check()
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_NAME reply: {e}")))?;

        self.conn
            .change_property32(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_window_type,
                AtomEnum::ATOM,
                &[self.atoms.net_wm_window_type_dock],
            )
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_TYPE send: {e}")))?
            .check()
            .map_err(|e| {
                OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_TYPE reply: {e}"))
            })?;

        let mut states = Vec::new();
        if spec.always_on_top {
            states.push(self.atoms.net_wm_state_above);
        }
        if spec.skip_taskbar {
            states.push(self.atoms.net_wm_state_skip_taskbar);
        }
        self.conn
            .change_property32(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_state,
                AtomEnum::ATOM,
                &states,
            )
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_STATE send: {e}")))?
            .check()
            .map_err(|e| OverlayError::Backend(format!("x11 set _NET_WM_STATE reply: {e}")))?;

        let opacity = opacity_to_cardinal(spec.opacity);
        self.conn
            .change_property32(
                PropMode::REPLACE,
                win,
                self.atoms.net_wm_window_opacity,
                AtomEnum::CARDINAL,
                &[opacity],
            )
            .map_err(|e| {
                OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_OPACITY send: {e}"))
            })?
            .check()
            .map_err(|e| {
                OverlayError::Backend(format!("x11 set _NET_WM_WINDOW_OPACITY reply: {e}"))
            })?;

        Ok(())
    }

    fn apply_input_shape(
        &self,
        win: Window,
        width: u32,
        height: u32,
        click_through: bool,
    ) -> Result<(), OverlayError> {
        if !self.capabilities.click_through {
            if click_through {
                return Err(OverlayError::Unsupported(
                    "click_through (X11 SHAPE extension missing)",
                ));
            }
            return Ok(());
        }
        let full_rect = [Rectangle {
            x: 0,
            y: 0,
            width: u16::try_from(width.max(1)).unwrap_or(u16::MAX),
            height: u16::try_from(height.max(1)).unwrap_or(u16::MAX),
        }];
        let rects: &[Rectangle] = if click_through { &[] } else { &full_rect };
        shape::rectangles(
            &self.conn,
            shape::SO::SET,
            shape::SK::INPUT,
            ClipOrdering::UNSORTED,
            win,
            0,
            0,
            rects,
        )
        .map_err(|e| OverlayError::Backend(format!("x11 shape::rectangles send: {e}")))?
        .check()
        .map_err(|e| OverlayError::Backend(format!("x11 shape::rectangles reply: {e}")))?;
        Ok(())
    }

    /// Uploads caption pixels onto a backing `Pixmap` attached as `background_pixmap` (so the X
    /// server automatically repaints exposed regions without requiring a client `Expose` loop),
    /// or clears any previously attached caption pixmap when `spec.caption_text` is `None`.
    fn sync_window_caption(
        &mut self,
        win: Window,
        gc: xproto::Gcontext,
        depth: u8,
        visual: Visualid,
        had_caption: bool,
        spec: &OverlayWindowSpec,
    ) -> Result<bool, OverlayError> {
        if let Some(frame) = &spec.frame {
            if depth != 32 {
                return Err(OverlayError::Unsupported("ARGB avatar"));
            }
            return self.install_pixels(win, gc, depth, visual, frame);
        }
        let Some(caption_text) = spec.caption_text.as_deref() else {
            if had_caption {
                self.conn
                    .change_window_attributes(win, &ChangeWindowAttributesAux::new().background_pixel(0))
                    .map_err(|e| {
                        OverlayError::Backend(format!("x11 clear background_pixmap send: {e}"))
                    })?
                    .check()
                    .map_err(|e| {
                        OverlayError::Backend(format!("x11 clear background_pixmap reply: {e}"))
                    })?;
                self.conn
                    .clear_area(false, win, 0, 0, 0, 0)
                    .map_err(|e| OverlayError::Backend(format!("x11 clear_area send: {e}")))?
                    .check()
                    .map_err(|e| OverlayError::Backend(format!("x11 clear_area reply: {e}")))?;
            }
            return Ok(false);
        };

        if depth != 32 && depth != 24 {
            return Err(OverlayError::Backend(format!(
                "x11 unsupported drawable depth {depth} for caption rendering"
            )));
        }

        // Pass `opacity = 1.0` to the software renderer so `spec.opacity` is applied exactly once
        // by `_NET_WM_WINDOW_OPACITY` instead of being double-attenuated.
        self.renderer.set_style(spec.caption_style.clone().unwrap_or_default());
        let surface = self.renderer.render_caption(
            caption_text,
            spec.bounds.width.max(1),
            spec.bounds.height.max(1),
            1.0,
            spec.transparent && depth == 32,
            spec.font_path.as_deref(),
        );
        self.install_pixels(win, gc, depth, visual, &surface)
    }

    fn install_pixels(&self, win: Window, gc: xproto::Gcontext, depth: u8, visual: Visualid, surface: &CaptionSurface) -> Result<bool, OverlayError> {
        let width = u16::try_from(surface.width)
            .map_err(|_| OverlayError::Backend("x11 pixmap width overflow".to_string()))?;
        let height = u16::try_from(surface.height)
            .map_err(|_| OverlayError::Backend("x11 pixmap height overflow".to_string()))?;

        let pixmap = self
            .conn
            .generate_id()
            .map_err(|e| OverlayError::Backend(format!("x11 pixmap id: {e}")))?;
        self.conn
            .create_pixmap(depth, pixmap, win, width, height)
            .map_err(|e| OverlayError::Backend(format!("x11 create_pixmap send: {e}")))?
            .check()
            .map_err(|e| OverlayError::Backend(format!("x11 create_pixmap reply: {e}")))?;

        let upload_res = upload_surface_x11(
            &self.conn,
            self.screen_num,
            pixmap,
            gc,
            depth,
            visual,
            surface,
        )
        .and_then(|()| {
            self.conn
                .change_window_attributes(
                    win,
                    &ChangeWindowAttributesAux::new().background_pixmap(pixmap),
                )
                .map_err(|e| OverlayError::Backend(format!("x11 set background_pixmap send: {e}")))?
                .check()
                .map_err(|e| OverlayError::Backend(format!("x11 set background_pixmap reply: {e}")))
        })
        .and_then(|()| {
            self.conn
                .clear_area(false, win, 0, 0, 0, 0)
                .map_err(|e| OverlayError::Backend(format!("x11 clear_area send: {e}")))?
                .check()
                .map_err(|e| OverlayError::Backend(format!("x11 clear_area reply: {e}")))
        });

        // The X server retains the backing pixmap while referenced by `background_pixmap`, so
        // freeing the client-side ID immediately prevents pixmap leaks across caption updates.
        let _ = self.conn.free_pixmap(pixmap);
        upload_res?;
        Ok(true)
    }

    fn create_checked_window(
        &mut self,
        spec: &OverlayWindowSpec,
    ) -> Result<X11WindowEntry, OverlayError> {
        let screen = &self.conn.setup().roots[self.screen_num];
        let root = screen.root;
        let root_depth = screen.root_depth;
        let root_visual = screen.root_visual;
        let win = self
            .conn
            .generate_id()
            .map_err(|e| OverlayError::Backend(format!("x11 generate_id: {e}")))?;

        let (create_depth, pixel_depth, visual, colormap) = if spec.transparent
            && let Some(argb_visual) = self.argb_visual
        {
            let cm = self
                .conn
                .generate_id()
                .map_err(|e| OverlayError::Backend(format!("x11 colormap id: {e}")))?;
            self.conn
                .create_colormap(ColormapAlloc::NONE, cm, root, argb_visual)
                .map_err(|e| OverlayError::Backend(format!("x11 create_colormap send: {e}")))?
                .check()
                .map_err(|e| OverlayError::Backend(format!("x11 create_colormap reply: {e}")))?;
            (32_u8, 32_u8, argb_visual, Some(cm))
        } else {
            (x11rb::COPY_DEPTH_FROM_PARENT, root_depth, root_visual, None)
        };

        let mut aux = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .override_redirect(u32::from(!spec.decorations));
        if let Some(cm) = colormap {
            aux = aux.colormap(cm);
        }

        let x = i16::try_from(spec.bounds.x).unwrap_or(0);
        let y = i16::try_from(spec.bounds.y).unwrap_or(0);
        let width = u16::try_from(spec.bounds.width.max(1)).unwrap_or(u16::MAX);
        let height = u16::try_from(spec.bounds.height.max(1)).unwrap_or(u16::MAX);

        let create_res = self
            .conn
            .create_window(
                create_depth,
                win,
                root,
                x,
                y,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &aux,
            )
            .map_err(|e| OverlayError::Backend(format!("x11 create_window send: {e}")))
            .and_then(|cookie| {
                cookie
                    .check()
                    .map_err(|e| OverlayError::Backend(format!("x11 create_window reply: {e}")))
            });
        if let Err(err) = create_res {
            if let Some(cm) = colormap {
                let _ = self.conn.free_colormap(cm);
                let _ = self.conn.flush();
            }
            return Err(err);
        }

        let gc = match self.conn.generate_id() {
            Ok(id) => id,
            Err(err) => {
                let _ = self.conn.destroy_window(win);
                if let Some(cm) = colormap {
                    let _ = self.conn.free_colormap(cm);
                }
                let _ = self.conn.flush();
                return Err(OverlayError::Backend(format!("x11 gc id: {err}")));
            }
        };

        let setup_res = self
            .conn
            .create_gc(gc, win, &CreateGCAux::new())
            .map_err(|e| OverlayError::Backend(format!("x11 create_gc send: {e}")))
            .and_then(|cookie| {
                cookie
                    .check()
                    .map_err(|e| OverlayError::Backend(format!("x11 create_gc reply: {e}")))
            })
            .and_then(|()| self.apply_properties(win, spec))
            .and_then(|()| {
                self.apply_input_shape(win, spec.bounds.width, spec.bounds.height, spec.click_through)
            })
            .and_then(|()| self.sync_window_caption(win, gc, pixel_depth, visual, false, spec))
            .and_then(|has_caption| {
                self.conn
                    .map_window(win)
                    .map_err(|e| OverlayError::Backend(format!("x11 map_window send: {e}")))?
                    .check()
                    .map_err(|e| OverlayError::Backend(format!("x11 map_window reply: {e}")))?;
                self.conn
                    .flush()
                    .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))?;
                Ok(has_caption)
            });

        let has_caption_pixmap = match setup_res {
            Ok(has_caption) => has_caption,
            Err(err) => {
                let _ = self.conn.free_gc(gc);
                let _ = self.conn.destroy_window(win);
                if let Some(cm) = colormap {
                    let _ = self.conn.free_colormap(cm);
                }
                let _ = self.conn.flush();
                return Err(err);
            }
        };

        Ok(X11WindowEntry {
            window: win,
            gc,
            depth: pixel_depth,
            visual,
            colormap,
            has_caption_pixmap,
            spec: spec.clone(),
        })
    }

    fn destroy_entry(&self, entry: &X11WindowEntry) -> Result<(), OverlayError> {
        let _ = self.conn.free_gc(entry.gc);
        let destroy_res = self
            .conn
            .destroy_window(entry.window)
            .map_err(|e| OverlayError::Backend(format!("x11 destroy_window send: {e}")))?
            .check();
        match destroy_res {
            Ok(()) => {}
            // If the X server reports `BadWindow`, the window was already destroyed externally;
            // still free any colormap and let `close()` clear the stale tracking entry.
            Err(x11rb::errors::ReplyError::X11Error(err))
                if err.error_kind == x11rb::protocol::ErrorKind::Window => {}
            Err(err) => {
                return Err(OverlayError::Backend(format!(
                    "x11 destroy_window reply: {err}"
                )));
            }
        }
        if let Some(cm) = entry.colormap {
            let _ = self.conn.free_colormap(cm);
        }
        self.conn
            .flush()
            .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))?;
        Ok(())
    }
}

impl Drop for X11OverlayBackend {
    fn drop(&mut self) {
        let entries = std::mem::take(&mut self.windows);
        for (_, entry) in entries {
            let _ = self.conn.free_gc(entry.gc);
            let _ = self.conn.destroy_window(entry.window);
            if let Some(cm) = entry.colormap {
                let _ = self.conn.free_colormap(cm);
            }
        }
        let _ = self.conn.flush();
    }
}

/// The work area of `_NET_WORKAREA` on `root` for the desktop shown now
/// (`_NET_CURRENT_DESKTOP`, the first where it is not set), when the window manager sets one.
fn announced_work_area<C: RequestConnection>(conn: &C, root: Window) -> Option<OverlayRect> {
    let atom_of = |name: &[u8]| -> Option<xproto::Atom> {
        let atom = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        (atom != x11rb::NONE).then_some(atom)
    };
    let areas = atom_of(b"_NET_WORKAREA")?;
    let current = atom_of(b"_NET_CURRENT_DESKTOP")
        .and_then(|atom| conn.get_property(false, root, atom, AtomEnum::CARDINAL, 0, 1).ok()?.reply().ok()?.value32()?.next())
        .unwrap_or(0);
    // Four values a desktop, the offset in 32-bit units.
    let reply = conn.get_property(false, root, areas, AtomEnum::CARDINAL, current.saturating_mul(4), 4).ok()?.reply().ok()?;
    let mut values = reply.value32()?;
    let (x, y, width, height) = (values.next()?, values.next()?, values.next()?, values.next()?);
    if width == 0 || height == 0 {
        return None;
    }
    Some(OverlayRect { x: i32::try_from(x).ok()?, y: i32::try_from(y).ok()?, width, height })
}

impl OverlayBackend for X11OverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        self.capabilities
    }

    /// The work area the window manager announces (`_NET_WORKAREA`): the screen without its
    /// panels. Where it announces none, the whole screen. With more than one monitor it spans
    /// them all: X11 says which monitor is which only through RandR, which this does not ask.
    fn work_area(&self) -> Option<OverlayRect> {
        let screen = &self.conn.setup().roots[self.screen_num];
        let whole = OverlayRect { x: 0, y: 0, width: u32::from(screen.width_in_pixels), height: u32::from(screen.height_in_pixels) };
        Some(announced_work_area(&self.conn, screen.root).unwrap_or(whole))
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, self.capabilities)?;
        let new_entry = self.create_checked_window(spec)?;
        if let Some(old_entry) = self.windows.insert(spec.kind, new_entry) {
            let _ = self.destroy_entry(&old_entry);
        }
        Ok(())
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        let Some((win, gc, depth, visual, had_caption, prev_transparent)) =
            self.windows.get(&spec.kind).map(|entry| {
                (
                    entry.window,
                    entry.gc,
                    entry.depth,
                    entry.visual,
                    entry.has_caption_pixmap,
                    entry.spec.transparent,
                )
            })
        else {
            return Err(OverlayError::NotOpen(spec.kind));
        };
        validate_spec_against_capabilities(spec, self.capabilities)?;

        // Changing `transparent` alters the X11 window depth/visual/colormap, which X11 fixes at
        // creation time. Recreate the window first so any failure preserves the existing window.
        if prev_transparent != spec.transparent {
            let new_entry = self.create_checked_window(spec)?;
            if let Some(old_entry) = self.windows.insert(spec.kind, new_entry) {
                let _ = self.destroy_entry(&old_entry);
            }
            return Ok(());
        }

        let cfg = ConfigureWindowAux::new()
            .x(spec.bounds.x)
            .y(spec.bounds.y)
            .width(spec.bounds.width.max(1))
            .height(spec.bounds.height.max(1));
        self.conn
            .configure_window(win, &cfg)
            .map_err(|e| OverlayError::Backend(format!("x11 configure_window send: {e}")))?
            .check()
            .map_err(|e| OverlayError::Backend(format!("x11 configure_window reply: {e}")))?;
        self.conn
            .change_window_attributes(
                win,
                &ChangeWindowAttributesAux::new().override_redirect(u32::from(!spec.decorations)),
            )
            .map_err(|e| {
                OverlayError::Backend(format!("x11 change_window_attributes send: {e}"))
            })?
            .check()
            .map_err(|e| {
                OverlayError::Backend(format!("x11 change_window_attributes reply: {e}"))
            })?;
        self.apply_properties(win, spec)?;
        self.apply_input_shape(win, spec.bounds.width, spec.bounds.height, spec.click_through)?;
        let has_caption_pixmap =
            self.sync_window_caption(win, gc, depth, visual, had_caption, spec)?;
        self.conn
            .flush()
            .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))?;

        if let Some(entry) = self.windows.get_mut(&spec.kind) {
            entry.has_caption_pixmap = has_caption_pixmap;
            entry.spec = spec.clone();
        }
        Ok(())
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        let Some((win, width, height)) = self
            .windows
            .get(&kind)
            .map(|e| (e.window, e.spec.bounds.width, e.spec.bounds.height))
        else {
            return Err(OverlayError::NotOpen(kind));
        };
        self.apply_input_shape(win, width, height, enabled)?;
        self.conn
            .flush()
            .map_err(|e| OverlayError::Backend(format!("x11 flush: {e}")))?;
        if let Some(entry) = self.windows.get_mut(&kind) {
            entry.spec.click_through = enabled;
        }
        Ok(())
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        let Some(entry) = self.windows.get(&kind) else {
            return Ok(());
        };
        self.destroy_entry(entry)?;
        self.windows.remove(&kind);
        Ok(())
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.windows.contains_key(&kind)
    }

    fn supports_caption_glyph_rendering(&self) -> bool {
        true
    }
}

/// Header budget in bytes: 4-byte request header + 4-byte BIG-REQUESTS extended length + 20-byte
/// PutImage body header.
const PUT_IMAGE_HEADER_BYTES: usize = 28;

/// Computes `(start_row, row_count)` bands so each X11 `PutImage` request (header + pixel data)
/// stays strictly within `max_request_bytes`. Returns an error if a single row exceeds the limit.
pub(crate) fn compute_x11_put_image_bands(
    height: u32,
    stride: usize,
    max_request_bytes: usize,
) -> Result<Vec<(u32, u32)>, OverlayError> {
    if stride == 0 {
        return Err(OverlayError::Backend("x11 zero scanline stride".to_string()));
    }
    let max_payload = max_request_bytes.saturating_sub(PUT_IMAGE_HEADER_BYTES);
    if max_payload < stride {
        return Err(OverlayError::Backend(format!(
            "x11 scanline ({stride} bytes) exceeds maximum PutImage payload ({max_payload} bytes)"
        )));
    }
    let rows_per_chunk = (max_payload / stride).max(1) as u32;
    let mut bands = Vec::new();
    let mut row = 0_u32;
    while row < height {
        let chunk_rows = rows_per_chunk.min(height - row);
        bands.push((row, chunk_rows));
        row += chunk_rows;
    }
    Ok(bands)
}

#[derive(Debug, Clone, Copy)]
struct X11PixelFormat {
    depth: u8,
    bits_per_pixel: u8,
    scanline_pad: u8,
    msb_first: bool,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
}

fn pack_channel(value: u8, mask: u32) -> u32 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    let scaled = (u32::from(value) * max_val + 127) / 255;
    (scaled << shift) & mask
}

/// Encodes `surface` into the exact `Z_PIXMAP` byte layout advertised by the X server's
/// `pixmap_formats`, `image_byte_order`, and visual masks, returning `(bytes, row_stride)`.
fn encode_surface_for_x11(
    surface: &CaptionSurface,
    fmt: X11PixelFormat,
) -> Result<(Vec<u8>, usize), OverlayError> {
    let is_standard_bgra = fmt.bits_per_pixel == 32
        && fmt.scanline_pad == 32
        && !fmt.msb_first
        && fmt.red_mask == 0x00ff_0000
        && fmt.green_mask == 0x0000_ff00
        && fmt.blue_mask == 0x0000_00ff;
    if is_standard_bgra {
        let pixels = if fmt.depth == 32 {
            surface.pixels_bgra.clone()
        } else {
            surface.to_opaque_bgrx([18, 20, 26])
        };
        return Ok((pixels, surface.stride()));
    }

    let bytes_per_pixel = match fmt.bits_per_pixel {
        24 => 3_usize,
        32 => 4_usize,
        other => {
            return Err(OverlayError::Backend(format!(
                "unsupported x11 pixmap bits_per_pixel: {other}"
            )));
        }
    };
    let pad_bytes = (usize::from(fmt.scanline_pad) / 8).max(1);
    let raw_row = (surface.width as usize) * bytes_per_pixel;
    let row_stride = raw_row.div_ceil(pad_bytes) * pad_bytes;
    let alpha_mask = if fmt.depth == 32 {
        !(fmt.red_mask | fmt.green_mask | fmt.blue_mask)
    } else {
        0
    };

    let src = if fmt.depth == 32 {
        None
    } else {
        Some(surface.to_opaque_bgrx([18, 20, 26]))
    };
    let src_bytes: &[u8] = src.as_deref().unwrap_or(&surface.pixels_bgra);
    let mut out = vec![0_u8; row_stride * (surface.height as usize)];

    for y in 0..(surface.height as usize) {
        let src_row = &src_bytes[y * surface.stride()..(y + 1) * surface.stride()];
        let dst_row = &mut out[y * row_stride..(y + 1) * row_stride];
        for (x, px) in src_row.as_chunks::<4>().0.iter().enumerate() {
            let b = px[0];
            let g = px[1];
            let r = px[2];
            let a = px[3];
            let word = pack_channel(r, fmt.red_mask)
                | pack_channel(g, fmt.green_mask)
                | pack_channel(b, fmt.blue_mask)
                | pack_channel(a, alpha_mask);
            let off = x * bytes_per_pixel;
            if bytes_per_pixel == 4 {
                let bytes = if fmt.msb_first {
                    word.to_be_bytes()
                } else {
                    word.to_le_bytes()
                };
                dst_row[off..off + 4].copy_from_slice(&bytes);
            } else if fmt.msb_first {
                dst_row[off] = ((word >> 16) & 0xff) as u8;
                dst_row[off + 1] = ((word >> 8) & 0xff) as u8;
                dst_row[off + 2] = (word & 0xff) as u8;
            } else {
                dst_row[off] = (word & 0xff) as u8;
                dst_row[off + 1] = ((word >> 8) & 0xff) as u8;
                dst_row[off + 2] = ((word >> 16) & 0xff) as u8;
            }
        }
    }
    Ok((out, row_stride))
}

fn find_visual_type(
    screen: &xproto::Screen,
    depth: u8,
    visual_id: Visualid,
) -> Option<&xproto::Visualtype> {
    screen
        .allowed_depths
        .iter()
        .filter(|d| d.depth == depth)
        .flat_map(|d| d.visuals.iter())
        .find(|v| v.visual_id == visual_id)
}

/// Uploads a [`CaptionSurface`] to an X11 drawable (`Pixmap` or `Window`) via `PutImage(Z_PIXMAP)`
/// in horizontal bands sized strictly below `maximum_request_bytes`.
fn upload_surface_x11(
    conn: &RustConnection,
    screen_num: usize,
    drawable: xproto::Drawable,
    gc: xproto::Gcontext,
    depth: u8,
    visual_id: Visualid,
    surface: &CaptionSurface,
) -> Result<(), OverlayError> {
    if depth != 32 && depth != 24 {
        return Err(OverlayError::Backend(format!(
            "x11 unsupported drawable depth {depth} for caption rendering"
        )));
    }
    let setup = conn.setup();
    let pixmap_fmt = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == depth)
        .ok_or_else(|| OverlayError::Backend(format!("x11 missing pixmap format for depth {depth}")))?;
    let visual = find_visual_type(&setup.roots[screen_num], depth, visual_id).ok_or_else(|| {
        OverlayError::Backend(format!(
            "x11 missing visual {visual_id:#x} for depth {depth}"
        ))
    })?;
    let fmt = X11PixelFormat {
        depth,
        bits_per_pixel: pixmap_fmt.bits_per_pixel,
        scanline_pad: pixmap_fmt.scanline_pad,
        msb_first: setup.image_byte_order == xproto::ImageOrder::MSB_FIRST,
        red_mask: visual.red_mask,
        green_mask: visual.green_mask,
        blue_mask: visual.blue_mask,
    };

    let width = u16::try_from(surface.width)
        .map_err(|_| OverlayError::Backend("x11 surface width overflow".to_string()))?;
    let (pixels, stride) = encode_surface_for_x11(surface, fmt)?;
    let bands = compute_x11_put_image_bands(surface.height, stride, conn.maximum_request_bytes())?;

    for (row, chunk_rows) in bands {
        let chunk_h = u16::try_from(chunk_rows)
            .map_err(|_| OverlayError::Backend("x11 chunk height overflow".to_string()))?;
        let dst_y = i16::try_from(row)
            .map_err(|_| OverlayError::Backend("x11 chunk y overflow".to_string()))?;
        let start = (row as usize) * stride;
        let end = start + (chunk_rows as usize) * stride;
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            drawable,
            gc,
            width,
            chunk_h,
            0,
            dst_y,
            0,
            depth,
            &pixels[start..end],
        )
        .map_err(|e| OverlayError::Backend(format!("x11 put_image send: {e}")))?
        .check()
        .map_err(|e| OverlayError::Backend(format!("x11 put_image reply: {e}")))?;
    }
    Ok(())
}

fn find_argb_visual(screen: &xproto::Screen) -> Option<Visualid> {
    screen
        .allowed_depths
        .iter()
        .filter(|depth| depth.depth == 32)
        .flat_map(|depth| depth.visuals.iter())
        .find(|visual| visual.class == VisualClass::TRUE_COLOR)
        .map(|visual| visual.visual_id)
}

/// Deterministic backend selector shared by [`default_linux_backend`] and unit tests.
fn select_linux_backend<W, X>(
    session: LinuxDisplaySession,
    connect_wayland: W,
    connect_x11: X,
) -> Result<Box<dyn OverlayBackend>, OverlayError>
where
    W: FnOnce() -> Result<Box<dyn OverlayBackend>, WaylandConnectError>,
    X: FnOnce() -> Result<Box<dyn OverlayBackend>, OverlayError>,
{
    match session {
        LinuxDisplaySession::WaylandWithX11Fallback => match connect_wayland() {
            Ok(backend) => Ok(backend),
            Err(WaylandConnectError::LayerShellUnsupported)
            | Err(WaylandConnectError::Backend(_)) => connect_x11(),
        },
        LinuxDisplaySession::WaylandOnly => {
            connect_wayland().map_err(WaylandConnectError::into_overlay_error)
        }
        LinuxDisplaySession::X11 => connect_x11(),
        LinuxDisplaySession::Headless => Err(OverlayError::Unsupported(
            "no Linux display server (DISPLAY / WAYLAND_DISPLAY unset)",
        )),
    }
}

/// Selects the default Linux overlay backend based on the active display environment:
/// - Wayland + XWayland (`WAYLAND_DISPLAY` and `DISPLAY` both set): tries native Wayland
///   `zwlr_layer_shell_v1` first (wlroots / KDE Plasma 6); if the compositor lacks
///   `zwlr_layer_shell_v1` (e.g. GNOME / Mutter), falls back to [`X11OverlayBackend`].
/// - Pure Wayland (`WAYLAND_DISPLAY` only): connects [`WaylandOverlayBackend`], or returns
///   [`OverlayError::Unsupported`] when `zwlr_layer_shell_v1` is absent.
/// - Pure X11 (`DISPLAY` only): connects [`X11OverlayBackend`].
/// - Headless: returns [`OverlayError::Unsupported`].
pub fn default_linux_backend() -> Result<Box<dyn OverlayBackend>, OverlayError> {
    let display = std::env::var("DISPLAY").ok();
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let session = detect_display_session(display.as_deref(), wayland.as_deref());
    select_linux_backend(
        session,
        || {
            WaylandOverlayBackend::connect()
                .map(|backend| Box::new(backend) as Box<dyn OverlayBackend>)
        },
        || {
            X11OverlayBackend::connect()
                .map(|backend| Box::new(backend) as Box<dyn OverlayBackend>)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoopOverlayBackend;
    use crate::wayland::WAYLAND_OVERLAY_CAPABILITIES;

    #[test]
    fn detect_display_session_distinguishes_wayland_x11_and_headless() {
        assert_eq!(
            detect_display_session(Some(":0"), None),
            LinuxDisplaySession::X11
        );
        assert_eq!(
            detect_display_session(Some(":0"), Some("wayland-0")),
            LinuxDisplaySession::WaylandWithX11Fallback
        );
        assert_eq!(
            detect_display_session(None, Some("wayland-0")),
            LinuxDisplaySession::WaylandOnly
        );
        assert_eq!(
            detect_display_session(Some(""), Some("wayland-0")),
            LinuxDisplaySession::WaylandOnly
        );
        assert_eq!(
            detect_display_session(None, None),
            LinuxDisplaySession::Headless
        );
    }

    #[test]
    fn select_linux_backend_prefers_wayland_layer_shell_and_falls_back_on_gnome() {
        // wlroots / KDE: Wayland layer-shell succeeds, X11 is never probed.
        let mut x11_called = false;
        let res = select_linux_backend(
            LinuxDisplaySession::WaylandWithX11Fallback,
            || Ok(Box::new(NoopOverlayBackend::with_capabilities(WAYLAND_OVERLAY_CAPABILITIES))),
            || {
                x11_called = true;
                Ok(Box::new(NoopOverlayBackend::with_capabilities(WAYLAND_OVERLAY_CAPABILITIES)))
            },
        );
        assert!(res.is_ok());
        assert!(!x11_called, "X11 must not be probed when Wayland layer-shell succeeds");

        // GNOME / Mutter with XWayland: Wayland lacks zwlr_layer_shell_v1 -> falls back to X11.
        let mut x11_fallback_called = false;
        let res = select_linux_backend(
            LinuxDisplaySession::WaylandWithX11Fallback,
            || Err(WaylandConnectError::LayerShellUnsupported),
            || {
                x11_fallback_called = true;
                Ok(Box::new(NoopOverlayBackend::with_capabilities(WAYLAND_OVERLAY_CAPABILITIES)))
            },
        );
        assert!(res.is_ok());
        assert!(x11_fallback_called, "GNOME/Mutter must fall back to XWayland");

        // Pure Wayland GNOME without XWayland -> explicit OverlayError::Unsupported.
        let err = select_linux_backend(
            LinuxDisplaySession::WaylandOnly,
            || Err(WaylandConnectError::LayerShellUnsupported),
            || unreachable!("X11 must not run in pure Wayland"),
        )
        .err()
        .expect("pure Wayland without layer-shell must error");
        assert_eq!(
            err,
            OverlayError::Unsupported(WAYLAND_LAYER_SHELL_PROTOCOL_MISSING)
        );
    }

    #[test]
    fn opacity_to_cardinal_clamps_bounds() {
        assert_eq!(opacity_to_cardinal(0.0), 0);
        assert_eq!(opacity_to_cardinal(1.0), u32::MAX);
        assert_eq!(opacity_to_cardinal(2.0), u32::MAX);
        assert_eq!(opacity_to_cardinal(-0.5), 0);
        assert_eq!(opacity_to_cardinal(f32::NAN), u32::MAX);
    }

    #[test]
    fn compute_x11_put_image_bands_chunks_large_surfaces_within_request_limit() {
        // 480 * 4 = 1920 bytes/row; max_request_bytes = 6400 -> 3 rows/chunk (5760 + 28 = 5788 <= 6400).
        let bands = compute_x11_put_image_bands(10, 1920, 6400).expect("valid bands");
        assert_eq!(bands, vec![(0, 3), (3, 3), (6, 3), (9, 1)]);
        // Single-band fast path when the whole surface fits.
        assert_eq!(
            compute_x11_put_image_bands(96, 1920, 262_144).expect("single band"),
            vec![(0, 96)]
        );
        // Reject when even one scanline + 28-byte PutImage header exceeds max_request_bytes.
        assert!(
            compute_x11_put_image_bands(10, 4096, 2048).is_err(),
            "oversized single scanline must fail before issuing PutImage"
        );
    }

    #[test]
    fn encode_surface_for_x11_supports_24bpp_packed_and_msb_first_formats() {
        let mut surface = CaptionSurface::transparent(3, 1);
        // Pixel 0: pure red (B=0, G=0, R=255, A=255)
        surface.pixels_bgra[0..4].copy_from_slice(&[0, 0, 255, 255]);
        // Pixel 1: pure green
        surface.pixels_bgra[4..8].copy_from_slice(&[0, 255, 0, 255]);
        // Pixel 2: pure blue
        surface.pixels_bgra[8..12].copy_from_slice(&[255, 0, 0, 255]);

        // 24-bpp packed LSB with 32-bit scanline pad: 3 * 3 = 9 bytes -> padded to 12 bytes.
        let (packed_24, stride_24) = encode_surface_for_x11(
            &surface,
            X11PixelFormat {
                depth: 24,
                bits_per_pixel: 24,
                scanline_pad: 32,
                msb_first: false,
                red_mask: 0x00ff_0000,
                green_mask: 0x0000_ff00,
                blue_mask: 0x0000_00ff,
            },
        )
        .expect("encode 24bpp");
        assert_eq!(stride_24, 12);
        assert_eq!(packed_24.len(), 12);
        assert_eq!(&packed_24[0..3], &[0, 0, 255]); // red in LSB BGR
        assert_eq!(&packed_24[3..6], &[0, 255, 0]); // green
        assert_eq!(&packed_24[6..9], &[255, 0, 0]); // blue

        // 32-bpp MSB-first ARGB.
        let (msb_32, stride_32) = encode_surface_for_x11(
            &surface,
            X11PixelFormat {
                depth: 32,
                bits_per_pixel: 32,
                scanline_pad: 32,
                msb_first: true,
                red_mask: 0x00ff_0000,
                green_mask: 0x0000_ff00,
                blue_mask: 0x0000_00ff,
            },
        )
        .expect("encode msb 32bpp");
        assert_eq!(stride_32, 12);
        assert_eq!(&msb_32[0..4], &[255, 255, 0, 0]); // ARGB big-endian for opaque red
    }

    #[test]
    fn mock_x11_server_opens_renders_caption_put_image_and_toggles_shape_click_through() {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;
        use std::path::Path;
        use std::sync::{Arc, Mutex};
        use std::thread;

        use x11rb::protocol::xproto::{
            BackingStore, Depth, Format, ImageOrder, Screen, Setup, Visualtype,
        };
        use x11rb::rust_connection::DefaultStream;
        use x11rb::x11_utils::Serialize;

        use crate::{OverlayManager, OverlayRect};

        const SHAPE_MAJOR_OPCODE: u8 = 128;

        #[derive(Debug, Default)]
        struct RecordedX11Traffic {
            created_window_depths: Vec<u8>,
            created_pixmaps: usize,
            freed_pixmaps: usize,
            clear_areas: usize,
            shape_rect_counts: Vec<usize>,
            put_image_depths: Vec<u8>,
            put_image_pixels: Vec<u8>,
            destroyed_windows: usize,
        }

        let (client, mut server) = UnixStream::pair().expect("UnixStream::pair");
        let recorded = Arc::new(Mutex::new(RecordedX11Traffic::default()));
        let rec = Arc::clone(&recorded);

        let server_thread = thread::spawn(move || {
            // 1. Read X11 client setup request header (12 bytes + padded auth).
            let mut setup_hdr = [0_u8; 12];
            if server.read_exact(&mut setup_hdr).is_err() {
                return;
            }
            let auth_name_len = u16::from_le_bytes([setup_hdr[6], setup_hdr[7]]) as usize;
            let auth_data_len = u16::from_le_bytes([setup_hdr[8], setup_hdr[9]]) as usize;
            let pad = |n: usize| (n + 3) & !3;
            let auth_skip = pad(auth_name_len) + pad(auth_data_len);
            if auth_skip > 0 {
                let mut skip = vec![0_u8; auth_skip];
                if server.read_exact(&mut skip).is_err() {
                    return;
                }
            }

            // 2. Reply with a valid X11 Setup exposing 24-bit root and 32-bit TrueColor ARGB.
            let visual_24 = Visualtype {
                visual_id: 0x21,
                class: VisualClass::TRUE_COLOR,
                bits_per_rgb_value: 8,
                colormap_entries: 256,
                red_mask: 0x00ff_0000,
                green_mask: 0x0000_ff00,
                blue_mask: 0x0000_00ff,
            };
            let visual_32 = Visualtype {
                visual_id: 0x32,
                class: VisualClass::TRUE_COLOR,
                bits_per_rgb_value: 8,
                colormap_entries: 256,
                red_mask: 0x00ff_0000,
                green_mask: 0x0000_ff00,
                blue_mask: 0x0000_00ff,
            };
            let screen = Screen {
                root: 1,
                default_colormap: 2,
                white_pixel: 0x00ff_ffff,
                black_pixel: 0,
                current_input_masks: xproto::EventMask::NO_EVENT,
                width_in_pixels: 1920,
                height_in_pixels: 1080,
                width_in_millimeters: 508,
                height_in_millimeters: 285,
                min_installed_maps: 1,
                max_installed_maps: 1,
                root_visual: 0x21,
                backing_stores: BackingStore::NOT_USEFUL,
                save_unders: false,
                root_depth: 24,
                allowed_depths: vec![
                    Depth {
                        depth: 24,
                        visuals: vec![visual_24],
                    },
                    Depth {
                        depth: 32,
                        visuals: vec![visual_32],
                    },
                ],
            };
            let mut setup = Setup {
                status: 1,
                protocol_major_version: 11,
                protocol_minor_version: 0,
                length: 0,
                release_number: 1,
                resource_id_base: 0x0040_0000,
                resource_id_mask: 0x001f_ffff,
                motion_buffer_size: 256,
                maximum_request_length: 65535,
                image_byte_order: ImageOrder::LSB_FIRST,
                bitmap_format_bit_order: ImageOrder::LSB_FIRST,
                bitmap_format_scanline_unit: 32,
                bitmap_format_scanline_pad: 32,
                min_keycode: 8,
                max_keycode: 255,
                vendor: b"mock".to_vec(),
                pixmap_formats: vec![
                    Format {
                        depth: 24,
                        bits_per_pixel: 32,
                        scanline_pad: 32,
                    },
                    Format {
                        depth: 32,
                        bits_per_pixel: 32,
                        scanline_pad: 32,
                    },
                ],
                roots: vec![screen],
            };
            let mut setup_bytes = setup.serialize();
            let extra_words = ((setup_bytes.len() - 8) / 4) as u16;
            setup.length = extra_words;
            setup_bytes[6..8].copy_from_slice(&extra_words.to_le_bytes());
            if server.write_all(&setup_bytes).is_err() {
                return;
            }

            // 3. Process X11 requests sequentially and answer sync/query/intern replies.
            let mut seq: u16 = 0;
            let mut next_atom: u32 = 100;
            let mut req_hdr = [0_u8; 4];
            while server.read_exact(&mut req_hdr).is_ok() {
                seq = seq.wrapping_add(1);
                let major = req_hdr[0];
                let minor = req_hdr[1];
                let words = u16::from_le_bytes([req_hdr[2], req_hdr[3]]) as usize;
                let total_bytes = if words == 0 {
                    // BigRequests extended length (unused here; guard anyway).
                    let mut ext = [0_u8; 4];
                    if server.read_exact(&mut ext).is_err() {
                        break;
                    }
                    (u32::from_le_bytes(ext) as usize) * 4 - 4
                } else {
                    words * 4
                };
                let body_len = total_bytes.saturating_sub(4);
                let mut body = vec![0_u8; body_len];
                if body_len > 0 && server.read_exact(&mut body).is_err() {
                    break;
                }

                match major {
                    // CreateWindow (opcode 1): minor byte carries depth.
                    1 => rec.lock().unwrap().created_window_depths.push(minor),
                    // DestroyWindow (opcode 4)
                    4 => rec.lock().unwrap().destroyed_windows += 1,
                    // InternAtom (opcode 16)
                    16 => {
                        let atom = next_atom;
                        next_atom += 1;
                        let mut reply = [0_u8; 32];
                        reply[0] = 1;
                        reply[2..4].copy_from_slice(&seq.to_le_bytes());
                        reply[8..12].copy_from_slice(&atom.to_le_bytes());
                        let _ = server.write_all(&reply);
                    }
                    // GetInputFocus (opcode 43) — used by x11rb `.check()` sync barriers!
                    43 => {
                        let mut reply = [0_u8; 32];
                        reply[0] = 1;
                        reply[1] = 1; // revert_to = PointerRoot
                        reply[2..4].copy_from_slice(&seq.to_le_bytes());
                        reply[8..12].copy_from_slice(&1_u32.to_le_bytes());
                        let _ = server.write_all(&reply);
                    }
                    // CreatePixmap (opcode 53)
                    53 => rec.lock().unwrap().created_pixmaps += 1,
                    // FreePixmap (opcode 54)
                    54 => rec.lock().unwrap().freed_pixmaps += 1,
                    // ClearArea (opcode 61)
                    61 => rec.lock().unwrap().clear_areas += 1,
                    // PutImage (opcode 72): body[17] = depth, body[20..] = pixel data.
                    72 => {
                        if body.len() >= 20 {
                            let depth = body[17];
                            let mut r = rec.lock().unwrap();
                            r.put_image_depths.push(depth);
                            r.put_image_pixels.extend_from_slice(&body[20..]);
                        }
                    }
                    // QueryExtension (opcode 98)
                    98 => {
                        let name_len = u16::from_le_bytes([body[0], body[1]]) as usize;
                        let name = &body[4..4 + name_len.min(body.len().saturating_sub(4))];
                        let mut reply = [0_u8; 32];
                        reply[0] = 1;
                        reply[2..4].copy_from_slice(&seq.to_le_bytes());
                        if name == b"SHAPE" {
                            reply[8] = 1; // present
                            reply[9] = SHAPE_MAJOR_OPCODE;
                        }
                        let _ = server.write_all(&reply);
                    }
                    // SHAPE extension Rectangles (minor opcode 1): header 16 bytes + 8 bytes/rect.
                    SHAPE_MAJOR_OPCODE if minor == 1 => {
                        let rect_bytes = body.len().saturating_sub(12);
                        rec.lock().unwrap().shape_rect_counts.push(rect_bytes / 8);
                    }
                    _ => {}
                }
            }
        });

        let (stream, _) = DefaultStream::from_unix_stream(client).expect("DefaultStream");
        let conn = RustConnection::connect_to_stream(stream, 0).expect("connect_to_stream");
        let backend = X11OverlayBackend::from_connection(conn, 0).expect("X11OverlayBackend");
        assert!(backend.capabilities().transparent);
        assert!(backend.capabilities().click_through);
        assert!(backend.supports_caption_glyph_rendering());

        let mut mgr = OverlayManager::new(backend);
        let font_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("repo root")
            .join("fonts")
            .join("NotoSansJP[wght].ttf");

        let mut spec = OverlayWindowSpec::caption_default(OverlayRect {
            x: 60,
            y: 40,
            width: 320,
            height: 80,
        })
        .with_caption_text("X11 日本語字幕テスト")
        .with_font_path(font_path);
        spec.opacity = 0.5;
        mgr.show(&spec).expect("open X11 caption overlay");

        mgr.set_click_through(OverlayKind::Caption, false)
            .expect("disable X11 click-through");
        mgr.set_click_through(OverlayKind::Caption, true)
            .expect("re-enable X11 click-through");

        // Clearing caption_text to None must reset background_pixmap and clear the window.
        spec.caption_text = None;
        mgr.show(&spec).expect("clear X11 caption text");

        mgr.hide(OverlayKind::Caption)
            .expect("close X11 caption overlay");
        drop(mgr);
        let _ = server_thread.join();

        let r = recorded.lock().unwrap();
        assert_eq!(r.created_window_depths, vec![32]);
        assert_eq!(r.created_pixmaps, 1);
        assert_eq!(r.freed_pixmaps, 1);
        assert_eq!(r.clear_areas, 2, "initial caption paint + clear on None");
        assert_eq!(r.shape_rect_counts, vec![0, 1, 0, 0]);
        assert!(!r.put_image_depths.is_empty());
        assert!(r.put_image_depths.iter().all(|&d| d == 32));
        assert_eq!(r.destroyed_windows, 1);

        // Verify the pixels transmitted over X11 PutImage were rendered at full alpha (no double
        // opacity attenuation with _NET_WM_WINDOW_OPACITY) and contain bright Japanese glyphs.
        let surface = CaptionSurface {
            width: 320,
            height: 80,
            pixels_bgra: r.put_image_pixels[..320 * 80 * 4].to_vec(),
        };
        assert_eq!(surface.pixels_bgra[3], 0, "rounded corner must stay transparent");
        assert!(
            surface.bright_glyph_pixel_count() > 250,
            "expected visible Japanese glyph pixels over X11 PutImage, got {}",
            surface.bright_glyph_pixel_count()
        );
    }
}
