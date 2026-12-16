//! The pages of the settings against a running core: a row's change reaches the core and is
//! saved, a refusal is said in words, and a page asks nothing that its settings rule out.
//!
//! The core runs in-process with stand-ins (`support`): no audio device, a fake VR, and settings
//! that send nothing to a VRChat that may run on this PC.

mod support;

use std::sync::Arc;
use std::time::Instant;

use astarot_core::config::{Config, keys};
use astarot_platform::{DialogOutcome, DialogService, MAIN_WINDOW_SCOPE, QueuedDialogs, RecordingUrlOpener, UpdateChannel, UpdateCheckResult, UpdateMode, UpdateService};
use astarot_ui::advanced_page::AdvancedPage;
use astarot_ui::appearance_page::AppearancePage;
use astarot_ui::captions_page::CaptionsPage;
use astarot_ui::device_page::{DevicePage, Source};
use astarot_ui::experimental_page::ExperimentalPage;
use astarot_ui::hotkeys_page::HotkeysPage;
use astarot_ui::rvc_page::RvcPage;
use astarot_ui::saved_phrases_page::SavedPhrasesPage;
use astarot_ui::ocr_page::OcrPage;
use astarot_ui::transcription_page::TranscriptionPage;
use astarot_ui::translation_page::{Server, TranslationPage};
use astarot_ui::tts_page::TtsPage;
use astarot_ui::updater_page::{UpdateStatus, UpdaterPage};
use astarot_ui::core_link::{CoreLink, endpoint};
use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
use astarot_ui::vrchat_page::{Presence, VrchatPage};
use cpui::accesskit::{Role, Toggled};
use cpui::{App, Key, Ui};
use segal_cpui::SegalTheme;
use support::{Run, Stage, TIMEOUT, eventually};

/// Hosts the frame of the settings over a running core, as the settings window does.
struct Host {
    applied_language: String,
    frame: SettingsFrame,
    link: Arc<CoreLink>,
    theme: SegalTheme,
    vrchat: VrchatPage,
    captions: CaptionsPage,
    /// Whether the desktop captions are on, where the PC can show them, and what their switch
    /// was pressed for, in order: the realtime controller's part in the settings window.
    desktop: Option<bool>,
    desktop_toggles: Vec<bool>,
    updater_page: UpdaterPage,
    updater: Arc<dyn UpdateService>,
    urls: RecordingUrlOpener,
    advanced: AdvancedPage,
    device: DevicePage,
    appearance: AppearancePage,
    /// The families the caption font offers: automatic, and one this PC may or may not have.
    caption_families: Vec<(String, String)>,
    /// The pickers the pages ask for: a test answers them in the user's place.
    dialogs: Arc<QueuedDialogs>,
    hotkeys: HotkeysPage,
    /// The app's global keys: a stand-in that records what it is asked.
    keys: Arc<KeysOnRecord>,
    ocr: OcrPage,
    translation: TranslationPage,
    transcription: TranscriptionPage,
    tts: TtsPage,
    rvc: RvcPage,
    saved_phrases: SavedPhrasesPage,
    experimental: ExperimentalPage,
}

/// A copy of the app that looks for updates and is updated by hand; nothing newer is out.
struct ByHand;

/// [`ByHand`] that records the channels it is asked to look at.
#[derive(Default)]
struct ByHandOnRecord {
    channels: std::sync::Mutex<Vec<UpdateChannel>>,
}

impl UpdateService for ByHandOnRecord {
    fn current_version(&self) -> &str {
        ByHand.current_version()
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, channel: UpdateChannel) -> UpdateCheckResult {
        self.channels.lock().unwrap().push(channel);
        ByHand.check_for_update(channel)
    }
    fn mode(&self) -> UpdateMode {
        ByHand.mode()
    }
    fn install_kind(&self) -> &str {
        "windows_portable"
    }
}

impl UpdateService for ByHand {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        UpdateCheckResult::UpToDate
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Manual
    }
    fn install_kind(&self) -> &str {
        "windows_portable"
    }
}

impl Host {
    fn config(&self) -> &Config {
        self.link.backend().core().config()
    }
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let before = astarot_i18n::language();
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let link = Arc::clone(&self.link);
        let config = link.backend().core().config();
        let cx = FrameContext { theme: &theme, config, core: Some(&link), width, in_scroll: false, absent_sections: &[], kept_pages: &[] };
        self.updater_page.poll(Some(&link), config);
        let mut frame = std::mem::take(&mut self.frame);
        ui.column().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                // As the settings window does: every page that is not shown is told so, also
                // when another page with content is shown.
                let shown = page.id();
                if shown != PageId::Hotkeys && shown != PageId::SavedPhrases {
                    self.hotkeys.left(config, Some(&link), self.keys.as_ref());
                }
                if shown != PageId::SavedPhrases {
                    self.saved_phrases.left(config, Some(&link));
                }
                if shown != PageId::Ocr {
                    self.ocr.left(config, Some(&link));
                }
                if shown != PageId::Appearance {
                    self.appearance.left(config, Some(&link));
                }
                if shown != PageId::Device {
                    self.device.left(config, Some(&link));
                }
                if shown != PageId::AdvancedSettings {
                    self.advanced.left(config, Some(&link));
                }
                if shown != PageId::Vrchat {
                    self.vrchat.left(config, Some(&link));
                }
                if shown != PageId::Translation {
                    self.translation.left(config, Some(&link));
                }
                if shown != PageId::Transcription {
                    self.transcription.left(config, Some(&link));
                }
                if shown != PageId::Tts {
                    self.tts.left(config, Some(&link));
                }
                if shown != PageId::Rvc {
                    self.rvc.left(config, Some(&link));
                }
                if shown != PageId::ExperimentalFeatures {
                    self.experimental.left(config, Some(&link));
                }
                match shown {
                PageId::Vrchat => {
                    self.vrchat.poll(&link, config, Instant::now());
                    if let Some(open) = self.vrchat.show(ui, &theme, page, config, Some(&link)) {
                        page_opened(open);
                    }
                }
                PageId::AdvancedSettings => {
                    self.vrchat.left(config, Some(&link));
                    self.advanced.poll(&link, self.dialogs.as_ref(), Instant::now());
                    self.advanced.show_head(ui, &theme, page, config, Some(&link), self.dialogs.as_ref());
                    self.advanced.show_rest(ui, &theme, page, config, Some(&link), &self.urls, self.dialogs.as_ref());
                }
                PageId::Device => {
                    self.device.poll(&link, Instant::now());
                    if let Some(open) = self.device.show(ui, &theme, page, config, Some(&link)) {
                        page_opened(open);
                    }
                }
                PageId::Updater => {
                    self.advanced.left(config, Some(&link));
                    self.vrchat.left(config, Some(&link));
                    self.updater_page.show(ui, &theme, page, config, Some(&link), &self.updater, &self.urls);
                }
                PageId::Vr => {
                    self.vrchat.left(config, Some(&link));
                    let now = Instant::now();
                    self.captions.poll(&link, config, now);
                    self.captions.show(ui, &theme, page, config, Some(&link), self.desktop, now);
                    if let Some(on) = self.captions.take_desktop_toggle() {
                        self.desktop_toggles.push(on);
                        self.desktop = Some(on);
                    }
                    self.appearance.poll(&link, true);
                    self.appearance.show_caption_font(ui, &theme, page, config, Some(&link), &self.caption_families);
                }
                PageId::Appearance => {
                    self.appearance.poll(&link, false);
                    let _ = self.appearance.show_look(ui, &theme, page, config, Some(&link));
                    self.appearance.show_more(ui, &theme, page, config, Some(&link));
                }
                PageId::Hotkeys => {
                    self.hotkeys.poll(&link);
                    self.hotkeys.show(ui, &theme, page, config, Some(&link), self.keys.as_ref());
                }
                PageId::Ocr => {
                    let now = Instant::now();
                    self.ocr.poll(&link, now);
                    self.ocr.show(ui, &theme, page, config, Some(&link), &self.urls, now);
                }
                PageId::Translation => {
                    let now = Instant::now();
                    self.translation.poll(&link, now);
                    self.translation.show_local(ui, &theme, page, config, Some(&link));
                    self.translation.show_rest(ui, &theme, page, config, Some(&link), &self.urls, now);
                }
                PageId::Tts => {
                    let now = Instant::now();
                    self.tts.poll(&link, config, now);
                    self.tts.show_main(ui, &theme, page, config, Some(&link));
                    self.tts.show_engines(ui, &theme, page, config, Some(&link));
                    if let Some(open) = self.tts.show_rest(ui, &theme, page, config, Some(&link), &self.urls, now) {
                        page_opened(open);
                    }
                }
                PageId::Transcription => {
                    let now = Instant::now();
                    self.transcription.poll(&link, config, now);
                    self.transcription.show(ui, &theme, page, config, Some(&link), &self.urls, now);
                }
                PageId::SavedPhrases => {
                    self.hotkeys.poll(&link);
                    let _ = self.saved_phrases.poll(&link, self.dialogs.as_ref(), Instant::now());
                    self.saved_phrases.show(ui, &theme, page, config, Some(&link), self.dialogs.as_ref(), &mut self.hotkeys, self.keys.as_ref());
                }
                PageId::ExperimentalFeatures => {
                    self.experimental.poll(&link);
                    if let Some(open) = self.experimental.show(ui, &theme, page, config, Some(&link)) {
                        page_opened(open);
                    }
                }
                PageId::Rvc => {
                    let _ = self.rvc.poll(&link, config, self.dialogs.as_ref(), Instant::now());
                    if let Some(open) = self.rvc.show(ui, &theme, page, config, Some(&link), self.dialogs.as_ref()) {
                        page_opened(open);
                    }
                }
                _ => page.pending(ui),
                }
            });
        });
        assert_eq!(astarot_i18n::language(), before, "a selector must not preview an unconfirmed language");
        astarot_ui::settings::apply_saved_language(ui, config, &mut self.applied_language);
        self.frame = frame;
    }
}

/// A pointer to another page was pressed: nothing to do in these tests.
fn page_opened(_: PageId) {}

/// The settings on `page` over the core of `run`, in a window high enough for the whole page.
fn stage_on(run: &Run, page: PageId) -> Stage<Host> {
    let config = run.link.backend().core().config();
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let mut frame = SettingsFrame::new();
    frame.open_page(page);
    let applied_language = config.read(keys::UI_LANGUAGE);
    let host = Host { applied_language, frame, link: Arc::clone(&run.link), theme, vrchat: VrchatPage::new(), captions: CaptionsPage::new(), desktop: None, desktop_toggles: Vec::new(), updater_page: UpdaterPage::new(), updater: Arc::new(ByHand), urls: RecordingUrlOpener::default(), advanced: AdvancedPage::new(), device: DevicePage::new(), appearance: AppearancePage::new(), caption_families: caption_families(), dialogs: Arc::new(QueuedDialogs::new()), hotkeys: HotkeysPage::new(), keys: Arc::new(KeysOnRecord::default()), ocr: OcrPage::new(), translation: TranslationPage::new(), transcription: TranscriptionPage::new(), tts: TtsPage::new(), rvc: RvcPage::new(), saved_phrases: SavedPhrasesPage::new(), experimental: ExperimentalPage::new() };
    Stage::new(host, theme.to_cpui_theme(), 900.0, 2800.0)
}

// ------------------------------------------------------------------------- the VRChat page

#[test]
fn a_switch_of_the_vrchat_page_is_saved_by_the_core_and_a_refusal_is_said() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let mut page = VrchatPage::new();
    page.poll(link, config, Instant::now());

    // A plain switch: the core saves the other value, and the row is free again.
    assert!(!config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES), "off by default");
    let row = "vrchat.send_only_translated_messages";
    assert!(page.writes_mut().send(link, row, &endpoint::set_enabled("send_only_translated_messages", true), None));
    assert!(page.writes_mut().is_pending(row));
    assert!(!page.writes_mut().send(link, row, &endpoint::set_enabled("send_only_translated_messages", false), None), "no second change while one is on its way");
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(row)
    });
    assert!(config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES));
    assert_eq!(page.writes_mut().refusal(row), None);
    // That the change was answered is told once, for a row that reads its value again then.
    assert!(page.writes_mut().take_ended(row));
    assert!(!page.writes_mut().take_ended(row));
    assert!(!page.writes_mut().take_ended("vrchat.vrc_mic_mute_sync"), "another row was not changed");

    // The mute sync needs OSCQuery, which these settings have off: the core refuses, the row
    // says why in words, and the setting stays as it was.
    let sync = "vrchat.vrc_mic_mute_sync";
    assert!(page.writes_mut().send(link, sync, &endpoint::set_enabled("vrc_mic_mute_sync", true), None));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(sync)
    });
    assert!(!config.read(keys::VRC_MIC_MUTE_SYNC), "refused, so it stays off");
    let words = page.writes_mut().refusal(sync).expect("the refusal is said").to_owned();
    assert!(!words.is_empty() && !words.contains("VRC_MIC_MUTE_SYNC_OSC_DISABLED"), "in words, not by its code: {words}");
    // Another row's refusal is not this one's.
    assert_eq!(page.writes_mut().refusal(row), None);
    let restarted = run.restart();
    let saved = restarted.link.backend().core().config();
    assert!(saved.read(keys::SEND_ONLY_TRANSLATED_MESSAGES));
    assert!(!saved.read(keys::VRC_MIC_MUTE_SYNC));
}

