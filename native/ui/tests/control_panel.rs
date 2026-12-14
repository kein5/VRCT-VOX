//! The control panel, drawn off screen from made-up states of the voice: what Stop speech and
//! Mute show, what a press of each asks its host for, the keyboard, both languages and narrow
//! windows.
//!
//! The panel only draws and says what was pressed. The presses reaching a running core are
//! covered in `native/app/tests/control_panel.rs`.

use std::time::{Duration, Instant};

use astarot_i18n::keys::main_page as main_page_text;
use astarot_i18n::keys::{companion, voice, voice_ui};
use astarot_ui::voice_controls::{STOPPED_FOR, VoiceAction, VoiceState};
use astarot_ui::feature_switches::Block;
use astarot_ui::settings_frame::PageId;
use astarot_ui::message_box::SendRules;
use astarot_ui::panel::{MessageView, PhraseButton};
use astarot_ui::io_flow::{FlowView, IoFlow};
use astarot_ui::language_settings::{EngineChoice, LanguageView};
use astarot_ui::quick_settings::QuickView;
use astarot_ui::{ControlPanel, Feature, PanelAction, PanelContext, SwitchView};
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;
use serde_json::json;

struct Host {
    panel: ControlPanel,
    theme: SegalTheme,
    ready: bool,
    ended: bool,
    startup_step: Option<u8>,
    voice: VoiceState,
    talk: Option<astarot_ui::core_link::talk_ai::Snapshot>,
    switches: Vec<SwitchView>,
    explained: Option<Feature>,
    switch_refusal: Option<String>,
    message: Option<MessageView<'static>>,
    quick: Option<QuickView>,
    languages: Option<LanguageView>,
    flow: Option<FlowView>,
    phrases: Vec<PhraseButton>,
    draft: String,
    /// Everything the panel asked for, in order.
    asked: Vec<PanelAction>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let actions = self.panel.show(
            ui,
            &PanelContext {
                theme: &theme,
                ready: self.ready,
                ended: self.ended,
                startup_step: self.startup_step,
                voice: &self.voice,
                talk: self.talk.clone(),
                switches: &self.switches,
                explained: self.explained,
                switch_refusal: self.switch_refusal.as_deref(),
                message: self.message,
                languages: self.languages.as_ref(),
                language_refusal: None,
                quick: self.quick,
                quick_refusal: None,
                flow: self.flow.as_ref(),
                phrases: &self.phrases,
            },
            &mut self.draft,
        );
        self.asked.extend(actions);
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
}

impl Stage {
    fn new(voice: VoiceState) -> Self {
        Self::sized(voice, 340.0, 420.0, 100)
    }

    fn sized(voice: VoiceState, width: f32, height: f32, scaling: i64) -> Self {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true).with_ui_scaling(scaling);
        let app = Host {
            panel: ControlPanel::new(),
            theme,
            ready: true,
            ended: false,
            startup_step: None,
            voice,
            talk: None,
            switches: Vec::new(),
            explained: None,
            switch_refusal: None,
            message: None,
            quick: None,
            languages: None,
            flow: None,
            phrases: Vec::new(),
            draft: String::new(),
            asked: Vec::new(),
        };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(width, height, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0 };
        stage.frames(3);
        stage
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.app);
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    /// Tab and back: the keyboard leaves the widget it is on and comes back to it.
    fn tab_away_and_back(&mut self) {
        self.key(Key::Tab);
        self.ctx.input.shift = true;
        self.ctx.input.keys.push(Key::Tab);
        self.frames(1);
        self.ctx.input.shift = false;
        self.frames(2);
    }

    fn click(&mut self, role: Role, label: &str) {
        let r = self.rect(role, label);
        self.press_at(r.x + r.w / 2.0, r.y + r.h / 2.0);
    }

    /// A press and release of the pointer at `x`, `y`.
    fn press_at(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn find(&self, role: Role, label: &str) -> Option<Node> {
        self.nodes().into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
    }

    fn node(&self, role: Role, label: &str) -> Node {
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.names()))
    }

    fn rect(&self, role: Role, label: &str) -> Rect {
        let b = self.node(role, label).bounds().expect("bounds");
        Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32)
    }

    fn names(&self) -> Vec<(Role, String)> {
        self.nodes().into_iter().filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned()))).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    /// The words of the tooltip that is open, if one is: CPUI's tooltip holds them as its text.
    fn tooltip(&self) -> Option<String> {
        let nodes = self.nodes();
        let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip)?;
        let words = |n: &Node| n.value().or(n.label()).map(str::to_owned);
        words(tip).or_else(|| nodes.iter().filter(|(id, _)| tip.children().contains(id)).find_map(|(_, n)| words(n)))
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    fn tab_to(&mut self, role: Role, label: &str) {
        for _ in 0..20 {
            if self.focused() == Some((role, label.to_owned())) {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never reached {role:?} {label}: {:?}", self.focused());
    }

    fn take_asked(&mut self) -> Vec<PanelAction> {
        std::mem::take(&mut self.app.asked)
    }

    /// The pixels of the last frame inside `r`, as `[red, green, blue]`.
    fn pixels_in(&self, r: Rect) -> Vec<[u8; 3]> {
        let snap = self.target.snapshot();
        let (x0, y0) = (r.x.ceil() as usize, r.y.ceil() as usize);
        let (x1, y1) = ((r.x + r.w).floor() as usize, (r.y + r.h).floor() as usize);
        (y0..y1.min(snap.height as usize))
            .flat_map(|y| (x0..x1.min(snap.width as usize)).map(move |x| (x, y)))
            .map(|(x, y)| {
                let argb = snap.pixels[y * snap.width as usize + x];
                [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8]
            })
            .collect()
    }
}

fn channels(color: cpui::Color) -> [u8; 3] {
    [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as u8)
}

fn speaking(queued: u64) -> VoiceState {
    let mut voice = VoiceState::default();
    voice.apply_status(&json!({ "active": true, "queued": queued }));
    voice
}

fn muted(phase: &str) -> VoiceState {
    let mut voice = VoiceState::default();
    voice.apply_route(&json!({ "observation_id": "1", "requested_muted": true, "phase": phase }));
    voice
}

fn stop_name() -> String {
    voice_ui::TOPBAR_STOP.to_string()
}

fn mute_name() -> String {
    voice_ui::MUTE_ROW.to_string()
}

#[test]
fn stop_and_mute_are_one_named_group_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(VoiceState::default());
        let group = stage.node(Role::Group, &voice_ui::STOP_ACTIONS.to_string());
        assert_eq!(group.children().len(), 2, "{language}: the stop and the mute, and nothing else");
        assert!(stage.find(Role::Button, &stop_name()).is_some(), "{language}: {:?}", stage.names());
        assert!(stage.find(Role::Button, &mute_name()).is_some(), "{language}: {:?}", stage.names());
        for key in [companion::OPEN_SETTINGS, companion::CLOSE, companion::QUIT] {
            assert!(stage.find(Role::Button, &key.to_string()).is_some(), "{language}: {key:?}");
        }
    }
}

