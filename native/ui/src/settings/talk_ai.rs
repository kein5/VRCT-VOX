//! Main and settings share Window::MAIN. Only a painted band can take over from the pill.
use super::*;
use crate::core_link::talk_ai::{Mode, Phase, Snapshot};
use astarot_i18n::keys::talk_ai::{self as text_ai, band, screen::source};

const SIZE: (f32, f32) = (420., 116.);
const AVATAR_ERROR_HEIGHT: f32 = 84.;
const PROXY_HEIGHT: f32 = 150.;
const TICK: Duration = Duration::from_millis(250);
const GRACE: Duration = Duration::from_secs(1);

pub(super) fn window() -> Window {
    Window::named("talk_ai_pill")
}

pub(crate) fn visible(s: &Snapshot) -> bool {
    !matches!(s.phase, Phase::Idle | Phase::Failed)
}

fn pill_size(mode: Option<Mode>, factor: f32) -> (f32, f32) {
    // The user can enable the avatar after the non-resizable pill opens.
    let height = if mode == Some(Mode::Proxy) { PROXY_HEIGHT } else { SIZE.1 + AVATAR_ERROR_HEIGHT };
    (SIZE.0 * factor, height * factor)
}

fn position(area: Rect, size: (f32, f32)) -> (f32, f32) {
    (
        area.x + (area.w - size.0 - 12.).max(0.),
        area.y + (area.h - size.1).clamp(0., 12.),
    )
}

pub(crate) fn uses_picker() -> bool {
    use astarot_platform::hotkey_x11::{this_hotkey_session, HotkeySession};
    cfg!(target_os = "linux") && this_hotkey_session() == HotkeySession::WaylandPortal
}

pub(crate) fn source_label(id: &str) -> Option<astarot_i18n::Key> {
    use text_ai::screen_consent as review;
    match id {
        "window" if uses_picker() => Some(review::SELECTED_WINDOW),
        "monitor" if uses_picker() => Some(review::SELECTED_MONITOR),
        "window" => Some(source::WINDOW),
        "monitor" => Some(review::PRIMARY_MONITOR),
        "vr" => Some(source::VR),
        _ => None,
    }
}

pub(crate) fn lines(s: &Snapshot) -> [String; 3] {
    let name = s
        .provider_name
        .as_deref()
        .or(s.provider_id.as_deref())
        .unwrap_or_default();
    let phase = match s.phase {
        Phase::Stopping if s.error.is_some() => band::RETRY,
        Phase::Stopping => band::ENDING,
        Phase::Ready => band::CONNECTED,
        _ => band::STARTING,
    };
    let heading = if s.phase == Phase::Connecting {
        tr!(text_ai::indicator::CONNECTING, name = name).to_string()
    } else {
        format!("{name} · {phase}")
    };
    let sound = if s.sending_audio {
        band::AUDIO_ON
    } else {
        band::AUDIO_OFF
    };
    let output = if s.stream_shared && s.game_shared {
        text_ai::output::LIVE_BOTH
    } else if s.stream_shared {
        text_ai::output::LIVE_STREAM
    } else if s.game_shared {
        text_ai::output::LIVE_GAME
    } else if s.share_output {
        band::OUTPUT_ON
    } else {
        band::OUTPUT_OFF
    };
    let screen = match s.screen_source.as_deref().and_then(source_label) {
        Some(label) if s.sending_screen => tr!(band::SHARING, source = label.to_string()).to_string(),
        Some(label) => tr!(text_ai::screen_consent::PREPARING, source = label.to_string()).to_string(),
        None if s.sending_screen => band::SCREEN_ON.to_string(),
        None => band::SCREEN_OFF.to_string(),
    };
    let screen = if s.mode == Some(Mode::Proxy) && s.phase == Phase::Ready {
        use astarot_i18n::keys::companion::talk_ai::proxy_state as state;
        let status = match s.proxy_state.as_deref() {
            Some("thinking") => state::THINKING,
            Some("answering") => state::ANSWERING,
            Some("yielded") => state::YIELDED,
            Some("muted") => state::MUTED,
            Some("rate_limited") => state::RATE_LIMITED,
            _ => state::LISTENING,
        };
        format!("{} · {status}", band::PROXY_TEXT)
    } else if s.mode == Some(Mode::Proxy) && s.phase == Phase::Stopping && s.proxy_state.is_some() {
        // Keep the last known sharing mode without claiming the worker is still answering.
        band::PROXY_TEXT.to_string()
    } else {
        screen
    };
    [heading, format!("{sound} · {output}"), screen]
}