#[test]
fn vrchat_is_not_looked_for_while_the_settings_rule_the_check_out() {
    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let mut page = VrchatPage::new();

    // These settings have sending off: the readout says so, and the core is asked nothing.
    assert_eq!(page.poll(link, config, Instant::now()), None, "no look is due");
    assert_eq!(page.presence(config), Presence::SendingOff);
    // What the core said of OSC reception while it started is read from its own lines: with
    // OSCQuery off it is not ready, and the mute sync says that it cannot be used. The core
    // says it from a thread of its own, which may end after the start-up has.
    eventually("the core says whether OSC reception is ready", || {
        page.poll(link, config, Instant::now());
        page.reception().ready.is_some()
    });
    assert_eq!(page.reception().ready, Some(false), "{:?}", page.reception());
    assert!(page.reception().blocks_mute_sync().is_some());

    // With sending on, the check itself still rules it out here: OSCQuery is off.
    config.write(keys::SEND_MESSAGE_TO_VRC, true).expect("the setting is saved");
    assert_eq!(page.poll(link, config, Instant::now()), None);
    assert_eq!(page.presence(config), Presence::OscQueryOff);
    config.write(keys::VRCHAT_PRESENCE_CHECK, false).expect("the setting is saved");
    assert_eq!(page.presence(config), Presence::CheckOff);
    config.write(keys::SEND_MESSAGE_TO_VRC, false).expect("the setting is saved");
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn a_message_format_is_saved_whole_and_the_default_is_the_cores_own() {
    use astarot_core::config::SettingValue;
    use astarot_ui::message_format::{FormatKind, default_format};

    let run = Run::start();
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    // What "Reset to default" writes is what a new profile has.
    assert_eq!(config.read(keys::SEND_MESSAGE_FORMAT_PARTS), default_format());
    assert_eq!(config.read(keys::RECEIVED_MESSAGE_FORMAT_PARTS), default_format());

    let mut page = VrchatPage::new();
    page.poll(link, config, Instant::now());
    let mut format = default_format();
    format.message.prefix = "[".into();
    format.message.suffix = "]".into();
    format.translation.separator = " / ".into();
    format.translation_first = true;
    let kind = FormatKind::Send;
    assert!(page.writes_mut().send(link, kind.id(), &endpoint::set_data(kind.name()), Some(&format.to_stored())));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(kind.id())
    });
    assert_eq!(page.writes_mut().refusal(kind.id()), None);
    assert_eq!(config.read(keys::SEND_MESSAGE_FORMAT_PARTS), format);
    assert_eq!(config.read(keys::RECEIVED_MESSAGE_FORMAT_PARTS), default_format(), "the other format is left as it was");

    // A format with a part missing is refused whole: the saved one stays, and the row says so.
    let kind = FormatKind::Received;
    let broken = serde_json::json!({ "message": { "prefix": "" }, "separator": "\n" });
    assert!(page.writes_mut().send(link, kind.id(), &endpoint::set_data(kind.name()), Some(&broken)));
    eventually("the core answers", || {
        page.poll(link, config, Instant::now());
        !page.writes_mut().is_pending(kind.id())
    });
    assert!(page.writes_mut().refusal(kind.id()).is_some());
    assert_eq!(config.read(keys::RECEIVED_MESSAGE_FORMAT_PARTS), default_format());
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn the_vrchat_page_is_used_with_the_keyboard_and_saves_what_is_typed() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Vrchat);

    // A switch at the head of the page: Tab reaches it, Space asks the core, and the row shows
    // the saved value once the core has answered.
    let only = "Send only translated messages";
    stage.tab_to(Role::Switch, only);
    assert_eq!(stage.node(Role::Switch, only).toggled(), Some(Toggled::False));
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::SEND_ONLY_TRANSLATED_MESSAGES));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Switch, only).is_disabled());
    assert_eq!(stage.node(Role::Switch, only).toggled(), Some(Toggled::True));

    // The mute sync cannot be used here (OSCQuery is off): its switch says why and takes no press.
    // The core says so from a thread of its own, which may end after the start-up has.
    stage.click(Role::Button, "More settings");
    stage.frames_until("the core says that OSC reception is not ready", |stage| {
        stage.says("Not available while OSCQuery is off. Turn it on in Advanced settings.")
    });
    assert!(stage.node(Role::Switch, "VRC mic mute sync").is_disabled());

    // A text of the format that is sent: typed, shown in the preview at once, saved on Enter.
    let before = "Before the original";
    stage.click(Role::TextInput, before);
    stage.type_text("[");
    assert!(stage.says("[Hello"), "the preview follows what is typed");
    assert_eq!(stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix, "", "not saved while it is typed");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the format", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix == "[");

    // Escape puts the saved text back, and nothing is sent.
    stage.frames_until("the fields take a press again", |stage| !stage.node(Role::TextInput, before).is_disabled());
    stage.type_text("((");
    assert_eq!(stage.node(Role::TextInput, before).value(), Some("[(("));
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, before).value(), Some("["));
    assert_eq!(stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix, "[");

    // Leaving the editor saves what was typed; a line break is typed as `\n`.
    stage.click(Role::TextInput, "After the original");
    stage.type_text("]\\n");
    stage.click(Role::Switch, only);
    stage.frames_until("the core saves the format", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.suffix == "]\n");

    // Another page chosen while a text is typed and not saved: it is saved as the page goes.
    stage.frames_until("the fields take a press again", |stage| !stage.node(Role::TextInput, before).is_disabled());
    stage.click(Role::TextInput, before);
    stage.type_text("<");
    assert_eq!(stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix, "[");
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).message.prefix == "[<");
    // Back on the page, its fold is open as it was left.
    stage.app.frame.open_page(PageId::Vrchat);
    stage.frames(3);

    // The order is saved at once, and so is the reset.
    stage.frames_until("the editor takes a press again", |stage| !stage.node(Role::Button, "Swap the order (now Original first)").is_disabled());
    stage.click(Role::Button, "Swap the order (now Original first)");
    stage.frames_until("the core saves the order", |stage| stage.app.config().read(keys::SEND_MESSAGE_FORMAT_PARTS).translation_first);
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the "Captions and VR" page

#[test]
fn the_captions_page_turns_the_headsets_captions_on_with_the_keyboard() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Vr);

    // No SteamVR runs here (the VR runtime is a stand-in): the captions are turned on and kept,
    // and would show once SteamVR runs.
    let single = "Show captions (single line)";
    stage.tab_to(Role::Switch, single);
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Switch, single).is_disabled());
    assert_eq!(stage.node(Role::Switch, single).toggled(), Some(Toggled::True));
    assert!(!stage.app.config().read(keys::OVERLAY_LARGE_LOG), "the other overlay is a switch of its own");

    // SteamVR cannot start the app in these tests: once the core has said so, there is no row.
    stage.frames_until("the core says that SteamVR cannot start the app here", |stage| stage.app.captions.steamvr_supported() == Some(false));
    stage.frames(3);
    assert!(stage.find(Role::Switch, "Start with SteamVR").is_none());

    // Behind "More settings": what the captions show.
    stage.click(Role::Button, "More settings");
    let only = "Show only translated messages";
    stage.click(Role::Switch, only);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES));
    // Voice typing is left off: it would paste into whatever window has the keyboard.
    assert!(!stage.app.config().read(keys::ENABLE_CLIPBOARD));

    // Off again, so nothing of this test stays on.
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Switch, single).is_disabled());
    stage.click(Role::Switch, single);
    stage.frames_until("the core saves it", |stage| !stage.app.config().read(keys::OVERLAY_SMALL_LOG));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_look_of_a_caption_overlay_is_set_with_the_keyboard_and_saved_whole() {
    use astarot_ui::caption_look::{Log, default_look};

    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    // What "Reset to default settings" writes is what a new profile has.
    {
        let config = run.link.backend().core().config();
        assert_eq!(config.read(keys::OVERLAY_SMALL_LOG_SETTINGS), default_look(Log::Small));
        assert_eq!(config.read(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large));
    }
    let mut stage = stage_on(&run, PageId::Vr);
    stage.click(Role::Button, "More settings");

    // A step by the keyboard holds nothing: it is saved at once, with the rest of the look.
    stage.tab_to(Role::Slider, "Opacity");
    stage.key(Key::Left);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["opacity"] == serde_json::json!(0.95));
    let saved = stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS);
    assert_eq!(saved["tracker"], "HMD", "the other parts are as they were: {saved}");
    assert_eq!(saved["display_duration"], 5);
    assert_eq!(stage.app.config().read(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large), "the other overlay is not touched");
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Opacity").is_disabled());
    assert!(stage.says("95%"));

    // A part that something else changed since the editor read the look is not put back: the
    // change names its own part, and the core keeps the others as they are saved now.
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Opacity").is_disabled());
    let mut moved = stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS);
    moved["x_pos"] = serde_json::json!(0.25);
    stage.app.config().write(keys::OVERLAY_SMALL_LOG_SETTINGS, moved).expect("saved");
    stage.key(Key::Left);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["opacity"] == serde_json::json!(0.9));
    assert_eq!(stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["x_pos"], serde_json::json!(0.25));

    // A whole number of seconds is saved as one.
    stage.tab_to(Role::Slider, "Display duration");
    stage.key(Key::Right);
    stage.frames_until("the core saves the look", |stage| stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS)["display_duration"] == serde_json::json!(6));

    // No overlay is on: the sample text cannot be sent, and nothing was sent by drawing.
    let start = "Check how it looks: Send sample text to the caption overlay";
    assert!(stage.node(Role::Button, start).is_disabled());

    // Both overlays go back to their defaults: the other one is moved away from them first, so
    // that the reset is seen to reach it too.
    let mut large = stage.app.config().read(keys::OVERLAY_LARGE_LOG_SETTINGS);
    large["opacity"] = serde_json::json!(0.5);
    stage.app.config().write(keys::OVERLAY_LARGE_LOG_SETTINGS, large).expect("saved");
    assert_ne!(stage.app.config().read(keys::OVERLAY_LARGE_LOG_SETTINGS), default_look(Log::Large));
    stage.frames_until("the rows are free again", |stage| !stage.node(Role::Button, "Reset to default settings: Reset to default").is_disabled());
    stage.click(Role::Button, "Reset to default settings: Reset to default");
    stage.frames_until("the core saves both defaults", |stage| {
        stage.app.config().read(keys::OVERLAY_SMALL_LOG_SETTINGS) == default_look(Log::Small) && stage.app.config().read(keys::OVERLAY_LARGE_LOG_SETTINGS) == default_look(Log::Large)
    });
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_desktop_captions_are_turned_on_through_the_switch_and_their_look_is_saved_whole() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let saved_before = run.link.backend().core().config().read(keys::OVERLAY_DESKTOP_SETTINGS);
    assert_eq!(saved_before, serde_json::json!({ "position": "bottom", "font_size": 28, "display_duration": 6, "opacity": 0.6 }));
    let mut stage = stage_on(&run, PageId::Vr);
    // This PC can show them, and they are off.
    stage.app.desktop = Some(false);
    stage.frames(3);
    assert_eq!(stage.app.config().read(keys::OVERLAY_DESKTOP_SETTINGS), saved_before, "drawing writes nothing");

    // The switch asks the realtime controller, which opens the window and saves the choice.
    stage.tab_to(Role::Switch, "Show captions on the desktop");
    stage.key(Key::Space);
    stage.frames(2);
    assert_eq!(stage.app.desktop_toggles, [true]);
    assert_eq!(stage.node(Role::Switch, "Show captions on the desktop").toggled(), Some(Toggled::True));

    // A step by the keyboard is saved at once, with the rest of the look as it was.
    stage.click(Role::Button, "More settings");
    stage.tab_to(Role::Slider, "Caption text size");
    stage.key(Key::Right);
    stage.frames_until("the core saves the size", |stage| stage.app.config().read(keys::OVERLAY_DESKTOP_SETTINGS)["font_size"] == serde_json::json!(30));
    assert!(stage.says("30 px"));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Caption background darkness").is_disabled());
    stage.tab_to(Role::Slider, "Caption background darkness");
    stage.key(Key::Left);
    stage.frames_until("the core saves the darkness", |stage| stage.app.config().read(keys::OVERLAY_DESKTOP_SETTINGS)["opacity"] == serde_json::json!(0.55));
    stage.frames_until("the row is free again", |stage| !stage.node(Role::Slider, "Caption display duration").is_disabled());
    stage.tab_to(Role::Slider, "Caption display duration");
    stage.key(Key::Right);
    stage.frames_until("the core saves the time", |stage| stage.app.config().read(keys::OVERLAY_DESKTOP_SETTINGS)["display_duration"] == serde_json::json!(7));
    let saved = stage.app.config().read(keys::OVERLAY_DESKTOP_SETTINGS);
    assert_eq!(saved["position"], "bottom", "the other parts are as they were: {saved}");
    // What the realtime controller draws follows the saved look.
    let look = astarot_ui::realtime::DesktopCaptionLook::from_config(stage.app.config());
    assert_eq!((look.top, look.font_size, look.display), (false, 30, std::time::Duration::from_secs(7)));
    assert!((look.opacity - 0.55).abs() < 1e-6);
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Updater page

/// The app's updater as the core asks it: version 9.9.9 is out, on whichever channel.
struct NewerIsOut;

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOut {
    fn check(&self, _channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9" })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

#[test]
fn what_the_check_at_start_found_reaches_the_updater_page_and_is_said_once() {
    use astarot_ui::notices::Notices;
    use astarot_ui::updater_page::UPDATE_INFO_LINE;

    let _language = astarot_i18n::testing::use_language("en");
    // "Check for updates at start" is on, and the app's updater says that 9.9.9 is out.
    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOut);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    // The core checks on a thread of its own, and says what it found by its own line.
    eventually("the core says what its check found", || link.latest_push(UPDATE_INFO_LINE).is_some());

    let mut page = UpdaterPage::new();
    assert_eq!(*page.status(), UpdateStatus::Idle);
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    let offered = page.offered().expect("an offer");
    assert_eq!(offered.version, "9.9.9");
    assert_eq!(offered.notes_url, "https://github.com/kein5/astarot/releases/tag/v9.9.9");
    // A line that does not say whether it can be installed from here is taken to be.
    assert!(offered.installable);

    // The same line is a notice for whichever window is open, told once.
    let mut notices = Notices::new();
    notices.poll(link);
    let told = notices.take();
    assert!(told.iter().any(|notice| notice.text == "Version 9.9.9 is available. See Settings > Updater."), "{told:?}");
    notices.poll(link);
    assert!(notices.take().is_empty());
    assert!(link.shutdown(TIMEOUT));
}

/// The app's updater as the core asks it: version 9.9.9 is out, and its release has no file this
/// copy installs.
struct NewerIsOutByHand;

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOutByHand {
    fn check(&self, _channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9", "channel": "stable", "installable": false })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

#[test]
fn a_version_the_check_at_start_found_without_a_file_of_this_copy_is_offered_to_get_by_hand() {
    use astarot_ui::updater_page::UPDATE_INFO_LINE;

    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOutByHand);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    eventually("the core says what its check found", || link.latest_push(UPDATE_INFO_LINE).is_some());

    // As a check of the page's own says it: no download is offered.
    let mut page = UpdaterPage::new();
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    let offered = page.offered().expect("an offer");
    assert_eq!(offered.version, "9.9.9");
    assert!(!offered.installable);
    assert!(link.shutdown(TIMEOUT));
}

/// The app's updater as the core asks it: version 9.9.9 is out, and the line names `on` as the
/// channel that was asked.
struct NewerIsOutOn(&'static str);

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOutOn {
    fn check(&self, _channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9", "channel": self.0 })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

/// A copy that is updated by hand, whose own check ends as given.
struct Answers(UpdateCheckResult);

impl UpdateService for Answers {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        self.0.clone()
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Manual
    }
}

#[test]
fn what_the_check_at_start_found_is_taken_for_its_channel_and_not_over_the_pages_own_answer() {
    use astarot_ui::updater_page::UPDATE_INFO_LINE;

    let start = |on: &'static str| {
        let run = Run::start_with(move |settings, services| {
            settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
            services.software_updates = Arc::new(NewerIsOutOn(on));
        });
        run.ready();
        eventually("the core says what its check found", || run.link.latest_push(UPDATE_INFO_LINE).is_some());
        run
    };
    let until_free = |page: &mut UpdaterPage, link: &CoreLink, config: &Config| {
        eventually("the page's own check ends", || {
            page.poll(Some(link), config);
            !page.is_busy()
        });
    };

    // The line is of the beta channel, and the settings name the stable one: no offer.
    let run = start("beta");
    let config = run.link.backend().core().config();
    assert_eq!(config.read(keys::SELECTED_RELEASE_CHANNEL), "stable");
    let mut page = UpdaterPage::new();
    page.poll(Some(&run.link), config);
    assert_eq!(*page.status(), UpdateStatus::Idle);
    assert!(page.offered().is_none());
    assert!(run.link.shutdown(TIMEOUT));

    let run = start("stable");
    let config = run.link.backend().core().config();
    // The page's own check runs when the line is there, and fails: the line is kept for after
    // it, and its offer is shown.
    let mut page = UpdaterPage::new();
    let fails: Arc<dyn UpdateService> = Arc::new(Answers(UpdateCheckResult::Unavailable { reason: "update_check_network".into() }));
    assert!(page.check(&fails, UpdateChannel::Stable, true));
    until_free(&mut page, &run.link, config);
    // In the look the check ended in: nothing draws again for it afterwards.
    assert_eq!(*page.status(), UpdateStatus::Available);
    assert_eq!(page.offered().expect("the offer of the check at start").version, "9.9.9");

    // The page's own check found that nothing is newer: the older line is not taken after it.
    let mut page = UpdaterPage::new();
    let up_to_date: Arc<dyn UpdateService> = Arc::new(Answers(UpdateCheckResult::UpToDate));
    assert!(page.check(&up_to_date, UpdateChannel::Stable, true));
    until_free(&mut page, &run.link, config);
    page.poll(Some(&run.link), config);
    assert_eq!(*page.status(), UpdateStatus::UpToDate);
    assert!(page.offered().is_none());
    assert!(run.link.shutdown(TIMEOUT));
}

/// The app's updater as the core asks it: version 9.9.9 is out on the channel that is asked.
struct NewerIsOutAsAsked;

impl astarot_core::controller::updates::SoftwareUpdates for NewerIsOutAsAsked {
    fn check(&self, channel: &str) -> serde_json::Value {
        serde_json::json!({ "is_update_available": true, "new_version": "9.9.9", "channel": channel })
    }
    fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
        astarot_core::controller::updates::UpdateOutcome::DownloadFailed
    }
}

/// A copy that fetches its updates: 9.9.9 is out, and its fetch ends, verified, once it is let go.
struct FetchesWhenLetGo(std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>);

impl UpdateService for FetchesWhenLetGo {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: None, installable: true }
    }
    fn mode(&self) -> UpdateMode {
        UpdateMode::Install
    }
    fn fetch_update(
        &self,
        _: UpdateChannel,
        _: &str,
        _: &(dyn Fn(astarot_platform::UpdateFetchProgress) + Sync),
        _: &std::sync::atomic::AtomicBool,
    ) -> astarot_platform::UpdateFetchResult {
        if let Some(go) = self.0.lock().unwrap().take() {
            let _ = go.recv();
        }
        astarot_platform::UpdateFetchResult::Verified { version: "9.9.9".into(), path: "ASTAROT_setup.exe".into() }
    }
}

