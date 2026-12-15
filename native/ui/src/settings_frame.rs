//! The frame of the settings: the menu of pages, the search, the uses and the page shown.
//!
//! It is what the Tauri UI's `ConfigPage` is: sixteen pages in four groups ([`pages`]), a search
//! over the settings ([`search`]), the uses that choose which pages the menu shows ([`usage`]),
//! and the page open now with its folds. It knows no window: [`SettingsFrame::show`] draws into
//! the space it is given, so the same frame serves a settings window of its own and a page of
//! another window. What hosts it brings the title bar, the way out and anything said about
//! saving.
//!
//! # State
//!
//! The frame keeps what belongs to it: the page open, the words in the search, which folds are
//! open, and whether "More pages" shows the pages the uses leave out. The uses themselves are
//! settings (`USAGE_PRESETS`, `USAGE_ENVIRONMENT`), read each frame and written when the user
//! picks one. Picking a use changes what is shown and nothing else.
//!
//! # A page
//!
//! The host draws the page's content in the closure it gives [`SettingsFrame::show`], through a
//! [`PageUi`]:
//!
//! ```no_run
//! use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame, sections};
//! use cpui::Ui;
//!
//! fn draw(frame: &mut SettingsFrame, ui: &mut Ui<'_>, cx: &FrameContext<'_>) {
//!     frame.show(ui, cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| match page.id() {
//!         PageId::Appearance => {
//!             // What the search leads to: a section, named as its settings name it.
//!             page.section(ui, sections::DISPLAY, |ui, _| {
//!                 ui.text("The rows of the section");
//!             });
//!             // What is set once and left alone, behind "More settings".
//!             page.advanced(ui, |ui, _| {
//!                 ui.text("The rows set once");
//!             });
//!         }
//!         // A page without content says that its settings are not ready.
//!         _ => page.pending(ui),
//!     });
//! }
//! ```
//!
//! A page that reads the core's state or calls its endpoints takes the link from
//! [`PageUi::core`] and the slices that changed since the last frame from [`PageUi::changed`].
//! It keeps its own [`RequestSlot`](crate::core_link::RequestSlot)s and sends only when the user
//! acts: drawing a page sends nothing.
//!
//! ```no_run
//! use astarot_core::ui_snapshot::Changed;
//! use astarot_ui::settings_frame::PageUi;
//!
//! struct Appearance {
//!     scaling: i64,
//! }
//!
//! fn read(state: &mut Appearance, page: &PageUi<'_>) {
//!     // Read again only what changed. Reading sends nothing to the core.
//!     if let Some(link) = page.core().filter(|_| page.changed().touches(Changed::APPEARANCE)) {
//!         state.scaling = link.with_slices(|slices| slices.appearance.ui_scaling);
//!     }
//! }
//! ```
//!
//! # Keyboard
//!
//! Tab goes through the search, the uses, the menu and the page in that order. In the search,
//! Down and Up move through the results, Enter opens the one marked (the first when none is) and
//! Escape puts the results away and stays in the field. A result opens its page with the folds
//! around the setting opened, brings the setting's section into view, marks it for a moment and
//! moves the keyboard there.

pub mod pages;
pub mod search;
pub mod usage;

use std::collections::HashSet;
use std::time::Duration;

use astarot_core::config::Config;
use astarot_core::ui_snapshot::Changed;
use astarot_i18n::keys::config_page::{self as menu_text, common as common_text, search as search_text, usage_presets};
use astarot_i18n::keys::cpui::settings::frame as frame_text;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{FontWeight, IconName, Key, Place, Rect, Response, Sizing, Style, Ui, Widget};
use segal_cpui::{
    ReadoutTone, SegalTheme, SidebarEntry, fold, sidebar_action, sidebar_compact_width, sidebar_entry,
    sidebar_group, sidebar_group_rule, sidebar_width, status_readout,
};

use crate::core_link::{CoreLink, Watch};
use crate::tab_stops::TabStops;

pub use pages::{PAGES, PageGroup, PageId, PageSpec, split_feature_label};
pub use search::{SETTINGS, SettingEntry, sections};
pub use usage::{Environment, Purpose, Usage};

/// The width at and under which the frame is narrow, in logical px at 100% UI scaling: the
/// search goes over the whole width and the menu becomes an icon rail (`isNarrowWidth` of the
/// Tauri UI, which also follows the UI size).
pub const NARROW_WIDTH_BASE: f32 = 800.0;

/// How long a setting a search result led to stays marked.
const REVEAL_MARK: Duration = Duration::from_millis(2500);
/// How long after a key press a focus that reaches the icon rail counts as the keyboard's.
const KEYBOARD_FOCUS: Duration = Duration::from_secs(1);
/// The widest the list of results gets, in logical px at 100% UI scaling.
const RESULTS_WIDTH_BASE: f32 = 360.0;
/// The highest the list of results gets, in logical px at 100% UI scaling.
const RESULTS_HEIGHT_BASE: f32 = 320.0;

/// What the frame is drawn with, each frame.
pub struct FrameContext<'a> {
    pub theme: &'a SegalTheme,
    /// The settings the uses are read from and written to.
    pub config: &'a Config,
    /// The link to the running core, for the pages that read its state or call its endpoints.
    /// The frame itself asks nothing of it.
    pub core: Option<&'a CoreLink>,
    /// The width that decides the narrow layout, in logical px: the window's, for a frame that
    /// fills a window.
    pub width: f32,
    /// Whether the frame stands in a scroll area of its host, which scrolls the menu and the
    /// page as one: a window too low for them to scroll on their own. The frame then takes the
    /// height of what it shows and the icon rail does not widen. The host calls
    /// [`SettingsFrame::end_host_scroll`] with the area after drawing it.
    pub in_scroll: bool,
    /// The sections of [`sections`] the host does not draw now. The search and
    /// [`SettingsFrame::open_setting`] leave their settings out.
    pub absent_sections: &'a [&'static str],
    /// Pages the host keeps in the menu regardless of the uses picked, such as the speech
    /// recognition page while the microphone can be stopped.
    pub kept_pages: &'a [PageId],
}

