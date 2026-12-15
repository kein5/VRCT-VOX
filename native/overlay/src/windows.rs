//! Win32 OS-native backend for frameless, transparent, click-through desktop overlays.
//!
//! Uses a dedicated Win32 message-pump thread (`HWND_MESSAGE` coordinator) so every overlay `HWND`
//! is created, modified, and destroyed strictly on its owning thread while exposing a `Send`
//! [`OverlayBackend`] handle.
//!
//! Overlay window styles and caption glyph rendering:
//! - Frameless (`!decorations`): `WS_POPUP`
//! - Caption glyph rendering (`caption_text.is_some()` on frameless overlays): dedicated
//!   software glyph rasterizer ([`crate::caption::CaptionRenderer`]) presented through a 32-bit
//!   premultiplied BGRA Win32 GDI `CreateDIBSection` + `UpdateLayeredWindow` (`ULW_ALPHA` +
//!   `AC_SRC_ALPHA`) for true per-pixel alpha transparency, while preserving `SetWindowTextW`
//!   title updates. Decorated overlays (`decorations = true`) paint via `WM_PAINT` +
//!   `SetDIBitsToDevice`.
//! - Non-caption transparent overlays (`transparent || opacity < 1.0`): `WS_EX_LAYERED` +
//!   `SetLayeredWindowAttributes` + best-effort `DwmExtendFrameIntoClientArea` (`-1` margins)
//! - Click-through (`click_through`): `WS_EX_TRANSPARENT` (toggled dynamically via
//!   `SetWindowLongPtrW` + `SWP_FRAMECHANGED`)
//! - Skip taskbar (`skip_taskbar`): `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`
//! - Always on top (`always_on_top`): `WS_EX_TOPMOST` + `HWND_TOPMOST`

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, BLENDFUNCTION,
    BeginPaint, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EndPaint, GetDC, GetStockObject, InvalidateRect, PAINTSTRUCT, ReleaseDC, SelectObject,
    SetDIBitsToDevice,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    self as w32wm, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE,
    GWL_STYLE, GetMessageW, HWND_MESSAGE, HWND_NOTOPMOST, HWND_TOPMOST, IsWindow, LWA_ALPHA, MSG,
    PostMessageW, PostQuitMessage, RegisterClassExW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos,
    SetWindowTextW, TranslateMessage, ULW_ALPHA, UnregisterClassW, UpdateLayeredWindow, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

use crate::caption::{CaptionRenderer, CaptionSurface};
use crate::{
    OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec,
    validate_spec_against_capabilities,
};

const WM_APP_COMMAND: u32 = WM_APP + 1;
static NEXT_CLASS_SEQ: AtomicU64 = AtomicU64::new(1);

/// Capabilities provided by [`WindowsOverlayBackend`].
pub const WINDOWS_OVERLAY_CAPABILITIES: OverlayCapabilities = OverlayCapabilities {
    always_on_top: true,
    frameless: true,
    transparent: true,
    click_through: true,
    skip_taskbar: true,
    programmatic_placement: true,
};

enum Command {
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
    #[cfg(test)]
    InspectHwnd {
        kind: OverlayKind,
        reply: mpsc::SyncSender<Option<isize>>,
    },
    Shutdown,
}

struct WorkerShared {
    queue: Mutex<VecDeque<Command>>,
    open_kinds: Mutex<BTreeMap<OverlayKind, OverlayWindowSpec>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayeredMode {
    None,
    Attributes,
    PerPixelBitmap,
}

struct WorkerThreadState {
    windows: BTreeMap<OverlayKind, HWND>,
    hwnd_to_kind: BTreeMap<isize, OverlayKind>,
    layered_mode: BTreeMap<OverlayKind, LayeredMode>,
    cached_surfaces: BTreeMap<OverlayKind, CaptionSurface>,
    renderer: CaptionRenderer,
    shared: Arc<WorkerShared>,
}

thread_local! {
    static WORKER_STATE: RefCell<Option<WorkerThreadState>> = const { RefCell::new(None) };
}

/// Real Win32 desktop overlay backend supporting all three ASTAROT overlay window classes
/// (`Caption`, `CompanionHexagram`, `Avatar`).
pub struct WindowsOverlayBackend {
    coord_hwnd: isize,
    shared: Arc<WorkerShared>,
    worker: Option<JoinHandle<()>>,
}

impl WindowsOverlayBackend {
    /// Starts the dedicated Win32 overlay window thread and registers its window classes.
    pub fn new() -> Result<Self, OverlayError> {
        let shared = Arc::new(WorkerShared {
            queue: Mutex::new(VecDeque::new()),
            open_kinds: Mutex::new(BTreeMap::new()),
        });
        let worker_shared = Arc::clone(&shared);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<isize, OverlayError>>(1);
        let seq = NEXT_CLASS_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let coord_class = encode_wide(format!("AstarotOverlayCoord_{pid}_{seq}"));
        let overlay_class = encode_wide(format!("AstarotOverlayWindow_{pid}_{seq}"));

        let worker = thread::Builder::new()
            .name("astarot-overlay-win32".to_string())
            .spawn(move || {
                run_overlay_thread(coord_class, overlay_class, worker_shared, ready_tx);
            })
            .map_err(|err| OverlayError::Backend(format!("spawn win32 overlay thread: {err}")))?;

        let coord_hwnd = match ready_rx.recv() {
            Ok(Ok(hwnd)) => hwnd,
            Ok(Err(err)) => {
                let _ = worker.join();
                return Err(err);
            }
            Err(_) => {
                let _ = worker.join();
                return Err(OverlayError::Backend(
                    "win32 overlay thread exited before initialization".to_string(),
                ));
            }
        };

        Ok(Self {
            coord_hwnd,
            shared,
            worker: Some(worker),
        })
    }

