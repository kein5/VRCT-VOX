//! Keeps Tab going through the controls of a scroll area.
//!
//! CPUI's Tab goes only to what is in sight: a control scrolled out of view is passed over, and
//! Tab leaves the scroll area for whatever comes after it. [`TabStops`] is the fallback on this
//! side. A screen hands it the controls of its scroll area in Tab order, every frame, and it
//! does two things:
//!
//! - When the keyboard reaches one of them, a nearby next stop is scrolled into view (the one before
//!   it on the way back), so the Tab that follows finds it. The settings' menu has done the same
//!   for its own rows; this is that rule for any list of controls.
//! - When Tab was pressed on one of them and CPUI still passed the next one over (it came after
//!   the keyboard arrived, or the pointer scrolled it away), the keyboard is put on it.
//!
//! A screen whose every control is a stop is [closed](TabStops::closed): there Tab also goes
//! round from the last stop to the first and back, and a Tab that enters the stops lands on
//! their first, or on their last on the way back, wherever the area is scrolled to.
//!
//! It scrolls when the keyboard arrives at a control and when another control takes the place
//! after it, not every frame, so the pointer can still scroll the area while the keyboard rests.

use std::time::Duration;

use cpui::{Id, Key, Response, Ui};

/// The controls of one scroll area, and where the keyboard last was among them.
#[derive(Debug, Default)]
pub struct TabStops {
    stops: Vec<Response>,
    /// The stop that had the keyboard in the last frame: its place, itself, the way the
    /// keyboard came to it, and the neighbour that was brought into view for it.
    last: Option<Last>,
    /// Where the Tab that was just pressed is to land, checked once CPUI has moved the keyboard.
    expected: Option<Expected>,
    /// The frame, by its time, whose Tab was taken: a frame is built more than once.
    tab_taken: Option<Duration>,
    /// Whether every control of the area is a stop.
    closed: bool,
    /// CPUI defers focus inside a dialog until after we have consumed Tab.
    dialog_ring: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Last {
    at: usize,
    stop: Id,
    back: bool,
    neighbour: Option<Id>,
    /// Retry the reveal once the newly added neighbour has a measured rectangle.
    awaiting_layout: bool,
}

/// Where a Tab is to land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expected {
    /// On this stop: the one after, or before, the stop Tab was pressed on.
    Stop(Id),
    /// On the first stop: Tab entered the stops from outside.
    First,
    /// On the last stop: Shift+Tab entered the stops from outside.
    Last,
}

impl TabStops {
    pub fn new() -> Self {
        Self::default()
    }

    /// Says that every control of the area that takes the keyboard is a stop. Tab then goes
    /// round among the stops, and enters them at their first or their last.
    #[must_use]
    pub fn closed(mut self) -> Self {
        self.closed = true;
        self
    }

    /// Starts a frame: the stops are declared again, in Tab order.
    pub fn begin(&mut self) {
        self.stops.clear();
    }

    /// Adds the next control in Tab order. Only controls that take the keyboard are stops: a
    /// disabled one is left out by its screen, so that the stop after it is the next enabled one.
    pub fn add(&mut self, control: &Response) {
        self.stops.push(control.clone());
    }

    /// Use the last layout, as Response::rect does. The viewport excludes padding.
    pub fn end_in(&mut self, ui: &mut Ui<'_>, area: &Response) -> bool {
        let viewport = ui.scroll_metrics(area).map_or(0.0, |metrics| metrics.viewport);
        self.finish(ui, viewport, false)
    }