/// Where the parts of the frame were laid out in the last frame, for layout tests.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameLayout {
    /// Whether the narrow layout was drawn.
    pub narrow: bool,
    /// Whether the menu was the icon rail.
    pub compact: bool,
    pub search: Rect,
    /// The menu, as wide as it was drawn.
    pub menu: Rect,
    pub page: Rect,
}

/// A setting a search result led to: its section is brought into view, marked, and takes the
/// keyboard.
#[derive(Debug, Clone, Copy)]
struct Reveal {
    entry: &'static SettingEntry,
    /// The section is still to be scrolled into view.
    scroll: bool,
    /// The keyboard is still to be moved.
    focus: bool,
    /// Whether the section declares the place the keyboard lands on.
    landing: bool,
    /// Whether the section is still marked.
    marked: bool,
    /// When the mark goes away, as [`Ui::elapsed`] counts.
    until: Option<Duration>,
}

/// The frame's own state. See the [module](self).
#[derive(Debug, Default)]
pub struct SettingsFrame {
    page: PageId,
    query: String,
    results_open: bool,
    /// The id of the search result explicitly selected by the keyboard or pointer.
    selected: Option<&'static str>,
    search_was_focused: bool,
    results_rect: Rect,
    results_pointer: Option<(f32, f32)>,
    results_hovered: Option<&'static str>,
    usage_open: bool,
    /// Set when the frame successfully writes a usage setting (`USAGE_ENVIRONMENT` or
    /// `USAGE_PRESETS`), so the host can refresh cached views such as developer tools.
    usage_written: bool,
    more_pages: bool,
    /// The pages whose "More settings" fold is open.
    advanced_open: HashSet<PageId>,
    /// The other folds that are open, by their page and their key.
    folds_open: HashSet<(PageId, &'static str)>,
    reveal: Option<Reveal>,
    /// Sections the host does not draw now, kept in sync with [`FrameContext::absent_sections`].
    absent_sections: Vec<&'static str>,
    /// The page drawn in the previous frame, so switching pages starts with every core slice.
    shown_page: Option<PageId>,
    /// The page changed: its scroll area starts from the top.
    to_top: bool,
    rail_hovered: bool,
    rail_keyboard: bool,
    last_key: Option<Duration>,
    /// Which of the menu's controls had the keyboard in the last frame, by its place among them.
    menu_stop: Option<usize>,
    /// The controls of the page open now, so that Tab goes through them where the page scrolls.
    page_stops: TabStops,
    /// The page whose row the menu last brought into view.
    menu_page: Option<PageId>,
    /// The row of the page open is to take the keyboard.
    focus_open_row: bool,
    watch: Watch,
    layout: FrameLayout,
}

impl SettingsFrame {
    pub fn new() -> Self {
        Self::default()
    }

    /// The page open now.
    pub fn page(&self) -> PageId {
        self.page
    }

    /// Opens a page, from its top. The menu shows the page while it is open, whatever the uses.
    pub fn open_page(&mut self, page: PageId) {
        if self.page != page {
            self.page = page;
            self.to_top = true;
            self.reveal = None;
        }
    }

    /// Moves the keyboard to the menu's row of the page open, as the Tauri UI does when the
    /// settings are opened: a keyboard user starts from where they are in the menu. For the host
    /// to call when it brings the settings up.
    pub fn focus_open_page(&mut self) {
        self.focus_open_row = true;
    }

    /// Records which sections of [`sections`] the host does not draw now, so
    /// [`Self::open_setting`] can reject them even before the first [`Self::show`].
    pub fn set_absent_sections(&mut self, sections: &[&'static str]) {
        self.absent_sections.clear();
        self.absent_sections.extend_from_slice(sections);
    }

    /// Opens the page of a setting on that setting, as a search result does: the folds around it
    /// open, its section comes into view and is marked for a moment, and the keyboard moves
    /// there. Returns `false` for an id that is no setting of [`SETTINGS`] or whose section the
    /// host does not draw now.
    pub fn open_setting(&mut self, id: &str) -> bool {
        let Some(entry) = SettingEntry::find(id) else {
            return false;
        };
        if self.absent_sections.contains(&entry.section) {
            return false;
        }
        self.reveal_entry(entry);
        true
    }

    fn reveal_entry(&mut self, entry: &'static SettingEntry) {
        self.query.clear();
        self.results_open = false;
        self.selected = None;
        self.page = entry.page;
        self.to_top = false;
        if entry.advanced {
            self.advanced_open.insert(entry.page);
        }
        self.reveal = Some(Reveal { entry, scroll: true, focus: true, landing: true, marked: true, until: None });
    }

    /// Returns whether the frame wrote a usage setting since the last call, clearing the flag.
    pub fn take_config_written(&mut self) -> bool {
        std::mem::take(&mut self.usage_written)
    }

    /// The setting a search result led to, while its section is marked or holds the keyboard.
    pub fn revealed_setting(&self) -> Option<&'static SettingEntry> {
        self.reveal.map(|reveal| reveal.entry)
    }

    /// Whether the fold `key` of a page ([`PageUi::fold`]) is open.
    pub fn is_fold_open(&self, page: PageId, key: &'static str) -> bool {
        self.folds_open.contains(&(page, key))
    }

    /// The words in the search field.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Whether the "More settings" fold of a page is open.
    pub fn is_advanced_open(&self, page: PageId) -> bool {
        self.advanced_open.contains(&page)
    }

    /// Whether "More pages" shows the pages the uses leave out.
    pub fn shows_more_pages(&self) -> bool {
        self.more_pages
    }

    /// Where the parts were laid out in the last frame.
    pub fn layout(&self) -> FrameLayout {
        self.layout
    }