pub(crate) fn control_error(view: &Snapshot) -> Option<String> {
    let label = match view.control_error.as_deref()? {
        "talk_not_ready" => band::NOT_READY,
        "talk_automatic_turns" => band::AUTOMATIC_TURNS,
        "talk_proxy_disabled" => band::PROXY_OFF,
        _ => band::CONTROL_FAILED,
    };
    Some(label.to_string())
}

fn draw(ui: &mut Ui<'_>, theme: &SegalTheme, s: &Snapshot, avatar_error: Option<astarot_i18n::Key>) -> Option<TalkAction> {
    let proxy = s.mode == Some(Mode::Proxy);
    let stop = if proxy {
        text_ai::proxy::STOP
    } else {
        text_ai::STOP
    };
    let mut pressed = None;
    let [heading, sound, screen] = lines(s);
    ui.column()
        .w_fill()
        .px(10.)
        .py(5.)
        .gap(2.)
        .bg(theme.palette.surface)
        .children(|ui| {
            ui.row()
                .w_fill()
                .flex_wrap()
                .items_center()
                .gap(6.)
                .children(|ui| {
                    if ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
                        ui.button(stop.to_string())
                            .small()
                            .primary()
                            .disabled(s.phase == Phase::Stopping && s.error.is_none())
                            .clicked()
                    }) {
                        pressed = Some(TalkAction::Stop);
                    }
                    if proxy {
                        for (action, label) in [
                            (TalkAction::Interrupt, text_ai::proxy::STOP_ANSWER),
                            (TalkAction::Resume, text_ai::proxy::RESUME),
                        ] {
                            if s.allows(action) && ui.key(action, |ui| ui.button(label.to_string()).small().clicked()) {
                                pressed = Some(action);
                            }
                        }
                    }
                    ui.text(&heading).text_size(theme.typography.description);
                });
            ui.text(sound)
                .text_size(theme.typography.description)
                .text_color(if s.share_output || s.stream_shared || s.game_shared {
                    theme.palette.state_warning
                } else {
                    theme.palette.secondary_text
                })
                .w_fill();
            ui.text(screen)
                .text_size(theme.typography.description)
                .w_fill();
            if let Some(reason) = control_error(s) {
                ui.text(reason).text_size(theme.typography.description).text_color(theme.palette.state_warning).w_fill();
            }
            if !proxy && let Some(error) = avatar_error {
                ui.text(error.to_string()).text_size(theme.typography.description).text_color(theme.palette.state_warning).w_fill();
            }
        });
    pressed
}

#[derive(Default)]
pub(super) struct Indicator {
    band: Option<Instant>,
    drawn_source: Option<String>,
    last_poll: Option<Instant>,
    drawn: Option<(astarot_platform::TalkTarget, Phase)>,
    pub(super) pill_generation: astarot_platform::TalkTarget,
    pill: Option<Instant>,
    opening: Option<Instant>,
    restoring: Option<Instant>,
    area: Option<Rect>,
    monitor: Option<avatar::Areas>,
    awaiting_band: Option<Instant>,
}

#[derive(Debug, PartialEq)]
enum Action {
    Wait,
    Open,
    Close,
    Restore,
    Stop,
}

impl Indicator {
    pub(super) fn begin_main_frame(&mut self) {
        self.band = None;
    }

