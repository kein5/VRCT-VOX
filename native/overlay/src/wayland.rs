//! Linux Wayland `zwlr_layer_shell_v1` overlay backend.
//!
//! Targets wlroots-based compositors (Sway, Hyprland, River, Wayfire) and KDE Plasma 6 / KWin,
//! which advertise the `zwlr_layer_shell_v1` global. Compositors that do not implement
//! `zwlr_layer_shell_v1` (such as GNOME / Mutter) fail cleanly at bind time with
//! [`WaylandConnectError::LayerShellUnsupported`], allowing [`crate::linux::default_linux_backend`]
//! to fall back to XWayland (when `DISPLAY` is available) or return [`OverlayError::Unsupported`].
//!
//! Uses `smithay-client-toolkit` (`calloop` + `wl_shm` `SlotPool`) and `wayland-client` already
//! locked in the workspace, sharing the [`crate::caption::CaptionRenderer`] software glyph layer
//! with the Windows and X11 backends.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::channel::{self, Channel, Sender};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopSignal};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure, SurfaceKind,
};
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_output, wl_shm, wl_surface};
use wayland_client::{Connection, Proxy, QueueHandle};

/// Maximum duration [`WaylandOverlayBackend::connect`] waits for the compositor registry handshake
/// before reporting a connection error instead of blocking startup indefinitely.
const WAYLAND_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Maximum number of unreleased Wayland `wl_shm` buffers retained per overlay surface.
///
/// A double-buffered compositor normally holds at most 1–2 buffers at a time. Capping
/// unreleased buffers prevents unbounded `SlotPool` mmap growth if a compositor stalls or
/// never emits `wl_buffer::release`; intermediate updates are dropped and the latest
/// [`OverlayWindowSpec`] is flushed once a buffer is released.
const MAX_IN_FLIGHT_BUFFERS_PER_SURFACE: usize = 4;

use crate::caption::{CaptionRenderer, CaptionSurface};
use crate::{
    OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec,
    validate_spec_against_capabilities,
};

/// Capabilities exposed by [`WaylandOverlayBackend`] on compositors with `zwlr_layer_shell_v1`.
pub const WAYLAND_OVERLAY_CAPABILITIES: OverlayCapabilities = OverlayCapabilities {
    always_on_top: true,
    frameless: true,
    transparent: true,
    click_through: true,
    skip_taskbar: true,
    programmatic_placement: true,
};

/// Explicit message returned when a Wayland compositor lacks `zwlr_layer_shell_v1` (e.g. GNOME/Mutter).
pub const WAYLAND_LAYER_SHELL_PROTOCOL_MISSING: &str =
    "wayland compositor does not expose zwlr_layer_shell_v1 (e.g. GNOME/Mutter)";

/// Structured connection error so [`crate::linux::default_linux_backend`] can distinguish missing
/// `zwlr_layer_shell_v1` (GNOME/Mutter -> XWayland fallback) from transport errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaylandConnectError {
    /// The Wayland compositor is reachable, but does not advertise `zwlr_layer_shell_v1`.
    LayerShellUnsupported,
    /// Socket connection, registry sync, or required core global (`wl_compositor` / `wl_shm`) failed.
    Backend(String),
}

impl WaylandConnectError {
    /// Converts this connection error into an [`OverlayError`].
    pub fn into_overlay_error(self) -> OverlayError {
        match self {
            Self::LayerShellUnsupported => {
                OverlayError::Unsupported(WAYLAND_LAYER_SHELL_PROTOCOL_MISSING)
            }
            Self::Backend(msg) => OverlayError::Backend(msg),
        }
    }
}

/// Pure layer-shell placement attributes derived from an [`OverlayWindowSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerPlacement {
    pub layer: Layer,
    pub anchor: Anchor,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub width: u32,
    pub height: u32,
    pub exclusive_zone: i32,
    pub keyboard_interactivity: KeyboardInteractivity,
}

/// Computes `zwlr_layer_shell_v1` parameters for `spec`.
pub fn compute_layer_placement(spec: &OverlayWindowSpec) -> LayerPlacement {
    let layer = if spec.always_on_top {
        Layer::Overlay
    } else {
        Layer::Top
    };
    // A window kept off the bottom edge: the compositor knows the output's size, this side
    // does not, and a top margin taken from an assumed size could put it below a smaller output.
    // Captions are centred. The avatar is also anchored to its selected side.
    if let Some(margin) = spec.bottom_margin {
        let avatar = spec.kind == OverlayKind::Avatar;
        return LayerPlacement {
            layer,
            anchor: Anchor::BOTTOM | match (avatar, spec.avatar_left) {
                (true, true) => Anchor::LEFT,
                (true, false) => Anchor::RIGHT,
                _ => Anchor::empty(),
            },
            margin_top: 0,
            margin_right: if avatar && !spec.avatar_left { margin } else { 0 },
            margin_bottom: margin.max(0),
            margin_left: if avatar && spec.avatar_left { margin } else { 0 },
            width: spec.bounds.width.max(1),
            height: spec.bounds.height.max(1),
            exclusive_zone: if avatar { 0 } else { -1 },
            keyboard_interactivity: KeyboardInteractivity::None,
        };
    }
    LayerPlacement {
        layer,
        anchor: Anchor::TOP | Anchor::LEFT,
        margin_top: spec.bounds.y,
        margin_right: 0,
        margin_bottom: 0,
        margin_left: spec.bounds.x,
        width: spec.bounds.width.max(1),
        height: spec.bounds.height.max(1),
        // Never displace desktop panels or reserve work-area space.
        exclusive_zone: -1,
        // Overlays must not steal keyboard focus from VRChat or other desktop apps.
        keyboard_interactivity: KeyboardInteractivity::None,
    }
}

/// Layer-shell namespace identifier for each [`OverlayKind`].
pub const fn layer_namespace(kind: OverlayKind) -> &'static str {
    match kind {
        OverlayKind::Caption => "astarot-caption",
        OverlayKind::CompanionHexagram => "astarot-companion",
        OverlayKind::Avatar => "astarot-avatar",
    }
}