    /// Draws the frame into the space of the current container. `content` draws the page open
    /// now; see the [module](self).
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        content: &mut dyn FnMut(&mut Ui<'_>, &mut PageUi<'_>),
    ) {
        let theme = cx.theme;
        self.set_absent_sections(cx.absent_sections);
        let mut usage = Usage::read(cx.config);
        if !usage.has_page(PageId::TalkAi) {
            self.absent_sections.push(sections::HOTKEYS_TALK);
        }
        if !usage.has_page(PageId::TalkAi) || usage.features["talk_ai_proxy"] != true {
            self.absent_sections.push(sections::HOTKEYS_PROXY);
        }
        for page in cx.kept_pages {
            if !usage.surfaced.contains(page) {
                usage.surfaced.push(*page);
            }
        }
        // A page that is unavailable (an unimplemented stub or an experimental feature that was
        // turned off) gives way to Experimental Features when gated by a feature, or the default
        // page otherwise.
        if !usage.has_page(self.page) {
            self.open_page(if self.page.spec().feature.is_some() {
                PageId::ExperimentalFeatures
            } else {
                PageId::default()
            });
        }
        if self.reveal.is_some_and(|reveal| {
            self.absent_sections.contains(&reveal.entry.section) || !usage.has_page(reveal.entry.page)
        }) {
            self.reveal = None;
        }
        self.expire_reveal(ui);
        if !ui.input().keys.is_empty() {
            self.last_key = Some(ui.elapsed());
        }

        let narrow = cx.width <= NARROW_WIDTH_BASE * scale(theme);
        // The icon rail widens over the page; inside the host's scroll area it stays as it is.
        let floats = narrow && !cx.in_scroll;
        let compact = narrow && !(floats && (self.rail_hovered || self.rail_keyboard));
        let gap = theme.spacing.small;
        let mut layout = FrameLayout { narrow, compact, ..FrameLayout::default() };
        let mut results = None;
        // When the icon rail cannot widen (narrow + short window), the uses lists open in the
        // page column instead of the narrow rail.
        let usage_in_page = compact && !floats;

        let outer = if cx.in_scroll { ui.column().w_fill() } else { ui.column().fill() };
        outer.gap(gap).children(|ui| {
            if narrow {
                (layout.search, results) = self.search_field(ui, cx, &usage);
                let row = if cx.in_scroll { ui.row().w_fill().items_start() } else { ui.row().fill() };
                row.gap(gap).children(|ui| {
                    layout.menu = self.menu(ui, cx, &usage, compact, floats);
                    layout.page = self.page_area(ui, cx, &usage, usage_in_page, content);
                });
            } else {
                let row = if cx.in_scroll { ui.row().w_fill().items_start() } else { ui.row().fill() };
                row.gap(gap).children(|ui| {
                    let side = ui.column().w(sidebar_width(theme)).gap(gap);
                    let side = if cx.in_scroll { side } else { side.h_fill() };
                    side.children(|ui| {
                        (layout.search, results) = self.search_field(ui, cx, &usage);
                        layout.menu = self.menu(ui, cx, &usage, false, false);
                    });
                    layout.page = self.page_area(ui, cx, &usage, false, content);
                });
            }
        });
        // The results are declared last, so they lie over the menu and the page.
        match results {
            Some(results) => self.search_results(ui, cx, layout.search, &results),
            None => {
                self.results_rect = Rect::default();
                self.results_hovered = None;
                self.results_pointer = ui.pointer();
            }
        }
        self.layout = layout;
    }

    /// Drops the mark of a setting a result led to once its time is over and the keyboard has
    /// left the place it landed on.
    fn expire_reveal(&mut self, ui: &mut Ui<'_>) {
        let now = ui.elapsed();
        let Some(reveal) = self.reveal.as_mut() else {
            return;
        };
        let until = *reveal.until.get_or_insert(now + REVEAL_MARK);
        if now < until {
            ui.request_repaint_after(until - now);
            return;
        }
        reveal.marked = false;
        if !reveal.landing {
            self.reveal = None;
        }
    }

    /// The search field. Returns where it is and, while it has the keyboard and words in it, the
    /// settings found, for [`Self::search_results`] to list under it.
    fn search_field(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage) -> (Rect, Option<Vec<&'static SettingEntry>>) {
        let label = tr!(search_text::LABEL).to_string();
        let (response, region) = block(ui, Style::column().w_fill(), Role::Search, &label, |ui| {
            ui.text_input(&mut self.query)
                .placeholder(tr!(search_text::PLACEHOLDER))
                .icon(IconName::Search)
                .clearable()
                .w_fill()
                .aria_label(&label)
                .response()
        });
        let focused = response.focused();
        let listed = self.results_open && !self.query.trim().is_empty();
        if listed && response.lost_focus() && ui.input().keys.contains(&Key::Escape) {
            // CPUI takes the keyboard out of the field on Escape. The results go away and the
            // keyboard stays in the field.
            self.results_open = false;
            ui.focus(&response);
            ui.request_repaint();
            return (region.rect(), None);
        }
        if response.changed() {
            self.selected = None;
            self.results_open = true;
        }
        if focused && !self.search_was_focused {
            self.results_open = true;
        }
        self.search_was_focused = focused;
        let over_results = ui.pointer().is_some_and(|at| contains(self.results_rect, at));
        let clicking_results = over_results && (ui.input().pressed || ui.input().down || ui.input().released);
        if !focused && !clicking_results {
            // Leaving the field puts the results away, by Tab (even while the pointer rests over
            // the list) as by a press elsewhere; only an active click on the list keeps it open
            // until release.
            self.results_open = false;
        }
        let has_query = !self.query.trim().is_empty();
        if !(self.results_open && has_query) {
            return (region.rect(), None);
        }

        let absent = &self.absent_sections;
        let voice = cx.config.get("VOICE_SETTINGS");
        let results = search::search(&self.query, astarot_i18n::language(), |entry| {
            (entry.id != "experimental_features.talk_ai_proxy" || usage.has_page(PageId::TalkAi))
                && usage.has_page(entry.page) && !absent.contains(&entry.section) && crate::tts_page::model_row_visible(entry.id, &voice)
        });
        if focused {
            let pressed = |key: Key| ui.input().keys.contains(&key);
            let count = results.len();
            if count > 0 && pressed(Key::Down) {
                let pos = self.selected.and_then(|id| results.iter().position(|entry| entry.id == id));
                let next = pos.map_or(0, |at| if at + 1 < count { at + 1 } else { 0 });
                self.selected = Some(results[next].id);
            }
            if count > 0 && pressed(Key::Up) {
                let pos = self.selected.and_then(|id| results.iter().position(|entry| entry.id == id));
                let prev = pos.filter(|at| *at > 0).map_or(count - 1, |at| at - 1);
                self.selected = Some(results[prev].id);
            }
            // Enter opens the result explicitly selected (if it is still in the list), or the
            // first result when none was selected. If the selected setting disappeared, do not
            // open another setting unexpectedly.
            let picked = match self.selected {
                Some(id) => results.iter().find(|entry| entry.id == id).copied(),
                None => results.first().copied(),
            };
            if response.submitted() {
                if let Some(entry) = picked {
                    self.reveal_entry(entry);
                    ui.request_repaint();
                    return (region.rect(), None);
                }
                self.selected = None;
            }
        }
        // Keep a missing selection across repaints. Enter consumes it without opening
        // the first result, and a new query or arrow key replaces it.
        (region.rect(), Some(results))
    }