#[test]
fn a_fetch_of_the_channel_before_does_not_use_up_what_the_check_of_the_new_channel_said() {
    use astarot_ui::updater_page::UPDATE_INFO_LINE;

    let run = Run::start_with(|settings, services| {
        settings["CHECK_SOFTWARE_UPDATES"] = serde_json::json!(true);
        services.software_updates = Arc::new(NewerIsOutAsAsked);
    });
    run.ready();
    let link = &run.link;
    let config = link.backend().core().config();
    let said_on = |channel: &str| link.latest_push(UPDATE_INFO_LINE).is_some_and(|said| said.result["channel"] == channel);
    eventually("the core says what its check of the stable channel found", || said_on("stable"));

    // The offer of the stable channel is being fetched.
    let (go, wait) = std::sync::mpsc::channel();
    let updater: Arc<dyn UpdateService> = Arc::new(FetchesWhenLetGo(std::sync::Mutex::new(Some(wait))));
    let mut page = UpdaterPage::new();
    page.poll(Some(link), config);
    assert_eq!(*page.status(), UpdateStatus::Available);
    assert!(page.fetch(&updater, UpdateChannel::Stable));

    // Meanwhile the beta channel is chosen, and the core says what its check of that one found.
    link.send(&endpoint::set_data("release_channel"), Some(&serde_json::json!("beta")));
    eventually("the beta channel is saved and checked", || config.read(keys::SELECTED_RELEASE_CHANNEL) == "beta" && said_on("beta"));
    page.poll(Some(link), config);
    assert!(page.is_busy());

    // The fetch of the stable channel ends: its file is not the beta channel's, and the offer of
    // the beta channel is shown, in the look the fetch ended in.
    go.send(()).unwrap();
    eventually("the fetch ends", || {
        page.poll(Some(link), config);
        !page.is_busy()
    });
    assert_eq!(*page.status(), UpdateStatus::Available);
    assert_eq!(page.offered().expect("the offer of the beta channel").version, "9.9.9");
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn with_the_check_at_start_off_nothing_is_asked_and_nothing_is_offered() {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    struct Counting(Arc<std::sync::atomic::AtomicUsize>);
    impl astarot_core::controller::updates::SoftwareUpdates for Counting {
        fn check(&self, _channel: &str) -> serde_json::Value {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            serde_json::json!({ "is_update_available": true, "new_version": "9.9.9" })
        }
        fn releases(&self, _channel: &str) -> Vec<serde_json::Value> {
            Vec::new()
        }
        fn install(&self, _target_version: Option<&str>, _channel: &str) -> astarot_core::controller::updates::UpdateOutcome {
            astarot_core::controller::updates::UpdateOutcome::DownloadFailed
        }
    }
    // The settings of these tests have the check at start off.
    let counted = Arc::clone(&asked);
    let run = Run::start_with(move |_, services| services.software_updates = Arc::new(Counting(counted)));
    run.ready();
    let link = &run.link;
    eventually("the core says that it did not look", || link.latest_push(astarot_ui::updater_page::UPDATE_INFO_LINE).is_some());
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0, "the updater is not asked");
    let mut page = UpdaterPage::new();
    page.poll(Some(link), link.backend().core().config());
    assert_eq!(*page.status(), UpdateStatus::Idle);
    assert!(page.offered().is_none());
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn the_update_channel_and_the_check_at_start_are_set_on_the_updater_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Updater);
    // An updater by hand that records the channels it is asked for.
    let asked = Arc::new(ByHandOnRecord::default());
    stage.app.updater = Arc::clone(&asked) as Arc<dyn UpdateService>;
    assert!(stage.says("The ZIP version cannot update itself."));

    // The check at start: off in these tests' settings, turned on with the keyboard.
    let at_start = "Check for updates at start";
    assert_eq!(stage.node(Role::Switch, at_start).toggled(), Some(Toggled::False));
    stage.tab_to(Role::Switch, at_start);
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| stage.app.config().read(keys::CHECK_SOFTWARE_UPDATES));
    // Turning it on does not look by itself: that is the next start's.
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Idle);

    // The channel: chosen once, it is kept as the user's choice.
    assert!(!stage.app.config().read(keys::RELEASE_CHANNEL_CHOSEN));
    stage.frames_until("the rows are free again", |stage| !stage.node(Role::Switch, at_start).is_disabled());
    let channel = stage.labels(Role::ComboBox).into_iter().find(|name| name == "Update channel").expect("the channel's select");
    stage.tab_to(Role::ComboBox, &channel);
    stage.key(Key::Down);
    stage.frames_until("the core saves the channel", |stage| stage.app.config().read(keys::SELECTED_RELEASE_CHANNEL) == "beta");
    assert!(stage.app.config().read(keys::RELEASE_CHANNEL_CHOSEN));
    // Once it is saved, the channel chosen is looked at, as in the shipping app: what the
    // other channel said is no answer for this one.
    stage.frames_until("the page looks at the beta channel", |stage| *stage.app.updater_page.status() == UpdateStatus::UpToDate);
    // It asked the updater for the beta channel.
    assert_eq!(asked.channels.lock().unwrap().last(), Some(&UpdateChannel::Beta));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the advanced page

/// Empties the text field that has the keyboard.
fn clear_field(stage: &mut Stage<Host>, label: &str) {
    // A press may have put the caret into the middle of a long text.
    stage.key(Key::End);
    for _ in 0..400 {
        if stage.node(Role::TextInput, label).value().unwrap_or_default().is_empty() {
            return;
        }
        stage.key(Key::Backspace);
    }
    panic!("{label} was not emptied");
}

#[test]
fn where_osc_is_sent_is_typed_checked_and_saved_on_the_advanced_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);

    // The port is checked whole: "1.5" is refused with the reason, not saved as 15.
    let port = "OSC port";
    stage.frames_until("the fields take typing", |stage| !stage.node(Role::TextInput, port).is_disabled());
    assert_eq!(stage.node(Role::TextInput, port).value(), Some("9000"));
    stage.click(Role::TextInput, port);
    clear_field(&mut stage, port);
    stage.type_text("1.5");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a whole number from 1 to 65535 for the OSC port."));
    stage.frames(3);
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9000);
    // A port is saved as a number on Enter.
    clear_field(&mut stage, port);
    stage.type_text("9001");
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9000, "not saved while it is typed");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the port", |stage| stage.app.config().read(keys::OSC_PORT) == 9001);

    // A port outside 1 to 65535 is not sent: the reason is said, and the saved one stays.
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, port).is_disabled());
    stage.type_text("99");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a whole number from 1 to 65535 for the OSC port."));
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9001);
    // Escape puts the saved port back, and the reason goes with what was typed.
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, port).value(), Some("9001"));
    assert!(!stage.says("Enter a whole number from 1 to 65535 for the OSC port."));

    // The address: one that is no IP address is not sent; one that is, is saved when the
    // keyboard leaves the field.
    let address = "OSC IP address";
    stage.click(Role::TextInput, address);
    clear_field(&mut stage, address);
    stage.type_text("localhost");
    stage.key(Key::Enter);
    assert!(stage.says("Enter an IPv4 address such as 127.0.0.1"));
    assert_eq!(stage.app.config().read(keys::OSC_IP_ADDRESS), "127.0.0.1");
    clear_field(&mut stage, address);
    assert!(!stage.says("Enter an IPv4 address such as 127.0.0.1"), "typed over, the reason is no longer said");
    stage.type_text("127.0.0.2");
    stage.click(Role::TextInput, port);
    stage.frames_until("the core saves the address", |stage| stage.app.config().read(keys::OSC_IP_ADDRESS) == "127.0.0.2");

    // Another page chosen while a port is typed and not saved: it is saved as the page goes.
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, port).is_disabled());
    stage.click(Role::TextInput, port);
    clear_field(&mut stage, port);
    stage.type_text("9002");
    assert_eq!(stage.app.config().read(keys::OSC_PORT), 9001);
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::OSC_PORT) == 9002);
    stage.app.frame.open_page(PageId::AdvancedSettings);
    stage.frames(3);

    // OSCQuery is a plain switch, reached with Tab.
    let query = "Use OSCQuery";
    stage.tab_to(Role::Switch, query);
    assert_eq!(stage.node(Role::Switch, query).toggled(), Some(Toggled::False), "off in these tests");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn leaving_advanced_settings_still_consumes_the_auto_save_reply() {
    let run = Run::start_with(|settings, _| settings["LOGGER_FEATURE"] = true.into());
    run.ready();
    let mut page = AdvancedPage::new();
    let logger = astarot_ui::advanced_page::rows::LOGGER;
    assert!(page.writes_mut().send(&run.link, logger, &endpoint::set_enabled("logger_feature", false), None));
    eventually("the auto-save reply is taken away from the page", || {
        page.poll_away(&run.link, Instant::now());
        !page.writes_mut().is_pending(logger)
    });
    assert!(page.writes_mut().refusal(logger).is_none());
    assert!(!run.link.backend().core().config().read(keys::LOGGER_FEATURE));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn drawing_a_failed_log_folder_row_does_not_acknowledge_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let folder = "Conversation log destination";
    stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, folder).is_disabled());
    let dir = tempfile::tempdir().unwrap();
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(&dir.path().join("missing").to_string_lossy());
    stage.key(Key::Enter);
    stage.frames_until("the check failed", |stage| !stage.app.advanced.log_folder_is_pending());
    stage.frames(3);
    let config = run.link.backend().core().config();
    assert!(!stage.app.advanced.poll_folder_at_exit(config, &run.link, Instant::now() + TIMEOUT));
    assert!(config.path().with_file_name("config.json.log-folder-check-interrupted").is_file());
    assert!(run.link.shutdown(TIMEOUT));
}

fn close_with_log_folder(path: &str, saved: bool) {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let folder = "Conversation log destination";
    stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, folder).is_disabled());
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(path);
    let config = run.link.backend().core().config();
    assert_eq!(config.read(keys::CONVERSATION_LOG_DIRECTORY), None);
    stage.app.advanced.left_at_exit(config, Some(&run.link), TIMEOUT);
    let until = Instant::now() + TIMEOUT;
    while stage.app.advanced.poll_folder_at_exit(config, &run.link, until) {
        assert!(Instant::now() < until, "the core should answer the folder change");
        std::thread::yield_now();
    }
    let marker = config.path().with_file_name("config.json.log-folder-check-interrupted");
    assert_eq!(marker.is_file(), !saved);
    assert_eq!(config.read(keys::CONVERSATION_LOG_DIRECTORY).as_deref(), saved.then_some(path));
    assert!(!stage.app.advanced.log_folder_is_pending());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn closing_with_the_log_folder_still_focused_saves_it_without_another_frame() {
    let dir = tempfile::tempdir().unwrap();
    close_with_log_folder(&dir.path().to_string_lossy(), true);
}

#[test]
fn a_missing_log_folder_at_exit_leaves_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    close_with_log_folder(&dir.path().join("missing").to_string_lossy(), false);
}

#[cfg(target_os = "linux")]
#[test]
fn a_log_folder_the_core_refuses_at_exit_leaves_a_notice() {
    // procfs passes the UI directory check but cannot hold the core's write probe.
    assert!(std::path::Path::new("/proc/self").is_dir());
    close_with_log_folder("/proc/self", false);
}

