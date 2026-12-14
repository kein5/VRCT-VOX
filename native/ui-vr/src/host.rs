//! Offscreen CPUI host that bridges `cpui::Offscreen` rendering and `astarot-vr-overlay`
//! [`PageHandoff`] commands/frames.

use std::sync::{Arc, Mutex};

use astarot_vr_overlay::surface::{Frame, OUTSIDE, PageCommand, PageHandoff, PointerInput};
use cpui::{App, Context, FontSet, Offscreen};
use segal_cpui::{FontConfig, SegalTheme};

/// Default logical dimensions (px) for the CPUI VR routes panel.
pub const DEFAULT_VR_PANEL_SIZE: (u32, u32) = (960, 560);

/// Converts CPUI's `0xAARRGGBB` pixel buffer into tightly packed BGRA bytes for
/// [`astarot_vr_overlay::surface::Frame`].
pub fn argb_pixels_to_bgra_frame(pixels: &[u32], width: u32, height: u32) -> Frame {
    let mut bgra = Vec::with_capacity(pixels.len() * 4);
    for &argb in pixels {
        let b = (argb & 0xff) as u8;
        let g = ((argb >> 8) & 0xff) as u8;
        let r = ((argb >> 16) & 0xff) as u8;
        let a_raw = ((argb >> 24) & 0xff) as u8;
        let a = if a_raw == 0 { 0xff } else { a_raw };
        bgra.extend_from_slice(&[b, g, r, a]);
    }
    Frame {
        bgra,
        width,
        height,
    }
}

/// Hosts a CPUI [`App`] inside an [`Offscreen`] render target and publishes every rendered frame
/// to an [`astarot_vr_overlay::surface::PageHandoff`].
pub struct VrPanelHost<A: App> {
    handoff: Arc<PageHandoff>,
    instance: u64,
    pending: Arc<Mutex<Vec<PageCommand>>>,
    target: Offscreen,
    ctx: Context,
    app: A,
    font_set: FontSet,
    width: u32,
    height: u32,
    scale: f32,
    pointer_down: bool,
}

impl<A: App> VrPanelHost<A> {
    /// Attaches a new offscreen CPUI panel to `handoff` and renders its initial frame.
    pub fn attach(
        handoff: Arc<PageHandoff>,
        app: A,
        theme: SegalTheme,
        font_config: &FontConfig,
        width: u32,
        height: u32,
    ) -> Result<Self, cpui::Error> {
        let width = width.max(1);
        let height = height.max(1);
        let scale = 1.0;
        let font_set = font_config.to_cpui_font_set();
        let target = Offscreen::with_fonts(width as f32, height as f32, scale, &font_set)?;
        let ctx = Context::new(theme.to_cpui_theme());

        let pending = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::clone(&pending);
        let instance = handoff.attach(Arc::new(move |_window, cmd| {
            if let Ok(mut guard) = queue.lock() {
                guard.push(cmd);
            }
        }));

        let mut host = Self {
            handoff,
            instance,
            pending,
            target,
            ctx,
            app,
            font_set,
            width,
            height,
            scale,
            pointer_down: false,
        };
        host.render_and_publish();
        Ok(host)
    }

    /// Returns the `PageHandoff` instance id registered for this panel.
    pub fn instance_id(&self) -> u64 {
        self.instance
    }

    /// Returns the hosted CPUI application state.
    pub fn app(&self) -> &A {
        &self.app
    }

    /// Returns mutable access to the hosted CPUI application state.
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// Returns the current surface dimensions `(width, height)` in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Apply queued gestures to the last published controls before changing their targets.
    pub fn pump_then_update(&mut self, update: impl FnOnce(&mut A) -> bool) -> Result<(), cpui::Error> {
        self.pump_and_render()?;
        if update(&mut self.app) {
            self.render_and_publish();
        }
        Ok(())
    }