    /// The settings the search found, listed under the field at `anchor`, or a line that says
    /// that none was found. A press on a result opens it.
    fn search_results(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, anchor: Rect, results: &[&'static SettingEntry]) {
        let theme = cx.theme;
        let factor = scale(theme);
        let mut picked: Option<&'static SettingEntry> = None;
        let (window, _) = ui.window_size();
        let width = anchor.w.max((RESULTS_WIDTH_BASE * factor).min(window - 2.0 * theme.spacing.medium)).max(0.0);
        let query = self.query.clone();
        let selected = self.selected;
        let mut hovered: Option<&'static str> = None;
        let (_, panel) = ui
            .overlay(Place::Below(anchor))
            .w(width)
            .bg(theme.palette.surface_elevated)
            .border(1.0, theme.palette.border)
            .rounded(theme.radii.control)
            .shadow(16.0, 4.0, theme.palette.shadow)
            .children_with_response(|ui| {
                if results.is_empty() {
                    let words = tr!(search_text::NO_RESULTS).to_string();
                    block(ui, Style::column().w_fill().p(theme.spacing.medium), Role::Status, &words, |ui| {
                        ui.text(&words).text_color(theme.palette.secondary_text).w_fill();
                    });
                    return;
                }
                let name = tr!(search_text::RESULTS).to_string();
                block(ui, Style::column().w_fill(), Role::ListBox, &name, |ui| {
                    ui.scroll().w_fill().max_h(RESULTS_HEIGHT_BASE * factor).p(theme.spacing.xsmall).children(|ui| {
                        for entry in results {
                            let is_selected = selected == Some(entry.id);
                            let row = ui.key(entry.id, |ui| result_row(ui, theme, entry, &query, is_selected));
                            if row.hovered() {
                                hovered = Some(entry.id);
                            }
                            if row.clicked() {
                                picked = Some(*entry);
                            }
                            if is_selected && ui.input().keys.iter().any(|key| matches!(key, Key::Down | Key::Up)) {
                                ui.scroll_into_view(&row);
                            }
                        }
                    });
                });
                // Announce the active result to assistive technology while keyboard focus stays
                // in the search field (CPUI's public API does not expose aria-selected).
                if let Some(entry) = selected.and_then(|id| results.iter().find(|entry| entry.id == id)) {
                    let active = entry.label_text();
                    ui.canvas(Sizing::FILL, 0.0).aria_role(Role::Status).aria_label(&active).paint(|_| {});
                }
            });
        self.results_rect = panel.rect();
        // Update selection on hover only when the pointer moves onto a different row, so a
        // stationary pointer does not pull keyboard Down/Up selection back.
        let pointer = ui.pointer();
        let pointer_moved = pointer.is_some() && pointer != self.results_pointer;
        self.results_pointer = pointer;
        if pointer_moved && hovered != self.results_hovered {
            if let Some(id) = hovered {
                if self.selected != Some(id) {
                    self.selected = Some(id);
                    ui.request_repaint();
                }
            }
            self.results_hovered = hovered;
        } else if hovered.is_none() {
            self.results_hovered = None;
        }
        if let Some(entry) = picked {
            self.reveal_entry(entry);
            ui.request_repaint();
        }
    }

    /// The menu: the uses, then the pages in their groups, then "More pages". Returns where it
    /// is. `compact`: the icon rail. `floats`: the menu is drawn over the page from the icon
    /// rail's place, so that it can widen without moving the page.
    fn menu(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage, compact: bool, floats: bool) -> Rect {
        let theme = cx.theme;
        let width = if compact { sidebar_compact_width(theme) } else { sidebar_width(theme) };
        let mut focused = false;
        let rect = if floats {
            // The rail's place in the row keeps the icon rail's width; the menu lies over it.
            let (_, slot) = ui.column().w(sidebar_compact_width(theme)).h_fill().children_with_response(|_| {});
            let place = slot.rect();
            if place.h > 0.0 {
                let rail = ui.overlay(Place::At(place.x, place.y)).w(width).h(place.h).bg(theme.palette.rail);
                let rail = if compact { rail } else { rail.shadow(16.0, 4.0, theme.palette.shadow) };
                rail.children(|ui| {
                    ui.scroll().fill().p(theme.spacing.small).gap(theme.spacing.small).children(|ui| {
                        focused = self.menu_items(ui, cx, usage, compact, floats);
                    });
                });
            } else {
                // Its place is known from the next frame on.
                ui.request_repaint();
            }
            Rect::new(place.x, place.y, width, place.h)
        } else if cx.in_scroll {
            let rail = ui.column().w(width).bg(theme.palette.rail).p(theme.spacing.small).gap(theme.spacing.small);
            let (_, response) = rail.children_with_response(|ui| focused = self.menu_items(ui, cx, usage, compact, floats));
            response.rect()
        } else {
            let (_, response) = ui.column().w_fill().h_fill().bg(theme.palette.rail).children_with_response(|ui| {
                ui.scroll().fill().p(theme.spacing.small).gap(theme.spacing.small).children(|ui| {
                    focused = self.menu_items(ui, cx, usage, compact, floats);
                });
            });
            response.rect()
        };

        // The icon rail widens for the pointer and for keyboard focus. A focus counts as the
        // keyboard's when a key was pressed just before it: focus from a click does not keep
        // the rail wide after the pointer has left.
        let hovered = floats && ui.pointer().is_some_and(|at| contains(rect, at));
        let recent_key = self.last_key.is_some_and(|at| ui.elapsed().saturating_sub(at) < KEYBOARD_FOCUS);
        let keyboard = floats && focused && !ui.input().pressed && (self.rail_keyboard || recent_key);
        if hovered != self.rail_hovered || keyboard != self.rail_keyboard {
            (self.rail_hovered, self.rail_keyboard) = (hovered, keyboard);
            ui.request_repaint();
        }
        rect
    }

    /// The content of the menu. Returns whether one of its controls has the keyboard.
    fn menu_items(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage, compact: bool, floats: bool) -> bool {
        let theme = cx.theme;
        // Every control of the menu that takes the keyboard, in the order Tab goes through them.
        let mut stops: Vec<Response> = Vec::new();
        self.usage_selector(ui, cx, usage, compact, floats, &mut stops);
        let shown = usage.menu_pages(self.page, self.more_pages);
        let tucked = usage.tucked_count(self.page);
        let open = self.page;
        let mut open_row: Option<Response> = None;
        let mut current = self.page;
        let mut toggle_more = false;
        let name = tr!(menu_text::SIDE_MENU_LABEL).to_string();
        let style = Style::column().w_fill().gap(theme.spacing.small + theme.spacing.xsmall);
        block(ui, style, Role::Navigation, &name, |ui| {
            for group in PageGroup::ALL {
                let in_group: Vec<PageId> = shown.iter().copied().filter(|page| page.spec().group == group).collect();
                // A group left without a page is left out: no heading stands over nothing.
                if in_group.is_empty() {
                    continue;
                }
                let heading = group.label().to_string();
                let mut entries = |ui: &mut Ui<'_>| {
                    for page in &in_group {
                        let full = page.label().to_string();
                        // One line for every page: the short name in brackets stays in the
                        // tooltip and the accessible name.
                        let (label, _) = split_feature_label(&full);
                        let entry = SidebarEntry { label, name: &full, icon: Some(page.icon()), compact };
                        let row = ui.key(page.id(), |ui| sidebar_entry(ui, theme, &mut current, *page, entry));
                        stops.push(row);
                        if *page == open {
                            open_row = Some(row);
                        }
                    }
                };
                if compact {
                    sidebar_group_rule(ui, theme, &heading, &mut entries);
                } else {
                    sidebar_group(ui, theme, &heading, &mut entries);
                }
            }
            if tucked > 0 {
                let words = if self.more_pages {
                    tr!(menu_text::MORE_PAGES_HIDE).to_string()
                } else {
                    tr!(menu_text::MORE_PAGES, number = tucked).to_string()
                };
                // A quiet row shaped like a page's, so the icon rail keeps its column.
                let icon = if self.more_pages { IconName::ChevronUp } else { IconName::ChevronDown };
                let entry = SidebarEntry { label: &words, name: &words, icon: Some(icon), compact };
                let hint = tr!(menu_text::MORE_PAGES_HINT).to_string();
                let (response, pressed) = sidebar_action(ui, theme, entry, &hint);
                stops.push(response);
                toggle_more = pressed;
            }
        });
        if toggle_more {
            // Shown or not, it is not saved and changes no setting.
            self.more_pages = !self.more_pages;
            ui.request_repaint();
        }
        // A page opened from elsewhere (the search, the host): its row comes into view, so the
        // menu shows where the user is.
        if self.menu_page != Some(open) {
            self.menu_page = Some(open);
            if let Some(row) = open_row {
                ui.scroll_into_view(&row);
            }
        }
        if std::mem::take(&mut self.focus_open_row)
            && let Some(row) = open_row
        {
            ui.focus(&row);
        }
        if current != self.page {
            self.open_page(current);
            self.menu_page = Some(current);
            ui.request_repaint();
        }
        // CPUI's Tab goes only to what is in sight. When the keyboard moves on in the menu, the
        // stop after the one it reached comes into view (the one before it on the way back), so
        // Tab goes through every page of a menu that scrolls.
        let at = stops.iter().position(|stop| stop.focused());
        if let Some(at) = at.filter(|at| self.menu_stop != Some(*at)) {
            let back = self.menu_stop.is_some_and(|before| before > at);
            let neighbour = if back { at.checked_sub(1) } else { Some(at + 1).filter(|next| *next < stops.len()) };
            if let Some(neighbour) = neighbour {
                ui.scroll_into_view(&stops[neighbour]);
            }
        }
        self.menu_stop = at;
        at.is_some()
    }