    fn decide(
        &mut self,
        now: Instant,
        shown: bool,
        open: bool,
        minimized: bool,
        lost_tray: bool,
    ) -> Action {
        let recent = |time: Instant| now.saturating_duration_since(time) < GRACE;
        // A start wakes update before the first frame. Allow that frame to draw without
        // flashing a second window. A hidden window gets no such delay.
        if shown
            && self.band.is_none()
            && !open
            && self.restoring.is_none()
            && recent(*self.awaiting_band.get_or_insert(now))
        {
            return Action::Wait;
        }
        if shown && self.band.is_some_and(recent) {
            self.awaiting_band = None;
            self.opening = None;
            self.restoring = None;
            self.pill = None;
            return if open { Action::Close } else { Action::Wait };
        }
        if !shown {
            self.band = None;
            self.awaiting_band = None;
        }
        if let Some(start) = self.restoring {
            if !recent(start) && !(open && !minimized && self.pill.is_some_and(recent)) {
                return Action::Stop;
            }
            return Action::Wait;
        }
        if lost_tray || minimized || (!open && self.opening.is_some()) {
            self.restoring = Some(now);
            return Action::Restore;
        }
        if !open {
            self.opening = Some(now);
            return Action::Open;
        }
        if !self.pill.or(self.opening).is_some_and(recent) {
            self.restoring = Some(now);
            return Action::Restore;
        }
        Action::Wait
    }
}

impl SettingsApp {
    pub(super) fn talk_frame(&mut self, ui: &mut Ui<'_>, pill: bool) {
        let Some(link) = &self.core_link else { return };
        let view = link.talk_ai();
        if !visible(&view) {
            return;
        }
        if pill {
            self.talk_indicator.pill_generation = view.generation;
            self.talk_indicator.pill = Some(Instant::now());
        } else {
            self.talk_indicator.band = Some(Instant::now());
            self.talk_indicator.drawn_source.clone_from(&view.screen_source);
            self.talk_indicator.drawn = Some((view.generation, view.phase));
            if let Some(monitor) = ui.window_monitor() {
                self.talk_indicator.area = Some(monitor.work_area);
                self.talk_indicator.monitor = Some(avatar::Areas::new(monitor, ui.monitors()));
            }
        }
        if let Some(action) = ui.key(view.generation, |ui| draw(ui, &self.theme, &view, self.avatar.error)) {
            link.control_talk_ai(action, view.generation);
        }
    }

    /// Called between frames, after pending stops. A pill can keep an existing
    /// conversation visible but cannot authorize a connection or a microphone.
    pub fn sync_talk_band(&mut self, main_visible: bool) {
        let Some(link) = &self.core_link else { return };
        let view = link.talk_ai();
        self.avatar.sync(link, &self.config, &view, self.talk_indicator.monitor, self.ended);
        if !visible(&view) || view.phase == Phase::Stopping {
            return;
        }
        let indicator = &self.talk_indicator;
        let recent = |time: Instant| time.elapsed() < GRACE;
        let shown = main_visible && !self.hidden_in_tray && !self.closed_to_tray && !self.main_minimized;
        let current = indicator.drawn.is_some_and(|(generation, _)| generation == view.generation);
        let band = shown && current && indicator.band.is_some_and(recent);
        let pill = indicator.pill_generation == view.generation && indicator.pill.is_some_and(recent);
        let waiting_for_first_frame = shown && !current && view.phase == Phase::Starting;
        if self.ended || link.talk_start_failed(view.generation) || !(band || pill || waiting_for_first_frame) {
            link.control_talk_ai(TalkAction::Stop, view.generation);
        } else if band && let Some((generation, phase)) = indicator.drawn {
            link.talk_band_shown(generation, phase);
            if phase == Phase::Ready && let Some(source) = &indicator.drawn_source {
                link.screen_band_shown(generation, source.clone());
            }
        }
    }