enum WaylandCommand {
    Open {
        spec: OverlayWindowSpec,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Update {
        spec: OverlayWindowSpec,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    SetClickThrough {
        kind: OverlayKind,
        enabled: bool,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Close {
        kind: OverlayKind,
        reply: mpsc::SyncSender<Result<(), OverlayError>>,
    },
    Shutdown,
}

struct WaylandSurfaceEntry {
    layer: LayerSurface,
    spec: OverlayWindowSpec,
    configured: bool,
    width: u32,
    height: u32,
    /// Buffers attached to this surface whose `wl_buffer::release` has not yet arrived.
    in_flight_buffers: Vec<Buffer>,
    /// Set when a frame was dropped because `in_flight_buffers` reached
    /// [`MAX_IN_FLIGHT_BUFFERS_PER_SURFACE`]; cleared once the latest `spec` is committed.
    pending_redraw: bool,
}

struct WaylandWorkerState {
    conn: Connection,
    qh: QueueHandle<Self>,
    registry_state: RegistryState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    renderer: CaptionRenderer,
    surfaces: BTreeMap<OverlayKind, WaylandSurfaceEntry>,
    open_kinds: Arc<Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>>,
    loop_signal: LoopSignal,
}

fn layer_surface_version(layer: &LayerSurface) -> u32 {
    match layer.kind() {
        SurfaceKind::Wlr(wlr) => wlr.version(),
        _ => 1,
    }
}

impl WaylandWorkerState {
    fn apply_layer_props(
        compositor: &CompositorState,
        layer: &LayerSurface,
        spec: &OverlayWindowSpec,
        send_set_layer: bool,
    ) -> Result<(), OverlayError> {
        let placement = compute_layer_placement(spec);
        // `zwlr_layer_surface_v1::set_layer` was introduced in protocol version 2; initial layer
        // is already passed to `create_layer_surface`, so only send `set_layer` on v2+ updates.
        if send_set_layer {
            layer.set_layer(placement.layer);
        }
        layer.set_anchor(placement.anchor);
        layer.set_margin(
            placement.margin_top,
            placement.margin_right,
            placement.margin_bottom,
            placement.margin_left,
        );
        layer.set_size(placement.width, placement.height);
        layer.set_exclusive_zone(placement.exclusive_zone);
        layer.set_keyboard_interactivity(placement.keyboard_interactivity);
        Self::apply_input_region(compositor, layer, spec.click_through)?;
        Ok(())
    }

    fn apply_input_region(
        compositor: &CompositorState,
        layer: &LayerSurface,
        click_through: bool,
    ) -> Result<(), OverlayError> {
        if click_through {
            let empty_region = Region::new(compositor).map_err(|err| {
                OverlayError::Backend(format!("wayland create empty input region: {err}"))
            })?;
            layer
                .wl_surface()
                .set_input_region(Some(empty_region.wl_region()));
        } else {
            layer.wl_surface().set_input_region(None);
        }
        Ok(())
    }

    fn render_and_commit_kind(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        let Some(entry) = self.surfaces.get_mut(&kind) else {
            return Err(OverlayError::NotOpen(kind));
        };
        if !entry.configured {
            // Protocol requires waiting for the initial configure event before attaching a buffer.
            entry.layer.commit();
            return Ok(());
        }

        // Reclaim every buffer the compositor has already released (`canvas()` returns `Some` only
        // once `wl_buffer::release` has fired for the slot).
        let pool = &mut self.pool;
        entry
            .in_flight_buffers
            .retain(|buf| pool.canvas(buf).is_none());
        if entry.in_flight_buffers.len() >= MAX_IN_FLIGHT_BUFFERS_PER_SURFACE {
            // Compositor is not releasing older buffers: drop this intermediate frame rather than
            // growing `SlotPool` unboundedly. `entry.spec` already holds the newest state, so mark
            // `pending_redraw` to flush it as soon as a buffer is released.
            entry.pending_redraw = true;
            return Ok(());
        }

        let width = entry.width.max(1);
        let height = entry.height.max(1);
        self.renderer.set_style(entry.spec.caption_style.clone().unwrap_or_default());
        let rendered = match entry.spec.caption_text.as_deref() {
            _ if entry.spec.frame.is_some() => entry.spec.frame.as_deref().unwrap().clone(),
            Some(text) => self.renderer.render_caption(
                text,
                width,
                height,
                entry.spec.opacity,
                entry.spec.transparent,
                entry.spec.font_path.as_deref(),
            ),
            None if kind == OverlayKind::Caption && entry.spec.transparent => {
                // Match X11 and Windows: clearing caption text leaves a transparent surface.
                CaptionSurface::transparent(width, height)
            }
            None => self.renderer.render_overlay_backdrop(
                width,
                height,
                entry.spec.opacity,
                entry.spec.transparent,
            ),
        };

        let stride = i32::try_from(rendered.stride())
            .map_err(|_| OverlayError::Backend("wayland shm stride overflow".to_string()))?;
        let buf_w = i32::try_from(rendered.width)
            .map_err(|_| OverlayError::Backend("wayland shm width overflow".to_string()))?;
        let buf_h = i32::try_from(rendered.height)
            .map_err(|_| OverlayError::Backend("wayland shm height overflow".to_string()))?;

        let (buffer, canvas) = self
            .pool
            .create_buffer(buf_w, buf_h, stride, wl_shm::Format::Argb8888)
            .map_err(|err| OverlayError::Backend(format!("wayland shm create_buffer: {err}")))?;

        let copy_len = canvas.len().min(rendered.pixels_bgra.len());
        canvas[..copy_len].copy_from_slice(&rendered.pixels_bgra[..copy_len]);

        let wl_surface = entry.layer.wl_surface();
        // `wl_surface::damage_buffer` requires `wl_compositor` v4+; use `damage` on v1..=v3.
        if wl_surface.version() >= 4 {
            wl_surface.damage_buffer(0, 0, buf_w, buf_h);
        } else {
            wl_surface.damage(0, 0, buf_w, buf_h);
        }
        buffer
            .attach_to(wl_surface)
            .map_err(|err| OverlayError::Backend(format!("wayland buffer attach: {err}")))?;
        entry.layer.commit();
        // Track the attached buffer until `wl_buffer::release` arrives so `SlotPool` memory stays
        // bounded by `MAX_IN_FLIGHT_BUFFERS_PER_SURFACE` even if a compositor stops releasing.
        entry.in_flight_buffers.push(buffer);
        entry.pending_redraw = false;
        Ok(())
    }

    /// Reclaims released `wl_shm` buffers across all surfaces and flushes the latest deferred
    /// update for any surface that previously hit [`MAX_IN_FLIGHT_BUFFERS_PER_SURFACE`].
    fn flush_pending_redraws(&mut self) {
        let pool = &mut self.pool;
        let ready_kinds: Vec<OverlayKind> = self
            .surfaces
            .iter_mut()
            .filter_map(|(&kind, entry)| {
                entry
                    .in_flight_buffers
                    .retain(|buf| pool.canvas(buf).is_none());
                (entry.configured
                    && entry.pending_redraw
                    && entry.in_flight_buffers.len() < MAX_IN_FLIGHT_BUFFERS_PER_SURFACE)
                    .then_some(kind)
            })
            .collect();
        let mut flushed = false;
        for kind in ready_kinds {
            if let Err(err) = self.render_and_commit_kind(kind) {
                eprintln!(
                    "astarot-overlay (wayland): deferred redraw failed for {}: {err}",
                    kind.label()
                );
            } else {
                flushed = true;
            }
        }
        if flushed {
            let _ = self.conn.flush();
        }
    }

    fn handle_command(&mut self, cmd: WaylandCommand) {
        match cmd {
            WaylandCommand::Open { spec, reply } => {
                let res = self.handle_open(spec);
                let _ = self.conn.flush();
                let _ = reply.send(res);
            }
            WaylandCommand::Update { spec, reply } => {
                let res = self.handle_update(spec);
                let _ = self.conn.flush();
                let _ = reply.send(res);
            }
            WaylandCommand::SetClickThrough {
                kind,
                enabled,
                reply,
            } => {
                let res = self.handle_set_click_through(kind, enabled);
                let _ = self.conn.flush();
                let _ = reply.send(res);
            }
            WaylandCommand::Close { kind, reply } => {
                self.surfaces.remove(&kind);
                self.open_kinds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&kind);
                let _ = self.conn.flush();
                let _ = reply.send(Ok(()));
            }
            WaylandCommand::Shutdown => {
                self.surfaces.clear();
                self.open_kinds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clear();
                let _ = self.conn.flush();
                self.loop_signal.stop();
            }
        }
    }

    fn handle_open(&mut self, spec: OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(&spec, WAYLAND_OVERLAY_CAPABILITIES)?;

        let placement = compute_layer_placement(&spec);
        let output = spec.output_origin.map(|origin| {
            self.output_state.outputs().find(|output| {
                self.output_state.info(output).is_some_and(|info| {
                    info.logical_position.unwrap_or(info.location) == origin
                })
            }).ok_or_else(|| OverlayError::Backend("Wayland target output is unavailable".into()))
        }).transpose()?;
        let wl_surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            wl_surface,
            placement.layer,
            Some(layer_namespace(spec.kind)),
            output.as_ref(),
        );
        Self::apply_layer_props(&self.compositor, &layer, &spec, false)?;
        // Initial bufferless commit triggers the compositor's configure event.
        layer.commit();

        let entry = WaylandSurfaceEntry {
            layer,
            width: placement.width,
            height: placement.height,
            configured: false,
            in_flight_buffers: Vec::new(),
            pending_redraw: false,
            spec: spec.clone(),
        };
        self.surfaces.insert(spec.kind, entry);
        self.open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(spec.kind, spec);
        Ok(())
    }

    fn handle_update(&mut self, spec: OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(&spec, WAYLAND_OVERLAY_CAPABILITIES)?;
        let Some((prev_layer, version)) = self.surfaces.get(&spec.kind).map(|entry| {
            (
                compute_layer_placement(&entry.spec).layer,
                layer_surface_version(&entry.layer),
            )
        }) else {
            return Err(OverlayError::NotOpen(spec.kind));
        };

        let next_layer = compute_layer_placement(&spec).layer;
        if prev_layer != next_layer && version < 2 {
            // Protocol v1 has no `set_layer` request: recreate the layer surface cleanly.
            return self.handle_open(spec);
        }

        let Some(entry) = self.surfaces.get_mut(&spec.kind) else {
            return Err(OverlayError::NotOpen(spec.kind));
        };
        let prev_spec = entry.spec.clone();
        let prev_width = entry.width;
        let prev_height = entry.height;
        Self::apply_layer_props(
            &self.compositor,
            &entry.layer,
            &spec,
            prev_layer != next_layer,
        )?;
        entry.width = spec.bounds.width.max(1);
        entry.height = spec.bounds.height.max(1);
        entry.spec = spec.clone();
        if let Err(err) = self.render_and_commit_kind(spec.kind) {
            if let Some(entry) = self.surfaces.get_mut(&spec.kind) {
                let _ = Self::apply_layer_props(
                    &self.compositor,
                    &entry.layer,
                    &prev_spec,
                    prev_layer != next_layer,
                );
                entry.width = prev_width;
                entry.height = prev_height;
                entry.spec = prev_spec;
            }
            return Err(err);
        }
        self.open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(spec.kind, spec);
        Ok(())
    }

    fn handle_set_click_through(
        &mut self,
        kind: OverlayKind,
        enabled: bool,
    ) -> Result<(), OverlayError> {
        let Some(entry) = self.surfaces.get_mut(&kind) else {
            return Err(OverlayError::NotOpen(kind));
        };
        Self::apply_input_region(&self.compositor, &entry.layer, enabled)?;
        entry.spec.click_through = enabled;
        entry.layer.commit();
        if let Some(tracked) = self
            .open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&kind)
        {
            tracked.click_through = enabled;
        }
        Ok(())
    }
}