#[test]
fn the_folder_of_the_message_logs_is_typed_chosen_and_put_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let folder = "Conversation log destination";
    let default: String = stage.app.config().read(keys::PATH_LOGS);
    let saved = |stage: &Stage<Host>| stage.app.config().read(keys::CONVERSATION_LOG_DIRECTORY);
    stage.frames_until("the fields take typing", |stage| !stage.node(Role::TextInput, folder).is_disabled());
    assert_eq!(stage.node(Role::TextInput, folder).value(), Some(default.as_str()), "the default folder while none is chosen");
    assert_eq!(saved(&stage), None);

    // The switch of the logs is saved by the core.
    let logs = "Auto save message logs";
    stage.click(Role::Switch, logs);
    stage.frames_until("the core turns the logs on", |stage| stage.app.config().read(keys::LOGGER_FEATURE));

    // A text that is no whole path is not sent: the core would put the logs back to the default.
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text("logs");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a full path"), "{:?}", stage.labels(Role::Label));
    assert_eq!(saved(&stage), None);

    // A folder that is there is saved on Enter.
    let typed = tempfile::tempdir().expect("a folder");
    let typed_path = typed.path().to_string_lossy().into_owned();
    clear_field(&mut stage, folder);
    stage.type_text(&typed_path);
    stage.key(Key::Enter);
    stage.frames_until("the core keeps the folder", |stage| saved(stage).as_deref() == Some(typed_path.as_str()));
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, folder).is_disabled());

    // "Choose folder" asks for the system's picker; what is chosen there is saved.
    let chosen = tempfile::tempdir().expect("a folder");
    let chosen_path = chosen.path().to_string_lossy().into_owned();
    stage.click(Role::Button, "Conversation log destination: Choose folder");
    let (key, request) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    assert_eq!(request.initial_dir.as_deref(), Some(typed.path()), "it opens in the folder in use");
    assert_eq!(saved(&stage).as_deref(), Some(typed_path.as_str()), "nothing changes before a folder is chosen");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![chosen.path().to_path_buf()]));
    stage.frames_until("the core keeps the chosen folder", |stage| saved(stage).as_deref() == Some(chosen_path.as_str()));
    stage.frames_until("the field shows it", |stage| stage.node(Role::TextInput, folder).value() == Some(chosen_path.as_str()));
    // The core's answer frees the button: the field shows the folder before it comes.
    let choose = "Conversation log destination: Choose folder";
    stage.frames_until("the picker can be asked again", |stage| !stage.node(Role::Button, choose).is_disabled());

    // A picker closed without a choice changes nothing.
    stage.click(Role::Button, "Conversation log destination: Choose folder");
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    stage.app.dialogs.finish(&key, DialogOutcome::Cancelled);
    stage.frames(5);
    assert_eq!(saved(&stage).as_deref(), Some(chosen_path.as_str()));
    stage.frames_until("the picker can be asked again", |stage| !stage.node(Role::Button, choose).is_disabled());

    // A folder chosen in the picker that is gone by then is not sent either.
    stage.click(Role::Button, "Conversation log destination: Choose folder");
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![chosen.path().join("gone")]));
    stage.frames_until("the missing pick is reported", |stage| stage.says("does not exist"));
    assert_eq!(saved(&stage).as_deref(), Some(chosen_path.as_str()), "the folder chosen before stays");
    // A folder that is not there is not sent: the core would put the logs back into the
    // default folder. Why is said, and the folder chosen stays; Escape puts it back in the
    // field and ends what was said.
    let missing = chosen.path().join("not-here").to_string_lossy().into_owned();
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(&missing);
    stage.key(Key::Enter);
    stage.frames_until("the missing typed folder is reported", |stage| stage.says("does not exist"));
    assert_eq!(saved(&stage).as_deref(), Some(chosen_path.as_str()), "the folder chosen stays");
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, folder).value(), Some(chosen_path.as_str()));
    assert!(!stage.says("does not exist"), "what was typed is given up, and so is its reason");

    // "Reset to default" puts the default folder back. ("Open", which saves a changed folder
    // first, is not pressed here: it would open the file manager of this PC.)
    stage.click(Role::TextInput, folder);
    clear_field(&mut stage, folder);
    stage.type_text(&typed_path);
    stage.key(Key::Enter);
    stage.frames_until("the core keeps the folder", |stage| saved(stage).as_deref() == Some(typed_path.as_str()));
    stage.frames_until("the buttons take a press again", |stage| !stage.node(Role::Button, "Conversation log destination: Reset to default").is_disabled());
    stage.click(Role::Button, "Conversation log destination: Reset to default");
    stage.frames_until("the default folder is in use again", |stage| saved(stage).is_none());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_block_length_is_chosen_from_its_list_and_the_gpu_check_starts_on_a_press() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|_, services| {
        services.machine_memory = Arc::new(|| astarot_core::controller::resource_budget::Machine {
            gpu: Some(8 << 30), ram: Some(16 << 30),
        });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let item = |stage: &Stage<Host>, name: &str| {
        [Role::ListBoxOption, Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio]
            .into_iter()
            .find(|role| stage.find(*role, name).is_some())
            .unwrap_or_else(|| panic!("no option {name}"))
    };

    let has_item = |stage: &Stage<Host>, name: &str| {
        [Role::ListBoxOption, Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio]
            .into_iter()
            .any(|role| stage.find(role, name).is_some())
    };

    // The lengths are listed in a Select control; Escape closes its popup and returns focus.
    let block_label = "Conversion block length";
    stage.frames_until("the row takes a press", |stage| !stage.node(Role::ComboBox, block_label).is_disabled());
    assert_eq!(stage.app.config().read(keys::RVC_BLOCK_MS), 0);
    assert_eq!(stage.node(Role::ComboBox, block_label).value(), Some("Automatic"));
    // Opening the popup and pressing Escape closes it without changing the value.
    stage.click(Role::ComboBox, block_label);
    assert!(has_item(&stage, "40 ms"), "select popup should list 40 ms");
    stage.key(Key::Escape);
    stage.frames(3);
    assert!(!has_item(&stage, "40 ms"), "Escape closes the block-length select popup");
    assert_eq!(stage.focused(), Some((Role::ComboBox, block_label.to_owned())));
    // Choosing another length saves it.
    stage.click(Role::ComboBox, block_label);
    let role = item(&stage, "40 ms");
    stage.click(role, "40 ms");
    stage.frames_until("the core saves the length", |stage| stage.app.config().read(keys::RVC_BLOCK_MS) == 40);
    stage.frames_until("the select says it", |stage| {
        stage.find(Role::ComboBox, block_label).is_some_and(|combo| combo.value() == Some("40 ms") && !combo.is_disabled())
    });

    // Safe mode memory deduction also uses a Select control that closes on Escape.
    let budget_label = "Memory to leave for VRChat and the rest of the PC";
    stage.frames_until("the budget select takes a press", |stage| !stage.node(Role::ComboBox, budget_label).is_disabled());
    assert_eq!(stage.node(Role::ComboBox, budget_label).value(), Some("4 GB"));
    stage.frames_until("the default memory limits", |stage| stage.says("VRAM 4.0 GB") && stage.says("RAM 12.0 GB"));
    stage.click(Role::ComboBox, budget_label);
    assert!(has_item(&stage, "2 GB"), "select popup should list 2 GB");
    stage.key(Key::Escape);
    stage.frames(3);
    assert!(!has_item(&stage, "2 GB"), "Escape closes the safe-mode budget select popup");
    assert_eq!(stage.focused(), Some((Role::ComboBox, budget_label.to_owned())));
    stage.click(Role::ComboBox, budget_label);
    let role = item(&stage, "2 GB");
    stage.click(role, "2 GB");
    stage.frames_until("the core saves the budget deduction", |stage| stage.app.config().read(keys::RESOURCE_BUDGET_DEDUCTION_GIB) == 2);
    stage.frames_until("the budget select says it", |stage| {
        stage.find(Role::ComboBox, budget_label).is_some_and(|combo| combo.value() == Some("2 GB") && !combo.is_disabled())
    });

    stage.frames_until("both limits rise after saving", |stage| stage.says("VRAM 6.0 GB") && stage.says("RAM 14.0 GB"));

    // Nothing asked for the state of the GPU check but once, and no check runs before a press.
    assert!(stage.says("Run the check"));
    assert_eq!(run.read("gpu_check_state")["run"], 0, "no check was started by showing the page");
    assert!(stage.find(Role::Button, "Stop").is_none());
    stage.click(Role::Button, "Run the check");
    stage.frames_until("the core starts a check", |stage| stage.app.advanced.gpu_mut().view().run == 1);
    // In these tests no speech server is there to measure with: the check ends, and the page
    // says how.
    stage.frames_until("the check ends", |stage| stage.app.advanced.gpu_mut().view().phase == astarot_ui::gpu_report::Phase::Idle && !stage.node(Role::Button, "Run the check").is_disabled());
    let view = stage.app.advanced.gpu_mut().view().clone();
    assert!(view.outcome.is_some(), "{view:?}");
    assert!(stage.find(Role::Button, "Stop").is_none(), "Stop is shown only while a check runs");
    assert!(run.link.shutdown(TIMEOUT));
}
#[test]
fn the_websocket_server_and_the_obs_page_are_set_up_without_being_started() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::AdvancedSettings);
    let free = |stage: &mut Stage<Host>, label: &str| {
        let label = label.to_owned();
        stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, &label).is_disabled());
    };
    // Types a text into a field in place of what it holds, and presses Enter.
    let enter = |stage: &mut Stage<Host>, label: &str, typed: &str| {
        free(stage, label);
        stage.click(Role::TextInput, label);
        clear_field(stage, label);
        stage.type_text(typed);
        stage.key(Key::Enter);
    };

    // The host: 0.0.0.0 would listen on every interface, and is not sent.
    let host = "WebSocket host (IPv4)";
    enter(&mut stage, host, "0.0.0.0");
    assert!(stage.says("0.0.0.0 cannot be used."));
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_HOST), "127.0.0.1");
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, host).value(), Some("127.0.0.1"));

    // The port is saved as a number. No server runs, so nothing is bound.
    enter(&mut stage, "WebSocket port", "2299");
    stage.frames_until("the core saves the port", |stage| stage.app.config().read(keys::WEBSOCKET_PORT) == 2299);

    // The URL is shown with dots in place of the key; the button copies it with the key.
    let token: String = stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN);
    assert!(!token.is_empty());
    stage.frames(3);
    assert!(stage.says("ws://127.0.0.1:2299/?token=••••••••"));
    assert!(!stage.says(&token), "the key is not on the screen");
    stage.click(Role::Button, "Copy the WebSocket URL");
    let copied = stage.clipboard.clone().expect("copied");
    assert!(copied.starts_with("ws://127.0.0.1:2299/?token=") && !copied.contains('•'), "{copied}");
    assert_eq!(copied, format!("ws://127.0.0.1:2299/?token={}", astarot_ui::gpu_report::encode_component(&token)));
    assert!(stage.says("Copied"));

    // A new key is made only after the question; Cancel leaves the key as it is.
    stage.click(Role::Button, "Make a new connection key");
    assert!(stage.says("Make a new connection key?"));
    assert_eq!(stage.focused(), Some((Role::Button, "Cancel".to_owned())), "Enter would make nothing");
    stage.click(Role::Button, "Cancel");
    stage.frames(5);
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN), token);
    stage.click(Role::Button, "Make a new connection key");
    stage.click(Role::Button, "Make a new key");
    stage.frames_until("the core makes a new key", |stage| stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN) != token);
    stage.frames_until("the page says so", |stage| stage.says("A new connection key was made."));
    assert!(!stage.says("Copied"), "the URL that was copied no longer works");
    let new_token: String = stage.app.config().read(keys::WEBSOCKET_AUTH_TOKEN);
    stage.click(Role::Button, "Copy the OBS URL");
    assert_eq!(stage.clipboard.as_deref(), Some(format!("http://127.0.0.1:2232/obs?token={}", astarot_ui::gpu_report::encode_component(&new_token)).as_str()));

    // The certificate without its key is not sent when the keyboard leaves the two fields.
    let (cert, key) = ("Certificate file", "Private key file");
    free(&mut stage, cert);
    stage.click(Role::TextInput, cert);
    stage.type_text("C:\\nowhere\\cert.pem");
    stage.click(Role::TextInput, key);
    stage.frames(3);
    assert!(!stage.says("Enter both the certificate and the private key"), "moving between the two fields saves nothing yet");
    stage.click(Role::TextInput, "WebSocket port");
    assert!(stage.says("Enter both the certificate and the private key"));
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_TLS_CERT_FILE), "");
    // Both are sent together; files that are not there are refused by the core, in words.
    stage.click(Role::TextInput, key);
    stage.type_text("C:\\nowhere\\key.pem");
    stage.key(Key::Enter);
    stage.frames_until("the core refuses the pair", |stage| stage.says("This certificate and key cannot be used."));
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_TLS_CERT_FILE), "");
    assert_eq!(stage.app.config().read(keys::WEBSOCKET_TLS_KEY_FILE), "");
    stage.frames_until("the fields show what is saved", |stage| stage.node(Role::TextInput, cert).value().unwrap_or_default().is_empty());

    // A picker gives one of the two: it waits in its field, and nothing is sent for it alone.
    let pick = |stage: &mut Stage<Host>, field: &str, path: &str| {
        stage.click(Role::Button, &format!("Choose file for \"{field}\""));
        let (picker, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
        stage.app.dialogs.finish(&picker, DialogOutcome::Picked(vec![path.into()]));
    };
    pick(&mut stage, cert, "C:\\nowhere\\new-cert.pem");
    stage.frames(5);
    assert_eq!(stage.node(Role::TextInput, cert).value(), Some("C:\\nowhere\\new-cert.pem"), "the choice stays in its field");
    assert!(!stage.node(Role::TextInput, cert).is_disabled(), "nothing was sent for one of the two");
    assert!(!stage.says("Enter both the certificate and the private key"));
    // The other one is chosen too: the two are sent as one pair, and the core answers.
    pick(&mut stage, key, "C:\\nowhere\\new-key.pem");
    stage.frames_until("the core refuses the pair, and the fields show what is saved", |stage| {
        stage.node(Role::TextInput, cert).value().unwrap_or_default().is_empty() && stage.node(Role::TextInput, key).value().unwrap_or_default().is_empty()
    });

    // A number of the OBS page has its range; a color is # and six hexadecimal digits.
    let max = "Max messages";
    enter(&mut stage, max, "99");
    assert!(stage.says("Enter a whole number from 1 to 50."));
    assert_eq!(stage.app.config().read(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES), 14);
    enter(&mut stage, max, "20");
    stage.frames_until("the core saves the number", |stage| stage.app.config().read(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES) == 20);
    // A number with a point is not a whole number: it is refused, not saved as 15.
    enter(&mut stage, max, "1.5");
    assert!(stage.says("Enter a whole number from 1 to 50."));
    stage.frames(5);
    assert_eq!(stage.app.config().read(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES), 20);
    stage.key(Key::Escape);
    let color = "Font color (#RRGGBB)";
    enter(&mut stage, color, "red");
    assert!(stage.says("Enter the font color as # and six characters"));
    enter(&mut stage, color, "#12ab34");
    stage.frames_until("the core saves the color", |stage| stage.app.config().read(keys::OBS_BROWSER_SOURCE_FONT_COLOR) == "#12AB34");

    // Nothing here started a server.
    assert!(!stage.app.config().read(keys::WEBSOCKET_SERVER));
    assert!(!stage.app.config().read(keys::OBS_BROWSER_SOURCE));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Device page

#[test]
fn a_device_is_chosen_once_the_core_no_longer_chooses_it() {
    let _language = astarot_i18n::testing::use_language("en");
    // A PC with two microphones and two speakers; the core follows the system's default.
    let run = Run::start_with(|_, services| services.audio = Arc::new(support::TwoOfEach));
    run.ready();
    let mut stage = stage_on(&run, PageId::Device);
    let (auto, device) = ("Speaker device: Auto select", "Speaker device: Device");
    // The page asks for the speakers, the microphones and the host each on its own.
    stage.frames_until("the page has read both lists and the host", |stage| {
        stage.app.device.devices(Source::Speaker).len() == 2
            && stage.app.device.devices(Source::Mic).len() == 2
            && stage.node(Role::ComboBox, "Microphone device: Host/driver").value() == Some(support::AUDIO_SYSTEM)
    });
    assert_eq!(stage.node(Role::ComboBox, device).value(), Some("Speaker A"), "the system's default");
    // While the core chooses, the choice takes no change.
    assert_eq!(stage.node(Role::Switch, auto).toggled(), Some(Toggled::True));
    assert!(stage.node(Role::ComboBox, device).is_disabled());
    assert!(stage.node(Role::ComboBox, "Microphone device: Device").is_disabled());

    // Auto select off, with the keyboard: the speaker can be chosen, the microphone still not.
    stage.tab_to(Role::Switch, auto);
    stage.key(Key::Space);
    stage.frames_until("the core saves it", |stage| !stage.app.config().read(keys::AUTO_SPEAKER_SELECT));
    stage.frames_until("the choice takes a change", |stage| !stage.node(Role::ComboBox, device).is_disabled());
    assert!(stage.node(Role::ComboBox, "Microphone device: Device").is_disabled());
    stage.tab_to(Role::ComboBox, device);
    stage.key(Key::Down);
    stage.frames_until("the core saves the speaker", |stage| stage.app.config().read(keys::SELECTED_SPEAKER_DEVICE) == "Speaker B");
    stage.frames_until("the row is free again", |stage| !stage.node(Role::ComboBox, device).is_disabled());
    assert_eq!(stage.node(Role::ComboBox, device).value(), Some("Speaker B"));
    assert!(stage.app.config().read(keys::AUTO_MIC_SELECT), "the microphone's own switch is untouched");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_sensitivity_is_set_with_the_keyboard_and_a_volume_check_starts_only_on_a_press() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Device);
    stage.click(Role::Button, "More settings");
    let (mode, threshold, check) = ("Microphone sensitivity mode", "Microphone sensitivity", "Microphone sensitivity: Check volume");
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::ComboBox, mode).is_disabled());
    // Showing the page started no check, and asked the core for none.
    assert!(!stage.app.config().read(keys::ENABLE_CHECK_ENERGY_SEND) && !stage.app.config().read(keys::ENABLE_CHECK_ENERGY_RECEIVE));
    assert_eq!((stage.app.device.checks_sent(Source::Mic), stage.app.device.checks_sent(Source::Speaker)), (0, 0), "no start was sent");
    assert_eq!(stage.node(Role::Switch, check).toggled(), Some(Toggled::False));

    // The threshold: typed, kept within its range, and saved as a number on Enter.
    assert_eq!(stage.node(Role::TextInput, threshold).value(), Some("300"));
    stage.click(Role::TextInput, threshold);
    clear_field(&mut stage, threshold);
    // What is not a whole number is kept as typed and not sent, not read as another number.
    stage.type_text("4x50");
    assert_eq!(stage.node(Role::TextInput, threshold).value(), Some("4x50"));
    stage.key(Key::Enter);
    stage.frames(5);
    assert_eq!(stage.app.config().read(keys::MIC_THRESHOLD), 300, "4x50 is not sent as 450");
    clear_field(&mut stage, threshold);
    stage.type_text("450");
    assert_eq!(stage.app.config().read(keys::MIC_THRESHOLD), 300, "not saved while it is typed");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the threshold", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 450);
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, threshold).is_disabled());
    clear_field(&mut stage, threshold);
    stage.type_text("99999");
    stage.key(Key::Enter);
    stage.frames_until("the largest threshold is saved", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 2000);
    stage.frames_until("the field shows what was saved", |stage| stage.node(Role::TextInput, threshold).value() == Some("2000"));
    // The slider holds the same value: one step by the keyboard is saved at once.
    stage.tab_to(Role::Slider, threshold);
    stage.key(Key::Left);
    stage.frames_until("the step is saved", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 1999);
    assert_eq!(stage.app.config().read(keys::SPEAKER_THRESHOLD), 300, "the speaker's is its own");

    // A threshold typed and not saved when another page is chosen: saved as the page goes.
    stage.frames_until("the field takes typing again", |stage| !stage.node(Role::TextInput, threshold).is_disabled());
    stage.click(Role::TextInput, threshold);
    clear_field(&mut stage, threshold);
    stage.type_text("120");
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::MIC_THRESHOLD) == 120);
    stage.app.frame.open_page(PageId::Device);
    stage.frames(3);

    // The mode: to automatic with the keyboard. The core then sets the threshold, and the
    // slider is gone.
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::ComboBox, mode).is_disabled());
    assert_eq!(stage.node(Role::ComboBox, mode).value(), Some("Manual"));
    stage.tab_to(Role::ComboBox, mode);
    stage.key(Key::Up);
    stage.frames_until("the core saves the mode", |stage| stage.app.config().read(keys::MIC_AUTOMATIC_THRESHOLD));
    assert!(!stage.app.config().read(keys::MIC_ENABLE_VAD));
    stage.frames_until("the slider is gone", |stage| stage.find(Role::Slider, threshold).is_none());
    assert!(stage.find(Role::Slider, "Speaker sensitivity").is_some());

    // The volume check: a press asks the core to start it. This PC has no microphone, so the
    // core answers that it does not run, and the page says so.
    assert_eq!(stage.app.device.checks_sent(Source::Mic), 0, "still none before the press");
    stage.tab_to(Role::Switch, check);
    stage.key(Key::Space);
    assert_eq!(stage.app.device.checks_sent(Source::Mic), 1, "the press sends one start");
    stage.frames_until("the core has answered", |stage| stage.says("Could not start the volume check."));
    assert_eq!(stage.node(Role::Switch, check).toggled(), Some(Toggled::False));
    assert!(!stage.app.device.is_checking(Source::Mic));
    assert!(!stage.says("Mute control failed"), "the route's report is its own");

    // A threshold typed and not saved is saved when another page with content is shown.
    stage.frames_until("the field takes typing", |stage| stage.find(Role::TextInput, "Speaker sensitivity").is_some_and(|field| !field.is_disabled()));
    stage.click(Role::TextInput, "Speaker sensitivity");
    clear_field(&mut stage, "Speaker sensitivity");
    stage.type_text("777");
    stage.app.frame.open_page(PageId::Appearance);
    stage.frames_until("the core saves the typed threshold", |stage| stage.app.config().read(keys::SPEAKER_THRESHOLD) == 777);
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Appearance page