#[test]
fn stop_asks_for_nothing_while_there_is_nothing_to_stop_and_says_when_it_can_be_pressed() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(VoiceState::default());
    // It keeps its place in the Tab order, and its description says when it can be pressed.
    stage.tab_to(Role::Button, &stop_name());
    let stop = stage.node(Role::Button, &stop_name());
    assert!(!stop.is_disabled());
    assert_eq!(stage.tooltip(), Some(voice_ui::TOPBAR_STOP_IDLE.to_string()));
    // Assistive technology reads the same after the button's name.
    assert_eq!(stop.value(), Some(voice_ui::TOPBAR_STOP_IDLE.to_string().as_str()));
    stage.key(Key::Enter);
    stage.click(Role::Button, &stop_name());
    assert_eq!(stage.take_asked(), [], "a press with nothing to stop asks for nothing");
}

/// How far the words of a button lean to red at their reddest: the failed color's red over its
/// blue, nothing in white.
fn reddest(stage: &Stage, button: Rect) -> i32 {
    let words = Rect::new(button.x + 4.0, button.y + 4.0, button.w - 8.0, button.h - 8.0);
    stage.pixels_in(words).iter().map(|[red, _, blue]| i32::from(*red) - i32::from(*blue)).max().expect("the words")
}

#[test]
fn stop_is_red_words_on_no_fill_while_there_is_something_to_stop() {
    let _language = astarot_i18n::testing::use_language("en");
    let name = "Stop speech (3)";
    let stage = Stage::new(speaking(3));
    let p = stage.app.theme.palette;
    let stop = stage.rect(Role::Button, name);
    // `DESIGN.md` "Components": the danger button has no fill, only the outline's ground.
    let body = Rect::new(stop.x + 3.0, stop.y + stop.h / 2.0 - 1.0, 2.0, 2.0);
    assert!(stage.pixels_in(body).iter().all(|&px| px == channels(p.surface)), "{:?}", stage.pixels_in(body));
    let lean = reddest(&stage, stop);
    assert!(lean > 30, "the words are in the failed color ({lean})");
}

#[test]
fn stop_is_red_words_at_half_strength_while_a_press_would_do_nothing() {
    let _language = astarot_i18n::testing::use_language("en");
    let full = {
        let stage = Stage::new(speaking(0));
        reddest(&stage, stage.rect(Role::Button, &stop_name()))
    };
    let mut stopping = speaking(0);
    assert!(stopping.press_stop(Instant::now()));
    // `DESIGN.md` "Components": with nothing to stop it is the danger button at half strength,
    // and so it is while a press is being answered.
    for (what, voice) in [("nothing to stop", VoiceState::default()), ("stopping", stopping)] {
        let stage = Stage::new(voice);
        let lean = reddest(&stage, stage.rect(Role::Button, &stop_name()));
        assert!(lean > 10 && lean * 3 < full * 2, "{what}: the words lean to red at half strength ({lean}, {full} at full)");
    }
}

#[test]
fn stop_is_asked_for_once_while_speech_plays_or_waits() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(speaking(3));
    // The name carries the queue's count.
    let name = "Stop speech (3)";
    stage.click(Role::Button, name);
    assert_eq!(stage.take_asked(), [PanelAction::StopSpeech]);

    // By the keyboard too, where its tooltip says what a press stops. The press left the focus
    // on it, where no tooltip opens: the keyboard comes to it.
    stage.tab_away_and_back();
    stage.tab_to(Role::Button, name);
    assert_eq!(stage.tooltip(), Some(voice::STOP.to_string()));
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::StopSpeech]);
}

#[test]
fn stop_says_what_its_press_is_doing_and_takes_no_other_press_meanwhile() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut voice = speaking(0);
    let now = Instant::now();
    assert!(voice.press_stop(now));
    let mut stage = Stage::new(voice.clone());
    // Its words say what the press is doing (`VoiceState::stop_words`); its name stays, so
    // assistive technology still finds it as Stop speech.
    assert_eq!(voice.stop_words(), "Stopping…");
    assert!(!stage.says(&voice_ui::TOPBAR_STOPPED_ANNOUNCE.to_string()));
    stage.click(Role::Button, &stop_name());
    assert_eq!(stage.take_asked(), [], "no second press while the first waits for its answer");

    voice.stop_answered(&json!({ "active": false, "queued": 0 }), now);
    stage.app.voice = voice;
    stage.frames(3);
    // The stop is announced once, as a live notice, while the keyboard stays where it is.
    let announce = voice_ui::TOPBAR_STOPPED_ANNOUNCE.to_string();
    let notices = |stage: &Stage| stage.nodes().into_iter().filter(|(_, n)| n.role() == Role::Status && n.label() == Some(announce.as_str())).count();
    assert_eq!(notices(&stage), 1, "{:?}", stage.names());
    assert!(stage.node(Role::Status, &announce).live().is_some());
    stage.frames(10);
    assert_eq!(notices(&stage), 1, "announced once, not once a frame");

    // A second stop answered before any frame showed the first one over is said too. The first
    // notice is closed first, so the one counted is the second stop's.
    stage.click(Role::Button, "Close");
    stage.frames(3);
    assert_eq!(notices(&stage), 0, "{:?}", stage.names());
    let mut voice = stage.app.voice.clone();
    let later = now + STOPPED_FOR;
    voice.tick(later);
    voice.apply_status(&json!({ "active": true, "queued": 0 }));
    assert!(voice.press_stop(later));
    voice.stop_answered(&json!({ "active": false, "queued": 0 }), later);
    stage.app.voice = voice;
    stage.frames(3);
    assert_eq!(notices(&stage), 1, "{:?}", stage.names());
}

#[test]
fn mute_shows_the_reported_mute_and_asks_for_the_toggle() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(VoiceState::default());
    let mute = stage.node(Role::Button, &mute_name());
    assert_eq!(mute.toggled(), Some(Toggled::False));
    stage.click(Role::Button, &mute_name());
    assert_eq!(stage.take_asked(), [PanelAction::ToggleMute]);
    // The press changes nothing by itself: the panel shows the core's mute, which has not come.
    assert_eq!(stage.node(Role::Button, &mute_name()).toggled(), Some(Toggled::False));

    stage.app.voice = muted("muted");
    stage.frames(3);
    assert_eq!(stage.node(Role::Button, &mute_name()).toggled(), Some(Toggled::True));
    // The press left the focus on it, where no tooltip opens: the keyboard comes to it.
    stage.tab_away_and_back();
    stage.tab_to(Role::Button, &mute_name());
    // With the keyboard on it, its tooltip says what it silences and that recognition goes on.
    assert_eq!(stage.tooltip(), Some(voice::MUTE_SCOPE_EXTERNAL.to_string()));
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::ToggleMute], "pressed again it asks to unmute");
}

#[test]
fn unmuting_cannot_be_pressed_until_the_route_has_confirmed_the_mute() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(muted("confirming"));
    assert!(stage.node(Role::Button, &mute_name()).is_disabled());
    stage.click(Role::Button, &mute_name());
    assert_eq!(stage.take_asked(), []);
    // Stop speech is untouched by the mute.
    assert!(!stage.node(Role::Button, &stop_name()).is_disabled());
}

#[test]
fn before_the_core_is_ready_only_the_foot_can_be_pressed() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(speaking(1));
    stage.app.ready = false;
    stage.frames(3);
    assert!(stage.says(&companion::STATE_STARTING.to_string()));
    // A core that ended is not said to be starting.
    stage.app.ended = true;
    stage.frames(3);
    assert!(stage.says("Engine disconnected") && !stage.says(&companion::STATE_STARTING.to_string()));
    assert!(stage.node(Role::Button, &mute_name()).is_disabled());
    stage.click(Role::Button, "Stop speech (1)");
    assert_eq!(stage.take_asked(), [], "nothing is sent to a core that is not ready");

    stage.click(Role::Button, &companion::OPEN_SETTINGS.to_string());
    stage.click(Role::Button, &companion::QUIT.to_string());
    stage.click(Role::Button, &companion::CLOSE.to_string());
    assert_eq!(stage.take_asked(), [PanelAction::OpenSettings, PanelAction::Quit, PanelAction::Close]);
}