    fn dispatch(&self, cmd: Command) -> Result<(), OverlayError> {
        // Hold the queue lock across `PostMessageW` so a failed post rolls back the queued
        // command atomically before the worker thread can ever observe it.
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        queue.push_back(cmd);
        let posted = unsafe { PostMessageW(self.coord_hwnd as HWND, WM_APP_COMMAND, 0, 0) };
        if posted == 0 {
            let _ = queue.pop_back();
            return Err(OverlayError::Backend(
                "PostMessageW to win32 overlay thread failed".to_string(),
            ));
        }
        Ok(())
    }

    /// Returns the stored specification for an open overlay, if any.
    pub fn spec(&self, kind: OverlayKind) -> Option<OverlayWindowSpec> {
        self.shared
            .open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&kind)
            .cloned()
    }

    #[cfg(test)]
    pub(crate) fn hwnd(&self, kind: OverlayKind) -> Option<isize> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::InspectHwnd {
            kind,
            reply: reply_tx,
        })
        .ok()?;
        reply_rx.recv().ok().flatten()
    }
}

impl Drop for WindowsOverlayBackend {
    fn drop(&mut self) {
        let mut signaled = false;
        if self.coord_hwnd != 0 {
            signaled = self.dispatch(Command::Shutdown).is_ok();
            if !signaled {
                signaled =
                    unsafe { PostMessageW(self.coord_hwnd as HWND, WM_CLOSE, 0, 0) } != 0;
            }
        }
        if signaled && let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl OverlayBackend for WindowsOverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        WINDOWS_OVERLAY_CAPABILITIES
    }