impl CompositorHandler for WaylandWorkerState {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for WaylandWorkerState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl ShmHandler for WaylandWorkerState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl LayerShellHandler for WaylandWorkerState {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        let closed_kind = self
            .surfaces
            .iter()
            .find(|(_, entry)| &entry.layer == layer)
            .map(|(&kind, _)| kind);
        if let Some(kind) = closed_kind {
            self.surfaces.remove(&kind);
            self.open_kinds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&kind);
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let target_kind = self
            .surfaces
            .iter()
            .find(|(_, entry)| &entry.layer == layer)
            .map(|(&kind, _)| kind);
        let Some(kind) = target_kind else {
            return;
        };
        if let Some(entry) = self.surfaces.get_mut(&kind) {
            if configure.new_size.0 > 0 {
                entry.width = configure.new_size.0;
            }
            if configure.new_size.1 > 0 {
                entry.height = configure.new_size.1;
            }
            entry.configured = true;
        }
        if let Err(err) = self.render_and_commit_kind(kind) {
            eprintln!(
                "astarot-overlay (wayland): initial configure render failed for {}: {err}",
                kind.label()
            );
            // Tear down the unrendered surface so `is_open` stays truthful and the next `show()`
            // recreates it cleanly instead of leaving an invisible surface mapped.
            self.surfaces.remove(&kind);
            self.open_kinds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&kind);
        }
        let _ = self.conn.flush();
    }
}