#[test]
fn escape_closes_the_panel() {
    let mut stage = Stage::new(VoiceState::default());
    stage.key(Key::Escape);
    assert_eq!(stage.take_asked(), [PanelAction::Close]);
}

#[test]
fn a_refusal_is_said_on_the_panel() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut voice = speaking(0);
    voice.press_stop(Instant::now());
    voice.stop_refused(Some("voice_request_unconfirmed"));
    let refusal = voice.refusal().expect("refused").clone();
    assert_eq!(refusal.action, VoiceAction::Stop);
    let stage = Stage::new(voice);
    assert!(stage.says(&refusal.words()), "{:?}", stage.names());
}

#[test]
fn both_controls_stay_inside_narrow_and_scaled_panels_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        for (width, height, scaling) in [(280.0, 240.0, 100), (340.0, 420.0, 100), (340.0, 420.0, 150), (280.0, 300.0, 200)] {
            let mut voice = speaking(12);
            voice.apply_route(&json!({ "observation_id": "1", "requested_muted": true, "phase": "muted" }));
            let stage = Stage::sized(voice, width, height, scaling);
            let stop = stage.rect(Role::Button, &voice_ui::TOPBAR_STOP_COUNT.message().arg("count", 12).to_string());
            let mute = stage.rect(Role::Button, &mute_name());
            let at = format!("{language} {width}x{height} at {scaling}%: stop {stop:?}, mute {mute:?}");
            for rect in [stop, mute] {
                assert!(rect.w > 0.0 && rect.h > 0.0, "{at}");
                assert!(rect.x >= 0.0 && rect.x + rect.w <= width + 0.5, "{at}");
            }
            assert!(stop.x + stop.w <= mute.x + 0.5, "the two do not overlap; {at}");
        }
    }
}

// ---- The feature switches ----

fn switch(feature: Feature) -> SwitchView {
    SwitchView { feature, on: false, pending: false, starting: false, waiting: false, block: None, status: None, level: None }
}

fn six() -> Vec<SwitchView> {
    Feature::ALL.iter().map(|feature| switch(*feature)).collect()
}

fn with_switches(switches: Vec<SwitchView>) -> Stage {
    let mut stage = Stage::new(VoiceState::default());
    stage.app.switches = switches;
    stage.frames(3);
    stage
}

fn name(feature: Feature) -> String {
    feature.label().to_string()
}

#[test]
fn the_six_switches_are_listed_in_order_under_their_names_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = with_switches(six());
        let listed: Vec<String> = stage.names().into_iter().filter(|(role, _)| *role == Role::Switch).map(|(_, name)| name).collect();
        let expected: Vec<String> = Feature::ALL.iter().map(|feature| name(*feature)).collect();
        assert_eq!(listed, expected, "{language}");
        assert!(stage.says(&companion::STATE_IDLE.to_string()), "{language}: all off");
    }
}

#[test]
fn a_switch_shows_the_reported_state_and_asks_for_its_toggle() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut switches = six();
    switches[0].on = true;
    switches[4].on = true;
    let mut stage = with_switches(switches);
    assert!(stage.says("In use (2 on)"), "{:?}", stage.names());
    assert_eq!(stage.node(Role::Switch, &name(Feature::Translation)).toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Switch, &name(Feature::Listening)).toggled(), Some(Toggled::False));

    stage.click(Role::Switch, &name(Feature::Listening));
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::Listening)]);
    // The press changes nothing by itself: the switch shows the core's state.
    assert_eq!(stage.node(Role::Switch, &name(Feature::Listening)).toggled(), Some(Toggled::False));

    // By the keyboard, and turning off what is on.
    stage.tab_to(Role::Switch, &name(Feature::Translation));
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::Translation)]);
}

#[test]
fn changing_the_log_folder_blocks_new_capture_but_allows_stop_and_cancel() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_switches(six());
    stage.app.message = Some(MessageView { waiting_for_logs: true, rules: SendRules::default(), sending: false, failure: None });
    stage.frames(3);
    for feature in Feature::ALL {
        let capture = matches!(feature, Feature::MicInput | Feature::Listening | Feature::ChatReading);
        assert_eq!(stage.node(Role::Switch, &name(feature)).is_disabled(), capture);
    }
    for view in &mut stage.app.switches {
        if view.feature == Feature::MicInput {
            view.pending = true;
            view.starting = true;
        } else {
            view.on = true;
        }
    }
    stage.frames(3);
    // All switches fit the taller panel for pointer input. Tab scrolls the short one.
    let mut tall = Stage::sized(VoiceState::default(), 340.0, 900.0, 100);
    tall.app.switches = stage.app.switches.clone();
    tall.app.message = stage.app.message;
    tall.frames(3);
    for feature in [Feature::MicInput, Feature::Listening, Feature::ChatReading] {
        assert!(!stage.node(Role::Switch, &name(feature)).is_disabled());
        stage.tab_to(Role::Switch, &name(feature));
        stage.key(Key::Space);
        assert!(stage.take_asked().contains(&PanelAction::Toggle(feature)));
        tall.click(Role::Switch, &name(feature));
        assert!(tall.take_asked().contains(&PanelAction::Toggle(feature)), "{feature:?}");
    }
}

#[test]
fn at_200_percent_a_switch_takes_a_press_where_its_track_would_reach() {
    // The impeccable critique's P2 #13: CPUI draws the switch 36 × 20 px at any UI scaling.
    // The panel's switch keeps its place at the row's end, and its target reaches toward the
    // name as far as the track would at 200%.
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 420.0, 200);
    stage.app.switches = six();
    stage.frames(3);
    let listening = name(Feature::Listening);
    let own = stage.rect(Role::Switch, &listening);
    let at = (own.x + own.w - 36.0 * 2.0 + 2.0, own.y + own.h / 2.0);
    assert!(at.0 < own.x, "outside what CPUI's switch takes: {own:?}");
    stage.press_at(at.0, at.1);
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::Listening)]);
    // The keyboard is on it, as after a press on the switch.
    assert_eq!(stage.focused(), Some((Role::Switch, listening)));
}

#[test]
fn a_pending_switch_takes_no_press_unless_its_start_can_be_taken_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut switches = six();
    switches[2].pending = true;
    (switches[1].pending, switches[1].starting) = (true, true);
    // Text to speech is on and its stop is on its way: a stop cannot be taken back.
    (switches[4].on, switches[4].pending) = (true, true);
    let mut stage = with_switches(switches);
    assert!(stage.node(Role::Switch, &name(Feature::Listening)).is_disabled());
    assert!(stage.node(Role::Switch, &name(Feature::Tts)).is_disabled(), "no second stop while the first is answered");
    // Mic input's start can be taken back while it is on its way.
    assert!(!stage.node(Role::Switch, &name(Feature::MicInput)).is_disabled());
    stage.click(Role::Switch, &name(Feature::MicInput));
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::MicInput)]);
}