    /// The button that names the uses picked and, under it while open, the two lists: where the
    /// app is used and what for. Its controls that take the keyboard are added to `stops`.
    fn usage_selector(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        usage: &Usage,
        compact: bool,
        floats: bool,
        stops: &mut Vec<Response>,
    ) {
        let theme = cx.theme;
        let summary = match usage.picked() {
            Some(picked) => {
                let separator = tr!(usage_presets::LIST_SEPARATOR).to_string();
                let names: Vec<String> = picked.iter().map(|purpose| purpose.label().to_string()).collect();
                tr!(usage_presets::SUMMARY, environment = usage.environment.label().to_string(), names = names.join(&separator))
                    .to_string()
            }
            None => tr!(astarot_i18n::keys::common::LOADING).to_string(),
        };
        let name = tr!(astarot_i18n::keys::cpui::USAGE_BUTTON, names = &summary).to_string();
        if compact {
            // A floating icon rail closes its inline lists once collapsed back to icons.
            // When the rail cannot widen (`!floats`, narrow + short window), keep `usage_open`
            // so the lists can be shown in the page column.
            if floats {
                self.usage_open = false;
            }
        } else {
            ui.text(tr!(usage_presets::TITLE))
                .text_size(theme.typography.description)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.palette.secondary_text);
        }
        let open = !compact && self.usage_open && usage.purposes.is_some();
        // A row of the rail, which names the uses picked on one line and keeps to the rail's
        // width; what the uses do is its tooltip.
        let entry = SidebarEntry { label: &summary, name: &name, icon: Some(IconName::Filter), compact };
        let help = tr!(astarot_i18n::keys::cpui::USAGE_HELP).to_string();
        let (response, pressed) = sidebar_action(ui, theme, entry, &help);
        stops.push(response);
        if pressed && usage.purposes.is_some() {
            self.usage_open = !self.usage_open;
            ui.request_repaint();
        }
        if open {
            self.usage_lists(ui, cx, usage, Some(stops));
        }
    }

    /// The two lists of the uses (where the app is used and what for), drawn either inside the
    /// wide rail or in the page column when the rail cannot widen.
    fn usage_lists(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        usage: &Usage,
        mut stops: Option<&mut Vec<Response>>,
    ) {
        let theme = cx.theme;
        let Some(picked) = usage.picked() else {
            return;
        };

        // Where the app is used: one of three, above what it is used for.
        let mut environment = usage.environment;
        let title = tr!(usage_presets::ENVIRONMENT_TITLE).to_string();
        block(ui, Style::column().w_fill().gap(theme.spacing.xsmall), Role::RadioGroup, &title, |ui| {
            list_title(ui, theme, &title);
            for choice in Environment::ALL {
                let words = choice.label().to_string();
                // The words stand beside the button, where they wrap inside the rail.
                let (response, row) = ui.row().w_fill().gap(theme.spacing.small).items_start().children_with_response(|ui| {
                    let button = ui.radio(&mut environment, choice, "").aria_label(&words);
                    let response = button.tooltip(choice.description()).response();
                    if let Some(stops) = stops.as_deref_mut() {
                        stops.push(response);
                    }
                    ui.text(&words).w_fill();
                    response
                });
                if row.clicked() && !response.clicked() {
                    environment = choice;
                    ui.focus(&response);
                    ui.request_repaint();
                }
            }
        });
        if environment != usage.environment {
            if usage::save_environment(cx.config, usage.environment, environment) {
                self.usage_written = true;
            }
            ui.request_repaint();
        }

        let mut toggled: Option<Purpose> = None;
        let title = tr!(usage_presets::PURPOSE_TITLE).to_string();
        block(ui, Style::column().w_fill().gap(theme.spacing.xsmall), Role::Group, &title, |ui| {
            list_title(ui, theme, &title);
            for purpose in Purpose::ALL {
                let mut checked = picked.contains(&purpose);
                // The last use picked stays: something is always picked.
                let last = checked && picked.len() == 1;
                let words = purpose.label().to_string();
                let (response, row) = ui.row().w_fill().gap(theme.spacing.small).items_start().children_with_response(|ui| {
                    let response = ui
                        .checkbox(&mut checked, "")
                        .aria_label(&words)
                        .tooltip(purpose.description())
                        .disabled(last)
                        .response();
                    if let Some(stops) = stops.as_deref_mut() {
                        stops.push(response);
                    }
                    if response.changed() {
                        toggled = Some(purpose);
                    }
                    let color = if last { theme.palette.description_text } else { theme.palette.text };
                    ui.text(&words).w_fill().text_color(color);
                    response
                });
                if !last && row.clicked() && !response.clicked() {
                    toggled = Some(purpose);
                    ui.focus(&response);
                    ui.request_repaint();
                }
            }
        });
        if let Some(purpose) = toggled {
            let next = usage::toggle_purpose(Some(picked), purpose);
            if usage::save_purposes(cx.config, picked, &next) {
                self.usage_written = true;
            }
            ui.request_repaint();
        }
    }

    /// Finish Tab navigation after the host has drawn its shared scroll area.
    pub fn end_host_scroll(&mut self, ui: &mut Ui<'_>, area: &Response) {
        self.page_stops.end_in(ui, area);
    }

    /// The page open now: its heading and what `content` draws. Returns where it is.
    fn page_area(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        usage: &Usage,
        usage_in_page: bool,
        content: &mut dyn FnMut(&mut Ui<'_>, &mut PageUi<'_>),
    ) -> Rect {
        let theme = cx.theme;
        let page = self.page;
        // Switching to a page starts a fresh watch so the page reads every slice it shows even if
        // a change happened while another page was open (including when search or the menu
        // switched the page earlier in this same frame).
        if self.shown_page != Some(page) {
            self.shown_page = Some(page);
            self.watch = Watch::new();
        }
        let changed = cx.core.map_or(Changed::NOTHING, |link| self.watch.poll(link));
        let to_top = std::mem::take(&mut self.to_top);
        let show_usage_panel = usage_in_page && self.usage_open && usage.purposes.is_some();
        let mut body = |ui: &mut Ui<'_>| {
            if show_usage_panel {
                ui.column()
                    .w_fill()
                    .p(theme.spacing.small)
                    .gap(theme.spacing.small)
                    .bg(theme.palette.surface)
                    .border(1.0, theme.palette.border)
                    .rounded(theme.radii.group)
                    .children(|ui| {
                        ui.text(tr!(usage_presets::TITLE))
                            .text_size(theme.typography.description)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.palette.secondary_text);
                        self.usage_lists(ui, cx, usage, None);
                    });
            }
            // The page's own name, the bracket included, which assistive technology reads as
            // the heading.
            let heading = ui
                .heading(page.label())
                .w_fill()
                .text_size(theme.typography.title)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.palette.text)
                .response();
            if to_top && cx.in_scroll {
                // The host's scroll area: the page's head comes into view.
                ui.scroll_into_view(&heading);
            }
            // Each page keeps the state of its own widgets.
            ui.key(("settings-page", page.id()), |ui| {
                let mut page_ui = PageUi {
                    id: page,
                    theme: *theme,
                    usage,
                    core: cx.core,
                    changed,
                    advanced_open: &mut self.advanced_open,
                    folds_open: &mut self.folds_open,
                    reveal: &mut self.reveal,
                    stops: &mut self.page_stops,
                    has_content: false,
                };
                page_ui.stops.begin();
                content(ui, &mut page_ui);
            });
            // If the page did not draw the target section (e.g. an absent or unimplemented
            // section), drop the reveal so it does not stay stuck.
            if self.reveal.is_some_and(|reveal| reveal.entry.page == page && reveal.focus) {
                self.reveal = None;
            }
        };
        if cx.in_scroll {
            let (_, response) = ui.column().w_fill().gap(theme.spacing.small).children_with_response(&mut body);
            return response.rect();
        }
        let (area, outer) = ui.column().fill().children_with_response(|ui| {
            ui.scroll().fill().gap(theme.spacing.small).children_with_response(&mut body).1
        });
        self.page_stops.end_in(ui, &area);
        if to_top {
            // A page opens from its top, as the Tauri UI resets the scroll position.
            ui.set_scroll_offset(&area, 0.0);
        }
        outer.rect()
    }
}