    /// The primary monitor's work area: the screen without the taskbar.
    fn work_area(&self) -> Option<crate::OverlayRect> {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
        let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: SPI_GETWORKAREA writes one RECT to the pointer given.
        let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
        (ok != 0 && area.right > area.left && area.bottom > area.top).then(|| crate::OverlayRect {
            x: area.left,
            y: area.top,
            width: (area.right - area.left) as u32,
            height: (area.bottom - area.top) as u32,
        })
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        validate_spec_against_capabilities(spec, WINDOWS_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::Open {
            spec: spec.clone(),
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        if !self.is_open(spec.kind) {
            return Err(OverlayError::NotOpen(spec.kind));
        }
        validate_spec_against_capabilities(spec, WINDOWS_OVERLAY_CAPABILITIES)?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::Update {
            spec: spec.clone(),
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        if !self.is_open(kind) {
            return Err(OverlayError::NotOpen(kind));
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::SetClickThrough {
            kind,
            enabled,
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        if !self.is_open(kind) {
            return Ok(());
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.dispatch(Command::Close {
            kind,
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| OverlayError::Backend("win32 overlay thread dropped reply".to_string()))??;
        Ok(())
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.shared
            .open_kinds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&kind)
    }

    fn supports_caption_glyph_rendering(&self) -> bool {
        true
    }
}

fn encode_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

fn opacity_to_alpha(opacity: f32) -> u8 {
    let clamped = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    (clamped * 255.0).round() as u8
}

fn desired_layered_mode(spec: &OverlayWindowSpec) -> LayeredMode {
    if !spec.decorations && (spec.caption_text.is_some() || spec.frame.is_some()) {
        LayeredMode::PerPixelBitmap
    } else if spec.transparent || opacity_to_alpha(spec.opacity) < 255 || spec.click_through {
        LayeredMode::Attributes
    } else {
        LayeredMode::None
    }
}

fn compute_styles(spec: &OverlayWindowSpec) -> (u32, u32) {
    let style = if spec.decorations {
        WS_OVERLAPPEDWINDOW
    } else {
        WS_POPUP
    };
    let mut ex_style = 0_u32;
    // Top-level Win32 input click-through and per-pixel caption rendering both require
    // `WS_EX_LAYERED`.
    if desired_layered_mode(spec) != LayeredMode::None {
        ex_style |= WS_EX_LAYERED;
    }
    if spec.click_through {
        ex_style |= WS_EX_TRANSPARENT;
    }
    if spec.skip_taskbar {
        ex_style |= WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    }
    if spec.always_on_top {
        ex_style |= WS_EX_TOPMOST;
    }
    (style, ex_style)
}

/// Presents a premultiplied BGRA8888 [`CaptionSurface`] onto a layered Win32 `HWND` using a
/// 32-bit top-down GDI DIB section and `UpdateLayeredWindow` (`ULW_ALPHA` + `AC_SRC_ALPHA`).
unsafe fn present_layered_bitmap(
    hwnd: HWND,
    spec: &OverlayWindowSpec,
    surface: &CaptionSurface,
) -> Result<(), OverlayError> {
    let width = i32::try_from(surface.width)
        .map_err(|_| OverlayError::Backend("win32 surface width overflow".to_string()))?;
    let height = i32::try_from(surface.height)
        .map_err(|_| OverlayError::Backend("win32 surface height overflow".to_string()))?;

    unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return Err(OverlayError::Backend("GetDC(NULL) failed".to_string()));
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err(OverlayError::Backend("CreateCompatibleDC failed".to_string()));
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative height specifies a top-down DIB matching `CaptionSurface` row order.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };

        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(
            mem_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            std::ptr::null_mut(),
            0,
        );
        if hbmp.is_null() || bits_ptr.is_null() {
            if !hbmp.is_null() {
                DeleteObject(hbmp as _);
            }
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err(OverlayError::Backend("CreateDIBSection failed".to_string()));
        }

        std::ptr::copy_nonoverlapping(
            surface.pixels_bgra.as_ptr(),
            bits_ptr.cast::<u8>(),
            surface.pixels_bgra.len(),
        );

        let prev_obj = SelectObject(mem_dc, hbmp as _);
        let dst_pt = POINT {
            x: spec.bounds.x,
            y: spec.bounds.y,
        };
        let src_pt = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let ok = UpdateLayeredWindow(
            hwnd,
            screen_dc,
            &dst_pt,
            &size,
            mem_dc,
            &src_pt,
            0 as COLORREF,
            &blend,
            ULW_ALPHA,
        );

        SelectObject(mem_dc, prev_obj);
        DeleteObject(hbmp as _);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        if ok == 0 {
            return Err(OverlayError::Backend(
                "UpdateLayeredWindow failed for caption overlay".to_string(),
            ));
        }
    }
    Ok(())
}

unsafe fn apply_window_attributes(
    hwnd: HWND,
    spec: &OverlayWindowSpec,
    prev_mode: LayeredMode,
    renderer: &mut CaptionRenderer,
    cached_surface: &mut Option<CaptionSurface>,
) -> Result<LayeredMode, OverlayError> {
    let (style, ex_style) = compute_styles(spec);
    let next_mode = desired_layered_mode(spec);

    unsafe {
        // Win32 forbids mixing `SetLayeredWindowAttributes` and `UpdateLayeredWindow` on the same
        // `HWND` without clearing `WS_EX_LAYERED` first.
        if prev_mode != next_mode
            && prev_mode != LayeredMode::None
            && next_mode != LayeredMode::None
        {
            let cleared = ex_style & !WS_EX_LAYERED;
            set_window_long_ptr(hwnd, GWL_EXSTYLE, cleared as isize);
        }

        let current_style = get_window_long_ptr(hwnd, GWL_STYLE) as u32;
        let next_style = style | (current_style & WS_VISIBLE);
        set_window_long_ptr(hwnd, GWL_STYLE, next_style as isize);
        set_window_long_ptr(hwnd, GWL_EXSTYLE, ex_style as isize);
    }

    let z_after = if spec.always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let width = spec.bounds.width.max(1) as i32;
    let height = spec.bounds.height.max(1) as i32;

    match next_mode {
        LayeredMode::PerPixelBitmap => {
            let text = spec.caption_text.as_deref().unwrap_or("");
            renderer.set_style(spec.caption_style.clone().unwrap_or_default());
            let surface = spec.frame.as_deref().cloned().unwrap_or_else(|| renderer.render_caption(
                text,
                spec.bounds.width.max(1),
                spec.bounds.height.max(1),
                spec.opacity,
                spec.transparent,
                spec.font_path.as_deref(),
            ));
            unsafe {
                present_layered_bitmap(hwnd, spec, &surface)?;
                SetWindowPos(
                    hwnd,
                    z_after,
                    spec.bounds.x,
                    spec.bounds.y,
                    width,
                    height,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                );
            }
            *cached_surface = Some(surface);
        }
        LayeredMode::Attributes => {
            let alpha = opacity_to_alpha(spec.opacity);
            unsafe {
                let _ = SetLayeredWindowAttributes(hwnd, 0 as COLORREF, alpha, LWA_ALPHA);
            }
            if spec.transparent {
                let margins = MARGINS {
                    cxLeftWidth: -1,
                    cxRightWidth: -1,
                    cyTopHeight: -1,
                    cyBottomHeight: -1,
                };
                // Best-effort: DWM composition can be unavailable in headless sessions, so ignore HRESULT.
                let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
            }
            let had_surface = cached_surface.is_some();
            if let Some(text) = spec.caption_text.as_deref() {
                // Pass `opacity = 1.0` so `SetLayeredWindowAttributes(LWA_ALPHA)` applies
                // `spec.opacity` once rather than double-attenuating cached RGB pixels.
                renderer.set_style(spec.caption_style.clone().unwrap_or_default());
                let surface = renderer.render_caption(
                    text,
                    spec.bounds.width.max(1),
                    spec.bounds.height.max(1),
                    1.0,
                    false,
                    spec.font_path.as_deref(),
                );
                *cached_surface = Some(surface);
            } else {
                *cached_surface = None;
            }
            unsafe {
                SetWindowPos(
                    hwnd,
                    z_after,
                    spec.bounds.x,
                    spec.bounds.y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                );
                if cached_surface.is_some() {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if had_surface {
                    // Erase client area with the window's background brush so cleared captions
                    // do not linger when position/size stay unchanged.
                    InvalidateRect(hwnd, std::ptr::null(), 1);
                }
            }
        }
        LayeredMode::None => {
            let had_surface = cached_surface.is_some();
            if let Some(text) = spec.caption_text.as_deref() {
                renderer.set_style(spec.caption_style.clone().unwrap_or_default());
                let surface = renderer.render_caption(
                    text,
                    spec.bounds.width.max(1),
                    spec.bounds.height.max(1),
                    spec.opacity,
                    false,
                    spec.font_path.as_deref(),
                );
                *cached_surface = Some(surface);
            } else {
                *cached_surface = None;
            }
            unsafe {
                SetWindowPos(
                    hwnd,
                    z_after,
                    spec.bounds.x,
                    spec.bounds.y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                );
                if cached_surface.is_some() {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if had_surface {
                    InvalidateRect(hwnd, std::ptr::null(), 1);
                }
            }
        }
    }

    Ok(next_mode)
}

fn run_overlay_thread(
    coord_class: Vec<u16>,
    overlay_class: Vec<u16>,
    shared: Arc<WorkerShared>,
    ready_tx: mpsc::SyncSender<Result<isize, OverlayError>>,
) {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());

        let coord_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(coord_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: coord_class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&coord_wc) == 0 {
            let _ = ready_tx.send(Err(OverlayError::Backend(
                "RegisterClassExW for overlay coordinator failed".to_string(),
            )));
            return;
        }

        let overlay_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(overlay_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: GetStockObject(BLACK_BRUSH),
            lpszMenuName: std::ptr::null(),
            lpszClassName: overlay_class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&overlay_wc) == 0 {
            UnregisterClassW(coord_class.as_ptr(), hinstance);
            let _ = ready_tx.send(Err(OverlayError::Backend(
                "RegisterClassExW for overlay window failed".to_string(),
            )));
            return;
        }

        let coord_hwnd = CreateWindowExW(
            0,
            coord_class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if coord_hwnd.is_null() {
            UnregisterClassW(overlay_class.as_ptr(), hinstance);
            UnregisterClassW(coord_class.as_ptr(), hinstance);
            let _ = ready_tx.send(Err(OverlayError::Backend(
                "CreateWindowExW for overlay coordinator failed".to_string(),
            )));
            return;
        }

        WORKER_STATE.with(|slot| {
            *slot.borrow_mut() = Some(WorkerThreadState {
                windows: BTreeMap::new(),
                hwnd_to_kind: BTreeMap::new(),
                layered_mode: BTreeMap::new(),
                cached_surfaces: BTreeMap::new(),
                renderer: CaptionRenderer::new(),
                shared: Arc::clone(&shared),
            });
        });

        let _ = ready_tx.send(Ok(coord_hwnd as isize));

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_APP_COMMAND {
                let mut should_exit = false;
                loop {
                    let next_cmd = {
                        let mut queue = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
                        queue.pop_front()
                    };
                    let Some(cmd) = next_cmd else {
                        break;
                    };
                    match cmd {
                        Command::Open { spec, reply } => {
                            let (style, ex_style) = compute_styles(&spec);
                            let title = encode_wide(&spec.title);
                            let hwnd = CreateWindowExW(
                                ex_style,
                                overlay_class.as_ptr(),
                                title.as_ptr(),
                                style,
                                spec.bounds.x,
                                spec.bounds.y,
                                spec.bounds.width.max(1) as i32,
                                spec.bounds.height.max(1) as i32,
                                std::ptr::null_mut(),
                                std::ptr::null_mut(),
                                hinstance,
                                std::ptr::null(),
                            );
                            if hwnd.is_null() {
                                let _ = reply.send(Err(OverlayError::Backend(format!(
                                    "CreateWindowExW failed for {}",
                                    spec.kind.label()
                                ))));
                            } else {
                                let apply_res = WORKER_STATE.with(|slot| {
                                    let mut guard = slot.borrow_mut();
                                    let state = guard.as_mut().expect("worker state initialized");
                                    let mut surface = None;
                                    let mode = apply_window_attributes(
                                        hwnd,
                                        &spec,
                                        LayeredMode::None,
                                        &mut state.renderer,
                                        &mut surface,
                                    )?;
                                    let prev = state.windows.insert(spec.kind, hwnd);
                                    if let Some(old) = prev {
                                        state.hwnd_to_kind.remove(&(old as isize));
                                    }
                                    state.hwnd_to_kind.insert(hwnd as isize, spec.kind);
                                    state.layered_mode.insert(spec.kind, mode);
                                    if let Some(surf) = surface {
                                        state.cached_surfaces.insert(spec.kind, surf);
                                    } else {
                                        state.cached_surfaces.remove(&spec.kind);
                                    }
                                    state
                                        .shared
                                        .open_kinds
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .insert(spec.kind, spec.clone());
                                    Ok::<Option<HWND>, OverlayError>(prev)
                                });
                                match apply_res {
                                    Ok(old_hwnd) => {
                                        if let Some(old) = old_hwnd {
                                            DestroyWindow(old);
                                        }
                                        let _ = reply.send(Ok(()));
                                    }
                                    Err(err) => {
                                        DestroyWindow(hwnd);
                                        let _ = reply.send(Err(err));
                                    }
                                }
                            }
                        }
                        Command::Update { spec, reply } => {
                            let target = WORKER_STATE.with(|slot| {
                                slot.borrow()
                                    .as_ref()
                                    .and_then(|s| s.windows.get(&spec.kind).copied())
                            });
                            if let Some(hwnd) = target
                                && IsWindow(hwnd) != 0
                            {
                                let title = encode_wide(&spec.title);
                                SetWindowTextW(hwnd, title.as_ptr());
                                let update_res = WORKER_STATE.with(|slot| {
                                    let mut guard = slot.borrow_mut();
                                    let state = guard.as_mut().expect("worker state initialized");
                                    let prev_mode = state
                                        .layered_mode
                                        .get(&spec.kind)
                                        .copied()
                                        .unwrap_or(LayeredMode::None);
                                    let mut surface = state.cached_surfaces.remove(&spec.kind);
                                    let mode = apply_window_attributes(
                                        hwnd,
                                        &spec,
                                        prev_mode,
                                        &mut state.renderer,
                                        &mut surface,
                                    )?;
                                    state.layered_mode.insert(spec.kind, mode);
                                    if let Some(surf) = surface {
                                        state.cached_surfaces.insert(spec.kind, surf);
                                    }
                                    Ok::<(), OverlayError>(())
                                });
                                match update_res {
                                    Ok(()) => {
                                        shared
                                            .open_kinds
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .insert(spec.kind, spec.clone());
                                        let _ = reply.send(Ok(()));
                                    }
                                    Err(err) => {
                                        let _ = reply.send(Err(err));
                                    }
                                }
                            } else {
                                remove_live_kind(&shared, spec.kind);
                                let _ = reply.send(Err(OverlayError::NotOpen(spec.kind)));
                            }
                        }
                        Command::SetClickThrough {
                            kind,
                            enabled,
                            reply,
                        } => {
                            let (target, active_mode) = WORKER_STATE.with(|slot| {
                                let guard = slot.borrow();
                                let s = guard.as_ref();
                                (
                                    s.and_then(|s| s.windows.get(&kind).copied()),
                                    s.and_then(|s| s.layered_mode.get(&kind).copied())
                                        .unwrap_or(LayeredMode::None),
                                )
                            });
                            if let Some(hwnd) = target
                                && IsWindow(hwnd) != 0
                            {
                                let updated_spec = {
                                    let mut open = shared
                                        .open_kinds
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner());
                                    open.get_mut(&kind).map(|s| {
                                        s.click_through = enabled;
                                        s.clone()
                                    })
                                };
                                let alpha = updated_spec
                                    .as_ref()
                                    .map_or(255, |s| opacity_to_alpha(s.opacity));
                                let current = get_window_long_ptr(hwnd, GWL_EXSTYLE) as u32;
                                let next = if enabled {
                                    current | WS_EX_LAYERED | WS_EX_TRANSPARENT
                                } else {
                                    let keep_layered = active_mode == LayeredMode::PerPixelBitmap
                                        || updated_spec.as_ref().is_some_and(|s| {
                                            s.transparent || opacity_to_alpha(s.opacity) < 255
                                        });
                                    let mut style = current & !WS_EX_TRANSPARENT;
                                    if !keep_layered {
                                        style &= !WS_EX_LAYERED;
                                    }
                                    style
                                };
                                set_window_long_ptr(hwnd, GWL_EXSTYLE, next as isize);
                                // Never call `SetLayeredWindowAttributes` on a `PerPixelBitmap`
                                // window, as Win32 drops per-pixel alpha if the two APIs mix.
                                let next_mode = if active_mode == LayeredMode::PerPixelBitmap {
                                    LayeredMode::PerPixelBitmap
                                } else if (next & WS_EX_LAYERED) != 0 {
                                    let _ = SetLayeredWindowAttributes(
                                        hwnd,
                                        0 as COLORREF,
                                        alpha,
                                        LWA_ALPHA,
                                    );
                                    LayeredMode::Attributes
                                } else {
                                    LayeredMode::None
                                };
                                WORKER_STATE.with(|slot| {
                                    if let Some(state) = slot.borrow_mut().as_mut() {
                                        state.layered_mode.insert(kind, next_mode);
                                    }
                                });
                                SetWindowPos(
                                    hwnd,
                                    std::ptr::null_mut(),
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE
                                        | SWP_NOSIZE
                                        | SWP_NOZORDER
                                        | SWP_NOACTIVATE
                                        | SWP_FRAMECHANGED,
                                );
                                let _ = reply.send(Ok(()));
                            } else {
                                remove_live_kind(&shared, kind);
                                let _ = reply.send(Err(OverlayError::NotOpen(kind)));
                            }
                        }
                        Command::Close { kind, reply } => {
                            let target = remove_live_kind(&shared, kind);
                            if let Some(hwnd) = target {
                                DestroyWindow(hwnd);
                            }
                            let _ = reply.send(Ok(()));
                        }
                        #[cfg(test)]
                        Command::InspectHwnd { kind, reply } => {
                            let hwnd = WORKER_STATE.with(|slot| {
                                slot.borrow()
                                    .as_ref()
                                    .and_then(|s| s.windows.get(&kind).copied())
                                    .filter(|&h| IsWindow(h) != 0)
                                    .map(|h| h as isize)
                            });
                            let _ = reply.send(hwnd);
                        }
                        Command::Shutdown => {
                            should_exit = true;
                        }
                    }
                }
                if should_exit {
                    let remaining = take_all_live_windows(&shared);
                    for hwnd in remaining {
                        DestroyWindow(hwnd);
                    }
                    DestroyWindow(coord_hwnd);
                    PostQuitMessage(0);
                }
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let remaining = take_all_live_windows(&shared);
        for hwnd in remaining {
            DestroyWindow(hwnd);
        }
        WORKER_STATE.with(|slot| {
            *slot.borrow_mut() = None;
        });
        UnregisterClassW(overlay_class.as_ptr(), hinstance);
        UnregisterClassW(coord_class.as_ptr(), hinstance);
    }
}

fn remove_live_kind(shared: &WorkerShared, kind: OverlayKind) -> Option<HWND> {
    let hwnd = WORKER_STATE.with(|slot| {
        slot.borrow_mut().as_mut().and_then(|state| {
            let removed = state.windows.remove(&kind);
            if let Some(h) = removed {
                state.hwnd_to_kind.remove(&(h as isize));
            }
            state.layered_mode.remove(&kind);
            state.cached_surfaces.remove(&kind);
            removed
        })
    });
    shared
        .open_kinds
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&kind);
    hwnd
}

fn take_all_live_windows(shared: &WorkerShared) -> Vec<HWND> {
    let hwnds = WORKER_STATE.with(|slot| {
        slot.borrow_mut()
            .as_mut()
            .map(|state| {
                state.hwnd_to_kind.clear();
                state.layered_mode.clear();
                state.cached_surfaces.clear();
                std::mem::take(&mut state.windows).into_values().collect()
            })
            .unwrap_or_default()
    });
    shared
        .open_kinds
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    hwnds
}

unsafe extern "system" fn coord_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn overlay_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_PAINT {
        let surface = WORKER_STATE.with(|slot| {
            slot.try_borrow().ok().and_then(|guard| {
                let state = guard.as_ref()?;
                let kind = *state.hwnd_to_kind.get(&(hwnd as isize))?;
                if state.layered_mode.get(&kind).copied() == Some(LayeredMode::PerPixelBitmap) {
                    return None;
                }
                state.cached_surfaces.get(&kind).cloned()
            })
        });
        if let Some(surf) = surface {
            unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if !hdc.is_null() {
                    let bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: surf.width as i32,
                            biHeight: -(surf.height as i32),
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB,
                            biSizeImage: 0,
                            biXPelsPerMeter: 0,
                            biYPelsPerMeter: 0,
                            biClrUsed: 0,
                            biClrImportant: 0,
                        },
                        bmiColors: [std::mem::zeroed()],
                    };
                    SetDIBitsToDevice(
                        hdc,
                        0,
                        0,
                        surf.width,
                        surf.height,
                        0,
                        0,
                        0,
                        surf.height,
                        surf.pixels_bgra.as_ptr().cast(),
                        &bmi,
                        DIB_RGB_COLORS,
                    );
                    EndPaint(hwnd, &ps);
                    return 0;
                }
            }
        }
    }
    if msg == WM_DESTROY {
        WORKER_STATE.with(|slot| {
            if let Ok(mut guard) = slot.try_borrow_mut()
                && let Some(state) = guard.as_mut()
                && let Some(kind) = state.hwnd_to_kind.remove(&(hwnd as isize))
                && state.windows.get(&kind).copied() == Some(hwnd)
            {
                state.windows.remove(&kind);
                state.layered_mode.remove(&kind);
                state.cached_surfaces.remove(&kind);
                state
                    .shared
                    .open_kinds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&kind);
            }
        });
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(target_pointer_width = "64")]
unsafe fn set_window_long_ptr(hwnd: HWND, index: i32, value: isize) -> isize {
    unsafe { w32wm::SetWindowLongPtrW(hwnd, index, value) }
}

