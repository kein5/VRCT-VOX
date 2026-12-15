//! OS-native window boundary for frameless, transparent, click-through desktop overlays.
//!
//! ASTAROT uses three desktop overlay window classes that require OS capabilities outside standard
//! application windows:
//! 1. **Caption overlay** (`caption_overlay`): frameless, transparent, always-on-top, click-through
//!    (toggleable while repositioning).
//! 2. **Tray companion hexagram** (`companion_handle`): frameless, transparent, skip-taskbar,
//!    always-on-top floating handle.
//! 3. **Talk AI avatar overlay** (`avatar_overlay`): frameless, transparent, always-on-top,
//!    click-through corner window.
//!
//! These were missing from CPUI when this crate was written. Since `cpui 0.2.0` (cpui#80) its own
//! window options cover them on Windows. On X11 it lacks `skip_taskbar` and, without a
//! compositing manager, transparency, and Wayland lacks most of them
//! ([`CPUI_0_2_0_MISSING_FEATURES`]). Keeping this crate separate from `astarot-ui` confines the
//! OS-specific window APIs it uses meanwhile (Win32 `WS_EX_LAYERED` / `WS_EX_TRANSPARENT` / DWM,
//! Wayland layer-shell / X11 override-redirect) behind [`OverlayBackend`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

pub mod caption;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(windows)]
pub mod windows;

/// Logical desktop overlay window classes managed by ASTAROT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OverlayKind {
    /// Desktop subtitle / caption overlay (`caption_overlay`).
    Caption,
    /// Tray companion floating hexagram handle (`companion_handle`).
    CompanionHexagram,
    /// Talk AI desktop avatar corner overlay (`avatar_overlay`).
    Avatar,
}

impl OverlayKind {
    /// Stable window label matching the existing Tauri host labels.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Caption => "caption_overlay",
            Self::CompanionHexagram => "companion_handle",
            Self::Avatar => "avatar_overlay",
        }
    }
}

/// Screen-space rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Desired OS window attributes for a desktop overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayWindowSpec {
    pub kind: OverlayKind,
    pub title: String,
    pub bounds: OverlayRect,
    pub always_on_top: bool,
    pub decorations: bool,
    pub transparent: bool,
    pub click_through: bool,
    pub skip_taskbar: bool,
    pub opacity: f32,
    /// Optional caption text rendered directly into the overlay client area by the dedicated
    /// glyph rendering layer (`crate::caption`). Coexists with [`Self::title`].
    pub caption_text: Option<String>,
    /// Optional path to a bundled or user-selected TrueType/OpenType font file for caption glyph
    /// rendering (falls back to bundled discovery and OS Japanese fonts when `None`).
    pub font_path: Option<PathBuf>,
    /// The look of the caption: its size, plate and text. The renderer's default when None.
    pub caption_style: Option<caption::CaptionStyle>,
    /// For a backend that cannot tell the size of the screen it shows on
    /// ([`OverlayBackend::work_area`] is None): a window kept this far above the screen's bottom
    /// edge, centred across it, instead of at [`Self::bounds`]' place. None for a window placed
    /// by its bounds.
    pub bottom_margin: Option<i32>,
    /// A validated, premultiplied BGRA frame shared with the window thread.
    frame: Option<std::sync::Arc<caption::CaptionSurface>>,
    pub avatar_left: bool,
    /// Logical origin of the Wayland output. None lets the compositor choose.
    pub output_origin: Option<(i32, i32)>,
}

impl OverlayWindowSpec {
    pub fn set_avatar_frame(&mut self, pixels_bgra: Vec<u8>) -> Result<(), OverlayError> {
        let OverlayRect { width, height, .. } = self.bounds;
        if self.kind != OverlayKind::Avatar || width == 0 || height == 0
            || width.checked_mul(height).and_then(|n| n.checked_mul(4)).map(|n| n as usize) != Some(pixels_bgra.len())
        {
            return Err(OverlayError::Backend("invalid avatar frame".into()));
        }
        self.frame = Some(std::sync::Arc::new(caption::CaptionSurface { width, height, pixels_bgra }));
        Ok(())
    }

    /// Default specification for the desktop caption overlay.
    pub fn caption_default(bounds: OverlayRect) -> Self {
        Self {
            kind: OverlayKind::Caption,
            title: "ASTAROT Captions".to_string(),
            bounds,
            always_on_top: true,
            decorations: false,
            transparent: true,
            click_through: true,
            skip_taskbar: true,
            opacity: 1.0,
            caption_text: None,
            font_path: None,
            caption_style: None,
            bottom_margin: None,
            frame: None,
            avatar_left: false,
            output_origin: None,
        }
    }