/// The page being drawn, handed to the closure of [`SettingsFrame::show`].
pub struct PageUi<'f> {
    id: PageId,
    theme: SegalTheme,
    usage: &'f Usage,
    core: Option<&'f CoreLink>,
    changed: Changed,
    advanced_open: &'f mut HashSet<PageId>,
    folds_open: &'f mut HashSet<(PageId, &'static str)>,
    reveal: &'f mut Option<Reveal>,
    stops: &'f mut TabStops,
    has_content: bool,
}

impl<'f> PageUi<'f> {
    /// The page to draw.
    pub fn id(&self) -> PageId {
        self.id
    }

    /// The uses picked, for a page that folds the parts they do not need.
    pub fn usage(&self) -> &Usage {
        self.usage
    }

    /// The link to the running core, when the host has one.
    pub fn core(&self) -> Option<&'f CoreLink> {
        self.core
    }

    /// The slices of the core's state that changed since the frame before; every slice the first
    /// time a page is shown, including after switching back to it from another page. Nothing
    /// without a link.
    pub fn changed(&self) -> Changed {
        self.changed
    }

    /// Whether a section, a fold or the notice of [`PageUi::pending`] was drawn.
    pub fn has_content(&self) -> bool {
        self.has_content
    }

    /// A part of the page that settings of [`SETTINGS`] name as their section. A search result
    /// that leads to one of them brings the part into view, marks it for a moment and moves the
    /// keyboard to its head, so that the next Tab reaches its first control.
    pub fn section<R>(
        &mut self,
        ui: &mut Ui<'_>,
        name: &'static str,
        body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>) -> R,
    ) -> R {
        self.has_content = true;
        let theme = self.theme;
        let id = self.id;
        let led_here = |reveal: &Reveal| reveal.entry.page == id && reveal.entry.section == name;
        let marked = self.reveal.as_ref().is_some_and(|reveal| led_here(reveal) && reveal.marked);
        // Where the keyboard lands: a place of its own before the part, declared only while a
        // result leads here, which reads the setting's name.
        let landing = self.reveal.as_ref().filter(|reveal| led_here(reveal) && reveal.landing).map(|reveal| {
            let label = reveal.entry.label_text();
            ui.key(("settings-landing", name), |ui| {
                ui.canvas(Sizing::FILL, 1.0).focusable().aria_role(Role::Group).aria_label(&label).paint(|_| {})
            })
        });
        let container = ui.column().w_fill();
        let container = if marked {
            container.rounded(theme.radii.group).ring(2.0, theme.palette.focus)
        } else {
            container
        };
        let (result, response) = container.children_with_response(|ui| body(ui, self));
        if let Some(reveal) = self.reveal.as_mut().filter(|reveal| led_here(reveal)) {
            if std::mem::take(&mut reveal.scroll) {
                ui.scroll_into_view(&response);
            }
            // Unless a control of the part took the keyboard itself ([`PageUi::reveal_target`]).
            if let Some(landing) = landing.filter(|_| reveal.landing) {
                if std::mem::take(&mut reveal.focus) {
                    ui.focus(&landing);
                } else if !landing.focused() {
                    // The keyboard moved on: the landing place goes away.
                    reveal.landing = false;
                }
            }
        }
        result
    }

    /// Tells the frame of a control of the page that takes the keyboard, in Tab order, so that
    /// Tab reaches it also while it is scrolled out of view ([`TabStops`]). A control named
    /// with [`Self::reveal_target`] is told already; this is for the others of its row, and
    /// for controls no setting names. Leave a disabled control out.
    pub fn tab_stop(&mut self, control: &Response) {
        self.stops.add(control);
    }

    /// Tells the frame which control sets a setting of [`SETTINGS`]: when a search result leads
    /// to the setting, this control takes the keyboard and comes into view, as the first field
    /// of a setting does in the Tauri UI. Call it inside the setting's [section](Self::section),
    /// right after the control is declared. The control is a [Tab stop](Self::tab_stop) too.
    pub fn reveal_target(&mut self, ui: &mut Ui<'_>, setting: &str, control: &Response) {
        self.stops.add(control);
        let Some(reveal) = self.reveal.as_mut().filter(|reveal| reveal.entry.id == setting) else {
            return;
        };
        if std::mem::take(&mut reveal.focus) {
            ui.focus(control);
        }
        if std::mem::take(&mut reveal.scroll) {
            ui.scroll_into_view(control);
        }
        reveal.landing = false;
    }

    /// The settings a page keeps for later, set once for a way of using the app and then left
    /// alone, behind the "More settings" fold. It starts closed; the frame keeps whether it is
    /// open for each page, and a search result that leads inside opens it. Returns what `body`
    /// returns, or `None` while closed.
    pub fn advanced<R>(
        &mut self,
        ui: &mut Ui<'_>,
        body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>) -> R,
    ) -> Option<R> {
        self.has_content = true;
        let theme = self.theme;
        let title = tr!(common_text::ADVANCED_SECTION).to_string();
        let mut open = self.advanced_open.contains(&self.id);
        let result = fold(ui, &theme, &title, &mut open, |ui| body(ui, self));
        if open {
            self.advanced_open.insert(self.id);
        } else {
            self.advanced_open.remove(&self.id);
        }
        result
    }

    /// Another fold of the page, titled `title` and told apart by `key`. It starts closed, and
    /// the frame keeps whether it is open. Returns what `body` returns, or `None` while closed.
    pub fn fold<R>(
        &mut self,
        ui: &mut Ui<'_>,
        key: &'static str,
        title: &str,
        body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>) -> R,
    ) -> Option<R> {
        self.has_content = true;
        let theme = self.theme;
        let place = (self.id, key);
        let mut open = self.folds_open.contains(&place);
        let result = ui.key(("settings-fold", key), |ui| fold(ui, &theme, title, &mut open, |ui| body(ui, self)));
        if open {
            self.folds_open.insert(place);
        } else {
            self.folds_open.remove(&place);
        }
        result
    }

    /// Says that the settings of this page are not ready yet: for a page this screen has no
    /// content for.
    pub fn pending(&mut self, ui: &mut Ui<'_>) {
        self.has_content = true;
        status_readout(ui, &self.theme, ReadoutTone::Info, &tr!(frame_text::PAGE_PENDING).to_string());
    }
}