#[test]
fn a_blocked_switch_says_that_it_needs_setup_and_its_press_shows_why_and_where() {
    let _language = astarot_i18n::testing::use_language("en");
    let block = Block { reason: "ocr_models".into(), action: Some("ocr_models".into()), missing: Vec::new(), budget: None };
    // At the panel's own size, and where the button under the switch starts out of view: in a
    // lower panel whose switches scroll, and in one that scrolls as a whole.
    for height in [420.0, 390.0, 300.0] {
    let mut switches = six();
    switches[3].block = Some(block.clone());
    let mut stage = Stage::sized(VoiceState::default(), 340.0, height, 100);
    stage.app.switches = switches;
    stage.frames(3);
    let said = "Chat reading (OCR), Needs setup";
    let blocked = stage.node(Role::Switch, said);
    assert!(!blocked.is_disabled(), "a blocked switch stays pressable, so that it can say why");
    assert!(!stage.says(&block.words()), "the reason is not shown before the press");
    stage.tab_to(Role::Switch, said);
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::ChatReading)]);

    // The host shows the reason of the switch that was pressed.
    stage.app.explained = Some(Feature::ChatReading);
    stage.frames(3);
    assert!(stage.says(&block.words()), "{:?}", stage.names());
    // Reached by Tab right after its switch, also where the panel scrolls.
    stage.tab_to(Role::Switch, said);
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, "Open Chat reading (OCR) settings".to_owned())), "at height {height}");
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::OpenSettingsPage(PageId::Ocr)], "at height {height}");
    }
}

#[test]
fn mic_input_says_what_it_is_doing_and_that_it_stays_on_while_muted() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut switches = six();
    switches[1].on = true;
    switches[1].status = Some(astarot_i18n::keys::realtime::STATE_HEARING);
    switches[1].level = Some(0.4);
    let mut stage = with_switches(switches.clone());
    assert!(stage.says("Hearing the microphone"), "{:?}", stage.names());

    switches[1].status = Some(astarot_i18n::keys::main_page::MIC_INPUT_MUTED);
    stage.app.switches = switches;
    stage.app.voice = muted("muted");
    stage.frames(3);
    assert!(stage.says("Still on while muted"), "{:?}", stage.names());
    assert_eq!(stage.node(Role::Switch, &name(Feature::MicInput)).toggled(), Some(Toggled::True), "Mute turns no switch off");
}

#[test]
fn a_refused_switch_is_said_under_the_switches_and_nothing_is_pressable_before_the_core_is_ready() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = with_switches(six());
    stage.app.switch_refusal = Some("refused, in words".into());
    stage.app.ready = false;
    stage.frames(3);
    assert!(stage.says("refused, in words"));
    for feature in Feature::ALL {
        assert!(stage.node(Role::Switch, &name(feature)).is_disabled(), "{feature:?}");
    }
}

#[test]
fn the_switches_fit_narrow_and_scaled_panels_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        for (width, height, scaling) in [(280.0, 240.0, 100), (340.0, 420.0, 100), (340.0, 420.0, 150), (280.0, 300.0, 200)] {
            let mut switches = six();
            switches[1].on = true;
            switches[1].status = Some(astarot_i18n::keys::realtime::STATE_HEARING);
            switches[1].level = Some(1.0);
            let mut stage = Stage::sized(VoiceState::default(), width, height, scaling);
            stage.app.switches = switches;
            stage.frames(3);
            // Every switch is reached by Tab, also where the panel scrolls, and is then in sight.
            for feature in Feature::ALL {
                stage.tab_to(Role::Switch, &name(feature));
                let rect = stage.rect(Role::Switch, &name(feature));
                let at = format!("{language} {width}x{height} at {scaling}%: {feature:?} {rect:?}");
                assert!(rect.w > 0.0 && rect.x >= 0.0 && rect.x + rect.w <= width + 0.5, "{at}");
                assert!(rect.y >= 0.0 && rect.y + rect.h <= height + 0.5, "{at}");
            }
        }
    }
}

// ---- The message box ----

fn with_message(rules: SendRules) -> Stage {
    let mut stage = Stage::new(VoiceState::default());
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules, sending: false, failure: None });
    stage.frames(3);
    stage
}

fn field_name() -> String {
    astarot_i18n::keys::studio::MESSAGE_INPUT.to_string()
}

fn send_name() -> String {
    astarot_i18n::keys::studio::SEND_MESSAGE.to_string()
}

fn type_in(stage: &mut Stage, text: &str) {
    stage.tab_to(Role::TextInput, &field_name());
    stage.ctx.input.text.push_str(text);
    stage.frames(3);
}

#[test]
fn enter_and_the_button_both_ask_to_send_what_is_typed() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = with_message(SendRules::default());
        type_in(&mut stage, "hello");
        assert_eq!(stage.app.draft, "hello", "{language}");
        assert_eq!(stage.take_asked(), [PanelAction::MessageEdited], "{language}: typing is told, nothing is sent");
        stage.key(Key::Enter);
        assert_eq!(stage.take_asked(), [PanelAction::SendMessage], "{language}");
        stage.click(Role::Button, &send_name());
        let asked = stage.take_asked();
        assert!(asked.contains(&PanelAction::SendMessage), "{language}: {asked:?}");
    }
}

#[test]
fn a_pending_log_destination_keeps_the_draft_and_blocks_sending() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules::default());
    stage.app.message.as_mut().unwrap().waiting_for_logs = true;
    stage.frames(3);
    type_in(&mut stage, "draft");
    stage.take_asked();
    stage.key(Key::Enter);
    assert!(stage.node(Role::Button, &send_name()).is_disabled());
    assert_eq!(stage.app.draft, "draft");
    assert!(stage.take_asked().is_empty());
    stage.app.message.as_mut().unwrap().waiting_for_logs = false;
    stage.frames(3);
    assert!(stage.take_asked().is_empty());
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendMessage]);
}

#[test]
fn enter_does_not_send_where_the_settings_leave_sending_to_the_button() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules { enter_sends: false, ..SendRules::default() });
    type_in(&mut stage, "hello");
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [], "Enter sends nothing");
    stage.click(Role::Button, &send_name());
    assert!(stage.take_asked().contains(&PanelAction::SendMessage));
}

#[test]
fn a_hidden_button_leaves_enter_and_no_second_message_goes_while_one_is_on_its_way() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules { show_button: false, ..SendRules::default() });
    assert!(stage.find(Role::Button, &send_name()).is_none());
    type_in(&mut stage, "hello");
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendMessage]);

    // The host says a message is on its way: Enter and the button send no other.
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: true, failure: None });
    stage.frames(3);
    assert!(stage.node(Role::Button, &send_name()).is_disabled());
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), []);
}

#[test]
fn the_notice_shows_one_past_144_and_does_not_hold_the_send_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules::default());
    let notice = "VRChat's chatbox shows up to 144 characters";
    type_in(&mut stage, &"a".repeat(144));
    assert!(!stage.says(notice), "144 is still within the chatbox");
    stage.ctx.input.text.push('b');
    stage.frames(3);
    assert!(stage.says(notice), "{:?}", stage.names());
    assert!(stage.says("145 / 144"), "{:?}", stage.names());
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendMessage], "a long message is still sent");
}