delegate_dispatch2!(WaylandWorkerState);
delegate_registry!(WaylandWorkerState);

impl ProvidesRegistryState for WaylandWorkerState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

/// Real Wayland `zwlr_layer_shell_v1` overlay backend driven by a dedicated `calloop` thread.
pub struct WaylandOverlayBackend {
    cmd_tx: Sender<WaylandCommand>,
    open_kinds: Arc<Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>>,
    worker: Option<JoinHandle<()>>,
}

impl WaylandOverlayBackend {
    /// Connects to the active Wayland display (`WAYLAND_DISPLAY`), verifies `zwlr_layer_shell_v1`,
    /// `wl_compositor`, and `wl_shm` globals, and starts the overlay event loop thread.
    pub fn connect() -> Result<Self, WaylandConnectError> {
        let conn = Connection::connect_to_env().map_err(|err| {
            WaylandConnectError::Backend(format!("wayland connect failed: {err}"))
        })?;
        Self::connect_with_connection(conn)
    }

    /// Connects using an already-established Wayland [`Connection`] (used by [`Self::connect`]
    /// and by in-process mock Wayland compositor tests).
    pub(crate) fn connect_with_connection(conn: Connection) -> Result<Self, WaylandConnectError> {
        Self::connect_with_timeout(conn, WAYLAND_CONNECT_TIMEOUT)
    }

    pub(crate) fn connect_with_timeout(
        conn: Connection,
        timeout: Duration,
    ) -> Result<Self, WaylandConnectError> {
        let (cmd_tx, cmd_rx) = channel::channel::<WaylandCommand>();
        let open_kinds = Arc::new(Mutex::new(BTreeMap::new()));
        let worker_open = Arc::clone(&open_kinds);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), WaylandConnectError>>(1);

        let worker = thread::Builder::new()
            .name("astarot-overlay-wayland".to_string())
            .spawn(move || run_wayland_worker(conn, cmd_rx, worker_open, ready_tx))
            .map_err(|err| {
                WaylandConnectError::Backend(format!("spawn wayland overlay thread: {err}"))
            })?;

        match ready_rx.recv_timeout(timeout) {
            Ok(Ok(())) => Ok(Self {
                cmd_tx,
                open_kinds,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Do not `join()` a worker blocked inside a stalled compositor handshake; drop the
                // command sender so it exits immediately if the socket later unblocks.
                drop(cmd_tx);
                Err(WaylandConnectError::Backend(
                    "wayland compositor initialization timed out".to_string(),
                ))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = worker.join();
                Err(WaylandConnectError::Backend(
                    "wayland overlay thread exited before completing initialization".to_string(),
                ))
            }
        }
    }

    fn send_and_wait(
        &self,
        cmd: WaylandCommand,
        reply_rx: mpsc::Receiver<Result<(), OverlayError>>,
    ) -> Result<(), OverlayError> {
        self.cmd_tx.send(cmd).map_err(|_| {
            OverlayError::Backend("wayland overlay worker channel closed".to_string())
        })?;
        reply_rx.recv().map_err(|_| {
            OverlayError::Backend("wayland overlay worker dropped reply".to_string())
        })?
    }
}