    /// Default specification for the tray companion hexagram handle.
    pub fn companion_hexagram_default(bounds: OverlayRect) -> Self {
        Self {
            kind: OverlayKind::CompanionHexagram,
            title: "ASTAROT Companion".to_string(),
            bounds,
            always_on_top: true,
            decorations: false,
            transparent: true,
            click_through: false,
            skip_taskbar: true,
            opacity: 1.0,
            caption_text: None,
            font_path: None,
            caption_style: None,
            bottom_margin: None,
            frame: None,
            avatar_left: false,
            output_origin: None,
        }
    }

    /// Default specification for the Talk AI corner avatar overlay.
    pub fn avatar_default(bounds: OverlayRect) -> Self {
        Self {
            kind: OverlayKind::Avatar,
            title: "ASTAROT Avatar".to_string(),
            bounds,
            always_on_top: true,
            decorations: false,
            transparent: true,
            click_through: true,
            skip_taskbar: true,
            opacity: 1.0,
            caption_text: None,
            font_path: None,
            caption_style: None,
            bottom_margin: None,
            frame: None,
            avatar_left: false,
            output_origin: None,
        }
    }

    /// Sets the caption body text rendered into the overlay window client area.
    #[must_use]
    pub fn with_caption_text(mut self, text: impl Into<String>) -> Self {
        self.caption_text = Some(text.into());
        self
    }

    /// Sets an explicit font file path for caption glyph rendering.
    #[must_use]
    pub fn with_font_path(mut self, path: PathBuf) -> Self {
        self.font_path = Some(path);
        self
    }
}

/// Capabilities reported by an [`OverlayBackend`] implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OverlayCapabilities {
    pub always_on_top: bool,
    pub frameless: bool,
    pub transparent: bool,
    pub click_through: bool,
    pub skip_taskbar: bool,
    pub programmatic_placement: bool,
}

/// What `cpui 0.2.0`'s own window options give an overlay on Windows, as its documentation says:
/// `Options::decorations`, `transparent`, `always_on_top`, `click_through` (also
/// `Ui::set_click_through` while open), `skip_taskbar` and `position`, with the screens' work
/// areas from `Ui::monitors` (cpui#80).
pub const CPUI_0_2_0_WINDOWS_CAPABILITIES: OverlayCapabilities = OverlayCapabilities {
    always_on_top: true,
    frameless: true,
    transparent: true,
    click_through: true,
    skip_taskbar: true,
    programmatic_placement: true,
};

/// The same on X11. Transparency needs a compositing manager: without one the window stays
/// opaque. `skip_taskbar` is ignored.
pub const CPUI_0_2_0_X11_CAPABILITIES: OverlayCapabilities = OverlayCapabilities {
    skip_taskbar: false,
    ..CPUI_0_2_0_WINDOWS_CAPABILITIES
};

/// The same on Wayland, where CPUI keeps the window opaque and ignores `always_on_top`,
/// `skip_taskbar` and the window's position.
pub const CPUI_0_2_0_WAYLAND_CAPABILITIES: OverlayCapabilities = OverlayCapabilities {
    always_on_top: false,
    frameless: true,
    transparent: false,
    click_through: true,
    skip_taskbar: false,
    programmatic_placement: false,
};

/// What `cpui 0.2.0` still lacks for these overlays, which the OS-native backends of this crate
/// provide.
pub const CPUI_0_2_0_MISSING_FEATURES: &[&str] = &[
    "X11: transparency without a compositing manager",
    "X11, Wayland: skip_taskbar (skip-taskbar hint)",
    "Wayland: transparent windows, always on top and programmatic placement",
    "Wayland layer-shell / X11 override-redirect overlay surface negotiation",
];

/// Errors returned by overlay lifecycle operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayError {
    /// The active backend does not support a required attribute of the requested overlay.
    Unsupported(&'static str),
    /// Tried to update or close an overlay that is not currently open.
    NotOpen(OverlayKind),
    /// OS backend error detail.
    Backend(String),
}

impl fmt::Display for OverlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(feature) => write!(f, "overlay backend lacks required feature: {feature}"),
            Self::NotOpen(kind) => write!(f, "overlay {} is not open", kind.label()),
            Self::Backend(msg) => write!(f, "overlay backend error: {msg}"),
        }
    }
}

impl std::error::Error for OverlayError {}

/// Platform-specific backend boundary for creating and updating OS overlay windows.
pub trait OverlayBackend: Send {
    fn capabilities(&self) -> OverlayCapabilities;
    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError>;
    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError>;
    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError>;
    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError>;
    fn is_open(&self, kind: OverlayKind) -> bool;

    /// Returns `true` when this backend renders [`OverlayWindowSpec::caption_text`] directly into
    /// the overlay client area using the shared glyph rendering layer.
    fn supports_caption_glyph_rendering(&self) -> bool {
        false
    }