#[cfg(target_pointer_width = "32")]
unsafe fn set_window_long_ptr(hwnd: HWND, index: i32, value: isize) -> isize {
    unsafe { w32wm::SetWindowLongW(hwnd, index, value as i32) as isize }
}

#[cfg(target_pointer_width = "64")]
unsafe fn get_window_long_ptr(hwnd: HWND, index: i32) -> isize {
    unsafe { w32wm::GetWindowLongPtrW(hwnd, index) }
}

#[cfg(target_pointer_width = "32")]
unsafe fn get_window_long_ptr(hwnd: HWND, index: i32) -> isize {
    unsafe { w32wm::GetWindowLongW(hwnd, index) as isize }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OverlayManager, OverlayRect};
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

    #[test]
    fn win32_backend_creates_all_three_overlays_toggles_click_through_and_cleans_up() {
        let backend = WindowsOverlayBackend::new().expect("start win32 overlay backend");
        let mut mgr = OverlayManager::new(backend);

        let caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 120,
            y: 160,
            width: 480,
            height: 96,
        });
        let companion = OverlayWindowSpec::companion_hexagram_default(OverlayRect {
            x: 640,
            y: 200,
            width: 112,
            height: 112,
        });
        let avatar = OverlayWindowSpec::avatar_default(OverlayRect {
            x: 800,
            y: 220,
            width: 240,
            height: 320,
        });

        mgr.show(&caption).expect("open caption overlay");
        mgr.show(&companion).expect("open companion overlay");
        mgr.show(&avatar).expect("open avatar overlay");

        let caption_hwnd = mgr
            .backend()
            .hwnd(OverlayKind::Caption)
            .expect("caption HWND") as HWND;
        let companion_hwnd = mgr
            .backend()
            .hwnd(OverlayKind::CompanionHexagram)
            .expect("companion HWND") as HWND;
        let avatar_hwnd = mgr
            .backend()
            .hwnd(OverlayKind::Avatar)
            .expect("avatar HWND") as HWND;

        unsafe {
            assert_ne!(IsWindow(caption_hwnd), 0);
            assert_ne!(IsWindow(companion_hwnd), 0);
            assert_ne!(IsWindow(avatar_hwnd), 0);

            let style = get_window_long_ptr(caption_hwnd, GWL_STYLE) as u32;
            let ex_style = get_window_long_ptr(caption_hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(style & WS_POPUP, 0, "caption must be frameless WS_POPUP");
            assert_ne!(ex_style & WS_EX_LAYERED, 0, "caption must have WS_EX_LAYERED");
            assert_ne!(
                ex_style & WS_EX_TRANSPARENT,
                0,
                "caption must start click-through"
            );
            assert_ne!(
                ex_style & WS_EX_TOOLWINDOW,
                0,
                "caption must be hidden from taskbar"
            );
            assert_ne!(ex_style & WS_EX_TOPMOST, 0, "caption must be topmost");

            // Companion starts interactive (not click-through).
            let comp_ex = get_window_long_ptr(companion_hwnd, GWL_EXSTYLE) as u32;
            assert_eq!(comp_ex & WS_EX_TRANSPARENT, 0);
            assert_ne!(comp_ex & WS_EX_LAYERED, 0);
            assert_ne!(comp_ex & WS_EX_TOOLWINDOW, 0);

            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            assert_ne!(GetWindowRect(caption_hwnd, &mut rect), 0);
            assert_eq!(rect.right - rect.left, 480);
            assert_eq!(rect.bottom - rect.top, 96);
        }

        // Toggle click-through off then back on for repositioning mode.
        mgr.set_click_through(OverlayKind::Caption, false)
            .expect("disable click-through");
        unsafe {
            let ex_style = get_window_long_ptr(caption_hwnd, GWL_EXSTYLE) as u32;
            assert_eq!(
                ex_style & WS_EX_TRANSPARENT,
                0,
                "WS_EX_TRANSPARENT must clear when click-through is disabled"
            );
        }

        mgr.set_click_through(OverlayKind::Caption, true)
            .expect("re-enable click-through");
        unsafe {
            let ex_style = get_window_long_ptr(caption_hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(
                ex_style & WS_EX_TRANSPARENT,
                0,
                "WS_EX_TRANSPARENT must restore when click-through is re-enabled"
            );
        }

        // Update placement & opacity.
        let mut moved = caption.clone();
        moved.bounds = OverlayRect {
            x: 150,
            y: 180,
            width: 520,
            height: 110,
        };
        moved.opacity = 0.85;
        mgr.show(&moved).expect("update caption overlay");
        unsafe {
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            assert_ne!(GetWindowRect(caption_hwnd, &mut rect), 0);
            assert_eq!(rect.right - rect.left, 520);
            assert_eq!(rect.bottom - rect.top, 110);
        }

        // Hide Avatar and verify its HWND is destroyed while others remain alive.
        mgr.hide(OverlayKind::Avatar).expect("close avatar");
        assert!(!mgr.is_open(OverlayKind::Avatar));
        unsafe {
            assert_eq!(IsWindow(avatar_hwnd), 0);
            assert_ne!(IsWindow(caption_hwnd), 0);
        }

        // Dropping the manager destroys all remaining overlay HWNDs cleanly.
        drop(mgr);
        unsafe {
            assert_eq!(IsWindow(caption_hwnd), 0);
            assert_eq!(IsWindow(companion_hwnd), 0);
        }
    }

    #[test]
    fn win32_backend_handles_opaque_click_through_decorations_and_user_close() {
        let backend = WindowsOverlayBackend::new().expect("start win32 overlay backend");
        let mut mgr = OverlayManager::new(backend);

        // Opaque + click_through must still set WS_EX_LAYERED so Win32 passes clicks through.
        let mut spec = OverlayWindowSpec::avatar_default(OverlayRect {
            x: 100,
            y: 100,
            width: 240,
            height: 240,
        });
        spec.transparent = false;
        spec.opacity = 1.0;
        spec.click_through = true;
        mgr.show(&spec).expect("open opaque click-through overlay");

        let hwnd1 = mgr.backend().hwnd(OverlayKind::Avatar).expect("hwnd1") as HWND;
        unsafe {
            let ex = get_window_long_ptr(hwnd1, GWL_EXSTYLE) as u32;
            assert_ne!(ex & WS_EX_LAYERED, 0, "opaque click-through must set WS_EX_LAYERED");
            assert_ne!(ex & WS_EX_TRANSPARENT, 0);
        }

        // Updating `decorations` from false -> true must update GWL_STYLE.
        spec.decorations = true;
        spec.skip_taskbar = false;
        spec.click_through = false;
        mgr.show(&spec).expect("update decorations");
        unsafe {
            let style = get_window_long_ptr(hwnd1, GWL_STYLE) as u32;
            assert_eq!(
                style & WS_OVERLAPPEDWINDOW,
                WS_OVERLAPPEDWINDOW,
                "decorations=true must set all WS_OVERLAPPEDWINDOW bits"
            );
        }

        // Simulate user closing the decorated window via WM_CLOSE.
        unsafe {
            PostMessageW(hwnd1, WM_CLOSE, 0, 0);
        }
        for _ in 0..50 {
            if !mgr.is_open(OverlayKind::Avatar) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !mgr.is_open(OverlayKind::Avatar),
            "WM_DESTROY must clear open_kinds after user close"
        );

        // Re-showing must recreate a fresh valid HWND.
        mgr.show(&spec).expect("reopen after user close");
        let hwnd2 = mgr.backend().hwnd(OverlayKind::Avatar).expect("hwnd2") as HWND;
        assert_ne!(hwnd1, hwnd2);
        unsafe {
            assert_ne!(IsWindow(hwnd2), 0);
        }
        drop(mgr);
    }

    #[test]
    fn win32_backend_renders_japanese_caption_glyphs_via_layered_dib_and_preserves_click_through() {
        let backend = WindowsOverlayBackend::new().expect("start win32 overlay backend");
        assert!(backend.supports_caption_glyph_rendering());
        let mut mgr = OverlayManager::new(backend);

        let font_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root")
            .join("fonts")
            .join("NotoSansJP[wght].ttf");

        let mut caption = OverlayWindowSpec::caption_default(OverlayRect {
            x: 100,
            y: 120,
            width: 480,
            height: 96,
        })
        .with_caption_text("こんにちは世界 — 字幕テスト")
        .with_font_path(font_path);
        caption.title = "ASTAROT Caption — こんにちは世界".to_string();

        mgr.show(&caption)
            .expect("open caption overlay with per-pixel glyph rendering");
        let hwnd = mgr
            .backend()
            .hwnd(OverlayKind::Caption)
            .expect("caption HWND") as HWND;
        unsafe {
            assert_ne!(IsWindow(hwnd), 0);
            let ex = get_window_long_ptr(hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(ex & WS_EX_LAYERED, 0);
            assert_ne!(ex & WS_EX_TRANSPARENT, 0);
        }

        // Updating caption text and toggling click-through off/on must keep the layered bitmap
        // window alive and healthy.
        caption.caption_text = Some("更新された字幕 / Updated caption".to_string());
        caption.opacity = 0.85;
        mgr.show(&caption).expect("update caption glyphs");
        mgr.set_click_through(OverlayKind::Caption, false)
            .expect("disable click-through on glyph overlay");
        unsafe {
            let ex = get_window_long_ptr(hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(
                ex & WS_EX_LAYERED,
                0,
                "PerPixelBitmap window must retain WS_EX_LAYERED when click-through clears"
            );
            assert_eq!(ex & WS_EX_TRANSPARENT, 0);
        }
        mgr.set_click_through(OverlayKind::Caption, true)
            .expect("re-enable click-through on glyph overlay");

        drop(mgr);
        unsafe {
            assert_eq!(IsWindow(hwnd), 0);
        }
    }

    #[test]
    fn win32_backend_transitions_layered_modes_decorations_and_system_font_fallback() {
        let backend = WindowsOverlayBackend::new().expect("start win32 overlay backend");
        let mut mgr = OverlayManager::new(backend);

        // 1. Start in PerPixelBitmap mode with a nonexistent explicit font path to confirm
        // graceful fallback to Windows system Japanese fonts (Yu Gothic / Meiryo).
        let mut spec = OverlayWindowSpec::caption_default(OverlayRect {
            x: 110,
            y: 130,
            width: 420,
            height: 88,
        })
        .with_caption_text("フォールバック書体テスト")
        .with_font_path(std::path::PathBuf::from("nonexistent-font-file.ttf"));

        let mut fallback_renderer = CaptionRenderer::new();
        let fallback_surface = fallback_renderer.render_caption(
            "フォールバック書体テスト",
            420,
            88,
            1.0,
            true,
            spec.font_path.as_deref(),
        );
        assert!(
            fallback_renderer.has_loaded_font(),
            "Windows system Japanese font fallback must load"
        );
        assert!(
            fallback_surface.bright_glyph_pixel_count() > 200,
            "system Japanese font fallback must rasterize visible glyphs"
        );

        mgr.show(&spec).expect("open PerPixelBitmap caption");
        let hwnd = mgr
            .backend()
            .hwnd(OverlayKind::Caption)
            .expect("caption HWND") as HWND;

        // 2. Transition PerPixelBitmap -> Attributes (caption_text cleared) -> PerPixelBitmap on
        // the SAME HWND to verify Win32 layered-mode reset works cleanly.
        spec.caption_text = None;
        mgr.show(&spec).expect("transition to Attributes mode");
        spec.caption_text = Some("再描画テスト".to_string());
        mgr.show(&spec).expect("transition back to PerPixelBitmap mode");

        // 3. Transition to decorated window with caption_text (WM_PAINT + SetDIBitsToDevice path),
        // then clear caption_text to None (verifying client-area invalidation succeeds).
        spec.decorations = true;
        spec.transparent = false;
        spec.click_through = false;
        mgr.show(&spec).expect("transition to decorated WM_PAINT caption");
        unsafe {
            assert_ne!(IsWindow(hwnd), 0);
            let style = get_window_long_ptr(hwnd, GWL_STYLE) as u32;
            assert_eq!(style & WS_OVERLAPPEDWINDOW, WS_OVERLAPPEDWINDOW);
        }
        spec.caption_text = None;
        mgr.show(&spec)
            .expect("clear caption_text on decorated window");

        // 4. Open opaque non-caption window (LayeredMode::None), enable click-through
        // (Attributes), then add caption_text (PerPixelBitmap): layered_mode tracking must clear
        // WS_EX_LAYERED before calling UpdateLayeredWindow so UpdateLayeredWindow succeeds.
        let mut opaque_spec = OverlayWindowSpec::avatar_default(OverlayRect {
            x: 200,
            y: 200,
            width: 260,
            height: 80,
        });
        opaque_spec.transparent = false;
        opaque_spec.opacity = 1.0;
        opaque_spec.click_through = false;
        opaque_spec.caption_text = None;
        mgr.show(&opaque_spec).expect("open opaque non-caption overlay");
        mgr.set_click_through(OverlayKind::Avatar, true)
            .expect("enable click-through on opaque overlay");
        opaque_spec.click_through = true;
        opaque_spec.caption_text = Some("モード切替後の字幕".to_string());
        mgr.show(&opaque_spec)
            .expect("UpdateLayeredWindow must succeed after SetClickThrough enabled Attributes");

        drop(mgr);
        unsafe {
            assert_eq!(IsWindow(hwnd), 0);
        }
    }
}