    /// Processes all queued [`PageCommand`]s from OpenVR/controller laser input and publishes the
    /// newest BGRA frame to [`PageHandoff`].
    ///
    /// Returns `true` when at least one frame was rendered and published.
    pub fn pump_and_render(&mut self) -> Result<bool, cpui::Error> {
        let commands = {
            let mut guard = self.pending.lock().unwrap();
            std::mem::take(&mut *guard)
        };
        if commands.is_empty() {
            return Ok(false);
        }

        let mut published = false;
        let mut iter = commands.into_iter();
        while let Some(cmd) = iter.next() {
            match cmd {
                PageCommand::Resize { width, height } => {
                    let w = width.max(1);
                    let h = height.max(1);
                    if (w, h) != (self.width, self.height) {
                        match Offscreen::with_fonts(w as f32, h as f32, self.scale, &self.font_set)
                        {
                            Ok(new_target) => {
                                self.target = new_target;
                                self.width = w;
                                self.height = h;
                            }
                            Err(err) => {
                                // Preserve any remaining queued gestures (such as a pointer
                                // release or Stop all click) ahead of newly arrived commands.
                                let remaining: Vec<PageCommand> = iter.collect();
                                if !remaining.is_empty() {
                                    let mut guard = self.pending.lock().unwrap();
                                    let newly_queued = std::mem::take(&mut *guard);
                                    guard.extend(remaining);
                                    guard.extend(newly_queued);
                                }
                                return Err(err);
                            }
                        }
                    }
                    self.render_and_publish();
                    published = true;
                }
                PageCommand::Pointer(input) => {
                    self.apply_pointer(input);
                    self.render_and_publish();
                    published = true;
                }
            }
        }
        Ok(published)
    }

    /// Forces a fresh software render and publishes the resulting BGRA frame to [`PageHandoff`].
    pub fn render_and_publish(&mut self) {
        let _ = self.ctx.frame(&mut self.target, &mut self.app);
        let snap = self.target.snapshot();
        let frame = argb_pixels_to_bgra_frame(&snap.pixels, snap.width, snap.height);
        self.handoff.publish(self.instance, frame);
    }

    fn apply_pointer(&mut self, input: PointerInput) {
        self.ctx.input.pressed = false;
        self.ctx.input.released = false;
        self.ctx.input.scroll = 0.0;

        match input {
            PointerInput::Move { x, y, pressed } => {
                if (x, y) == OUTSIDE || x < 0 || y < 0 {
                    self.ctx.input.pointer = None;
                    self.pointer_down = false;
                    self.ctx.input.down = false;
                } else {
                    self.ctx.input.pointer = Some((x as f32, y as f32));
                    self.pointer_down = pressed;
                    self.ctx.input.down = pressed;
                }
            }
            PointerInput::Down { x, y } => {
                if (x, y) != OUTSIDE && x >= 0 && y >= 0 {
                    self.ctx.input.pointer = Some((x as f32, y as f32));
                    self.pointer_down = true;
                    self.ctx.input.pressed = true;
                    self.ctx.input.down = true;
                }
            }
            PointerInput::Up { x, y } => {
                if (x, y) == OUTSIDE || x < 0 || y < 0 {
                    self.ctx.input.pointer = None;
                } else {
                    self.ctx.input.pointer = Some((x as f32, y as f32));
                }
                self.pointer_down = false;
                self.ctx.input.released = true;
                self.ctx.input.down = false;
            }
            PointerInput::Wheel { x, y, delta } => {
                if (x, y) != OUTSIDE && x >= 0 && y >= 0 {
                    self.ctx.input.pointer = Some((x as f32, y as f32));
                }
                // Windows WHEEL_DELTA is +120 per notch upward, whereas `cpui::Input::scroll`
                // scrolls downward on positive values.
                self.ctx.input.scroll = -(delta as f32 / 120.0) * 48.0;
                self.ctx.input.down = self.pointer_down;
            }
        }
    }
}

impl<A: App> Drop for VrPanelHost<A> {
    fn drop(&mut self) {
        self.handoff.detach(self.instance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::Ui;

    struct DummyApp {
        last_scroll: f32,
    }

    impl App for DummyApp {
        fn ui(&mut self, ui: &mut Ui) {
            let _ = ui;
        }
    }

    #[test]
    fn wheel_up_windows_delta_maps_to_negative_cpui_scroll() {
        let handoff = Arc::new(PageHandoff::default());
        let mut host = VrPanelHost::attach(
            handoff,
            DummyApp { last_scroll: 0.0 },
            SegalTheme::dark_studio(),
            &FontConfig::default(),
            320,
            240,
        )
        .expect("attach host");

        host.apply_pointer(PointerInput::Wheel {
            x: 100,
            y: 100,
            delta: 120,
        });
        host.app.last_scroll = host.ctx.input.scroll;
        assert!(
            (host.app.last_scroll - (-48.0)).abs() < f32::EPSILON,
            "positive Windows WHEEL_DELTA (+120, scroll up) must map to -48.0 in cpui, got {}",
            host.app.last_scroll
        );
    }
}