    /// The part of the screen a window may take without covering the taskbar or the panels,
    /// in the same pixels as [`OverlayWindowSpec::bounds`]; None where it cannot be told.
    fn work_area(&self) -> Option<OverlayRect> {
        None
    }
}

impl OverlayBackend for Box<dyn OverlayBackend> {
    fn capabilities(&self) -> OverlayCapabilities {
        (**self).capabilities()
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        (**self).open(spec)
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        (**self).update(spec)
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        (**self).set_click_through(kind, enabled)
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        (**self).close(kind)
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        (**self).is_open(kind)
    }

    fn supports_caption_glyph_rendering(&self) -> bool {
        (**self).supports_caption_glyph_rendering()
    }

    fn work_area(&self) -> Option<OverlayRect> {
        (**self).work_area()
    }
}

/// Constructs the OS-native overlay backend for the current platform, or returns an explicit
/// [`OverlayError::Unsupported`] when the current OS/display server lacks a native backend.
pub fn default_overlay_backend() -> Result<Box<dyn OverlayBackend>, OverlayError> {
    #[cfg(windows)]
    {
        Ok(Box::new(windows::WindowsOverlayBackend::new()?))
    }
    #[cfg(target_os = "linux")]
    {
        linux::default_linux_backend()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err(OverlayError::Unsupported(
            "OS-native overlay backend is only implemented for Windows and Linux (Wayland layer-shell / X11)",
        ))
    }
}

/// Validates that `caps` satisfies every window attribute required by `spec`.
pub fn validate_spec_against_capabilities(
    spec: &OverlayWindowSpec,
    caps: OverlayCapabilities,
) -> Result<(), OverlayError> {
    if spec.always_on_top && !caps.always_on_top {
        return Err(OverlayError::Unsupported("always_on_top"));
    }
    if !spec.decorations && !caps.frameless {
        return Err(OverlayError::Unsupported("frameless (decorations = false)"));
    }
    if spec.transparent && !caps.transparent {
        return Err(OverlayError::Unsupported("transparent"));
    }
    if spec.click_through && !caps.click_through {
        return Err(OverlayError::Unsupported("click_through"));
    }
    if spec.skip_taskbar && !caps.skip_taskbar {
        return Err(OverlayError::Unsupported("skip_taskbar"));
    }
    Ok(())
}

/// In-memory no-op backend used by tests and by builds before OS-native overlay backends are wired.
#[derive(Debug, Default)]
pub struct NoopOverlayBackend {
    capabilities: OverlayCapabilities,
    open_windows: BTreeMap<OverlayKind, OverlayWindowSpec>,
}

impl NoopOverlayBackend {
    /// Creates a no-op backend reporting `capabilities`.
    pub fn with_capabilities(capabilities: OverlayCapabilities) -> Self {
        Self {
            capabilities,
            open_windows: BTreeMap::new(),
        }
    }

    /// Returns the stored specification for an open overlay, if any.
    pub fn spec(&self, kind: OverlayKind) -> Option<&OverlayWindowSpec> {
        self.open_windows.get(&kind)
    }
}

impl OverlayBackend for NoopOverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        self.capabilities
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, self.capabilities)?;
        self.open_windows.insert(spec.kind, spec.clone());
        Ok(())
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        if !self.open_windows.contains_key(&spec.kind) {
            return Err(OverlayError::NotOpen(spec.kind));
        }
        validate_spec_against_capabilities(spec, self.capabilities)?;
        self.open_windows.insert(spec.kind, spec.clone());
        Ok(())
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        if enabled && !self.capabilities.click_through {
            return Err(OverlayError::Unsupported("click_through"));
        }
        let Some(spec) = self.open_windows.get_mut(&kind) else {
            return Err(OverlayError::NotOpen(kind));
        };
        spec.click_through = enabled;
        Ok(())
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        self.open_windows.remove(&kind);
        Ok(())
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.open_windows.contains_key(&kind)
    }
}

/// High-level manager coordinating ASTAROT's desktop overlay windows over any [`OverlayBackend`].
pub struct OverlayManager<B: OverlayBackend> {
    backend: B,
}