#[test]
fn the_language_the_theme_and_the_reading_aids_are_saved_by_the_core() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Appearance);
    let theme_of = |stage: &Stage<Host>| stage.app.config().read(keys::THEME);
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::ComboBox, "Theme").is_disabled());

    // A preset, with the keyboard: the user's own colors stay as they are.
    let own = theme_of(&stage)["custom"].clone();
    assert_eq!(theme_of(&stage)["preset"], "dark_plum");
    stage.tab_to(Role::ComboBox, "Theme");
    stage.key(Key::Down);
    stage.frames_until("the core saves the theme", |stage| theme_of(stage)["preset"] == "midnight");
    assert_eq!(theme_of(&stage)["custom"], own);

    // The user's own theme: a color is typed, checked, and saved in lower case on Enter.
    run.link.backend().core().config().write(keys::THEME, serde_json::json!({ "preset": "custom", "custom": own.clone() })).expect("saved");
    stage.frames_until("the colors are shown", |stage| stage.find(Role::TextInput, "Accent").is_some_and(|field| !field.is_disabled()));
    stage.click(Role::TextInput, "Accent");
    clear_field(&mut stage, "Accent");
    stage.type_text("#12");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a color as # and six hex digits, such as #a47af5."));
    assert_eq!(theme_of(&stage)["custom"], own, "what is no color is not sent");
    clear_field(&mut stage, "Accent");
    stage.type_text("#3FC8C2");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the color", |stage| theme_of(stage)["custom"]["accent"] == "#3fc8c2");
    assert_eq!(theme_of(&stage)["preset"], "custom");
    assert_eq!(theme_of(&stage)["custom"]["base"], own["base"]);

    // The language: saved and applied immediately without requiring a restart.
    stage.frames_until("the rows are free again", |stage| !stage.node(Role::ComboBox, "UI language").is_disabled());
    stage.tab_to(Role::ComboBox, "UI language");
    stage.key(Key::Down);
    stage.frames_until("the saved language reaches the screen", |stage| {
        stage.app.config().read(keys::UI_LANGUAGE) == "ja" && stage.app.applied_language == "ja"
    });
    assert_eq!(astarot_i18n::language(), "ja", "UI language switches immediately");
    stage.frames_until("Japanese labels appear immediately", |stage| stage.find(Role::Button, "詳細設定").is_some());
    let restart_now = astarot_i18n::keys::config_page::common::restart_offer::RESTART_NOW.to_string();
    assert!(stage.find(Role::Button, &restart_now).is_none(), "no restart offer for UI language");

    // Behind "More settings": how the message box sends, and the reading aids.
    stage.click(Role::Button, "詳細設定");
    let send = astarot_i18n::keys::config_page::appearance::send_message_button_type::LABEL.to_string();
    stage.frames_until("the rows take a change", |stage| !stage.node(Role::ComboBox, &send).is_disabled());
    stage.tab_to(Role::ComboBox, &send);
    stage.key(Key::Down);
    stage.frames_until("the core saves how it sends", |stage| stage.app.config().read(keys::SEND_MESSAGE_BUTTON_TYPE) == "show_and_disable_enter_key");
    let hiragana = astarot_i18n::keys::config_page::others::convert_message_to_hiragana::LABEL.to_string();
    stage.tab_to(Role::Switch, &hiragana);
    stage.key(Key::Space);
    stage.frames_until("the core saves the reading aid", |stage| stage.app.config().read(keys::CONVERT_MESSAGE_TO_HIRAGANA));
    assert!(!stage.app.config().read(keys::CONVERT_MESSAGE_TO_ROMAJI));
    assert!(run.link.shutdown(TIMEOUT));
}

/// A family the core can find on this PC, as the overlay's font library finds it: none on a PC
/// without fonts. Read once: it reads every font's names.
fn installed_family() -> Option<&'static str> {
    use astarot_core::vr_overlay::fonts::FontLibrary;
    static FOUND: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let library = FontLibrary::new(Vec::new());
            library.family_names().into_iter().find(|name| library.has_family(name) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' '))
        })
        .as_deref()
}

/// A family name no PC has.
const NO_SUCH_FAMILY: &str = "No Such Family For The Test";

/// The caption font's choices in these tests: automatic, and a family of this PC (or, on a PC
/// without fonts, one that is not there).
fn caption_families() -> Vec<(String, String)> {
    let second = installed_family().unwrap_or(NO_SUCH_FAMILY).to_owned();
    vec![(String::new(), "Noto Sans JP".to_owned()), (second.clone(), second)]
}

#[test]
fn the_font_of_the_captions_is_chosen_on_the_captions_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Vr);
    let font = "Caption font";
    stage.frames_until("the row takes a change", |stage| !stage.node(Role::ComboBox, font).is_disabled());
    assert_eq!(stage.app.config().read(keys::OVERLAY_FONT_FAMILY), "");
    stage.tab_to(Role::ComboBox, font);
    stage.key(Key::Down);
    match installed_family() {
        // A family of this PC is saved. The fonts differ from PC to PC: the test takes one that
        // the core finds here.
        Some(family) => {
            stage.frames_until("the core saves the font", |stage| stage.app.config().read(keys::OVERLAY_FONT_FAMILY) == family);
            // Whether the core names languages no installed font can show depends on the fonts
            // of the PC (a CI runner has no CJK font): it is not checked here.
            stage.frames_until("the row is free again", |stage| !stage.node(Role::ComboBox, font).is_disabled());
        }
        // A PC without fonts: the family is refused, and why is said.
        None => {
            stage.frames_until("the core refuses the font", |stage| stage.says("That font is not installed on your PC."));
            assert_eq!(stage.app.config().read(keys::OVERLAY_FONT_FAMILY), "");
        }
    }
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Hotkeys page

/// The app's global keys as a stand-in: it records what it is asked, and refuses Ctrl+Alt+Q as
/// a key another program holds.
#[derive(Default)]
struct KeysOnRecord {
    desktop: Option<astarot_platform::hotkey::ShortcutStatus>,
    calls: std::sync::Mutex<Vec<String>>,
}

impl KeysOnRecord {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn forget(&self) {
        self.calls.lock().unwrap().clear();
    }
}

impl astarot_platform::hotkey::DesktopShortcuts for KeysOnRecord {
    fn replace(&self, bindings: Vec<(astarot_platform::HotkeyBinding, String)>) {
        let keys = bindings.into_iter().map(|(binding, label)| {
            assert!(!label.is_empty());
            format!("{} {}", binding.id.0, binding.accelerator)
        }).collect::<Vec<_>>();
        self.calls.lock().unwrap().push(keys.join(", "));
    }
    fn pause(&self) { self.calls.lock().unwrap().push("pause".into()); }
    fn status(&self) -> astarot_platform::hotkey::ShortcutStatus { self.desktop.clone().unwrap() }
    fn configure(&self) { self.calls.lock().unwrap().push("configure".into()); }
    fn retry(&self) { self.calls.lock().unwrap().push("retry".into()); }
}

impl astarot_platform::HotkeyService for KeysOnRecord {
    fn desktop(&self) -> Option<&dyn astarot_platform::hotkey::DesktopShortcuts> {
        self.desktop.as_ref().map(|_| self as _)
    }
    fn is_supported(&self) -> bool {
        true
    }
    fn register(&self, binding: astarot_platform::HotkeyBinding) -> Result<(), astarot_platform::HotkeyError> {
        self.calls.lock().unwrap().push(format!("register {} {}", binding.id.0, binding.accelerator));
        if binding.accelerator == "Ctrl+Alt+Q" {
            return Err(astarot_platform::HotkeyError::AlreadyRegistered(binding.accelerator));
        }
        Ok(())
    }
    fn unregister(&self, id: &astarot_platform::HotkeyId) -> Result<(), astarot_platform::HotkeyError> {
        self.calls.lock().unwrap().push(format!("unregister {}", id.0));
        Ok(())
    }
    fn unregister_all(&self) {
        self.calls.lock().unwrap().push("unregister_all".to_owned());
    }
}

/// Presses `key` with the modifiers, as the keyboard does while a row waits for keys.
fn press_keys(stage: &mut Stage<Host>, key: impl Into<cpui::KeyCode>, ctrl: bool, shift: bool, alt: bool) {
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods { cmd: false, ctrl, alt, shift }, key: key.into() });
    stage.frames(3);
}

fn saved_hotkey(stage: &Stage<Host>, action: &str) -> serde_json::Value {
    stage.app.config().hotkeys().hotkeys[action].clone()
}

#[test]
fn a_conflict_in_old_settings_does_not_discard_unrelated_desktop_shortcuts() {
    let service = KeysOnRecord {
        desktop: Some(astarot_platform::hotkey::ShortcutStatus::Empty),
        ..Default::default()
    };
    let saved = serde_json::json!({
        "stop_voice": ["Shift","Ctrl","+"],
        "talk_ai_stop": ["Ctrl","Shift","="],
        "talk_ai_end_turn": ["Ctrl","Enter"],
        "talk_ai_resume": ["Ctrl","R"]
    });
    let failed = astarot_ui::hotkeys_page::bind_saved_hotkeys(
        &service, &saved, &["stop_voice","talk_ai_stop","talk_ai_end_turn"]
    );
    assert_eq!(service.calls(), ["stop_voice Ctrl+Shift+=, talk_ai_end_turn Ctrl+Enter"]);
    assert!(matches!(failed.as_slice(), [(action, astarot_platform::HotkeyError::AlreadyRegistered(_))] if action == "talk_ai_stop"));
}

#[test]
fn desktop_hotkeys_show_actual_assignments_and_submit_one_batch_without_trials() {
    use astarot_platform::hotkey::ShortcutStatus;
    for (language, assigned, unassigned, configure) in [
        ("en", "Desktop shortcut: Meta+S", "No key assigned by the desktop", "Change desktop shortcuts"),
        ("ja", "デスクトップの割り当ては「Meta+S」です。", "デスクトップでの割り当てなし", "デスクトップのショートカットを変更"),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        let run = Run::start_with(|settings, _| {
            settings["UI_LANGUAGE"] = serde_json::json!(language);
            settings["HOTKEYS"] = serde_json::json!({"stop_voice":["Ctrl","S"], "toggle_voice_mute":["Ctrl","M"]});
        });
        run.ready();
        let mut stage = stage_on(&run, PageId::Translation);
        stage.app.keys = Arc::new(KeysOnRecord {
            desktop: Some(ShortcutStatus::Active {
                configurable: true,
                assigned: std::collections::HashMap::from([("stop_voice".into(), "Meta+S".into())]).into(),
            }),
            ..Default::default()
        });
        stage.target = cpui::Offscreen::new(620.0, 1200.0, 1.0).unwrap();
        stage.app.frame.open_page(PageId::Hotkeys);
        stage.frames(3);
        assert!(stage.says(assigned), "{language}");
        assert!(stage.says(unassigned), "{language}");
        stage.click(Role::Button, configure);
        assert_eq!(saved_hotkey(&stage,"stop_voice"),serde_json::json!(["Ctrl","S"]));
        if language == "en" {
            stage.click(Role::Button, "Stop speech: Ctrl + S");
            press_keys(&mut stage, 't', true, false, false);
            stage.frames_until("save preferred shortcut", |stage| saved_hotkey(stage,"stop_voice") == serde_json::json!(["Ctrl","T"]));
        }
        assert_eq!(stage.app.keys.calls(), ["pause","configure"]);
        stage.app.frame.open_page(PageId::Translation);
        stage.frames_until("submit one batch", |stage| stage.app.keys.calls().len() == 3);
        let key = if language == "en" { "T" } else { "S" };
        assert_eq!(stage.app.keys.calls()[2],format!("stop_voice Ctrl+{key}, toggle_voice_mute Ctrl+M, open_quick_chat Ctrl+Shift+Q"));
        assert!(run.link.shutdown(TIMEOUT));
    }
}

// CT-13 (docs/spec/contracts.md): the page identifies the action that kept the shortcut.
#[test]
fn quick_chat_names_the_action_that_already_uses_its_default() {
    for (language, more, reason) in [
        ("en", "More settings", "Ctrl+Shift+Q is already assigned to “Stop speech”."),
        ("ja", "詳細設定", "Ctrl+Shift+Qは「読み上げを停止」に割り当て済みです。"),
    ] {
        let _language = astarot_i18n::testing::use_language(language);
        let run = Run::start_with(|settings, _| {
            settings["UI_LANGUAGE"] = serde_json::json!(language);
            settings["HOTKEYS"] = serde_json::json!({"stop_voice": ["Shift", "Ctrl", "Q"]});
        });
        run.ready();
        let mut stage = stage_on(&run, PageId::Hotkeys);
        stage.target = cpui::Offscreen::new(620.0, 1200.0, 1.0).unwrap();
        stage.frames(3);
        stage.click(Role::Button, more);
        assert_eq!(saved_hotkey(&stage, "open_quick_chat"), serde_json::Value::Null);
        assert!(stage.says(reason), "{language}");
        assert!(run.link.shutdown(TIMEOUT));
    }
}