    pub(super) fn update_talk(&mut self, app: &mut AppControl<'_>) -> Option<Duration> {
        let link = self.core_link.clone()?;
        let open = app.windows().contains(&window());
        let view = link.talk_ai();
        if !visible(&view) || self.ended {
            self.talk_indicator = Indicator::default();
            if open {
                app.close_window(window());
            }
            return None;
        }
        // The capture worker changes sending_screen without a status event.
        if view.phase == Phase::Ready && view.screen_source.is_some()
            && self.talk_indicator.last_poll.is_none_or(|time| time.elapsed() >= Duration::from_secs(1))
        {
            self.talk_indicator.last_poll = Some(Instant::now());
            link.refresh_talk_ai();
        }
        let hidden = self.hidden_in_tray || self.closed_to_tray;
        let shown = app.is_window_visible(Window::MAIN) && !hidden && !self.main_minimized;
        let lost_tray = hidden && !self.platform.tray.is_available();
        let unavailable = !open || !app.is_window_visible(window()) || app.is_window_minimized(window());
        if unavailable {
            self.talk_indicator.pill = None;
        }
        match self.talk_indicator.decide(
            Instant::now(),
            shown,
            open,
            open && unavailable,
            lost_tray,
        ) {
            Action::Open => {
                let mut options = self.main_window_options.clone().unwrap_or_default();
                let factor = (self.theme.ui_scaling_percent as f32 / 100.).max(1.);
                options.size = pill_size(view.mode, factor);
                options.min_size = None;
                options.max_size = None;
                options.title = text_ai::indicator::TITLE.to_string();
                options.always_on_top = true;
                options.decorations = false;
                options.integrated_title_bar = false;
                options.focused = false;
                options.visible = true;
                options.resizable = false;
                options.skip_taskbar = true;
                options.centered = false;
                options.position = self
                    .talk_indicator
                    .area
                    .map(|area| position(area, options.size));
                app.open_window(window(), options);
            }
            Action::Close => app.close_window(window()),
            Action::Restore => self.platform.commands.send(AppCommand::ShowMainWindow),
            Action::Stop => {
                link.control_talk_ai(TalkAction::Stop, view.generation);
            }
            Action::Wait => {}
        }
        Some(if self.avatar.running() { Duration::from_millis(40) } else { TICK })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, Offscreen, accesskit::Role};

    #[test]
    fn minimize_and_restore_waits_for_the_band_to_paint() {
        let now = Instant::now();
        let mut state = Indicator::default();
        assert_eq!(state.decide(now, true, false, false, false), Action::Wait);
        state.band = Some(now);
        assert_eq!(state.decide(now, true, false, false, false), Action::Wait);
        assert_eq!(state.decide(now, false, false, false, false), Action::Open);
        state.pill = Some(now);
        assert_eq!(state.decide(now, false, true, false, false), Action::Wait);
        assert_eq!(state.decide(now, true, true, false, false), Action::Wait);
        state.band = Some(now);
        assert_eq!(state.decide(now, true, true, false, false), Action::Close);
    }

    #[test]
    fn loss_of_tray_recovers_the_window_and_keeps_a_working_pill_until_then() {
        let now = Instant::now();
        let mut state = Indicator::default();
        assert_eq!(state.decide(now, false, true, false, true), Action::Restore);
        state.pill = Some(now + GRACE);
        assert_eq!(
            state.decide(now + GRACE, false, true, false, true),
            Action::Wait
        );
        state.band = Some(now + GRACE);
        assert_eq!(
            state.decide(now + GRACE, true, true, false, false),
            Action::Close
        );
    }

    #[test]
    fn missing_minimized_or_unpainted_pill_restores_then_stops_if_no_band_returns() {
        let now = Instant::now();
        for (open, minimized) in [(false, false), (true, true), (true, false)] {
            let mut state = Indicator::default();
            assert_eq!(state.decide(now, false, false, false, false), Action::Open);
            let later = now + GRACE;
            assert_eq!(
                state.decide(later, false, open, minimized, false),
                Action::Restore
            );
            assert_eq!(
                state.decide(later + TICK, true, open, minimized, false),
                Action::Wait
            );
            assert_eq!(
                state.decide(later + GRACE, true, open, minimized, false),
                Action::Stop
            );
        }
    }

    #[test]
    fn stale_band_needs_a_pill_even_when_the_desktop_does_not_report_minimization() {
        let now = Instant::now();
        let mut state = Indicator {
            band: Some(now),
            ..Default::default()
        };
        assert_eq!(
            state.decide(now + GRACE, true, false, false, false),
            Action::Open
        );
    }