#[test]
fn leaving_the_box_is_told_and_escape_in_the_box_does_not_close_the_panel() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules::default());
    type_in(&mut stage, "hello");
    stage.take_asked();
    stage.key(Key::Tab);
    assert_eq!(stage.take_asked(), [PanelAction::MessageLeft], "so that the typing indicator goes");

    stage.tab_to(Role::TextInput, &field_name());
    stage.take_asked();
    stage.key(Key::Escape);
    assert!(!stage.take_asked().contains(&PanelAction::Close), "Escape is the field's own key there");
}

#[test]
fn a_message_that_was_not_sent_is_said_above_the_box() {
    let mut stage = with_message(SendRules::default());
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: Some("not sent, in words") });
    stage.frames(3);
    assert!(stage.says("not sent, in words"));
}

#[test]
fn the_message_box_fits_narrow_and_scaled_panels_and_is_reached_by_tab() {
    for (width, height, scaling) in [(280.0, 240.0, 100), (340.0, 420.0, 150), (280.0, 300.0, 200)] {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut stage = Stage::sized(VoiceState::default(), width, height, scaling);
        stage.app.switches = six();
        stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: None });
        for empty in ["", "  "] {
            stage.app.draft = empty.into();
            stage.frames(3);
            assert!(stage.node(Role::Button, &send_name()).is_disabled());
        }
        stage.app.draft = "hello".into();
        stage.frames(3);
        for (role, name) in [(Role::TextInput, field_name()), (Role::Button, send_name())] {
            stage.tab_to(role, &name);
            let rect = stage.rect(role, &name);
            let at = format!("{width}x{height} at {scaling}%: {name} {rect:?}");
            assert!(rect.w > 0.0 && rect.x >= 0.0 && rect.x + rect.w <= width + 0.5, "{at}");
            assert!(rect.y >= 0.0 && rect.y + rect.h <= height + 0.5, "{at}");
        }
    }
}
#[test]
fn tab_goes_round_a_low_panel_from_its_last_control_to_its_first_and_back() {
    let _language = astarot_i18n::testing::use_language("en");
    // Low enough that the first and the last control are never in view together.
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 240.0, 100);
    stage.app.switches = six();
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: None });
    stage.frames(3);
    let (first, last) = (stop_name(), companion::QUIT.to_string());
    stage.tab_to(Role::Button, &last);
    let quit = stage.rect(Role::Button, &last);
    assert!(quit.y >= 0.0 && quit.y + quit.h <= 240.5, "the last control is in view: {quit:?}");
    // On: the first control, which was scrolled away.
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, first.clone())));
    let stop = stage.rect(Role::Button, &first);
    assert!(stop.y >= 0.0 && stop.y + stop.h <= 240.5, "the first control came into view: {stop:?}");
    // And back: Shift+Tab from the first lands on the last.
    stage.ctx.input.shift = true;
    stage.ctx.input.keys.push(Key::Tab);
    stage.frames(1);
    stage.ctx.input.shift = false;
    stage.frames(3);
    assert_eq!(stage.focused(), Some((Role::Button, last)));
}
#[test]
fn while_the_core_starts_the_panel_says_so_and_how_far_it_has_come() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = with_switches(six());
        stage.app.ready = false;
        stage.frames(3);
        let status = astarot_i18n::keys::studio::STARTUP_STATUS.to_string();
        assert!(stage.says(&status), "{language}");
        // Nothing is said of the steps before the core's first report.
        assert!(stage.nodes().iter().all(|(_, n)| n.role() != Role::ProgressIndicator), "{language}");
        stage.app.startup_step = Some(3);
        stage.frames(3);
        let step = astarot_i18n::keys::studio::STARTUP_STEP.message().arg("step", 3).arg("total", 4).to_string();
        assert!(stage.says(&step), "{language}: {:?}", stage.names());
        let bar = stage.nodes().into_iter().find(|(_, n)| n.role() == Role::ProgressIndicator).map(|(_, n)| n).expect("the progress");
        assert_eq!(bar.label(), Some(astarot_i18n::keys::studio::STARTUP_LABEL.to_string().as_str()), "{language}");
        // Ready: the progress goes, and so do its words.
        stage.app.ready = true;
        stage.frames(3);
        assert!(!stage.says(&status), "{language}");
        // Ended instead: no progress either.
        stage.app.ready = false;
        stage.app.ended = true;
        stage.frames(3);
        assert!(!stage.says(&status), "{language}");
    }
}
// ---- The quick settings ----

#[test]
fn the_quick_settings_open_from_a_button_that_says_how_many_are_on() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_switches(six());
    stage.app.quick = Some(QuickView { mute_sync: true, mute_sync_pending: false, caption_overlay: Some(false), foreground: false });
    stage.frames(3);
    let opener = "Quick settings · 1 on";
    assert_eq!(stage.node(Role::Button, opener).toggled(), Some(Toggled::False));
    let sync = "VRC mic mute sync";
    assert!(stage.find(Role::Switch, sync).is_none(), "closed until asked for");

    stage.tab_to(Role::Button, opener);
    stage.key(Key::Space);
    assert_eq!(stage.node(Role::Switch, sync).toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Switch, "Caption overlay").toggled(), Some(Toggled::False));
    // Each asks its host for the toggle, and shows the core's value until it changes.
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Switch, sync.to_owned())));
    stage.key(Key::Space);
    stage.key(Key::Tab);
    stage.key(Key::Space);
    // Always on top is the last of them, and is the saved setting: off here.
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Switch, "Always on top".to_owned())));
    assert_eq!(stage.node(Role::Switch, "Always on top").toggled(), Some(Toggled::False));
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::ToggleMuteSync, PanelAction::ToggleCaptionOverlay, PanelAction::ToggleForeground]);
    assert_eq!(stage.node(Role::Switch, sync).toggled(), Some(Toggled::True));

    // All off, and no caption overlay on this PC: its switch is not offered.
    stage.app.quick = Some(QuickView { mute_sync: false, mute_sync_pending: true, caption_overlay: None, foreground: false });
    stage.frames(3);
    assert!(stage.find(Role::Button, "Quick settings · All off").is_some(), "{:?}", stage.names());
    assert!(stage.find(Role::Switch, "Caption overlay").is_none());
    assert!(stage.node(Role::Switch, sync).is_disabled(), "a change on its way takes no other");

    // Always on top counts among those that are on, and shows on.
    stage.app.quick = Some(QuickView { foreground: true, ..QuickView::default() });
    stage.frames(3);
    assert!(stage.find(Role::Button, "Quick settings · 1 on").is_some(), "{:?}", stage.names());
    assert_eq!(stage.node(Role::Switch, "Always on top").toggled(), Some(Toggled::True));
}
// ---- The inputs and outputs ----