// CT-13 (docs/spec/contracts.md): pause shortcuts during recording and restore them on exit.
#[test]
fn a_hotkey_is_recorded_checked_and_saved_and_the_keys_are_paused_while_the_page_is_shown() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    // Shown, the page drops the hotkeys and changes no key.
    assert_eq!(stage.app.keys.calls(), ["unregister_all"]);
    assert!(stage.says("Hotkeys are paused while this page is open."));
    assert_eq!(saved_hotkey(&stage, "stop_voice"), serde_json::Value::Null);

    // The button waits for keys; the first key pressed with the modifiers held is taken.
    stage.click(Role::Button, "Stop speech: Not set");
    assert!(stage.says("Press the keys to use. Esc cancels."));
    assert_eq!(stage.focused(), Some((Role::Button, "Stop speech: Press a key combination".to_owned())));
    press_keys(&mut stage, 's', true, true, false);
    stage.frames_until("the core saves the keys", |stage| saved_hotkey(stage, "stop_voice") == serde_json::json!(["Ctrl", "Shift", "S"]));
    // The core saves the keys before it answers: the rows take the next press once it has.
    let mute_row = "Mute or unmute ASTAROT's audio output: Not set";
    stage.frames_until("the rows are free again", |stage| stage.find(Role::Button, mute_row).is_some_and(|row| !row.is_disabled()));
    assert!(stage.find(Role::Button, "Stop speech: Ctrl + Shift + S").is_some());
    // They were tried before they were saved, under an id of no action.
    assert!(stage.app.keys.calls().contains(&"register hotkeys_page.trial Ctrl+Shift+S".to_owned()), "{:?}", stage.app.keys.calls());

    // The same keys for another action are refused, in words, and nothing is sent.
    stage.click(Role::Button, "Mute or unmute ASTAROT's audio output: Not set");
    press_keys(&mut stage, 's', true, true, false);
    assert!(stage.says("The hotkey (Ctrl + Shift + S) for \"Mute or unmute ASTAROT's audio output\" cannot be registered because it is already in use elsewhere."));
    stage.frames(5);
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // The Quick Chat default participates in the same conflict check.
    stage.click(Role::Button, mute_row);
    press_keys(&mut stage, 'q', true, true, false);
    assert!(stage.says("The hotkey (Ctrl + Shift + Q) for \"Mute or unmute ASTAROT's audio output\" cannot be registered because it is already in use elsewhere."));
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // Keys another program holds are refused the same way.
    stage.click(Role::Button, "Mute or unmute ASTAROT's audio output: Not set");
    press_keys(&mut stage, 'q', true, false, true);
    assert!(stage.says("The hotkey (Ctrl + Alt + Q) for \"Mute or unmute ASTAROT's audio output\""));
    stage.frames(5);
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // Esc stops waiting: nothing is taken, and the row says its keys again.
    stage.click(Role::Button, "Mute or unmute ASTAROT's audio output: Not set");
    press_keys(&mut stage, cpui::Key::Escape, false, false, false);
    assert!(!stage.says("Press the keys to use."));
    press_keys(&mut stage, 'm', true, false, false);
    stage.frames(5);
    assert_eq!(saved_hotkey(&stage, "toggle_voice_mute"), serde_json::Value::Null);

    // A single key is taken too, and the keys of the switches are behind "More settings".
    stage.click(Role::Button, "More settings");
    stage.click(Role::Button, "Toggle Translation: Not set");
    press_keys(&mut stage, cpui::Key::F7, false, false, false);
    stage.frames_until("the core saves the key", |stage| saved_hotkey(stage, "toggle_translation") == serde_json::json!(["F7"]));
    stage.frames_until("the rows are free again", |stage| stage.find(Role::Button, "Clear shortcut: Stop speech").is_some_and(|button| !button.is_disabled()));

    // Clear removes the keys.
    stage.click(Role::Button, "Clear shortcut: Stop speech");
    stage.frames_until("the core clears the keys", |stage| saved_hotkey(stage, "stop_voice") == serde_json::Value::Null);
    assert!(stage.find(Role::Button, "Stop speech: Not set").is_some());

    // Another page shown: the saved keys are bound again, the cleared one not.
    stage.app.keys.forget();
    stage.app.frame.open_page(PageId::Translation);
    // The keys are bound again once the core has answered the change: that takes real time.
    stage.frames_until("the saved keys are bound again", |stage| {
        stage.app.keys.calls() == ["unregister_all", "register open_quick_chat Ctrl+Shift+Q", "register toggle_translation F7"]
    });
    // Shown again, the page drops them again, once.
    stage.app.keys.forget();
    stage.app.frame.open_page(PageId::Hotkeys);
    stage.frames_until("the page drops the keys", |stage| stage.app.keys.calls() == ["unregister_all"]);
    stage.frames(3);
    assert_eq!(stage.app.keys.calls(), ["unregister_all"]);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn keys_that_come_with_the_starting_keys_repeat_in_one_frame_are_taken() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    // Space on the row starts the wait; Space held repeats, and the keys pressed next come in
    // the same frame as a repeat of it.
    stage.tab_to(Role::Button, "Stop speech: Not set");
    // Space comes as a key and as a shortcut, as the keyboard gives it.
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods::default(), key: cpui::Key::Space.into() });
    stage.key(cpui::Key::Space);
    assert!(stage.says("Press the keys to use. Esc cancels."));
    // A frame of the repeat alone, as a shortcut and as a key that presses the button: the wait
    // goes on.
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods::default(), key: cpui::Key::Space.into() });
    stage.key(cpui::Key::Space);
    assert!(stage.says("Press the keys to use. Esc cancels."), "a repeat does not end the wait");
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods::default(), key: cpui::Key::Space.into() });
    stage.ctx.input.shortcuts.push(cpui::Shortcut { mods: cpui::Mods { cmd: false, ctrl: true, alt: false, shift: true }, key: 's'.into() });
    stage.frames_until("the core saves the keys after the repeat", |stage| saved_hotkey(stage, "stop_voice") == serde_json::json!(["Ctrl", "Shift", "S"]));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn keys_saved_where_they_cannot_be_bound_are_said_under_their_row() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Hotkeys);
    // Saved before, and held by another program: binding them on leaving fails.
    let config = run.link.backend().core().config();
    run.link.request(&endpoint::set_data("hotkeys"), Some(&serde_json::json!({ "stop_voice": ["Ctrl", "Alt", "Q"] })));
    eventually("the core saves the keys", || config.hotkeys().hotkeys["stop_voice"] == serde_json::json!(["Ctrl", "Alt", "Q"]));
    stage.app.frame.open_page(PageId::Translation);
    stage.frames(3);
    stage.app.frame.open_page(PageId::Hotkeys);
    stage.frames(3);
    assert!(stage.says("The hotkey (Ctrl + Alt + Q) for \"Stop speech\" is unavailable because it is in use by another application."));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Chat reading (OCR) page