    /// CPUI 0.2.0 keeps the dialog's scroll response private. Its panel_layer
    /// reserves a 16 px margin, 1 px border and 2.5 spacings of padding per side.
    pub fn end_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let viewport = ui.window_size().1 - 2.0 * (16.0 + 1.0 + 2.5 * ui.theme().spacing);
        self.finish(ui, viewport, true)
    }

    fn finish(&mut self, ui: &mut Ui<'_>, viewport: f32, dialog: bool) -> bool {
        let count = self.stops.len();
        let mut at = self.stops.iter().position(Response::focused);
        let fresh_tab = ui.input().keys.contains(&Key::Tab) && self.tab_taken != Some(ui.elapsed());

        if dialog {
            let focused = at.map(|i| &self.stops[i]);
            if fresh_tab || ui.input().pressed || focused.map(Response::id) != self.dialog_ring {
                self.dialog_ring = None;
            } else if let Some(stop) = focused {
                paint_dialog_ring(ui, stop, viewport);
            }
        }

        // The Tab of an earlier pass: CPUI has moved the keyboard by now. Where it passed the
        // stop over that was to take it, the keyboard is put there.
        if !fresh_tab && let Some(expected) = self.expected.take() {
            let target = match expected {
                Expected::Stop(id) => self.stops.iter().position(|stop| stop.id() == id),
                Expected::First => (count > 0).then_some(0),
                Expected::Last => count.checked_sub(1),
            };
            // In an area with other controls among the stops, a Tab that landed on none of the
            // stops may be on one of those, and is left there.
            let landed_elsewhere = at.is_none() && !self.closed;
            if let Some(target) = target.filter(|target| at != Some(*target) && !landed_elsewhere) {
                ui.focus(&self.stops[target]);
                ui.scroll_into_view(&self.stops[target]);
                ui.request_repaint();
                at = Some(target);
            }
        }
        // When the other download buttons become disabled, the stop after Cancel can
        // be several screens away. Never scroll Cancel away to prepare for a possible
        // Tab. Cross that gap only on Tab itself, even if CPUI cannot see the target.
        let measured = |i: usize| self.stops[i].rect().h > 0.0;
        let far = |from: usize, to: usize| {
            let a = self.stops[from].rect();
            let b = self.stops[to].rect();
            // A newly inserted button has no layout yet. Revealing it now can
            // scroll the focused select away before CPUI knows their distance.
            if !measured(from) || !measured(to) {
                return true;
            }
            // CPUI 0.2.0 Context::reveal_rect leaves 8 logical pixels at each edge.
            const MARGIN: f32 = 8.0;
            (a.y + a.h).max(b.y + b.h) - a.y.min(b.y) + 2.0 * MARGIN > viewport
        };
        if fresh_tab {
            self.tab_taken = Some(ui.elapsed());
            let back = ui.input().shift;
            if let Some(from) = at
                && let Some(to) = step(from, back, count, false)
                // The first measured rectangle can still be outside the viewport:
                // CPUI has not yet applied the reveal requested below.
                && (far(from, to) || self.last.is_some_and(|last| {
                    last.awaiting_layout && last.stop == self.stops[from].id() && last.neighbour == Some(self.stops[to].id())
                }))
            {
                // request_focus checks for keyboard input before take_key removes it.
                // It also reveals the target. A second reveal would scroll twice.
                ui.focus(&self.stops[to]);
                ui.take_key(Key::Tab);
                self.dialog_ring = dialog.then(|| self.stops[to].id());
                ui.request_repaint();
                self.expected = None;
                return true;
            }
            self.expected = match at {
                Some(at) => step(at, back, count, self.closed).map(|next| Expected::Stop(self.stops[next].id())),
                None if self.closed && count > 0 => Some(if back { Expected::Last } else { Expected::First }),
                None => None,
            };
        }

        let Some(at) = at else {
            self.last = None;
            return false;
        };
        let stop = self.stops[at].id();
        // The way the keyboard came: kept while it stays on the same control.
        let back = match self.last {
            Some(last) if last.stop == stop => last.back,
            Some(last) => last.at > at,
            None => false,
        };
        let neighbour = step(at, back, count, false);
        let neighbour_id = neighbour.map(|index| self.stops[index].id());
        // Brought into view when the keyboard arrives, and again when another control took the
        // neighbour's place (a button that appeared under the control).
        let arrived = self.last.is_none_or(|last| last.stop != stop);
        let replaced = self.last.is_some_and(|last| last.neighbour != neighbour_id);
        let awaiting_layout = neighbour.is_some_and(|i| !measured(at) || !measured(i));
        let measured_now = self.last.is_some_and(|last| last.awaiting_layout) && !awaiting_layout;
        if let Some(index) = neighbour.filter(|_| arrived || replaced || measured_now) {
            if awaiting_layout {
                ui.request_repaint();
            }
            ui.scroll_into_view(&self.stops[if far(at, index) { at } else { index }]);
        }
        self.last = Some(Last { at, stop, back, neighbour: neighbour_id, awaiting_layout });
        true
    }
}