#[test]
fn the_inputs_and_outputs_open_from_a_button_and_say_the_routes_the_times_and_the_gpu_memory() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut flow = IoFlow::new();
    let mut stage = with_switches(six());
    stage.app.flow = Some(flow.view());
    stage.frames(3);
    let opener = "Inputs and outputs";
    assert_eq!(stage.node(Role::Button, opener).toggled(), Some(Toggled::False));
    assert!(!stage.app.panel.is_flow_open(), "closed, so its host reads nothing");
    assert!(!stage.says("Reading the settings"));

    stage.tab_to(Role::Button, opener);
    stage.key(Key::Space);
    assert!(stage.app.panel.is_flow_open());
    // Open before the core has answered: it says that it is reading.
    assert!(stage.says("Reading the settings"), "{:?}", stage.names());
    assert!(stage.says("Reading the VRAM in use."));

    let route = json!({
        "voice": { "on": true, "translation": { "on": false, "targets": [] }, "outputs": [
            { "id": "chatbox", "on": true, "reason": null, "content": "original" },
            { "id": "speech", "on": false, "reason": "tts_off" },
        ] },
        "chat": { "on": true, "translation": { "on": false, "targets": [] }, "outputs": [] },
    });
    let gb = 1024_u64 * 1024 * 1024;
    let memory = json!({ "state": "ready", "age_ms": 100, "gpus": [
        { "name": "GPU A", "total": 8 * gb, "used": 3 * gb, "app": { "speech": 2 * gb, "conversion": 0, "other": 0 }, "app_shared": 0 },
    ] });
    let spoken = json!({ "id": "a", "input": "voice", "text": "hello", "origin": "recognition",
        "stages": { "recognition": 300, "deliver": 10 }, "outputs": { "chatbox": { "state": "sent", "at_ms": 320 } } });
    flow.set_for_test(Some(route), Some(memory), &[spoken]);
    stage.app.flow = Some(flow.view());
    stage.frames(3);
    assert!(!stage.says("Reading the settings"));
    // Each input is a group of its own, named for assistive technology.
    assert!(stage.find(Role::Group, "Your voice").is_some(), "{:?}", stage.names());
    assert!(stage.find(Role::Group, "Chat").is_some());
    for words in [
        "VRChat chatbox",
        "Original",
        "Not used: Text to speech (Text to speech (TTS) is off)",
        "Latest: “hello”",
        "Speech recognition",
        "300 ms",
        "Handing to outputs",
        "10 ms",
        "Total",
        "320 ms",
        "Counted from the start of speech recognition",
        // The chat has no message measured yet.
        "Nothing measured yet. Speak or send a chat message to see it here.",
        "GPU memory (VRAM)",
        "GPU A",
        "ASTAROT uses 2.0 GB",
        "Whole GPU 3.0 GB / 8.0 GB",
    ] {
        assert!(stage.says(words), "{words}: {:?}", stage.names());
    }
    assert_eq!(stage.take_asked(), [], "reading it asks for nothing");
}

// ---- The language settings ----

fn language_view() -> LanguageView {
    let key = |language: &str, country: &str| format!("{language}\u{1f}{country}");
    LanguageView {
        preset: 0,
        yours: key("Japanese", "Japan"),
        targets: vec![(key("English", "United States"), true), (key("Korean", "South Korea"), false), (key("French", "France"), false)],
        languages: vec![
            (key("Japanese", "Japan"), "Japanese (Japan)".into()),
            (key("English", "United States"), "English (United States)".into()),
            (key("Korean", "South Korea"), "Korean (South Korea)".into()),
            (key("French", "France"), "French (France)".into()),
        ],
        engine: "CTranslate2".into(),
        engines: vec![
            EngineChoice { id: "CTranslate2".into(), name: "AI translation (local)".into(), available: true },
            EngineChoice { id: "DeepL_API".into(), name: "DeepL API".into(), available: true },
            EngineChoice { id: "Gemini_API".into(), name: "Gemini API".into(), available: false },
        ],
        busy: false,
    }
}

#[test]
fn the_language_settings_open_from_a_button_that_names_the_pair_in_use() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
    stage.app.languages = Some(language_view());
    stage.frames(3);
    let opener = "Language settings · Japanese (Japan) → English (United States)";
    assert!(stage.find(Role::Button, "Switch languages").is_none(), "closed until asked for");
    stage.tab_to(Role::Button, opener);
    stage.key(Key::Space);

    // The three presets by their numbers, the one in use pressed.
    assert_eq!(stage.node(Role::Button, "Preset 1").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Button, "Preset 2").toggled(), Some(Toggled::False));
    stage.click(Role::Button, "Preset 3");
    assert_eq!(stage.take_asked(), [PanelAction::SetPreset(2)]);
    // Pressing the preset in use asks for nothing.
    stage.click(Role::Button, "Preset 1");
    assert_eq!(stage.take_asked(), []);

    stage.click(Role::Button, "Switch languages");
    stage.click(Role::Button, "Add a target language");
    assert_eq!(stage.take_asked(), [PanelAction::SwapLanguages, PanelAction::AddTarget]);
    // One target is in use: there is none to remove, and one select for it.
    assert!(stage.node(Role::Button, "Remove the last target language").is_disabled());
    assert!(stage.says("Engines you cannot select do not work with these languages or your current settings. Check API keys and other setup in Settings > Translation."));
}

#[test]
fn the_translators_are_listed_under_a_button_and_the_ones_that_cannot_be_chosen_are_greyed() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
    stage.app.languages = Some(language_view());
    stage.frames(3);
    stage.tab_to(Role::Button, "Language settings · Japanese (Japan) → English (United States)");
    stage.key(Key::Space);
    // The button names what it sets and the translator in use.
    let opener = "Translator: AI translation (local)";
    assert!(stage.find(Role::MenuItem, "DeepL API").is_none(), "{:?}", stage.names());
    stage.click(Role::Button, opener);
    let item = |stage: &Stage, name: &str| stage.names().into_iter().find(|(role, label)| matches!(role, Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio) && label == name).map(|(role, label)| stage.node(role, &label));
    // Every translator is in the list: the one that cannot be chosen is there, and greyed.
    assert!(!item(&stage, "DeepL API").expect("listed").is_disabled());
    assert!(item(&stage, "Gemini API").expect("listed").is_disabled(), "{:?}", stage.names());
    // A press on a greyed one asks for nothing; on one that can be chosen, for that one.
    let role_of = |stage: &Stage, name: &str| stage.names().into_iter().find(|(role, label)| matches!(role, Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio) && label == name).map(|(role, _)| role).expect("listed");
    let role = role_of(&stage, "Gemini API");
    stage.click(role, "Gemini API");
    assert_eq!(stage.take_asked(), []);
    if item(&stage, "DeepL API").is_none() {
        stage.click(Role::Button, opener);
    }
    let role = role_of(&stage, "DeepL API");
    stage.click(role, "DeepL API");
    assert_eq!(stage.take_asked(), [PanelAction::SetTranslator("DeepL_API".into())]);
}