impl Drop for WaylandOverlayBackend {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WaylandCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl OverlayBackend for WaylandOverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        WAYLAND_OVERLAY_CAPABILITIES
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, WAYLAND_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::Open {
                spec: spec.clone(),
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, WAYLAND_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::Update {
                spec: spec.clone(),
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::SetClickThrough {
                kind,
                enabled,
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        if !self.is_open(kind) {
            return Ok(());
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_and_wait(
            WaylandCommand::Close {
                kind,
                reply: reply_tx,
            },
            reply_rx,
        )
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&kind)
    }

    fn supports_caption_glyph_rendering(&self) -> bool {
        true
    }
}

fn run_wayland_worker(
    conn: Connection,
    cmd_rx: Channel<WaylandCommand>,
    open_kinds: Arc<Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>>,
    ready_tx: mpsc::SyncSender<Result<(), WaylandConnectError>>,
) {
    let (globals, mut event_queue) = match registry_queue_init::<WaylandWorkerState>(&conn) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland registry init failed: {err}"
            ))));
            return;
        }
    };
    let qh = event_queue.handle();

    let compositor = match CompositorState::bind(&globals, &qh) {
        Ok(c) => c,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland wl_compositor unavailable: {err}"
            ))));
            return;
        }
    };
    let layer_shell = match LayerShell::bind(&globals, &qh) {
        Ok(ls) => ls,
        Err(_) => {
            let _ = ready_tx.send(Err(WaylandConnectError::LayerShellUnsupported));
            return;
        }
    };
    let shm = match Shm::bind(&globals, &qh) {
        Ok(s) => s,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland wl_shm unavailable: {err}"
            ))));
            return;
        }
    };
    let pool = match SlotPool::new(480 * 96 * 4, &shm) {
        Ok(p) => p,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "wayland shm SlotPool init failed: {err}"
            ))));
            return;
        }
    };

    let mut event_loop: EventLoop<WaylandWorkerState> = match EventLoop::try_new() {
        Ok(ev) => ev,
        Err(err) => {
            let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
                "calloop EventLoop init failed: {err}"
            ))));
            return;
        }
    };
    let loop_handle = event_loop.handle();
    let loop_signal = event_loop.get_signal();

    if let Err(err) = loop_handle.insert_source(cmd_rx, |event, _, state| match event {
        channel::Event::Msg(cmd) => state.handle_command(cmd),
        channel::Event::Closed => state.handle_command(WaylandCommand::Shutdown),
    }) {
        let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
            "wayland command channel insert failed: {err}"
        ))));
        return;
    }

    let mut state = WaylandWorkerState {
        conn,
        qh: qh.clone(),
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        renderer: CaptionRenderer::new(),
        surfaces: BTreeMap::new(),
        open_kinds,
        loop_signal,
    };

    // OutputState bound wl_output and xdg-output after registry discovery.
    // Read the initial locations before accepting the first Open command.
    if state.output_state.outputs().next().is_some()
        && let Err(err) = event_queue.roundtrip(&mut state)
    {
        let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
            "wayland output discovery failed: {err}"
        ))));
        return;
    }
    if let Err(err) = WaylandSource::new(state.conn.clone(), event_queue).insert(loop_handle.clone()) {
        let _ = ready_tx.send(Err(WaylandConnectError::Backend(format!(
            "wayland calloop source insert failed: {err}"
        ))));
        return;
    }

    let _ = ready_tx.send(Ok(()));
    let _ = event_loop.run(None, &mut state, |state| {
        state.flush_pending_redraws();
    });
    state.surfaces.clear();
    state
        .open_kinds
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OverlayRect;

    #[test]
    fn compute_layer_placement_maps_always_on_top_and_margins() {
        let caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 120,
            y: 48,
            width: 540,
            height: 96,
        });
        let placed = compute_layer_placement(&caption);
        assert_eq!(placed.layer, Layer::Overlay);
        assert_eq!(placed.anchor, Anchor::TOP | Anchor::LEFT);
        assert_eq!(placed.margin_left, 120);
        assert_eq!(placed.margin_top, 48);
        assert_eq!(placed.width, 540);
        assert_eq!(placed.height, 96);
        assert_eq!(placed.exclusive_zone, -1);
        assert_eq!(placed.keyboard_interactivity, KeyboardInteractivity::None);

        let mut non_topmost = caption;
        non_topmost.always_on_top = false;
        non_topmost.bounds.width = 0;
        non_topmost.bounds.height = 0;
        let placed2 = compute_layer_placement(&non_topmost);
        assert_eq!(placed2.layer, Layer::Top);
        assert_eq!(placed2.width, 1);
        assert_eq!(placed2.height, 1);
    }

    #[test]
    fn avatar_frames_anchor_to_the_selected_corner_without_taking_keyboard_focus() {
        let mut spec = OverlayWindowSpec::avatar_default(OverlayRect { x: 0, y: 0, width: 3, height: 4 });
        spec.bottom_margin = Some(20);
        assert!(spec.set_avatar_frame(vec![0; 47]).is_err());
        spec.set_avatar_frame(vec![0; 48]).unwrap();
        for (left, side) in [(true, Anchor::LEFT), (false, Anchor::RIGHT)] {
            spec.avatar_left = left;
            let placed = compute_layer_placement(&spec);
            assert_eq!(placed.anchor, Anchor::BOTTOM | side);
            assert_eq!(placed.keyboard_interactivity, KeyboardInteractivity::None);
            assert_eq!(placed.margin_bottom, 20);
            assert_eq!(placed.exclusive_zone, 0);
        }
    }

    #[test]
    fn a_window_kept_off_the_bottom_edge_is_anchored_to_it() {
        let mut caption = OverlayWindowSpec::caption_default(OverlayRect { x: 192, y: 917, width: 1536, height: 130 });
        caption.bottom_margin = Some(32);
        let placed = compute_layer_placement(&caption);
        // The bottom edge alone: centred across whatever size the output has.
        assert_eq!(placed.anchor, Anchor::BOTTOM);
        assert_eq!((placed.margin_top, placed.margin_bottom, placed.margin_left), (0, 32, 0));
        assert_eq!((placed.width, placed.height), (1536, 130));
    }

    #[test]
    fn layer_namespaces_are_distinct_per_kind() {
        assert_eq!(layer_namespace(OverlayKind::Caption), "astarot-caption");
        assert_eq!(
            layer_namespace(OverlayKind::CompanionHexagram),
            "astarot-companion"
        );
        assert_eq!(layer_namespace(OverlayKind::Avatar), "astarot-avatar");
    }

    #[test]
    fn layer_shell_unsupported_maps_to_explicit_unsupported_error() {
        let err = WaylandConnectError::LayerShellUnsupported.into_overlay_error();
        assert_eq!(
            err,
            OverlayError::Unsupported(WAYLAND_LAYER_SHELL_PROTOCOL_MISSING)
        );
    }

    mod mock_compositor {
        use std::collections::HashMap;
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;
        use std::path::Path;
        use std::sync::{Arc, Mutex};
        use std::thread;
        use std::time::{Duration, Instant};

        use super::*;
        use crate::OverlayManager;

        #[derive(Debug, Default)]
        struct RecordedWaylandTraffic {
            bound_interfaces: Vec<String>,
            layer_surfaces: Vec<(u32, u32, String)>, // (id, layer, namespace)
            shm_buffers: Vec<(u32, i32, i32, i32, u32)>, // (id, w, h, stride, format)
            shm_pool_resizes: Vec<i32>,
            attached_buffers: Vec<u32>,
            input_regions: Vec<u32>,
            damaged_rects: Vec<(i32, i32, i32, i32)>,
            surface_damage_rects: Vec<(i32, i32, i32, i32)>,
            set_layer_calls: Vec<u32>,
            exclusive_zones: Vec<i32>,
            keyboard_interactivities: Vec<u32>,
            configured_serials_acked: Vec<u32>,
        }

        fn push_u32(buf: &mut Vec<u8>, v: u32) {
            buf.extend_from_slice(&v.to_ne_bytes());
        }

        fn push_wl_string(buf: &mut Vec<u8>, s: &str) {
            let bytes = s.as_bytes();
            let len_with_nul = (bytes.len() + 1) as u32;
            push_u32(buf, len_with_nul);
            buf.extend_from_slice(bytes);
            buf.push(0);
            while !buf.len().is_multiple_of(4) {
                buf.push(0);
            }
        }

        fn read_u32(slice: &[u8], off: usize) -> u32 {
            u32::from_ne_bytes(slice[off..off + 4].try_into().unwrap())
        }

        fn read_i32(slice: &[u8], off: usize) -> i32 {
            i32::from_ne_bytes(slice[off..off + 4].try_into().unwrap())
        }

        fn read_wl_string(slice: &[u8], off: usize) -> (String, usize) {
            let len = read_u32(slice, off) as usize;
            let start = off + 4;
            let raw = &slice[start..start + len.saturating_sub(1)];
            let padded = (len + 3) & !3;
            (String::from_utf8_lossy(raw).into_owned(), start + padded)
        }

        fn send_msg(stream: &mut UnixStream, obj_id: u32, opcode: u16, payload: &[u8]) {
            let total = (8 + payload.len()) as u32;
            let mut frame = Vec::with_capacity(total as usize);
            push_u32(&mut frame, obj_id);
            push_u32(&mut frame, (total << 16) | u32::from(opcode));
            frame.extend_from_slice(payload);
            let _ = stream.write_all(&frame);
        }

        struct MockServerControls {
            close_tx: mpsc::Sender<()>,
            release_buffer_tx: mpsc::Sender<u32>,
        }

        fn spawn_mock_wayland_server(
            expose_layer_shell: bool,
        ) -> (
            UnixStream,
            Arc<Mutex<RecordedWaylandTraffic>>,
            MockServerControls,
            thread::JoinHandle<()>,
        ) {
            spawn_mock_wayland_server_with_versions(4, if expose_layer_shell { Some(4) } else { None })
        }

        fn spawn_mock_wayland_server_with_versions(
            compositor_version: u32,
            layer_shell_version: Option<u32>,
        ) -> (
            UnixStream,
            Arc<Mutex<RecordedWaylandTraffic>>,
            MockServerControls,
            thread::JoinHandle<()>,
        ) {
            let (client, mut server) = UnixStream::pair().expect("UnixStream::pair");
            server
                .set_read_timeout(Some(Duration::from_millis(20)))
                .expect("set_read_timeout");
            let recorded = Arc::new(Mutex::new(RecordedWaylandTraffic::default()));
            let rec = Arc::clone(&recorded);
            let (close_tx, close_rx) = mpsc::channel::<()>();
            let (release_buffer_tx, release_buffer_rx) = mpsc::channel::<u32>();

            let handle = thread::spawn(move || {
                let mut objects: HashMap<u32, String> = HashMap::new();
                objects.insert(1, "wl_display".to_string());
                let mut surface_to_layer: HashMap<u32, u32> = HashMap::new();
                let mut configured_layers: HashMap<u32, bool> = HashMap::new();
                let mut last_layer_id: Option<u32> = None;

                let mut hdr = [0_u8; 8];
                loop {
                    while let Ok(buf_id) = release_buffer_rx.try_recv() {
                        // wl_buffer::release (event opcode 0, empty payload).
                        send_msg(&mut server, buf_id, 0, &[]);
                    }
                    if close_rx.try_recv().is_ok()
                        && let Some(layer_id) = last_layer_id
                    {
                        // zwlr_layer_surface_v1::closed (event opcode 1, empty payload).
                        send_msg(&mut server, layer_id, 1, &[]);
                    }
                    match server.read_exact(&mut hdr) {
                        Ok(()) => {}
                        Err(err)
                            if matches!(
                                err.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    }

                    let obj_id = read_u32(&hdr, 0);
                    let word1 = read_u32(&hdr, 4);
                    let size = (word1 >> 16) as usize;
                    let opcode = (word1 & 0xFFFF) as u16;
                    let payload_len = size.saturating_sub(8);
                    let mut payload = vec![0_u8; payload_len];
                    if payload_len > 0 && server.read_exact(&mut payload).is_err() {
                        break;
                    }

                    let iface = objects.get(&obj_id).cloned().unwrap_or_default();
                    match (iface.as_str(), opcode) {
                        // wl_display::sync(callback: new_id)
                        ("wl_display", 0) => {
                            let cb_id = read_u32(&payload, 0);
                            let mut p = Vec::new();
                            push_u32(&mut p, 0);
                            send_msg(&mut server, cb_id, 0, &p); // wl_callback::done
                            let mut del = Vec::new();
                            push_u32(&mut del, cb_id);
                            send_msg(&mut server, 1, 1, &del); // wl_display::delete_id
                        }
                        // wl_display::get_registry(registry: new_id)
                        ("wl_display", 1) => {
                            let reg_id = read_u32(&payload, 0);
                            objects.insert(reg_id, "wl_registry".to_string());
                            let mut globals: Vec<(u32, &str, u32)> =
                                vec![(1, "wl_compositor", compositor_version), (2, "wl_shm", 1)];
                            if let Some(ls_ver) = layer_shell_version {
                                globals.push((3, "zwlr_layer_shell_v1", ls_ver));
                            }
                            for (name, g_iface, version) in globals {
                                let mut p = Vec::new();
                                push_u32(&mut p, name);
                                push_wl_string(&mut p, g_iface);
                                push_u32(&mut p, version);
                                send_msg(&mut server, reg_id, 0, &p); // wl_registry::global
                            }
                        }
                        // wl_registry::bind(name, interface, version, id)
                        ("wl_registry", 0) => {
                            let (bound_iface, next) = read_wl_string(&payload, 4);
                            let new_id = read_u32(&payload, next + 4);
                            objects.insert(new_id, bound_iface.clone());
                            rec.lock()
                                .unwrap()
                                .bound_interfaces
                                .push(bound_iface.clone());
                            if bound_iface == "wl_shm" {
                                for fmt in [0_u32, 1_u32] {
                                    let mut p = Vec::new();
                                    push_u32(&mut p, fmt);
                                    send_msg(&mut server, new_id, 0, &p); // wl_shm::format
                                }
                            }
                        }
                        // wl_compositor::create_surface(id)
                        ("wl_compositor", 0) => {
                            let id = read_u32(&payload, 0);
                            objects.insert(id, "wl_surface".to_string());
                        }
                        // wl_compositor::create_region(id)
                        ("wl_compositor", 1) => {
                            let id = read_u32(&payload, 0);
                            objects.insert(id, "wl_region".to_string());
                        }
                        // wl_shm::create_pool(id, size) (fd discarded by read on Linux)
                        ("wl_shm", 0) => {
                            let id = read_u32(&payload, 0);
                            objects.insert(id, "wl_shm_pool".to_string());
                        }
                        // wl_shm_pool::create_buffer(id, offset, w, h, stride, format)
                        ("wl_shm_pool", 0) => {
                            let id = read_u32(&payload, 0);
                            let w = read_i32(&payload, 8);
                            let h = read_i32(&payload, 12);
                            let stride = read_i32(&payload, 16);
                            let format = read_u32(&payload, 20);
                            objects.insert(id, "wl_buffer".to_string());
                            rec.lock()
                                .unwrap()
                                .shm_buffers
                                .push((id, w, h, stride, format));
                        }
                        // wl_shm_pool::resize(size)
                        ("wl_shm_pool", 2) => {
                            let size = read_i32(&payload, 0);
                            rec.lock().unwrap().shm_pool_resizes.push(size);
                        }
                        // zwlr_layer_shell_v1::get_layer_surface(id, surface, output, layer, ns)
                        ("zwlr_layer_shell_v1", 0) => {
                            let id = read_u32(&payload, 0);
                            let surface_id = read_u32(&payload, 4);
                            let layer = read_u32(&payload, 12);
                            let (ns, _) = read_wl_string(&payload, 16);
                            objects.insert(id, "zwlr_layer_surface_v1".to_string());
                            surface_to_layer.insert(surface_id, id);
                            configured_layers.insert(id, false);
                            last_layer_id = Some(id);
                            rec.lock().unwrap().layer_surfaces.push((id, layer, ns));
                        }
                        // zwlr_layer_surface_v1::set_exclusive_zone(zone)
                        ("zwlr_layer_surface_v1", 2) => {
                            rec.lock()
                                .unwrap()
                                .exclusive_zones
                                .push(read_i32(&payload, 0));
                        }
                        // zwlr_layer_surface_v1::set_keyboard_interactivity(val)
                        ("zwlr_layer_surface_v1", 4) => {
                            rec.lock()
                                .unwrap()
                                .keyboard_interactivities
                                .push(read_u32(&payload, 0));
                        }
                        // zwlr_layer_surface_v1::ack_configure(serial)
                        ("zwlr_layer_surface_v1", 6) => {
                            rec.lock()
                                .unwrap()
                                .configured_serials_acked
                                .push(read_u32(&payload, 0));
                        }
                        // zwlr_layer_surface_v1::set_layer(layer) (since v2)
                        ("zwlr_layer_surface_v1", 8) => {
                            rec.lock()
                                .unwrap()
                                .set_layer_calls
                                .push(read_u32(&payload, 0));
                        }
                        // wl_surface::attach(buffer, x, y)
                        ("wl_surface", 1) => {
                            let buf_id = read_u32(&payload, 0);
                            rec.lock().unwrap().attached_buffers.push(buf_id);
                        }
                        // wl_surface::damage(x, y, w, h) (v1..=v3)
                        ("wl_surface", 2) => {
                            rec.lock().unwrap().surface_damage_rects.push((
                                read_i32(&payload, 0),
                                read_i32(&payload, 4),
                                read_i32(&payload, 8),
                                read_i32(&payload, 12),
                            ));
                        }
                        // wl_surface::set_input_region(region)
                        ("wl_surface", 5) => {
                            let region_id = read_u32(&payload, 0);
                            rec.lock().unwrap().input_regions.push(region_id);
                        }
                        // wl_surface::commit()
                        ("wl_surface", 6) => {
                            if let Some(&layer_id) = surface_to_layer.get(&obj_id)
                                && !configured_layers.get(&layer_id).copied().unwrap_or(false)
                            {
                                configured_layers.insert(layer_id, true);
                                // zwlr_layer_surface_v1::configure(serial=42, width=0, height=0)
                                let mut p = Vec::new();
                                push_u32(&mut p, 42);
                                push_u32(&mut p, 0);
                                push_u32(&mut p, 0);
                                send_msg(&mut server, layer_id, 0, &p);
                            }
                        }
                        // wl_surface::damage_buffer(x, y, w, h) (v4+)
                        ("wl_surface", 9) => {
                            rec.lock().unwrap().damaged_rects.push((
                                read_i32(&payload, 0),
                                read_i32(&payload, 4),
                                read_i32(&payload, 8),
                                read_i32(&payload, 12),
                            ));
                        }
                        _ => {}
                    }
                }
            });

            (
                client,
                recorded,
                MockServerControls {
                    close_tx,
                    release_buffer_tx,
                },
                handle,
            )
        }

        fn wait_for(timeout: Duration, mut pred: impl FnMut() -> bool) {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if pred() {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out waiting for mock Wayland compositor state");
        }

        #[test]
        fn mock_wlroots_compositor_full_layer_shell_click_through_and_shm_glyph_lifecycle() {
            let (client, recorded, controls, server_thread) = spawn_mock_wayland_server(true);
            let conn = Connection::from_socket(client).expect("Connection::from_socket");
            let backend = WaylandOverlayBackend::connect_with_connection(conn)
                .expect("connect to mock wlroots/KDE Wayland compositor");
            assert!(backend.supports_caption_glyph_rendering());
            let mut mgr = OverlayManager::new(backend);

            let font_path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .and_then(Path::parent)
                .expect("repo root")
                .join("fonts")
                .join("NotoSansJP[wght].ttf");

            let mut spec = OverlayWindowSpec::caption_default(OverlayRect {
                x: 80,
                y: 40,
                width: 480,
                height: 96,
            })
            .with_caption_text("Wayland 字幕テスト")
            .with_font_path(font_path);
            mgr.show(&spec).expect("open Wayland caption layer surface");

            // Initial commit triggers configure -> shm Argb8888 buffer attach + damage_buffer.
            wait_for(Duration::from_secs(3), || {
                let r = recorded.lock().unwrap();
                !r.attached_buffers.is_empty() && !r.damaged_rects.is_empty()
            });
            {
                let r = recorded.lock().unwrap();
                assert_eq!(r.layer_surfaces.len(), 1);
                assert_eq!(r.layer_surfaces[0].1, 3, "Layer::Overlay == 3");
                assert_eq!(r.layer_surfaces[0].2, "astarot-caption");
                assert!(r.exclusive_zones.contains(&-1));
                assert!(r.keyboard_interactivities.contains(&0));
                assert!(r.configured_serials_acked.contains(&42));
                assert_eq!(r.shm_buffers[0].1, 480);
                assert_eq!(r.shm_buffers[0].2, 96);
                assert_eq!(r.shm_buffers[0].3, 480 * 4);
                assert_eq!(r.shm_buffers[0].4, 0, "wl_shm::Format::Argb8888 == 0");
                assert!(
                    r.input_regions.first().copied().unwrap_or(0) != 0,
                    "click_through=true must set a non-null empty wl_region"
                );
            }

            // Toggle click-through off -> null input region (0), then back on -> non-zero region.
            mgr.set_click_through(OverlayKind::Caption, false)
                .expect("disable click-through");
            wait_for(Duration::from_secs(3), || {
                recorded.lock().unwrap().input_regions.contains(&0)
            });
            mgr.set_click_through(OverlayKind::Caption, true)
                .expect("re-enable click-through");
            wait_for(Duration::from_secs(3), || {
                let r = recorded.lock().unwrap();
                r.input_regions.len() >= 3 && *r.input_regions.last().unwrap() != 0
            });

            // Updating caption text attaches a fresh shm buffer.
            spec.caption_text = Some("更新後の日本語字幕".to_string());
            mgr.show(&spec).expect("update Wayland caption");
            wait_for(Duration::from_secs(3), || {
                recorded.lock().unwrap().attached_buffers.len() >= 2
            });

            // Compositor-initiated closed event removes the overlay from `is_open`.
            controls
                .close_tx
                .send(())
                .expect("trigger compositor closed event");
            wait_for(Duration::from_secs(3), || !mgr.is_open(OverlayKind::Caption));

            drop(mgr);
            let _ = server_thread.join();
        }

        #[test]
        fn mock_gnome_mutter_compositor_without_layer_shell_returns_unsupported() {
            let (client, recorded, _close_tx, server_thread) = spawn_mock_wayland_server(false);
            let conn = Connection::from_socket(client).expect("Connection::from_socket");
            let err = WaylandOverlayBackend::connect_with_connection(conn)
                .err()
                .expect("GNOME/Mutter mock without zwlr_layer_shell_v1 must fail");
            assert_eq!(err, WaylandConnectError::LayerShellUnsupported);
            assert!(
                !recorded
                    .lock()
                    .unwrap()
                    .bound_interfaces
                    .iter()
                    .any(|i| i == "zwlr_layer_shell_v1")
            );
            let _ = server_thread.join();
        }

        #[test]
        fn mock_wayland_v1_layer_shell_and_v3_compositor_uses_damage_and_skips_set_layer() {
            let (client, recorded, _close_tx, server_thread) =
                spawn_mock_wayland_server_with_versions(3, Some(1));
            let conn = Connection::from_socket(client).expect("Connection::from_socket");
            let backend = WaylandOverlayBackend::connect_with_connection(conn)
                .expect("connect to v3 compositor + v1 layer-shell");
            let mut mgr = OverlayManager::new(backend);

            let mut spec = OverlayWindowSpec::caption_default(OverlayRect {
                x: 20,
                y: 20,
                width: 320,
                height: 80,
            })
            .with_caption_text("v1/v3 互換テスト");
            mgr.show(&spec).expect("open on v1 layer-shell");
            wait_for(Duration::from_secs(3), || {
                !recorded.lock().unwrap().attached_buffers.is_empty()
            });

            // Change always_on_top (layer Overlay -> Top): v1 must recreate surface rather than
            // issuing `set_layer` (opcode 8, introduced in v2).
            spec.always_on_top = false;
            mgr.show(&spec).expect("recreate surface on v1 layer change");
            wait_for(Duration::from_secs(3), || {
                recorded.lock().unwrap().layer_surfaces.len() >= 2
            });

            {
                let r = recorded.lock().unwrap();
                assert!(
                    r.set_layer_calls.is_empty(),
                    "must never send zwlr_layer_surface_v1::set_layer on v1"
                );
                assert!(
                    r.damaged_rects.is_empty(),
                    "must not send wl_surface::damage_buffer on wl_compositor v3"
                );
                assert!(
                    !r.surface_damage_rects.is_empty(),
                    "must send wl_surface::damage on wl_compositor v3"
                );
            }
            drop(mgr);
            let _ = server_thread.join();
        }

        #[test]
        fn mock_unresponsive_wayland_socket_times_out_without_hanging() {
            let (client, _silent_server) = UnixStream::pair().expect("UnixStream::pair");
            let conn = Connection::from_socket(client).expect("Connection::from_socket");
            let started = Instant::now();
            let err = WaylandOverlayBackend::connect_with_timeout(conn, Duration::from_millis(120))
                .err()
                .expect("unresponsive compositor must time out");
            assert!(
                matches!(err, WaylandConnectError::Backend(_)),
                "expected timeout Backend error, got {err:?}"
            );
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "timeout must return promptly without blocking on worker.join()"
            );
        }

        #[test]
        fn mock_wayland_caps_unreleased_slot_pool_buffers_and_flushes_latest_on_release() {
            let (client, recorded, controls, server_thread) = spawn_mock_wayland_server(true);
            let conn = Connection::from_socket(client).expect("Connection::from_socket");
            let backend = WaylandOverlayBackend::connect_with_connection(conn)
                .expect("connect to mock Wayland compositor");
            let mut mgr = OverlayManager::new(backend);

            let mut spec = OverlayWindowSpec::caption_default(OverlayRect {
                x: 80,
                y: 40,
                width: 480,
                height: 96,
            })
            .with_caption_text("初期字幕");
            mgr.show(&spec).expect("open Wayland caption surface");

            // Wait for initial configure + first buffer attach.
            wait_for(Duration::from_secs(3), || {
                !recorded.lock().unwrap().attached_buffers.is_empty()
            });

            // Push 10 rapid updates while the mock compositor withholds `wl_buffer::release`.
            for i in 1..=10 {
                spec.caption_text = Some(format!("更新字幕 #{i}"));
                mgr.show(&spec).expect("update Wayland caption");
            }
            // Wait until the surface fills its unreleased buffer budget.
            wait_for(Duration::from_secs(3), || {
                recorded.lock().unwrap().attached_buffers.len()
                    >= MAX_IN_FLIGHT_BUFFERS_PER_SURFACE
            });
            // Give the socket a brief moment to verify no extra buffers arrive above the cap.
            thread::sleep(Duration::from_millis(60));

            let oldest_buf_id = {
                let r = recorded.lock().unwrap();
                assert_eq!(
                    r.attached_buffers.len(),
                    MAX_IN_FLIGHT_BUFFERS_PER_SURFACE,
                    "frames beyond MAX_IN_FLIGHT_BUFFERS_PER_SURFACE must be dropped when compositor withholds wl_buffer::release"
                );
                assert_eq!(
                    r.shm_buffers.len(),
                    MAX_IN_FLIGHT_BUFFERS_PER_SURFACE,
                    "SlotPool must not allocate unbounded wl_buffers while older buffers remain unreleased"
                );
                let frame_bytes = 480_i32 * 96 * 4;
                if let Some(&max_pool_size) = r.shm_pool_resizes.iter().max() {
                    assert!(
                        max_pool_size <= frame_bytes * (MAX_IN_FLIGHT_BUFFERS_PER_SURFACE as i32) * 2,
                        "SlotPool mmap size grew unexpectedly: {max_pool_size} bytes"
                    );
                }
                r.attached_buffers[0]
            };

            // Release the oldest buffer -> worker should reclaim its slot and flush the latest
            // coalesced caption update exactly once (not all dropped intermediate frames).
            controls
                .release_buffer_tx
                .send(oldest_buf_id)
                .expect("send wl_buffer::release");
            wait_for(Duration::from_secs(3), || {
                recorded.lock().unwrap().attached_buffers.len()
                    > MAX_IN_FLIGHT_BUFFERS_PER_SURFACE
            });
            thread::sleep(Duration::from_millis(60));
            {
                let r = recorded.lock().unwrap();
                assert_eq!(
                    r.attached_buffers.len(),
                    MAX_IN_FLIGHT_BUFFERS_PER_SURFACE + 1,
                    "all dropped intermediate updates must coalesce into one latest redraw upon release"
                );
            }

            drop(mgr);
            let _ = server_thread.join();
        }
    }
}