    #[test]
    fn pill_fits_the_work_area_even_left_of_the_primary_screen() {
        let area = Rect {
            x: -1280.,
            y: 24.,
            w: 1280.,
            h: 900.,
        };
        assert_eq!(position(area, SIZE), (-432., 36.));
        assert_eq!(position(area, (1400., 900.)), (-1280., 24.));
    }

    #[test]
    fn sending_flags_are_independent_of_connection_and_the_source_is_localized() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let mut view = Snapshot::default();
            assert!(!visible(&view));
            view.phase = Phase::Connecting;
            view.provider_name = Some("Gemini Live".into());
            assert!(visible(&view));
            let [heading, sound, screen] = lines(&view);
            assert!(heading.contains("Gemini Live"));
            assert!(sound.contains(&band::AUDIO_OFF.to_string()));
            assert!(sound.contains(&band::OUTPUT_OFF.to_string()));
            assert_eq!(screen, band::SCREEN_OFF.to_string());
            view.phase = Phase::Ready;
            for id in ["monitor", "window", "vr"] {
                let label = source_label(id).unwrap();
                view.sending_screen = false;
                view.screen_source = Some(id.into());
                assert!(lines(&view)[2].contains(&label.to_string()));
                let pending = lines(&view);
                view.sending_screen = true;
                assert_ne!(lines(&view), pending);
                assert!(lines(&view)[2].contains(&label.to_string()));
            }
            view.phase = Phase::Stopping;
            assert!(visible(&view));
            view.phase = Phase::Failed;
            assert!(!visible(&view));
        }
    }

    struct Host {
        theme: SegalTheme,
        view: Snapshot,
        pressed: Option<TalkAction>,
        error: Option<astarot_i18n::Key>,
    }
    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.pressed = draw(ui, &self.theme, &self.view, self.error).or(self.pressed);
        }
    }

    #[test]
    fn the_band_and_pill_warn_only_for_the_purposes_using_a_virtual_mic() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (game_shared, stream_shared, expected) in [
                (false, false, band::OUTPUT_OFF),
                (true, false, text_ai::output::LIVE_GAME),
                (false, true, text_ai::output::LIVE_STREAM),
                (true, true, text_ai::output::LIVE_BOTH),
            ] {
                let view = Snapshot { game_shared, stream_shared, ..Default::default() };
                assert!(lines(&view)[1].contains(&expected.to_string()));
            }
        }
    }

    #[test]
    fn stopping_keeps_the_last_known_media_and_offers_a_retry_after_refusal() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut view = Snapshot {
            phase: Phase::Stopping,
            provider_name: Some("OpenAI".into()),
            sending_audio: true,
            share_output: true,
            ..Default::default()
        };
        let [heading, sound, _] = lines(&view);
        assert!(heading.contains(&band::ENDING.to_string()));
        assert!(sound.contains(&band::AUDIO_ON.to_string()));
        assert!(sound.contains(&band::OUTPUT_ON.to_string()));
        view.error = Some("talk_request_failed".into());
        assert!(lines(&view)[0].contains(&band::RETRY.to_string()));
    }

    #[test]
    fn pill_shows_a_model_failure_while_the_main_window_is_hidden() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let theme = SegalTheme::dark_studio();
            let mut ctx = Context::new(theme.to_cpui_theme());
            let (width, height) = pill_size(Some(Mode::Direct), 1.);
            let mut target = Offscreen::new(width, height, 1.).unwrap();
            let error = text_ai::avatar::problem::AVATAR_MODEL_IMAGES_TOO_LARGE;
            let mut host = Host {
                theme,
                view: Snapshot {phase: Phase::Ready, mode: Some(Mode::Direct), ..Default::default()},
                error: None,
                pressed: None,
            };
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            host.error = Some(error);
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            let label = error.to_string();
            assert!(ctx.accessibility().nodes.iter().any(|(_, n)|
                (n.label() == Some(&label) || n.value() == Some(&label))
                && n.bounds().is_some_and(|r| r.y1 <= f64::from(height) && r.x1 <= f64::from(width + 1.))));
        }
    }

    #[test]
    fn proxy_buttons_follow_the_live_state_and_accept_keyboard_activation() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (state, expected) in [
                ("thinking", Some(TalkAction::Interrupt)),
                ("answering", Some(TalkAction::Interrupt)),
                ("yielded", Some(TalkAction::Resume)),
                ("rate_limited", Some(TalkAction::Resume)),
                ("muted", None),
                ("listening", None),
            ] {
                let theme = SegalTheme::dark_studio();
                let mut ctx = Context::new(theme.to_cpui_theme());
                ctx.set_window_focused(true);
                let (width, height) = pill_size(Some(Mode::Proxy), 1.);
                assert_eq!(height, PROXY_HEIGHT);
                let mut target = Offscreen::new(width, height, 1.).unwrap();
                let mut host = Host {
                    theme,
                    view: Snapshot {
                        phase: Phase::Ready, mode: Some(Mode::Proxy), session_id: Some(1),
                        proxy_state: Some(state.into()), ..Default::default()
                    },
                    pressed: None,
                    error: None,
                };
                for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
                let nodes = ctx.accessibility().nodes;
                let buttons = nodes.iter().filter(|(_, n)| n.role() == Role::Button).count();
                assert_eq!(buttons, 1 + usize::from(expected.is_some()));
                if expected.is_some() {
                    for key in [cpui::Key::Tab, cpui::Key::Tab, cpui::Key::Enter] {
                        ctx.input.keys.push(key);
                        let _ = ctx.frame(&mut target, &mut host);
                    }
                    assert_eq!(host.pressed, expected, "{language} {state}");
                }
            }
        }
    }

    #[test]
    fn narrow_band_and_pill_expose_status_and_end_by_keyboard() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (mode, stop) in [
                (Mode::Direct, text_ai::STOP),
                (Mode::Proxy, text_ai::proxy::STOP),
            ] {
                let height = if mode == Mode::Proxy { PROXY_HEIGHT } else { SIZE.1 };
                for (width, height, scale) in
                    [(SIZE.0, height, 100), (320., 160., 100), (840., height * 2., 200)]
                {
                    let theme = SegalTheme::dark_studio().with_ui_scaling(scale);
                    let mut ctx = Context::new(theme.to_cpui_theme());
                    ctx.set_window_focused(true);
                    let mut target = Offscreen::new(width, height, 1.).unwrap();
                    let mut host = Host {
                        theme,
                        view: Snapshot {
                            phase: Phase::Ready,
                            mode: Some(mode),
                            session_id: Some(1),
                            proxy_state: Some("answering".into()),
                            provider_name: Some("OpenAI Realtime".into()),
                            control_error: Some("talk_automatic_turns".into()),
                            sending_audio: mode == Mode::Direct,
                            share_output: true,
                            sending_screen: mode == Mode::Direct,
                            screen_source: Some("window".into()),
                            ..Default::default()
                        },
                        pressed: None,
                        error: None,
                    };
                    for _ in 0..3 {
                        let _ = ctx.frame(&mut target, &mut host);
                    }
                    let nodes = ctx.accessibility().nodes;
                    let button = nodes
                        .iter()
                        .find(|(_, n)| {
                            n.role() == Role::Button && n.label() == Some(&stop.to_string())
                        })
                        .unwrap();
                    assert!(button.1.bounds().unwrap().x1 <= width as f64);
                    for line in lines(&host.view).into_iter().chain([band::AUTOMATIC_TURNS.to_string()]) {
                        assert!(
                            nodes.iter().any(|(_, n)| (n.label() == Some(&line)
                                || n.value() == Some(&line))
                                && n.bounds().is_some_and(
                                    |r| r.x1 <= width as f64 + 1. && r.y1 <= height as f64 + 1.
                                )),
                            "{language}: {line}"
                        );
                    }
                    assert_eq!(host.pressed, None);
                    for key in [cpui::Key::Tab, cpui::Key::Enter] {
                        ctx.input.keys.push(key);
                        let _ = ctx.frame(&mut target, &mut host);
                    }
                    assert_eq!(host.pressed, Some(TalkAction::Stop), "{language} {mode:?}");
                }
            }
        }
    }
}