#[test]
fn while_a_language_change_is_on_its_way_the_controls_take_no_other() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
    let mut view = language_view();
    view.busy = true;
    view.targets[1].1 = true;
    stage.app.languages = Some(view);
    stage.frames(3);
    let opener = stage.names().into_iter().find(|(role, name)| *role == Role::Button && name.contains('→')).map(|(_, name)| name).expect("the opener");
    stage.tab_to(Role::Button, &opener);
    stage.key(Key::Space);
    for name in [main_page_text::SWAP_BUTTON_LABEL, main_page_text::ADD_TARGET_LANGUAGE, main_page_text::REMOVE_TARGET_LANGUAGE] {
        assert!(stage.node(Role::Button, &name.to_string()).is_disabled(), "{name:?}");
    }
    stage.click(Role::Button, &main_page_text::SWAP_BUTTON_LABEL.to_string());
    assert_eq!(stage.take_asked(), []);
}
#[test]
fn the_saved_phrases_are_buttons_named_by_what_a_press_sends() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
        // None while there is none: the panel has no heading for them.
        assert!(stage.find(Role::Group, &companion::SAVED_PHRASES.to_string()).is_none());
        stage.app.phrases = vec![
            PhraseButton { waiting_for_logs: false, slot: "saved_phrase_1", label: "よろしくお願いします".into(), audio: false },
            PhraseButton { waiting_for_logs: false, slot: "saved_phrase_3", label: "ありがとう".into(), audio: true },
        ];
        stage.frames(3);
        assert!(stage.find(Role::Group, &companion::SAVED_PHRASES.to_string()).is_some(), "{language}");
        let first = astarot_i18n::tr!(companion::SAVED_PHRASE_SEND, number = 1, text = "よろしくお願いします").to_string();
        let third = astarot_i18n::tr!(companion::SAVED_PHRASE_SEND_AUDIO, number = 3, text = "ありがとう").to_string();
        stage.take_asked();
        stage.click(Role::Button, &third);
        assert_eq!(stage.take_asked(), [PanelAction::SendPhrase("saved_phrase_3")], "{language}");
        // By the keyboard too.
        stage.tab_to(Role::Button, &first);
        stage.key(Key::Enter);
        assert!(stage.take_asked().contains(&PanelAction::SendPhrase("saved_phrase_1")), "{language}");
        stage.app.phrases[0].waiting_for_logs = true;
        stage.frames(3);
        assert!(stage.node(Role::Button, &first).is_disabled());
        assert!(!stage.node(Role::Button, &third).is_disabled());
        // Before the core is ready nothing is sent.
        stage.app.ready = false;
        stage.frames(3);
        assert!(stage.node(Role::Button, &first).is_disabled());
    }
}
#[test]
fn eight_phrases_scroll_with_the_switches_and_the_foot_stays_in_reach() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 420.0, 100);
    stage.app.phrases = (1..=8)
        .map(|number| PhraseButton { waiting_for_logs: false, slot: ["saved_phrase_1", "saved_phrase_2", "saved_phrase_3", "saved_phrase_4", "saved_phrase_5", "saved_phrase_6", "saved_phrase_7", "saved_phrase_8"][number - 1], label: format!("Phrase {number}"), audio: false })
        .collect();
    stage.frames(3);
    // The foot is inside the window, under the phrases.
    let quit = stage.rect(Role::Button, &companion::QUIT.to_string());
    assert!(quit.y + quit.h <= 420.0, "{quit:?}");
    // And Tab reaches it.
    stage.tab_to(Role::Button, &companion::QUIT.to_string());
}

#[test]
fn the_keyboard_stays_on_its_phrase_when_one_before_it_goes() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
    let phrase = |slot: &'static str, label: &str| PhraseButton { waiting_for_logs: false, slot, label: label.into(), audio: false };
    stage.app.phrases = vec![phrase("saved_phrase_1", "One"), phrase("saved_phrase_2", "Two"), phrase("saved_phrase_3", "Three")];
    stage.frames(3);
    let two = astarot_i18n::tr!(companion::SAVED_PHRASE_SEND, number = 2, text = "Two").to_string();
    stage.tab_to(Role::Button, &two);
    // Phrase 1 is emptied in the settings: it leaves the panel.
    stage.app.phrases.remove(0);
    stage.frames(3);
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendPhrase("saved_phrase_2")]);
}

#[test]
fn default_panel_size_shows_all_six_switches_without_clipping() {
    use astarot_ui::settings::CONTROL_PANEL_SIZE;
    use segal_cpui::FontConfig;

    let (width, height) = CONTROL_PANEL_SIZE;
    let font_set = FontConfig::default().to_cpui_font_set();
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        let mut app = Host {
            panel: ControlPanel::new(),
            theme,
            ready: true,
            ended: false,
            startup_step: None,
            voice: VoiceState::default(),
            talk: None,
            switches: six(),
            explained: None,
            switch_refusal: None,
            message: Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: None }),
            quick: None,
            languages: None,
            flow: None,
            phrases: Vec::new(),
            draft: String::new(),
            asked: Vec::new(),
        };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::with_fonts(width, height, 1.0, &font_set).expect("offscreen");
        let start = Instant::now();
        for i in 1..=4u64 {
            ctx.input.time = Some(start + Duration::from_millis(i * 16));
            let _ = ctx.frame(&mut target, &mut app);
        }
        let nodes = ctx.accessibility().nodes;
        let bounds_of = |role: Role, label: &str| {
            nodes
                .iter()
                .find(|(_, n)| n.role() == role && n.label() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("{language}: missing {role:?} {label}"))
        };
        let message = bounds_of(Role::TextInput, &astarot_i18n::keys::quick_chat::MESSAGE.to_string());
        for feature in Feature::ALL {
            let sw = bounds_of(Role::Switch, &name(feature));
            assert!(
                sw.y0 >= 0.0 && sw.y1 <= message.y0 - 4.0,
                "{language}: {feature:?} switch {sw:?} clipped or overlaps message box {message:?} at {width}x{height}"
            );
        }
        // Also check the fresh-install case where switches show their "Needs setup" line.
        app.switches = Feature::ALL
            .iter()
            .map(|&feature| SwitchView {
                feature,
                on: false,
                pending: false,
                starting: false,
                waiting: false,
                block: Some(Block { reason: "ocr_models".into(), action: Some("ocr_models".into()), missing: Vec::new(), budget: None }),
                status: None,
                level: None,
            })
            .collect();
        for i in 5..=8u64 {
            ctx.input.time = Some(start + Duration::from_millis(i * 16));
            let _ = ctx.frame(&mut target, &mut app);
        }
        let nodes = ctx.accessibility().nodes;
        let bounds_of = |role: Role, label: &str| {
            nodes
                .iter()
                .find(|(_, n)| n.role() == role && n.label() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("{language}: missing {role:?} {label}"))
        };
        let message = bounds_of(Role::TextInput, &astarot_i18n::keys::quick_chat::MESSAGE.to_string());
        let blocked_label = |feature: Feature| {
            let base = name(feature);
            let needs = companion::UNAVAILABLE.to_string();
            let separator = companion::LIST_SEPARATOR.to_string();
            [base.as_str(), needs.as_str()].join(&separator)
        };
        for feature in Feature::ALL {
            let sw = bounds_of(Role::Switch, &blocked_label(feature));
            assert!(
                sw.y0 >= 0.0 && sw.y1 <= message.y0 - 4.0,
                "{language} (all blocked): {feature:?} switch {sw:?} clipped or overlaps message box {message:?} at {width}x{height}"
            );
        }
    }
}

#[test]
fn toast_stays_below_stop_and_mute_controls() {
    let _language = astarot_i18n::testing::use_language("en");
    let now = Instant::now();
    let mut voice = speaking(0);
    assert!(voice.press_stop(now));
    voice.stop_answered(&json!({ "active": false, "queued": 0 }), now);
    let stage = Stage::sized(voice, 340.0, 520.0, 100);
    let stop = stage.rect(Role::Button, &stop_name());
    let announce = voice_ui::TOPBAR_STOPPED_ANNOUNCE.to_string();
    let toast = stage.rect(Role::Status, &announce);
    assert!(
        toast.y >= stop.y + stop.h,
        "toast {toast:?} should appear below stop button {stop:?}"
    );
}