#[test]
fn the_ocr_page_reads_its_status_and_saves_where_and_how_often_it_reads() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Ocr);

    // Shown, the page reads the readiness and what chat reading does; it starts nothing.
    stage.frames_until("the page has read the core", |stage| stage.app.ocr.readiness().is_some() && stage.app.ocr.capture().is_some());
    assert!(!stage.says("Checking chat reading status…"));
    assert!(stage.says("Chat reading is off."));
    assert_eq!(stage.app.ocr.capture().and_then(|capture| capture["active"].as_bool()), Some(false));
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // The language is chosen with the keyboard, and the readiness is read again for it.
    stage.tab_to(Role::ComboBox, "Source language");
    stage.key(Key::Down);
    stage.frames_until("the core saves the language", |stage| stage.app.config().read(keys::OCR_SOURCE_LANGUAGE) != "auto");
    let language = stage.app.config().read(keys::OCR_SOURCE_LANGUAGE);
    stage.frames_until("the readiness is of the new language", |stage| {
        stage.app.ocr.readiness().and_then(|readiness| readiness["language"].as_str().map(str::to_owned)) == Some(language.clone())
    });

    stage.click(Role::Button, "More settings");
    // The window name: an empty one is not sent, and the reason is said; one that is, is saved
    // trimmed on Enter.
    let name = "Window name";
    stage.frames_until("the field takes typing", |stage| !stage.node(Role::TextInput, name).is_disabled());
    stage.click(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.key(Key::Enter);
    assert!(stage.says("The window name is empty."));
    assert_eq!(stage.app.config().read(keys::OCR_WINDOW_TITLE), "VRChat");
    stage.type_text("  VRChat Beta ");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the name", |stage| stage.app.config().read(keys::OCR_WINDOW_TITLE) == "VRChat Beta");

    // A step of the keyboard on a slider is saved at once.
    stage.tab_to(Role::Slider, "Capture interval (ms)");
    stage.key(Key::Right);
    stage.frames_until("the core saves the interval", |stage| stage.app.config().read(keys::OCR_POLL_INTERVAL_MS) == 800);
    stage.tab_to(Role::Slider, "Minimum confidence");
    stage.key(Key::Left);
    stage.frames_until("the core saves the confidence", |stage| (stage.app.config().read(keys::OCR_MIN_CONFIDENCE) - 0.84).abs() < 1e-9);

    // Moving the left edge narrows the area, which stays inside the window.
    stage.tab_to(Role::Slider, "Desktop window reading area: Left (%)");
    stage.key(Key::Right);
    stage.frames_until("the core saves the area", |stage| stage.app.config().read(keys::OCR_CAPTURE_REGION)["x"].as_f64() == Some(0.01));
    assert_eq!(stage.app.config().read(keys::OCR_CAPTURE_REGION)["width"].as_f64(), Some(0.99));
    stage.frames_until("the area can be put back", |stage| !stage.node(Role::Button, "Use the whole window").is_disabled());
    stage.click(Role::Button, "Use the whole window");
    stage.frames_until("the core saves the whole window", |stage| stage.app.config().read(keys::OCR_CAPTURE_REGION)["x"].as_f64() == Some(0.0));

    // Another page chosen while a name is typed and not saved: it is saved as the page goes.
    stage.click(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.type_text("VRChat");
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves what was typed", |stage| stage.app.config().read(keys::OCR_WINDOW_TITLE) == "VRChat");
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Translation page

#[test]
fn the_translation_page_checks_what_is_typed_hides_keys_and_asks_for_a_non_commercial_license() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Translation);

    // Shown, the page reads what the core keeps; no server is checked and nothing is downloaded.
    stage.frames_until("the page has read the core", |stage| {
        stage.app.translation.connected(Server::LmStudio).is_some() && stage.app.translation.connected(Server::Ollama).is_some()
    });
    assert_eq!(stage.app.translation.connected(Server::LmStudio), Some(false));
    assert!(stage.says("LM Studio connection required"));
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // A key the core refuses by its form: the reason is said, nothing is saved, and the field
    // does not keep what was typed.
    let key = "Gemini API key";
    stage.frames_until("the field takes typing", |stage| !stage.node(Role::PasswordInput, key).is_disabled());
    stage.click(Role::PasswordInput, key);
    stage.type_text("too-short");
    stage.key(Key::Enter);
    stage.frames_until("the core refuses the key", |stage| stage.says("The Gemini API key is too short."));
    assert!(!stage.app.config().read(keys::AUTH_KEYS).has("Gemini_API"));
    assert!(!stage.says("too-short"), "what was typed is not shown");
    // The field itself is empty: a masked draft would not show either.
    assert_eq!(stage.node(Role::PasswordInput, key).value().unwrap_or_default(), "", "what was typed is not kept");
    assert!(stage.says("No key is saved. Paste the key and press Enter."));

    // An address without http:// is not sent, and Escape puts the saved one back.
    let url = "LM Studio URL";
    let saved_url = stage.app.config().translation().lmstudio_url;
    stage.click(Role::TextInput, url);
    clear_field(&mut stage, url);
    stage.type_text("localhost:1234");
    stage.key(Key::Enter);
    assert!(stage.says("Enter the address of the LM Studio server, starting with http:// or https://"));
    assert_eq!(stage.app.config().translation().lmstudio_url, saved_url);
    stage.key(Key::Escape);
    stage.frames(2);
    assert_eq!(stage.node(Role::TextInput, url).value(), Some(saved_url.as_str()));

    // The temperature, under "More settings": one out of range is not sent; one in range is
    // saved on Enter.
    // The page is long: the setting is reached as a search result reaches it, which opens the
    // fold and puts the keyboard on the field.
    let temperature = "Temperature";
    assert!(stage.app.frame.open_setting("translation.temperature"));
    stage.frames_until("the fold opens on the field", |stage| stage.focused() == Some((Role::TextInput, temperature.to_owned())));
    stage.type_text("3");
    stage.key(Key::Enter);
    assert!(stage.says("Enter a temperature from 0 to 2 with at most two decimal places"));
    assert_eq!(stage.app.config().translation().llm_temperature, "");
    clear_field(&mut stage, temperature);
    stage.type_text("0.3");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the temperature", |stage| stage.app.config().translation().llm_temperature == "0.3");

    // A model with a non-commercial license is used only after its license was agreed to.
    let config = run.link.backend().core().config();
    config
        .write(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT, serde_json::json!({ "m2m100_418M-ct2-int8": true, "nllb-200-distilled-600M-ct2-int8": true }))
        .expect("the models on this PC are set");
    let model = "Translation model";
    stage.frames_until("the model can be chosen", |stage| !stage.node(Role::ComboBox, model).is_disabled());
    // The page is long: the row is reached as a search result reaches it.
    assert!(stage.app.frame.open_setting("translation.model"));
    stage.frames_until("the keyboard is on the model", |stage| stage.focused() == Some((Role::ComboBox, model.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the license is asked for", |stage| stage.find(Role::Button, "Use this model").is_some());
    assert!(stage.node(Role::Button, "Use this model").is_disabled(), "not before the license is agreed to");
    stage.click(Role::Button, "Cancel");
    stage.frames(3);
    assert_eq!(stage.app.config().translation().weight_type, "m2m100_418M-ct2-int8", "nothing was sent");

    // The page is long: the row is reached as a search result reaches it.
    assert!(stage.app.frame.open_setting("translation.model"));
    stage.frames_until("the keyboard is on the model", |stage| stage.focused() == Some((Role::ComboBox, model.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the license is asked for again", |stage| stage.find(Role::Button, "Use this model").is_some());
    stage.click(Role::CheckBox, "I have read the license and will use this model only for non-commercial purposes.");
    stage.click(Role::Button, "Use this model");
    stage.frames_until("the core saves the model", |stage| stage.app.config().translation().weight_type == "nllb-200-distilled-600M-ct2-int8");
    assert!(stage.says("Non-commercial license (CC-BY-NC-4.0)"));
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Speech recognition page

#[test]
fn the_transcription_page_saves_the_word_filter_the_timeouts_the_address_and_the_engine() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Transcription);

    // Shown, the page asks no service and downloads nothing.
    let engine = "Transcription engine used for speech recognition";
    stage.frames_until("the engine can be chosen", |stage| !stage.node(Role::ComboBox, engine).is_disabled());
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // The word filter: Enter adds the words typed, split at commas and without the doubles; a
    // word's button removes it.
    let filter = "Mic input word filter";
    assert!(stage.app.frame.open_setting("transcription.mic_word_filter"));
    stage.frames_until("the keyboard is on the word filter", |stage| stage.focused() == Some((Role::TextInput, filter.to_owned())));
    stage.type_text(" spam , ham,spam");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the words", |stage| stage.app.config().transcription().mic_word_filter == ["spam", "ham"]);
    stage.frames_until("the field empties", |stage| stage.node(Role::TextInput, filter).value().unwrap_or_default().is_empty());
    // The buttons take a press again once the core has answered the change before.
    stage.frames_until("the word's button can be pressed", |stage| !stage.node(Role::Button, "Remove spam").is_disabled());
    // By the keyboard, back from the field to the word's button: a press by the pointer can
    // miss a button that the list moved meanwhile.
    for _ in 0..6 {
        if stage.focused() == Some((Role::Button, "Remove spam".to_owned())) {
            break;
        }
        stage.ctx.input.shift = true;
        stage.ctx.input.keys.push(Key::Tab);
        stage.frames(1);
        stage.ctx.input.shift = false;
        stage.frames(2);
    }
    assert_eq!(stage.focused(), Some((Role::Button, "Remove spam".to_owned())));
    stage.key(Key::Space);
    stage.frames_until("the core removes the word", |stage| stage.app.config().transcription().mic_word_filter == ["ham"]);

    // A record timeout longer than the phrase timeout is not sent; once the phrase timeout is
    // longer, it is.
    let record = "Mic input record timeout";
    let phrase = "Mic input phrase timeout";
    assert_eq!((stage.app.config().transcription().mic_record_timeout, stage.app.config().transcription().mic_phrase_timeout), (3, 3));
    assert!(stage.app.frame.open_setting("transcription.mic_record_timeout"));
    stage.frames_until("the keyboard is on the record timeout", |stage| stage.focused() == Some((Role::ComboBox, record.to_owned())));
    stage.key(Key::Down);
    assert!(stage.says("The record timeout cannot be longer than the phrase timeout."));
    assert_eq!(stage.app.config().transcription().mic_record_timeout, 3, "nothing was sent");
    assert!(stage.app.frame.open_setting("transcription.mic_phrase_timeout"));
    stage.frames_until("the keyboard is on the phrase timeout", |stage| stage.focused() == Some((Role::ComboBox, phrase.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the phrase timeout", |stage| stage.app.config().transcription().mic_phrase_timeout == 4);
    assert!(stage.app.frame.open_setting("transcription.mic_record_timeout"));
    stage.frames_until("the keyboard is on the record timeout again", |stage| stage.focused() == Some((Role::ComboBox, record.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the record timeout", |stage| stage.app.config().transcription().mic_record_timeout == 4);

    // One's own server: an address the core refuses is said, a good one is saved.
    let url = "Custom Whisper server URL";
    assert!(stage.app.frame.open_setting("transcription.custom_whisper_url"));
    stage.frames_until("the keyboard is on the address", |stage| stage.focused() == Some((Role::TextInput, url.to_owned())));
    stage.type_text("ftp://example.com");
    stage.key(Key::Enter);
    stage.frames_until("the core refuses the address", |stage| stage.says("The URL is invalid or the server could not be reached."));
    assert_eq!(stage.app.config().transcription().custom_url, "", "the address was not saved");
    assert!(stage.app.frame.open_setting("transcription.custom_whisper_url"));
    stage.frames_until("the keyboard is on the address again", |stage| stage.focused() == Some((Role::TextInput, url.to_owned())));
    clear_field(&mut stage, url);
    stage.type_text("http://127.0.0.1:8000/v1");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the address", |stage| stage.app.config().transcription().custom_url == "http://127.0.0.1:8000/v1");

    // The engine is chosen among the ones the core says it can use; the others are listed with
    // what they need.
    let config = run.link.backend().core().config();
    assert_eq!(config.transcription().engine, None, "none is chosen in a new profile");
    assert!(stage.says("Groq Whisper: Register its API key"));
    config.write(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS, serde_json::json!({ "Deepgram": true })).expect("the usable engines are set");
    assert!(stage.app.frame.open_setting("transcription.engine"));
    stage.frames_until("the keyboard is on the engine", |stage| stage.focused() == Some((Role::ComboBox, engine.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the engine", |stage| stage.app.config().transcription().engine.as_deref() == Some("Deepgram"));
    assert!(!stage.app.transcription.engine_not_chosen());
    assert!(!stage.says("Deepgram: Register its API key"), "a usable engine is not listed as one that needs something");
    drop(stage);
    let restarted = run.restart();
    let saved = restarted.link.backend().core().config().transcription();
    assert_eq!(saved.mic_word_filter, ["ham"]);
    assert_eq!((saved.mic_record_timeout, saved.mic_phrase_timeout), (4, 4));
    assert_eq!(saved.custom_url, "http://127.0.0.1:8000/v1");
    assert_eq!(saved.engine.as_deref(), Some("Deepgram"));
}
// ------------------------------------------------------------------------- the TTS page

#[test]
fn the_tts_page_saves_what_is_read_the_voice_the_engine_and_the_monitor() {
    let _language = astarot_i18n::testing::use_language("en");
    // VOICEVOX is looked for on a server of the test's own, not at its usual port of this PC:
    // it counts the connections and closes each at once.
    let engine_server = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let engine_url = format!("http://{}", engine_server.local_addr().expect("its address"));
    let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&reached);
    std::thread::spawn(move || {
        for stream in engine_server.incoming().flatten() {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            drop(stream);
        }
    });
    let run = Run::start_with(move |settings, _| settings["VOICE_SETTINGS"]["voicevox_url"] = serde_json::json!(engine_url));
    run.ready();
    let mut stage = stage_on(&run, PageId::Tts);
    let voice = |stage: &Stage<Host>, field: &str| stage.app.config().get("VOICE_SETTINGS")[field].as_str().unwrap_or_default().to_owned();

    // Shown, the page reaches no engine and downloads nothing.
    let mode = "Chat voice";
    stage.frames_until("what is read can be chosen", |stage| !stage.node(Role::ComboBox, mode).is_disabled());
    assert!(stage.app.tts.engine_result().is_none(), "no engine was checked");
    let jobs = run.read("model_download_state");
    assert!(jobs["jobs"].as_object().is_none_or(serde_json::Map::is_empty), "no download was started: {jobs}");

    // What is read: chosen with the keyboard. With no output device on the external route the
    // core refuses it, and the refusal is said in its words.
    assert!(stage.app.frame.open_setting("tts.mode"));
    stage.frames_until("the keyboard is on what is read", |stage| stage.focused() == Some((Role::ComboBox, mode.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core refuses what is read", |stage| stage.says("The speech settings could not be saved. Choose an output and the server to use."));
    assert_eq!(voice(&stage, "mode"), "off", "nothing was saved");
    assert_eq!(stage.node(Role::ComboBox, mode).value(), Some("Off / silent send"), "the saved choice again");

    // A voice name is saved on Enter; an empty field is no reference recording.
    let name = "Multilingual voice name";
    assert!(stage.app.frame.open_setting("tts.multilingual_voice"));
    stage.frames_until("the keyboard is on the voice", |stage| stage.focused() == Some((Role::TextInput, name.to_owned())));
    clear_field(&mut stage, name);
    stage.type_text("aiden");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the voice", |stage| voice(stage, "multilingual_voice") == "aiden");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());
    assert!(stage.app.frame.open_setting("tts.multilingual_voice"));
    stage.frames_until("the keyboard is on the voice again", |stage| stage.focused() == Some((Role::TextInput, name.to_owned())));
    clear_field(&mut stage, name);
    stage.key(Key::Enter);
    stage.frames_until("the core saves no reference recording", |stage| voice(stage, "multilingual_voice") == "none");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());

    // Another engine: the voice of the one before is forgotten, and the chosen one is checked.
    let engine = "Engine that reads Japanese";
    assert!(stage.app.frame.open_setting("tts.engine"));
    stage.frames_until("the keyboard is on the engine", |stage| stage.focused() == Some((Role::ComboBox, engine.to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the engine", |stage| voice(stage, "japanese_engine") == "voicevox");
    assert_eq!(voice(&stage, "engine_voice_id"), "");
    stage.frames_until("the engine was checked", |stage| stage.app.tts.engine_result().is_some());
    assert_eq!(stage.app.tts.engine_result().expect("an answer")["engine"], "voicevox");
    assert!(reached.load(std::sync::atomic::Ordering::SeqCst) > 0, "the check went to the test's server");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());

    // The monitor, under "More settings": on, then a step of its volume by the keyboard.
    assert!(stage.app.frame.open_setting("tts.monitor"));
    stage.frames_until("the keyboard is on the monitor", |stage| stage.focused() == Some((Role::ComboBox, "Hear it on my speakers".to_owned())));
    stage.key(Key::Down);
    stage.frames_until("the core saves the monitor", |stage| voice(stage, "monitor") == "on");
    stage.frames_until("the rows are free again", |stage| !stage.app.tts.is_saving());
    assert!(stage.app.frame.open_setting("tts.monitor_volume"));
    stage.frames_until("the keyboard is on the volume", |stage| stage.focused() == Some((Role::Slider, "Monitor volume".to_owned())));
    stage.key(Key::Left);
    stage.frames_until("the core saves the volume", |stage| voice(stage, "monitor_volume") == "95");
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Saved phrases page

/// A WAV file of `ms` milliseconds of silence, 16-bit mono at 16 kHz.
fn silent_wav(path: &std::path::Path, ms: u32) {
    let samples = 16 * ms;
    let data = samples * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&16_000u32.to_le_bytes());
    bytes.extend_from_slice(&32_000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.resize(bytes.len() + data as usize, 0);
    std::fs::write(path, bytes).expect("the WAV file");
}

#[test]
fn a_phrase_is_saved_by_itself_and_its_audio_is_chosen_and_removed() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let config = run.link.backend().core().config();
    let id = run.link.request(&endpoint::set_data("experimental_features"), Some(&serde_json::json!({ "saved_phrases": true })));
    eventually("the feature is on", || run.link.take_reply(id).is_some());
    let mut stage = stage_on(&run, PageId::SavedPhrases);
    let phrases = |stage: &Stage<Host>| stage.app.config().read_json(keys::SAVED_PHRASES);

    // The hotkeys are paused while the page is shown, and each slot has its key's row.
    stage.frames(3);
    assert!(stage.app.hotkeys.is_paused());
    assert!(stage.find(Role::Button, "Key for saved phrase 8: Not set").is_some(), "{:?}", stage.labels(Role::Button));

    // A phrase, saved on Enter, by itself.
    stage.click(Role::TextInput, "Saved phrase 2");
    stage.type_text("Nice to meet you");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the phrase", |stage| phrases(stage)["saved_phrase_2"]["text"] == "Nice to meet you");
    assert_eq!(phrases(&stage)["saved_phrase_1"]["text"], "", "the other slots stay as they were");

    // Its audio: a WAV file chosen in the picker, of which the core keeps a copy.
    let dir = tempfile::tempdir().expect("tempdir");
    let wav = dir.path().join("hello.wav");
    silent_wav(&wav, 500);
    assert!(stage.says("No audio file. The phrase is read aloud."));
    stage.click(Role::Button, "Audio for saved phrase 2: Choose file");
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![wav.clone()]));
    // The frame that takes the pick asks the core to keep it; an exit waits for that answer
    // as it waits for the words, so the audio is in once nothing waits.
    stage.frames(1);
    eventually("the audio's change is answered", || !stage.app.saved_phrases.waits(&run.link));
    assert_eq!(phrases(&stage)["saved_phrase_2"]["audio"]["name"], "hello.wav", "nothing waited while the audio was taken in");
    stage.frames_until("the core keeps the audio", |stage| phrases(stage)["saved_phrase_2"]["audio"]["name"] == "hello.wav");
    stage.frames_until("the row says it plays", |stage| stage.says("hello.wav (0.5 s) plays instead of reading the phrase aloud."));
    std::fs::remove_file(&wav).expect("the chosen file is only read");

    // Removed: read aloud again.
    stage.click(Role::Button, "Remove the audio of saved phrase 2");
    stage.frames_until("the core removes the audio", |stage| phrases(stage)["saved_phrase_2"].get("audio").is_none_or(serde_json::Value::is_null));
    // Recording needs words: an empty slot cannot record. The page takes the removal's answer
    // in a frame after the core has saved it.
    stage.frames_until("the slot can record again", |stage| !stage.node(Role::Button, "Record the voice of saved phrase 2").is_disabled());
    assert!(stage.node(Role::Button, "Record the voice of saved phrase 1").is_disabled());

    // New words, and Record pressed before they are saved: the recording waits for the save.
    // The page left before then, the recording does not start, there or on coming back.
    stage.click(Role::TextInput, "Saved phrase 2");
    stage.key(Key::SelectAll);
    stage.type_text("See you");
    let b = stage.node(Role::Button, "Record the voice of saved phrase 2").bounds().expect("bounds");
    stage.ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
    stage.frames(1);
    // Pressed and released in one frame: the words are sent as the field loses the keyboard,
    // and Record waits for their save, which no frame has taken yet.
    (stage.ctx.input.pressed, stage.ctx.input.released, stage.ctx.input.down) = (true, true, false);
    stage.frames(1);
    stage.ctx.input.pointer = None;
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves the new words", |stage| phrases(stage)["saved_phrase_2"]["text"] == "See you");
    stage.app.frame.open_page(PageId::SavedPhrases);
    stage.frames(10);
    let recording = stage.app.saved_phrases.recording();
    assert_eq!((recording.slot, recording.failed.clone()), (None, None), "no recording was asked for");

    // Another page shown: the hotkeys are bound again.
    stage.app.frame.open_page(PageId::Translation);
    stage.frames(3);
    assert!(!stage.app.hotkeys.is_paused());
    let _ = config;
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the Experimental page

#[test]
fn a_feature_is_turned_on_and_the_avatar_links_names_are_checked_before_they_are_saved() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::config_page::experimental_features::items::avatar_parameters as avatar;
    let run = Run::start_with(|settings, _| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({ "talk_ai_proxy": true });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::ExperimentalFeatures);
    let features = |stage: &Stage<Host>| stage.app.config().read_json(keys::EXPERIMENTAL_FEATURES);

    let proxy = astarot_i18n::keys::config_page::experimental_features::items::talk_ai_proxy::LABEL.to_string();
    let talk = astarot_i18n::keys::config_page::experimental_features::items::talk_ai_conversation::LABEL.to_string();
    assert!(stage.find(Role::Switch, &proxy).is_none());
    assert!(stage.find(Role::Link, &talk).is_none());
    stage.click(Role::TextInput, "Search settings");
    stage.type_text("Talk AI");
    let results = stage.labels(Role::ListBoxOption);
    assert!(results.contains(&talk));
    assert!(!results.contains(&proxy));
    assert!(!results.contains(&astarot_i18n::keys::config_page::hotkeys::talk_ai_stop::LABEL.to_string()));
    stage.key(Key::Escape);
    stage.tab_to(Role::Switch, &talk);
    stage.key(Key::Space);
    stage.frames_until("Talk AI appears in the menu", |s| s.find(Role::Link, &talk).is_some());
    for enabled in [false, true] {
        stage.click(Role::Switch, &proxy);
        stage.frames_until("the core saves the proxy switch", |stage| features(stage)["talk_ai_proxy"] == enabled);
    }
    stage.click(Role::Switch, &talk);
    stage.frames_until("Talk AI disappears", |s| s.find(Role::Link, &talk).is_none() && s.find(Role::Switch, &proxy).is_none());
    assert!(!run.received().iter().any(|endpoint| endpoint.starts_with("/set/enable/talk_ai")));
    // Turning on the avatar link leaves the proxy setting alone.
    let link_switch = avatar::LABEL.to_string();
    stage.tab_to(Role::Switch, &link_switch);
    stage.key(Key::Space);
    stage.frames_until("the core saves the feature", |stage| features(stage)["avatar_parameters"] == serde_json::json!(true));
    assert_eq!(features(&stage)["saved_phrases"], serde_json::json!(false));
    assert_eq!(features(&stage)["talk_ai_proxy"], serde_json::json!(true));
    stage.frames_until("its parts show", |stage| stage.find(Role::Switch, &avatar::controls::LABEL.to_string()).is_some());

    // A part turned off: saved, and its names go.
    let controls = avatar::controls::LABEL.to_string();
    stage.click(Role::Switch, &controls);
    stage.frames_until("the core saves the part", |stage| stage.app.config().read_json(keys::AVATAR_PARAMETERS)["controls"] == serde_json::json!(false));
    stage.frames_until("its names go", |stage| stage.find(Role::TextInput, &avatar::names::toggle_tts::LABEL.to_string()).is_none());

    // A name the core would refuse is not sent, and why is said under it.
    let rvc = avatar::names::rvc::LABEL.to_string();
    stage.click(Role::TextInput, &rvc);
    stage.key(Key::SelectAll);
    stage.type_text("ASTAROT/Speaking");
    stage.key(Key::Enter);
    assert!(stage.says("Another value already uses this name."), "the speaking value has it");
    assert_eq!(stage.app.config().read_json(keys::AVATAR_PARAMETERS)["names"]["rvc"], serde_json::json!("ASTAROT/RVC"));

    // A good one is saved by itself, the other names as they were.
    stage.key(Key::SelectAll);
    stage.type_text("Mine/RVC");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the name", |stage| stage.app.config().read_json(keys::AVATAR_PARAMETERS)["names"]["rvc"] == serde_json::json!("Mine/RVC"));
    assert_eq!(stage.app.config().read_json(keys::AVATAR_PARAMETERS)["names"]["speaking"], serde_json::json!("ASTAROT/Speaking"));
    assert!(run.link.shutdown(TIMEOUT));
}
// ------------------------------------------------------------------------- the Voice changer page

#[test]
fn rvc_is_chosen_by_its_own_press_and_each_field_saves_by_itself() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::{voice, voice_ui};
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Rvc);
    let direct = |stage: &Stage<Host>| stage.app.config().read_json(keys::DIRECT_VOICE_SETTINGS);
    stage.frames_until("the state is read", |stage| !stage.says(&voice::INPUT_UNKNOWN.to_string()));
    // Showing the page started nothing.
    assert_eq!(run.read("direct_voice_state")["requested"], serde_json::json!(false));

    // A field saved before RVC is chosen keeps the mode as it was.
    let pitch = voice::VC_RVC_PITCH.to_string();
    stage.click(Role::TextInput, &pitch);
    stage.key(Key::SelectAll);
    stage.type_text("7");
    stage.key(Key::Enter);
    stage.frames_until("the core saves the pitch", |stage| direct(stage)["rvc_pitch"] == serde_json::json!(7));
    assert_ne!(direct(&stage)["mode"], serde_json::json!("converted"), "saving a field switches nothing");

    // A number out of range is not sent, and why is said.
    stage.frames_until("the fields take typing again", |stage| !stage.node(Role::TextInput, &pitch).is_disabled());
    stage.click(Role::TextInput, &pitch);
    stage.key(Key::SelectAll);
    stage.type_text("30");
    stage.key(Key::Enter);
    assert!(stage.says(&voice_ui::INVALID_RVC_NUMBERS.to_string()));
    assert_eq!(direct(&stage)["rvc_pitch"], serde_json::json!(7));
    stage.key(Key::Escape);

    // Choosing RVC: its own press.
    stage.click(Role::Button, &voice_ui::SELECT_RVC.to_string());
    stage.frames_until("the core saves converted RVC", |stage| direct(stage)["mode"] == serde_json::json!("converted") && direct(stage)["engine"] == serde_json::json!("rvc"));
    assert_eq!(direct(&stage)["rvc_pitch"], serde_json::json!(7), "the other fields stay");

    // A runtime folder picked: saved at once.
    stage.frames_until("the buttons take a press again", |stage| !stage.node(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME)).is_disabled());
    stage.click(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME));
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    let folder = tempfile::tempdir().expect("tempdir");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![folder.path().to_path_buf()]));
    stage.frames_until("the core saves the runtime", |stage| direct(stage)["rvc_runtime"].as_str() == Some(&*folder.path().to_string_lossy()));

    // Still no model: Start waits, and says for what; nothing was started.
    assert!(stage.node(Role::Button, &voice::INPUT_START.to_string()).is_disabled());
    assert_eq!(run.read("direct_voice_state")["requested"], serde_json::json!(false));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn rvc_a_change_kept_behind_another_is_sent_after_the_page_is_left() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::voice;
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Rvc);
    let direct = |stage: &Stage<Host>| stage.app.config().read_json(keys::DIRECT_VOICE_SETTINGS);
    stage.frames_until("the state is read", |stage| !stage.says(&voice::INPUT_UNKNOWN.to_string()));
    // A runtime folder and a model picked at once: the folder is sent, and the model is kept
    // until the folder's change is answered.
    let folder = tempfile::tempdir().expect("tempdir");
    let model = folder.path().join("voice.pth");
    stage.click(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME));
    let (runtime_key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the folder picker is asked for");
    stage.click(Role::Button, &format!("{}: Choose file", voice::VC_RVC_MODEL));
    let (model_key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the file picker is asked for");
    stage.app.dialogs.finish(&runtime_key, DialogOutcome::Picked(vec![folder.path().to_path_buf()]));
    stage.app.dialogs.finish(&model_key, DialogOutcome::Picked(vec![model.clone()]));
    stage.frames(1);
    assert!(stage.app.rvc.holds(), "the model waits behind the folder");
    // Another page is shown before the RVC page is drawn again: the model is still saved.
    stage.app.frame.open_page(PageId::Translation);
    stage.frames_until("the core saves the folder and the model", |stage| {
        direct(stage)["rvc_runtime"].as_str() == Some(&*folder.path().to_string_lossy()) && direct(stage)["rvc_model"].as_str() == Some(&*model.to_string_lossy())
    });
    assert!(!stage.app.rvc.holds());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn rvc_a_change_on_its_way_when_the_core_ends_is_not_waited_for() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::voice;
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Rvc);
    stage.frames_until("the state is read", |stage| !stage.says(&voice::INPUT_UNKNOWN.to_string()));
    // A runtime folder picked: it is sent in the frame that takes the pick, and the core ends
    // before a later frame takes the answer.
    stage.click(Role::Button, &format!("{}: Choose folder", voice::VC_RVC_RUNTIME));
    let (key, _) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).expect("the picker is asked for");
    let folder = tempfile::tempdir().expect("tempdir");
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec![folder.path().to_path_buf()]));
    stage.frames(1);
    assert!(run.link.shutdown(TIMEOUT));
    assert!(!run.link.is_ready());
    // At exit the page waits no longer than for the core to say how the change ended.
    let config = run.link.backend().core().config();
    eventually("the change is answered", || !stage.app.rvc.waits(config, &run.link));
}
// ------------------------------------------------------------------------- the rows' descriptions

/// With the core running the rows take the keyboard. On every page and in its "More settings",
/// each control whose keyboard focus opens its row's tooltip is described by the tooltip's words
/// (DESIGN.md: the words stay the control's accessible description): a screen reader says what
/// the tooltip shows.
#[test]
fn a_control_that_opens_its_rows_tooltip_is_described_by_its_words() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_ui::settings_frame::{PAGES, SETTINGS};
    let run = Run::start_with(|settings, _| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({ "saved_phrases": true, "talk_ai_conversation": true, "talk_ai_proxy": true, "avatar_parameters": true });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Translation);
    let mut described = 0;
    for spec in PAGES {
        // The page with its "More settings" open, as a search result inside the fold opens it.
        match SETTINGS.iter().find(|entry| entry.page == spec.id && entry.advanced) {
            Some(entry) => assert!(stage.app.frame.open_setting(entry.id), "{}", entry.id),
            None => stage.app.frame.open_page(spec.id),
        }
        // What the page asks the core is answered before Tab goes round: its rows take the
        // keyboard once they have read what they show.
        stage.frames(6);
        assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
        stage.frames(6);
        let mut first = None;
        for _ in 0..300 {
            stage.ctx.input.keys.push(Key::Tab);
            stage.frames(1);
            let tree = stage.ctx.accessibility();
            if first == Some(tree.focus) {
                break;
            }
            first.get_or_insert(tree.focus);
            // The row's own bubble carries its words as its value; CPUI's tooltips have none.
            let Some(shown) = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Tooltip).find_map(|(_, n)| n.value()) else {
                continue;
            };
            let (_, focused) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).expect("the focused node");
            assert!(
                focused.description().is_some_and(|said| said.contains(shown)),
                "{:?}: {:?} {:?} opens the tooltip {shown:?} but is described as {:?}",
                spec.id,
                focused.role(),
                focused.label(),
                focused.description()
            );
            described += 1;
        }
    }
    // Most rows with a description take the keyboard once the core is ready: far fewer would
    // mean that Tab no longer reaches them.
    assert!(described >= 80, "only {described} focused controls opened their row's tooltip");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_recognition_server_can_be_changed_by_keyboard_without_starting_a_download() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut stage = stage_on(&run, PageId::Transcription);
    assert!(stage.app.frame.open_setting("transcription.server"));
    stage.frames_until("the server has keyboard focus", |stage| {
        stage.focused() == Some((Role::ComboBox, "Speech recognition server".to_owned()))
    });
    let was_bundled = stage.app.config().read(keys::REALTIME_ASR_SETTINGS).bundled();
    stage.key(if was_bundled { Key::Down } else { Key::Up });
    stage.frames_until("the core saves the new server", |stage| {
        stage.app.config().read(keys::REALTIME_ASR_SETTINGS).bundled() != was_bundled
    });
    let received = run.received();
    assert!(received.iter().any(|line| line.contains("/set/data/realtime_asr_settings")), "{received:?}");
    assert!(!received.iter().any(|line| line.contains("start_model_download")), "{received:?}");
    assert!(run.read("model_download_state")["jobs"].as_object().is_none_or(serde_json::Map::is_empty));
}

#[test]
fn listening_can_clear_a_whitespace_only_override_with_the_keyboard() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = serde_json::json!("mic.gguf");
        next["profiles"]["asr"]["listening_model"] = serde_json::json!(" ");
        next
    });
    let path = || config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["listening_model"].clone();
    assert_eq!(path(), " ");
    let mut stage = stage_on(&run, PageId::Transcription);
    assert!(stage.app.frame.open_setting("transcription.listening_model"));
    stage.frames_until("Listening's model has focus", |stage| {
        stage.focused() == Some((Role::ComboBox, "Listening's model".to_owned()))
    });
    stage.key(Key::Up);
    stage.frames_until("Listening shares the mic model", |_| path() == "");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn listening_shows_why_it_cannot_share_an_unset_mic_model() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = serde_json::json!("  ");
        next["profiles"]["asr"]["listening_model"] = serde_json::json!("listening.gguf");
        next
    });
    let stage = stage_on(&run, PageId::Transcription);
    assert!(stage.node(Role::ComboBox, "Listening's model").is_disabled());
    assert!(stage.says("Choose a model for Mic input before sharing it with Listening."));
    assert!(run.link.shutdown(TIMEOUT));
}