fn scale(theme: &SegalTheme) -> f32 {
    theme.ui_scaling_percent as f32 / 100.0
}

fn contains(rect: Rect, (x, y): (f32, f32)) -> bool {
    rect.w > 0.0 && rect.h > 0.0 && x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

/// A container that assistive technology is told the role and the name of, which CPUI's own
/// containers do not carry.
struct Block<F> {
    style: Style,
    body: F,
}

impl<F: FnOnce(&mut Ui<'_>)> Widget for Block<F> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        ui.container(self.style).children_with_response(self.body).1
    }
}

/// Declares `body` in a container of `style` that is read as `role`, named `label`. Returns what
/// `body` returns and the container's response.
fn block<R>(
    ui: &mut Ui<'_>,
    style: Style,
    role: Role,
    label: &str,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> (R, Response) {
    let mut result = None;
    let body = |ui: &mut Ui<'_>| result = Some(body(ui));
    let response = ui.add(Block { style, body }).aria_role(role).aria_label(label).response();
    (result.expect("a block declares its content"), response)
}

/// The quiet title over one of the lists of the uses.
fn list_title(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str) {
    ui.text(title)
        .text_size(theme.typography.description)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.palette.secondary_text);
}

/// One result of the search: its page, the setting's name with the words found marked, what it
/// needs, and its description.
fn result_row(ui: &mut Ui<'_>, theme: &SegalTheme, entry: &SettingEntry, query: &str, selected: bool) -> Response {
    let label = entry.label_text();
    let style = Style::column()
        .w_fill()
        .px(theme.spacing.small)
        .py(theme.spacing.xsmall + 2.0)
        .gap(theme.spacing.xsmall)
        .rounded(theme.radii.small)
        .bg(if selected { theme.palette.secondary_hover } else { theme.palette.secondary_hover.alpha(0.0) });
    let (_, response) = block(ui, style, Role::ListBoxOption, &label, |ui| {
        ui.row().w_fill().flex_wrap().gap(theme.spacing.small).items_center().children(|ui| {
            ui.row().px(theme.spacing.xsmall + 2.0).py(1.0).rounded(theme.radii.small).bg(theme.palette.surface).children(|ui| {
                ui.text(entry.page.label())
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.secondary_text);
            });
            marked_text(ui, theme, &label, query, theme.typography.body, theme.palette.text);
            if let Some(parent) = entry.parent() {
                ui.text(tr!(search_text::REQUIRES, name = parent.label_text()))
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.state_warning);
            }
        });
        if let Some(description) = entry.description {
            let words = search::without_variables(&description.to_string());
            marked_text(ui, theme, &words, query, theme.typography.description, theme.palette.description_text);
        }
    });
    response
}