#[test]
fn talk_ai_controls_are_keyboard_accessible_and_separate_from_speech() {
    use astarot_platform::TalkAction;
    use astarot_ui::core_link::talk_ai::{Mode, Phase, Snapshot};
    use astarot_i18n::keys::{talk_ai, config_page::hotkeys};
    for language in ["en", "ja"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::sized(speaking(1), 300., 500., 100);
        let generation = astarot_platform::TalkTarget::allocate().unwrap();
        stage.app.talk = Some(Snapshot {
            generation, mode: Some(Mode::Direct), phase: Phase::Ready, session_id: Some(4),
            sending_audio: true, manual_turns: true, ..Default::default()
        });
        stage.frames(3);
        for (label, action) in [
            (talk_ai::STOP, TalkAction::Stop),
            (talk_ai::INTERRUPT, TalkAction::Interrupt),
            (talk_ai::END_TURN, TalkAction::EndTurn),
        ] {
            stage.tab_to(Role::Button, &label.to_string());
            stage.key(Key::Enter);
            assert_eq!(stage.take_asked(), [PanelAction::Talk(action, generation)]);
        }
        let view = stage.app.talk.as_mut().unwrap();
        view.mode = Some(Mode::Proxy);
        view.proxy_state = Some("yielded".into());
        view.control_error = Some("talk_proxy_disabled".into());
        stage.frames(3);
        let reason = talk_ai::band::PROXY_OFF.to_string();
        assert!(stage.says(&reason));
        stage.app.talk.as_mut().unwrap().control_error = None;
        stage.frames(3);
        assert!(!stage.says(&reason));
        assert!(stage.find(Role::Button, &talk_ai::END_TURN.to_string()).is_none());
        assert!(stage.find(Role::Button, &talk_ai::proxy::STOP.to_string()).is_some());
        stage.tab_to(Role::Button, &hotkeys::talk_ai_resume::LABEL.to_string());
        stage.key(Key::Enter);
        assert_eq!(stage.take_asked(), [PanelAction::Talk(TalkAction::Resume, generation)]);
    }
}

#[test]
fn talk_ai_panel_keeps_sending_status_until_the_core_confirms_the_end() {
    use astarot_i18n::keys::talk_ai::{self, band};
    use astarot_ui::core_link::talk_ai::{Mode, Phase, Snapshot};

    let _language = astarot_i18n::testing::use_language("ja");
    for mode in [Mode::Direct, Mode::Proxy] {
        let mut stage = Stage::new(VoiceState::default());
        let direct = mode == Mode::Direct;
        let stop = if direct { talk_ai::STOP } else { talk_ai::proxy::STOP }.to_string();
        stage.app.talk = Some(Snapshot {
            generation: astarot_platform::TalkTarget::allocate().unwrap(),
            mode: Some(mode),
            phase: Phase::Stopping,
            session_id: Some(42),
            provider_name: Some("Example".into()),
            sending_audio: direct,
            sending_screen: direct,
            share_output: true,
            proxy_state: (!direct).then(|| "answering".into()),
            ..Default::default()
        });
        stage.frames(3);
        assert!(stage.says(&band::ENDING.to_string()));
        assert!(stage.says(&band::OUTPUT_ON.to_string()));
        if direct {
            assert!(stage.says(&band::AUDIO_ON.to_string()));
            assert!(stage.says(&band::SCREEN_ON.to_string()));
        } else {
            assert!(stage.says(&band::PROXY_TEXT.to_string()));
        }
        assert!(stage.find(Role::Button, &stop).is_none());
        stage.app.talk.as_mut().unwrap().error = Some("talk_request_failed".into());
        stage.frames(3);
        assert!(stage.says(&band::RETRY.to_string()));
        assert!(stage.find(Role::Button, &stop).is_some());

        stage.app.talk = Some(Snapshot::default());
        stage.frames(3);
        assert!(!stage.says("Example"));
        assert!(!stage.says(&band::OUTPUT_ON.to_string()));
        assert!(stage.find(Role::Button, &stop).is_none());
    }
}

#[test]
fn project_controls_work_by_keyboard_in_a_narrow_panel_with_japanese_ime() {
    use astarot_core::config::{Config, Environment, Platform, secrets::MemoryStore};
    use astarot_core::controller::messages::plan::Project;
    use astarot_i18n::keys::io_flow as words;
    use astarot_ui::io_flow::Projects;
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().unwrap();
    let config = Config::open_with(Environment {
        version: "0.0.0".into(), state_dir: dir.path().into(), app_dir: dir.path().into(),
        data_dir: dir.path().into(), platform: Platform::current(), compute_devices: vec![Environment::cpu_device()],
        devices: None, websocket_token: None,
    }, MemoryStore::new());
    let mut stage = Stage::sized(VoiceState::default(), 300., 560., 100);
    stage.app.switches = six();
    let mut flow = IoFlow::new().view();
    flow.projects = Some(Projects { default: Project::from_config(&config), active: None, saved: vec![],
        forecast: vec![], saving: None, file_updates: vec![], warning_ids: vec![], incomplete: false, epoch: 0, problems: vec![], preview: None, prepared: None, recording: false, busy: false, notice: None });
    stage.app.flow = Some(flow);
    stage.frames(3);
    stage.tab_to(Role::Button, &words::OPEN.to_string());
    stage.key(Key::Space);
    stage.tab_to(Role::Button, &words::DUPLICATE.to_string());
    stage.key(Key::Space);
    stage.tab_to(Role::TextInput, &words::PLAN_NAME.to_string());
    assert!(stage.says(&words::FILE_CHAT_SCOPE.to_string()));
    stage.ctx.input.preedit = "かいわ".into();
    let frame = stage.ctx.frame(&mut stage.target, &mut stage.app);
    assert!(frame.ime && frame.ime_area.is_some());
    assert!(stage.take_asked().is_empty());
    stage.ctx.input.preedit.clear();
    stage.ctx.input.text.push_str("日本語の長い会話用の計画");
    stage.frames(3);
    stage.tab_to(Role::Button, &words::MIC_EDGE.to_string());
    stage.key(Key::Space);
    let label = astarot_i18n::tr!(words::FILE_LABEL, source = words::FILE_MIC.to_string(), format = words::FILE_TXT.to_string())
        .to_string();
    stage.tab_to(Role::Button, &label);
    stage.key(Key::Space);
    stage.tab_to(Role::Button, &words::SAVE_PLAN.to_string());
    stage.key(Key::Space);
    let asked = stage.take_asked();
    let [PanelAction::SaveProject(copy)] = asked.as_slice() else { panic!("{asked:?}") };
    assert!(!copy.routes.get("mic_chatbox").on);
    assert_eq!(copy.files, [1, 0, 0, 0]);
    assert!(copy.name.contains("会話"));
    stage.app.flow.as_mut().unwrap().projects.as_mut().unwrap().saving = Some(42);
    stage.frames(3);
    assert!(stage.says(&words::FILE_LIVE.to_string()));
    stage.tab_to(Role::Button, &words::FILE_STOP.to_string());
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::Files(astarot_ui::io_flow::FileAction::Stop(42))]);
    stage.tab_to(Role::Button, &words::STOP_ALL.to_string());
    let rect = stage.rect(Role::Button, &words::STOP_ALL.to_string());
    assert!(rect.x >= 0. && rect.x + rect.w <= 300. && rect.y >= 0. && rect.y < 160.);
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::StopAll]);
    stage.app.flow.as_mut().unwrap().projects.as_mut().unwrap().warning_ids = vec![1, 3];
    stage.frames(3);
    stage.tab_to(Role::Button, &words::FILE_ACK.to_string());
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::Files(astarot_ui::io_flow::FileAction::Acknowledge(vec![1, 3]))]);
}