// CT-42: two panels write the same endpoint. Each must take its own answer, and the
// refused panel must read the other panel's change even before the next periodic poll.
#[test]
fn a_refused_language_change_reads_back_the_other_panels_saved_target() {
    use astarot_ui::language_settings::LanguageSettings;

    let run = Run::start();
    run.ready();
    let link = &run.link;
    let now = Instant::now();
    let mut desktop = LanguageSettings::new();
    let mut other = LanguageSettings::new();
    let settle = |panel: &mut LanguageSettings| {
        eventually("the panel has fresh language choices", || {
            panel.poll(link, now);
            panel.is_fresh()
        });
        panel.view().expect("loaded")
    };
    let before = settle(&mut desktop);
    assert_eq!(settle(&mut other).targets, before.targets);
    assert!(!before.targets[1].1);

    // An unknown language keeps the old value, so exercise the core's refusal with
    // an incomplete slot instead. Only the second panel's cached snapshot is damaged.
    let mut targets = run.read("selected_target_languages");
    targets["1"]["1"].as_object_mut().unwrap().remove("enable");
    other.set_for_test("1", run.read("selected_your_languages"), targets, run.read("selected_translation_engines"), &[], &[]);

    // Leave the successful answer unread while the other panel handles its refusal.
    assert!(desktop.set_target_count(link, true));
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(other.set_target(link, 0, &before.yours));
    assert!(!other.set_preset(link, 1));
    let recovered = settle(&mut other);
    assert!(other.refusal().is_some());
    assert_eq!(recovered.targets[0], before.targets[0]);
    assert!(recovered.targets[1].1, "the second target was enabled on the other panel");
    assert_eq!(settle(&mut desktop).targets, recovered.targets);
    assert_eq!(desktop.refusal(), None);

    assert!(other.set_target_count(link, false));
    assert_eq!(settle(&mut other).targets, before.targets);
    assert_eq!(other.refusal(), None);
    let reopened = run.restart();
    assert_eq!(reopened.read("selected_target_languages")["1"]["2"]["enable"], false);
}

// CT-43: the same focus changes as the browser's autoSave test, through the native
// field and the running core. A rejected edit must not come back after a restart.
#[test]
fn the_window_name_saves_on_blur_and_a_refused_edit_does_not_survive_leaving() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let name = "Window name";
    // Opening the row by its setting id avoids clicking a moving disclosure
    // while the core fills in model readiness above it.
    let reveal = |stage: &mut Stage<Host>| {
        assert!(stage.app.frame.open_setting(astarot_ui::ocr_page::rows::WINDOW_TITLE));
        stage.frames_until("the field takes typing", |stage| {
            stage.find(Role::TextInput, name).is_some_and(|field| !field.is_disabled())
        });
    };
    let open = |run: &Run| {
        let mut stage = stage_on(run, PageId::Ocr);
        stage.frames_until("chat reading is ready", |stage| stage.app.ocr.readiness().is_some());
        reveal(&mut stage);
        stage
    };
    let mut stage = open(&run);
    stage.tab_to(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.type_text("VRChat Beta");
    stage.key(Key::Tab);
    // The core changes the saved value before its reply enables the field again.
    stage.frames_until("focus loss saves the name and the field accepts another edit", |stage| {
        stage.app.config().read(keys::OCR_WINDOW_TITLE) == "VRChat Beta" && !stage.node(Role::TextInput, name).is_disabled()
    });

    stage.tab_to(Role::TextInput, name);
    clear_field(&mut stage, name);
    stage.key(Key::Tab);
    stage.frames_until("the empty name is refused", |stage| stage.says("The window name is empty."));
    stage.app.frame.open_page(PageId::Translation);
    stage.frames(3);
    assert_eq!(stage.app.config().read(keys::OCR_WINDOW_TITLE), "VRChat Beta");
    assert!(stage.find(Role::TextInput, name).is_none());
    reveal(&mut stage);
    stage.frames_until("returning drops the rejected edit", |stage| {
        stage.node(Role::TextInput, name).value() == Some("VRChat Beta") && !stage.says("The window name is empty.")
    });
    drop(stage);

    let reopened = run.restart();
    let mut stage = open(&reopened);
    stage.frames_until("the saved value is on screen", |stage| stage.node(Role::TextInput, name).value() == Some("VRChat Beta"));
    assert!(!stage.says("The window name is empty."));
}

#[test]
fn microphone_caption_permission_is_local_and_keyboard_operable() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["REALTIME_ASR_SETTINGS"] = serde_json::json!({
            "server":"external", "base_url":"http://127.0.0.1:8080", "model":"local-test"
        });
    });
    run.ready();
    let mut stage = stage_on(&run, PageId::Transcription);
    let core = run.link.backend().core();
    assert!(!core.caption_permission().selected);
    stage.tab_to(Role::Button, "Allow for captions only");
    stage.key(Key::Space);
    stage.frames_until("permission saved", |_| core.caption_permission().approved);
    assert_eq!(run.read("realtime_asr_state")["mic"]["requested"], false);
    drop(stage);
    let run = run.restart();
    let mut stage = stage_on(&run, PageId::Transcription);
    let core = run.link.backend().core();
    assert!(core.caption_permission().approved);
    stage.tab_to(Role::Button, "Revoke and use direct recognition");
    stage.key(Key::Space);
    stage.frames_until("permission revoked", |_| !core.caption_permission().selected);
    assert_eq!(run.read("realtime_asr_state")["mic"]["requested"], false);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn microphone_caption_permission_can_be_repaired_from_the_keyboard() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["REALTIME_ASR_SETTINGS"] = serde_json::json!({
            "server":"external", "base_url":"http://127.0.0.1:8080", "model":"local-test"
        });
    });
    run.ready();
    let path = run.link.backend().core().config().environment().state_dir.join("mic-caption-worker.json");
    let mut run = run;
    for (allow, label) in [(true, "Allow for captions only"), (false, "Revoke and use direct recognition")] {
        std::fs::write(&path, b"{").unwrap();
        run = run.restart();
        let mut stage = stage_on(&run, PageId::Transcription);
        let core = run.link.backend().core();
        assert!(core.caption_permission().needs_repair);
        stage.tab_to(Role::Button, label);
        stage.key(Key::Space);
        stage.frames_until("permission repaired", |_| !core.caption_permission().needs_repair);
        assert_eq!(core.caption_permission().approved, allow);
        assert_eq!(run.read("realtime_asr_state")["mic"]["requested"], false);
    }
    assert!(run.link.shutdown(TIMEOUT));
}