/// `text` with the places where `query` stands in it drawn in the accent color.
fn marked_text(ui: &mut Ui<'_>, theme: &SegalTheme, text: &str, query: &str, size: f32, color: cpui::Color) {
    let parts = search::highlight_parts(text, query);
    ui.rich_text::<()>(|runs| {
        for (part, hit) in &parts {
            let run = runs.text(part);
            if *hit {
                run.text_color(theme.palette.primary).font_bold();
            } else {
                run.text_color(color);
            }
        }
    })
    .text_size(size)
    .w_fill();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setting a page keeps in its "More settings" fold. No page of this screen has one yet.
    static KEPT_FOR_LATER: SettingEntry = SettingEntry {
        id: "made_up.kept_for_later",
        page: PageId::Tts,
        section: "made_up",
        label: frame_text::PAGE_PENDING,
        description: None,
        texts: &[],
        names: &[],
        under: None,
        advanced: true,
        label_arg: None,
    };

    #[test]
    fn a_result_inside_more_settings_opens_the_fold_around_it() {
        let mut frame = SettingsFrame::new();
        frame.query = "words".to_owned();
        frame.results_open = true;
        assert!(!frame.is_advanced_open(PageId::Tts));
        frame.reveal_entry(&KEPT_FOR_LATER);
        assert_eq!(frame.page(), PageId::Tts);
        assert!(frame.is_advanced_open(PageId::Tts), "the fold around the setting is open");
        assert_eq!(frame.revealed_setting().map(|entry| entry.id), Some("made_up.kept_for_later"));
        // The search is put away.
        assert_eq!(frame.query(), "");
        assert!(!frame.results_open);

        // Another page drops the mark; the fold stays as it was left.
        frame.open_page(PageId::Rvc);
        assert!(frame.revealed_setting().is_none());
        assert!(frame.is_advanced_open(PageId::Tts));
        assert!(!frame.is_advanced_open(PageId::Rvc));
    }

    #[test]
    fn the_frame_opens_on_the_first_page_with_everything_closed() {
        let frame = SettingsFrame::new();
        assert_eq!(frame.page(), PageId::Translation);
        assert_eq!(frame.query(), "");
        assert!(!frame.shows_more_pages());
        assert!(PageId::all().all(|page| !frame.is_advanced_open(page)));
        assert!(frame.revealed_setting().is_none());
    }
}