impl<B: OverlayBackend> OverlayManager<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn capabilities(&self) -> OverlayCapabilities {
        self.backend.capabilities()
    }

    /// Opens or updates an overlay window after checking backend capabilities.
    ///
    /// If the window closed asynchronously between `is_open()` and `update()` (for example,
    /// compositor-initiated close on Wayland or user close on Win32), recovers by calling
    /// `open()` once so the caption update is not dropped.
    pub fn show(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, self.backend.capabilities())?;
        if self.backend.is_open(spec.kind) {
            match self.backend.update(spec) {
                Ok(()) => Ok(()),
                Err(OverlayError::NotOpen(_)) => self.backend.open(spec),
                Err(err) => Err(err),
            }
        } else {
            self.backend.open(spec)
        }
    }

    pub fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        self.backend.set_click_through(kind, enabled)
    }

    pub fn hide(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        self.backend.close(kind)
    }

    pub fn is_open(&self, kind: OverlayKind) -> bool {
        self.backend.is_open(kind)
    }

    /// The part of the screen a window may take ([`OverlayBackend::work_area`]).
    pub fn work_area(&self) -> Option<OverlayRect> {
        self.backend.work_area()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_OS_CAPS: OverlayCapabilities = OverlayCapabilities {
        always_on_top: true,
        frameless: true,
        transparent: true,
        click_through: true,
        skip_taskbar: true,
        programmatic_placement: true,
    };

    #[test]
    fn cpui_0_2_0_holds_the_caption_overlay_on_windows_only() {
        let caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 100,
            y: 800,
            width: 900,
            height: 120,
        });
        let mut mgr = OverlayManager::new(NoopOverlayBackend::with_capabilities(CPUI_0_2_0_WINDOWS_CAPABILITIES));
        assert_eq!(mgr.show(&caption), Ok(()));
        assert_eq!(CPUI_0_2_0_WINDOWS_CAPABILITIES, FULL_OS_CAPS, "every overlay, the companion handle too");
        // The caption stays out of the taskbar, which CPUI leaves to Windows alone.
        let mut mgr = OverlayManager::new(NoopOverlayBackend::with_capabilities(CPUI_0_2_0_X11_CAPABILITIES));
        assert_eq!(mgr.show(&caption), Err(OverlayError::Unsupported("skip_taskbar")));
        let mut mgr = OverlayManager::new(NoopOverlayBackend::with_capabilities(CPUI_0_2_0_WAYLAND_CAPABILITIES));
        assert_eq!(mgr.show(&caption), Err(OverlayError::Unsupported("always_on_top")));
        assert!(!mgr.is_open(OverlayKind::Caption));
        assert!(!CPUI_0_2_0_MISSING_FEATURES.is_empty());
    }

    #[test]
    fn capable_backend_manages_all_three_overlay_kinds_and_click_through() {
        let mut mgr = OverlayManager::new(NoopOverlayBackend::with_capabilities(FULL_OS_CAPS));
        let caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 0,
            y: 0,
            width: 800,
            height: 100,
        });
        let companion = OverlayWindowSpec::companion_hexagram_default(OverlayRect {
            x: 1600,
            y: 900,
            width: 120,
            height: 120,
        });
        let avatar = OverlayWindowSpec::avatar_default(OverlayRect {
            x: 1400,
            y: 600,
            width: 320,
            height: 480,
        });

        mgr.show(&caption).expect("open caption");
        mgr.show(&companion).expect("open companion");
        mgr.show(&avatar).expect("open avatar");
        assert!(mgr.is_open(OverlayKind::Caption));
        assert!(mgr.is_open(OverlayKind::CompanionHexagram));
        assert!(mgr.is_open(OverlayKind::Avatar));

        // Repositioning caption temporarily disables click-through.
        mgr.set_click_through(OverlayKind::Caption, false)
            .expect("disable click-through");
        assert!(!mgr.backend().spec(OverlayKind::Caption).unwrap().click_through);

        mgr.hide(OverlayKind::Avatar).expect("close avatar");
        assert!(!mgr.is_open(OverlayKind::Avatar));
        assert_eq!(
            mgr.set_click_through(OverlayKind::Avatar, true),
            Err(OverlayError::NotOpen(OverlayKind::Avatar))
        );
    }

    #[test]
    fn show_reopens_when_update_races_with_asynchronous_close() {
        struct RacingCloseBackend {
            open_calls: usize,
            update_calls: usize,
            is_open: bool,
        }
        impl OverlayBackend for RacingCloseBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                FULL_OS_CAPS
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.open_calls += 1;
                self.is_open = true;
                Ok(())
            }
            fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.update_calls += 1;
                self.is_open = false;
                Err(OverlayError::NotOpen(spec.kind))
            }
            fn set_click_through(&mut self, _: OverlayKind, _: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _: OverlayKind) -> Result<(), OverlayError> {
                self.is_open = false;
                Ok(())
            }
            fn is_open(&self, _: OverlayKind) -> bool {
                self.is_open
            }
        }

        let mut mgr = OverlayManager::new(RacingCloseBackend {
            open_calls: 0,
            update_calls: 0,
            is_open: true,
        });
        let caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 10,
            y: 10,
            width: 300,
            height: 80,
        })
        .with_caption_text("競合テスト");
        mgr.show(&caption)
            .expect("show must reopen when update returns NotOpen");
        assert_eq!(mgr.backend().update_calls, 1);
        assert_eq!(mgr.backend().open_calls, 1);
        assert!(mgr.is_open(OverlayKind::Caption));
    }
}