/// CPUI applies dialog focus after Tab has been consumed, so its built-in ring
/// stays off. Draw the same ring only while the target remains in the dialog.
/// The overlay has no hit area and its child is passive.
fn paint_dialog_ring(ui: &mut Ui<'_>, stop: &Response, viewport: f32) {
    let r = stop.rect();
    let inset = (ui.window_size().1 - viewport) / 2.0;
    if r.y < inset || r.y + r.h > inset + viewport {
        return;
    }
    let theme = ui.theme();
    let ring = cpui::Style::column().w(r.w).h(r.h).rounded(theme.radius).focus_ring(&theme, 1.0);
    ui.overlay(cpui::Place::At(r.x, r.y)).w(0).h(0).children(|ui| {
        ui.container(ring).children(|_| {});
    });
}

/// The stop one step from `at` among `count` stops: the one after it, or the one before it going
/// `back`. At the end it moved towards there is none, unless the stops go `round`.
fn step(at: usize, back: bool, count: usize, round: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    if back {
        at.checked_sub(1).or_else(|| round.then(|| count - 1).filter(|last| *last != at))
    } else {
        Some(at + 1).filter(|next| *next < count).or_else(|| round.then_some(0).filter(|first| *first != at))
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn the_next_stop_is_the_one_after_and_the_one_before_on_the_way_back() {
        assert_eq!(step(0, false, 4, false), Some(1));
        assert_eq!(step(1, false, 4, false), Some(2));
        assert_eq!(step(3, false, 4, false), None, "nothing after the last stop");
        assert_eq!(step(2, true, 4, false), Some(1));
        assert_eq!(step(0, true, 4, false), None, "nothing before the first stop");
    }

    #[test]
    fn stops_that_go_round_join_the_last_to_the_first() {
        assert_eq!(step(3, false, 4, true), Some(0));
        assert_eq!(step(0, true, 4, true), Some(3));
        assert_eq!(step(1, false, 4, true), Some(2), "in the middle nothing changes");
        assert_eq!(step(0, false, 1, true), None, "a single stop has no other to go to");
        assert_eq!(step(0, true, 1, true), None);
        assert_eq!(step(0, false, 0, true), None);
    }

    #[test]
    fn restart_below_the_viewport_is_revealed_after_layout_and_reachable_even_on_an_early_tab() {
        use cpui::{App, Context, Key, Offscreen, Ui};

        #[derive(Default)]
        struct Page {
            stops: super::TabStops,
            focus_font: bool,
            restart: bool,
        }

        impl App for Page {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().children(|ui| {
                    self.stops.begin();
                    let (_, area) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
                        ui.column().h(156).children(|_| {});
                        let font = ui.button("Font").response();
                        if std::mem::take(&mut self.focus_font) {
                            ui.focus(&font);
                        }
                        self.stops.add(&font);
                        if self.restart {
                            ui.column().h(20).children(|_| {});
                            self.stops.add(&ui.button("Restart").response());
                        }
                        ui.column().h(300).children(|_| {});
                    });
                    self.stops.end_in(ui, &area);
                    // A visible control outside this page would otherwise take Tab.
                    let _ = ui.button("Outside").response();
                });
            }
        }

        for frames_before_tab in [0, 1, 2, 4] {
            let mut page = Page { focus_font: true, ..Page::default() };
            let mut ctx = Context::new(cpui::Theme::dark());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut page);
            }
            page.restart = true;
            for _ in 0..frames_before_tab {
                let _ = ctx.frame(&mut target, &mut page);
            }
            if frames_before_tab == 4 {
                let tree = ctx.accessibility();
                for name in ["Font", "Restart"] {
                    let (id, node) = tree.nodes.iter().find(|(_, n)| n.label() == Some(name)).unwrap();
                    assert_eq!(*id == tree.focus, name == "Font");
                    let rect = node.bounds().unwrap();
                    assert!(rect.y0 >= 8.0 && rect.y1 <= 192.0, "{name}: {rect:?}");
                }
            }
            ctx.input.push_key(Key::Tab);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut page);
            }
            let tree = ctx.accessibility();
            let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
            assert_eq!(node.label(), Some("Restart"), "frames before Tab: {frames_before_tab}");
        }
    }

    #[test]
    fn a_download_keeps_cancel_in_view_until_tab_crosses_the_disabled_rows() {
        // The two buttons and 13 disabled rows span 480 px. With 10 rows they span
        // 384 px, just too tall for a 396 px viewport with two 8 px reveal margins.
        for (rows, height) in [(13, 400), (10, 396), (30, 400)] {
            check_download(rows, height, false);
        }
    }

    #[test]
    fn a_distant_tab_stop_keeps_its_keyboard_ring_in_a_dialog() {
        check_download(30, 400, true);
    }

    fn check_download(rows: usize, height: i32, modal: bool) {
        use cpui::{App, Context, Key, Offscreen, Ui};

        struct List {
            stops: super::TabStops,
            rows: usize,
            height: i32,
            modal: bool,
            downloading: bool,
            focus_cancel: bool,
        }

        impl List {
            fn buttons(&mut self, ui: &mut Ui<'_>) {
                self.stops.begin();
                let first = ui.button(if self.downloading { "Cancel" } else { "Review" }).response();
                if std::mem::take(&mut self.focus_cancel) {
                    ui.focus(&first);
                }
                self.stops.add(&first);
                for _ in 0..self.rows {
                    let review = ui.button("Review").disabled(self.downloading).response();
                    if !self.downloading {
                        self.stops.add(&review);
                    }
                }
                self.stops.add(&ui.button("API").response());
            }
        }

        impl App for List {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if self.modal {
                    if !ui.is_dialog_open("list") {
                        ui.open_dialog("list");
                    }
                    ui.dialog("list").children(|ui| {
                        ui.column().w_fill().children(|ui| self.buttons(ui));
                    });
                    self.stops.end_dialog(ui);
                } else {
                    ui.column().fill().children(|ui| {
                        ui.column().h(100).children(|_| {});
                        let (_, area) = ui.scroll().w_fill().h(self.height).px(12).children_with_response(|ui| {
                            ui.column().h(8).children(|_| {});
                            self.buttons(ui);
                            ui.column().h(32).children(|_| {});
                        });
                        self.stops.end_in(ui, &area);
                    });
                }
            }
        }

        let mut app = List { stops: super::TabStops::new(), rows, height, modal, downloading: false, focus_cancel: false };
        let mut target = Offscreen::new(600.0, 600.0, 1.0).unwrap();
        let mut theme = cpui::Theme::dark();
        theme.ring = cpui::Color::hex(0xff00ff);
        let mut ctx = Context::new(theme);
        ctx.set_window_focused(true);
        let start = std::time::Instant::now();
        let mut time = start;
        let mut draw = |ctx: &mut Context, target: &mut Offscreen, app: &mut List| {
            for _ in 0..4 {
                time += std::time::Duration::from_millis(100);
                ctx.input.time = Some(time);
                let _ = ctx.frame(target, app);
            }
        };
        draw(&mut ctx, &mut target, &mut app);
        app.downloading = true;
        app.focus_cancel = true;
        for (index, expected) in ["Cancel", "API", "Cancel"].into_iter().enumerate() {
            draw(&mut ctx, &mut target, &mut app);
            let tree = ctx.accessibility();
            let node = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
            assert_eq!(node.label(), Some(expected));
            let rect = node.bounds().unwrap();
            let (top, bottom) = if modal { (0.0, 600.0) } else { (108.0, 100.0 + f64::from(height) - 8.0) };
            assert!(rect.y0 >= top && rect.y1 <= bottom, "{expected} ({rows} rows): {rect:?}");
            if index > 0 {
                let shot = target.snapshot();
                let pixel = ((rect.y0 + rect.y1) / 2.0) as usize * shot.width as usize + rect.x0 as usize - 2;
                assert_eq!(shot.pixels[pixel] & 0xffffff, 0xff00ff, "ring on {expected} at {rect:?}");
            }
            ctx.input.shift = expected == "API";
            ctx.input.keys.push(Key::Tab);
        }
    }
}
