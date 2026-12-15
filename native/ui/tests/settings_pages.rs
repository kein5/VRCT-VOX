//! The pages of the settings, drawn off screen inside the frame with made-up answers of the
//! core: what each page says, in which order, what a search result leads to, and where Tab goes.
//!
//! No core runs here, so no row can be changed: the rows show the saved values and take no
//! press. What a press sends is covered against a running core in `native/app/tests`.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment as CoreEnvironment, Platform as CorePlatform, keys};
use astarot_i18n::keys::config_page::others as vrchat_text;
use astarot_platform::Platform;
use astarot_ui::SettingsApp;
use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SETTINGS, SettingsFrame};
use astarot_platform::{QueuedDialogs, RecordingUrlOpener, UpdateChannel, UpdateCheckResult, UpdateFetchProgress, UpdateFetchResult, UpdateInstallResult, UpdateMode, UpdateService};
use astarot_ui::about_page::AboutPage;
use astarot_ui::advanced_page::AdvancedPage;
use astarot_ui::appearance_page::AppearancePage;
use astarot_ui::device_page::{DevicePage, Source};
use astarot_ui::experimental_page::ExperimentalPage;
use astarot_ui::hotkeys_page::HotkeysPage;
use astarot_ui::rvc_page::RvcPage;
use astarot_ui::ocr_page::OcrPage;
use astarot_ui::transcription_page::TranscriptionPage;
use astarot_ui::translation_page::{Server, TranslationPage};
use astarot_ui::tts_page::TtsPage;
use astarot_ui::gpu_report::{CheckView, Phase};
use astarot_ui::captions_page::{CaptionsPage, SteamVr};
use astarot_ui::updater_page::{UpdateStatus, UpdaterPage};
use astarot_ui::vrchat_page::{OscReception, VrchatPage};
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::{FontConfig, SegalTheme};

fn open_config(dir: &Path) -> Arc<Config> {
    let env = CoreEnvironment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![CoreEnvironment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

/// Hosts the frame as the settings window does, with the pages under test.
struct Host {
    frame: SettingsFrame,
    config: Arc<Config>,
    theme: SegalTheme,
    vrchat: VrchatPage,
    captions: CaptionsPage,
    /// Whether the desktop captions are on, where the PC can show them, and what their switch
    /// was pressed for, in order: the realtime controller's part in the settings window.
    desktop: Option<bool>,
    desktop_toggles: Vec<bool>,
    updater_page: UpdaterPage,
    about: AboutPage,
    advanced: AdvancedPage,
    device: DevicePage,
    appearance: AppearancePage,
    hotkeys: HotkeysPage,
    ocr: OcrPage,
    translation: TranslationPage,
    transcription: TranscriptionPage,
    tts: TtsPage,
    rvc: RvcPage,
    experimental: ExperimentalPage,
    /// The models of one's own, and the uses the catalog lets them have.
    user_models: astarot_ui::user_models::UserModels,
    uses: Vec<astarot_ui::user_models::Use>,
    /// Whether a row asked for a restart.
    restart: bool,
    dialogs: QueuedDialogs,
    /// The app's updater: a stand-in that answers as it was told to.
    updater: Arc<dyn UpdateService>,
    urls: RecordingUrlOpener,
    /// The pages a row asked to open, in order.
    opened: Vec<PageId>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let config = Arc::clone(&self.config);
        let cx = FrameContext { theme: &theme, config: &config, core: None, width, in_scroll: false, absent_sections: &[], kept_pages: &[] };
        // As the settings window does on any page: what a check or a fetch found is taken.
        self.updater_page.poll(None, &config);
        let mut frame = std::mem::take(&mut self.frame);
        ui.column().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| match page.id() {
                PageId::Vrchat => self.opened.extend(self.vrchat.show(ui, &theme, page, &config, None)),
                PageId::Vr => {
                    self.captions.show(ui, &theme, page, &config, None, self.desktop, Instant::now());
                    if let Some(on) = self.captions.take_desktop_toggle() {
                        self.desktop_toggles.push(on);
                        self.desktop = Some(on);
                    }
                    let families = [(String::new(), "Noto Sans JP".to_owned()), ("Meiryo".to_owned(), "Meiryo".to_owned())];
                    self.appearance.show_caption_font(ui, &theme, page, &config, None, &families);
                }
                PageId::Appearance => {
                    self.restart |= self.appearance.show_look(ui, &theme, page, &config, None);
                    self.appearance.show_more(ui, &theme, page, &config, None);
                }
                PageId::Updater => self.updater_page.show(ui, &theme, page, &config, None, &self.updater, &self.urls),
                PageId::AboutVrct => self.about.show(ui, &theme, page, self.updater.current_version(), &self.urls),
                PageId::AdvancedSettings => {
                    self.advanced.show_head(ui, &theme, page, &config, None, &self.dialogs);
                    self.advanced.show_rest(ui, &theme, page, &config, None, &self.urls, &self.dialogs);
                    self.user_models.show(ui, &theme, page, &config, None, &self.uses, &self.dialogs, Instant::now());
                }
                PageId::Device => {
                    if let Some(open) = self.device.show(ui, &theme, page, &config, None) {
                        self.opened.push(open);
                    }
                }
                // A session with no global keys, as a Wayland session is for now.
                PageId::Hotkeys => self.hotkeys.show(ui, &theme, page, &config, None, &astarot_platform::NoopHotkeys),
                PageId::Ocr => self.ocr.show(ui, &theme, page, &config, None, &self.urls, Instant::now()),
                PageId::Translation => {
                    self.translation.show_local(ui, &theme, page, &config, None);
                    self.translation.show_rest(ui, &theme, page, &config, None, &self.urls, Instant::now());
                }
                PageId::Transcription => self.transcription.show(ui, &theme, page, &config, None, &self.urls, Instant::now()),
                PageId::Tts => {
                    self.tts.show_main(ui, &theme, page, &config, None);
                    self.tts.show_engines(ui, &theme, page, &config, None);
                    self.opened.extend(self.tts.show_rest(ui, &theme, page, &config, None, &self.urls, Instant::now()));
                }
                PageId::ExperimentalFeatures => self.opened.extend(self.experimental.show(ui, &theme, page, &config, None)),
                PageId::Rvc => self.opened.extend(self.rvc.show(ui, &theme, page, &config, None, &self.dialogs)),
                _ => page.pending(ui),
            });
        });
        self.frame = frame;
    }
}

/// An updater that answers as it is told to, at once and without a network.
struct FakeUpdater {
    mode: UpdateMode,
    kind: &'static str,
    check: UpdateCheckResult,
    fetch: UpdateFetchResult,
    install: UpdateInstallResult,
    /// The versions a fetch was asked for, in order.
    fetched: Arc<std::sync::Mutex<Vec<String>>>,
    /// The versions an install was asked for, in order.
    installed: Arc<std::sync::Mutex<Vec<String>>>,
}

impl FakeUpdater {
    /// A copy that fetches its updates, with version 9.9.9 out.
    fn installer() -> Self {
        Self {
            mode: UpdateMode::Install,
            kind: "windows_installer",
            check: UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: Some("https://github.com/kein5/astarot/releases/tag/v9.9.9".into()), installable: true },
            fetch: UpdateFetchResult::Verified { version: "9.9.9".into(), path: "ASTAROT_setup.exe".into() },
            install: UpdateInstallResult::Ready { version: "9.9.9".into() },
            fetched: Arc::default(),
            installed: Arc::default(),
        }
    }
}

impl UpdateService for FakeUpdater {
    fn current_version(&self) -> &str {
        "0.8.0"
    }
    fn can_self_update(&self) -> bool {
        false
    }
    fn check_for_update(&self, _: UpdateChannel) -> UpdateCheckResult {
        self.check.clone()
    }
    fn mode(&self) -> UpdateMode {
        self.mode.clone()
    }
    fn install_kind(&self) -> &str {
        self.kind
    }
    fn fetch_update(&self, _: UpdateChannel, version: &str, progress: &(dyn Fn(UpdateFetchProgress) + Sync), _: &std::sync::atomic::AtomicBool) -> UpdateFetchResult {
        self.fetched.lock().unwrap().push(version.to_owned());
        progress(UpdateFetchProgress { received: 50, total: Some(100) });
        self.fetch.clone()
    }
    fn install_update(&self, version: &str) -> UpdateInstallResult {
        self.installed.lock().unwrap().push(version.to_owned());
        self.install.clone()
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
    /// What the last press put on the clipboard.
    clipboard: Option<String>,
    _dir: tempfile::TempDir,
}

impl Stage {
    /// The settings on `page`, in a window high enough for the whole of it.
    fn on(page: PageId) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        let mut frame = SettingsFrame::new();
        frame.open_page(page);
        let app = Host { frame, config, theme, vrchat: VrchatPage::new(), captions: CaptionsPage::new(), desktop: None, desktop_toggles: Vec::new(), updater_page: UpdaterPage::new(), about: AboutPage::new(), advanced: AdvancedPage::new(), device: DevicePage::new(), appearance: AppearancePage::new(), hotkeys: HotkeysPage::new(), ocr: OcrPage::new(), translation: TranslationPage::new(), transcription: TranscriptionPage::new(), tts: TtsPage::new(), rvc: RvcPage::new(), experimental: ExperimentalPage::new(), user_models: astarot_ui::user_models::UserModels::new(), uses: Vec::new(), restart: false, dialogs: QueuedDialogs::new(), updater: Arc::new(FakeUpdater::installer()), urls: RecordingUrlOpener::default(), opened: Vec::new() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(900.0, 2800.0, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0, clipboard: None, _dir: dir };
        stage.frames(3);
        stage
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let output = self.ctx.frame(&mut self.target, &mut self.app);
            if output.clipboard.is_some() {
                self.clipboard = output.clipboard;
            }
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    fn click(&mut self, role: Role, label: &str) {
        let b = self.node(role, label).bounds().expect("bounds");
        let r = Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
        self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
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
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.labels(role)))
    }

    fn labels(&self, role: Role) -> Vec<String> {
        self.nodes().into_iter().filter(|(_, n)| n.role() == role).map(|(_, n)| n.label().unwrap_or_default().to_owned()).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    /// Opens the page's "More settings".
    fn open_more(&mut self) {
        self.click(Role::Button, "More settings");
    }
}

// ------------------------------------------------------------------------- the VRChat page

#[test]
fn the_vrchat_page_starts_with_whether_a_message_can_arrive() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    // Sending is on by default and nothing was answered yet: VRChat is being looked for.
    assert!(stage.says("Looking for VRChat…"));
    assert_eq!(stage.node(Role::Switch, "Send message to VRChat").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Switch, "Send only translated messages").toggled(), Some(Toggled::False));
    // Without a core no row takes a press: the saved value is shown, and nothing is sent.
    assert!(stage.node(Role::Switch, "Send message to VRChat").is_disabled());

    stage.app.vrchat.set_for_test(Some("not_found"), OscReception::default());
    stage.frames(3);
    assert!(stage.says("No VRChat with OSC enabled was found on your PC."));
    assert!(stage.says("set Options → OSC to Enabled"), "with the step that turns OSC on");
    stage.app.vrchat.set_for_test(Some("found"), OscReception::default());
    stage.frames(3);
    assert!(stage.says("VRChat with OSC enabled was found on your PC."));
    assert!(!stage.says("set Options → OSC to Enabled"));

    // What rules the check out is said in place of the answer, sending first.
    stage.app.config.write(keys::VRCHAT_PRESENCE_CHECK, false).expect("saved");
    stage.frames(3);
    assert!(stage.says("Checking for VRChat is off. Messages are still sent."));
    stage.app.config.write(keys::SEND_MESSAGE_TO_VRC, false).expect("saved");
    stage.frames(3);
    assert!(stage.says("Sending messages to VRChat is off."));
    assert_eq!(stage.node(Role::Switch, "Send message to VRChat").toggled(), Some(Toggled::False), "the row shows what is saved");
}

#[test]
fn the_rest_of_the_vrchat_page_is_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    let sync = vrchat_text::vrc_mic_mute_sync::LABEL.to_string();
    assert!(stage.find(Role::Switch, &sync).is_none(), "closed until asked for");
    stage.open_more();
    for (name, on) in [
        (vrchat_text::notification_vrc_sfx::LABEL, true),
        (vrchat_text::send_received_message_to_vrc::LABEL, false),
        (vrchat_text::vrc_mic_mute_sync::LABEL, false),
        (vrchat_text::vrchat_presence_check::LABEL, true),
    ] {
        let expected = if on { Toggled::True } else { Toggled::False };
        assert_eq!(stage.node(Role::Switch, &name.to_string()).toggled(), Some(expected), "{name:?}");
    }
    assert!(!stage.says("Not available while OSCQuery is off"), "nothing is said before the core has said");

    // While the core says OSC reception is not ready, the mute sync says why it cannot be used.
    stage.app.vrchat.set_for_test(None, OscReception { ready: Some(false), reason: Some("turned_off".into()) });
    stage.frames(3);
    assert!(stage.says("Not available while OSCQuery is off. Turn it on in Advanced settings."));
    assert!(stage.node(Role::Switch, &sync).is_disabled());

    // A refusal of a row is said under it.
    stage.app.vrchat.writes_mut().refuse_for_test("vrchat.notification_vrc_sfx", "The core said no.");
    stage.frames(3);
    assert!(stage.says("The core said no."));
}

#[test]
fn the_vrchat_page_leads_to_the_pages_that_set_the_rest() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    stage.open_more();
    // No way is shown before its page has what it leads to.
    assert!(!stage.says("Set on other pages"));
    assert!(stage.find(Role::Button, "Open Chat reading (OCR)").is_none());
    stage.app.vrchat.offer_way_to(PageId::Tts, true);
    stage.frames(3);
    assert!(stage.find(Role::Button, "Speech output: Choose the output").is_some());
    assert!(stage.find(Role::Button, "OSC destination: Change the destination").is_none(), "each page is said for itself");
    for page in [PageId::AdvancedSettings, PageId::Ocr] {
        stage.app.vrchat.offer_way_to(page, true);
    }
    stage.frames(3);
    // Each button says where it leads; its row says what is set there.
    stage.click(Role::Button, "OSC destination: Change the destination");
    stage.click(Role::Button, "Speech output: Choose the output");
    stage.click(Role::Button, "Open Chat reading (OCR)");
    assert_eq!(stage.app.opened, [PageId::AdvancedSettings, PageId::Tts, PageId::Ocr]);
}

#[test]
fn a_search_result_leads_into_the_vrchat_pages_fold() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Translation);
    // Every setting of the page is one the search finds, with the page's own words.
    let ids: Vec<&str> = SETTINGS.iter().filter(|entry| entry.page == PageId::Vrchat).map(|entry| entry.id).collect();
    assert_eq!(
        ids,
        [
            "vrchat.send_message_to_vrc",
            "vrchat.send_only_translated_messages",
            "vrchat.notification_vrc_sfx",
            "vrchat.send_received_message_to_vrc",
            "vrchat.vrc_mic_mute_sync",
            "vrchat.vrchat_presence_check",
            "vrchat.send_message_format",
            "vrchat.received_message_format",
        ]
    );
    // A result that is inside "More settings" opens the page and the fold around it.
    assert!(stage.app.frame.open_setting("vrchat.vrchat_presence_check"));
    stage.frames(4);
    assert_eq!(stage.app.frame.page(), PageId::Vrchat);
    assert!(stage.find(Role::Switch, "Check for VRChat on your PC").is_some(), "{:?}", stage.labels(Role::Switch));
    // Without a core the switch takes no keyboard, so the result lands on its section's head.
    stage.key(Key::Tab);
    assert!(stage.focused().is_some());
}

#[test]
fn a_message_format_shows_its_preview_and_its_texts() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    stage.open_more();
    assert!(stage.says("Message format (send)") && stage.says("Message format (received)"));
    // The preview of the default format: the original, then its translation on the next line.
    assert!(stage.says("Original + translation"));
    assert!(stage.says("Hello") && stage.says("こんにちは"));
    // The examples kept for later are behind their own fold, for the format that is sent:
    // not shown until it is opened.
    assert!(!stage.says("Translation only (multi-language)"));
    stage.click(Role::Button, "More examples (3)");
    assert!(stage.says("Translation only (multi-language)"));
    stage.click(Role::Button, "More examples (3)");
    assert!(!stage.says("Translation only (multi-language)"));

    // A line break is shown as it is typed. Both formats have the five texts; only the one
    // that is sent has the text between several translations.
    let fields = stage.labels(Role::TextInput);
    for name in ["Before the original", "After the original", "Between original and translation", "Before the translation", "After the translation"] {
        assert_eq!(fields.iter().filter(|field| field.as_str() == name).count(), 2, "{name}: {fields:?}");
    }
    assert_eq!(fields.iter().filter(|field| field.as_str() == "Between translations").count(), 1);
    let between = stage.node(Role::TextInput, "Between original and translation");
    assert_eq!(between.value(), Some("\\n"));
    // Without a core nothing can be changed.
    assert!(between.is_disabled());
    assert!(stage.node(Role::Button, "Swap the order (now Original first)").is_disabled());

    // The saved order shows in the button and in the order of the fields.
    let mut format = stage.app.config.read(keys::SEND_MESSAGE_FORMAT_PARTS);
    format.translation_first = true;
    format.message.prefix = "「".into();
    format.message.suffix = "」".into();
    stage.app.config.write(keys::SEND_MESSAGE_FORMAT_PARTS, format).expect("saved");
    stage.frames(3);
    assert!(stage.find(Role::Button, "Swap the order (now Translation first)").is_some(), "{:?}", stage.labels(Role::Button));
    assert!(stage.says("「Hello」"), "the preview follows what is saved");
    let fields = stage.labels(Role::TextInput);
    let at = |name: &str| fields.iter().position(|field| field == name).expect("the field");
    assert!(at("Before the translation") < at("Before the original"), "{fields:?}");
}

#[test]
fn a_pointer_of_the_settings_window_opens_its_page_at_either_height_of_the_window() {
    let _language = astarot_i18n::testing::use_language("en");
    // A window of the usual height, and one so low that the menu and the page scroll as one:
    // the settings window draws the page in another way for each.
    for height in [654.0, 380.0] {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        app.settings_frame_mut().open_page(PageId::Vrchat);
        // The way to chat reading is not offered yet in the app: shown here to use it.
        app.vrchat_page_mut().offer_way_to(PageId::Ocr, true);
        let mut target = Offscreen::new(870.0, height, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let start = Instant::now();
        let mut ms = 0;
        let mut frames = |ctx: &mut Context, app: &mut SettingsApp, count: u32| {
            for _ in 0..count {
                ms += 16;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let _ = ctx.frame(&mut target, app);
            }
        };
        frames(&mut ctx, &mut app, 3);
        // The way to chat reading at the foot of the page. Tab brings it into view, in the low
        // window by scrolling the whole frame; it is pressed where it is then.
        let button = |ctx: &Context| {
            let node = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("Open Chat reading (OCR)"))?.1;
            let b = node.bounds()?;
            (b.y0 >= 0.0 && b.y1 <= f64::from(height)).then(|| (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        };
        for _ in 0..120 {
            if button(&ctx).is_some() {
                break;
            }
            ctx.input.keys.push(Key::Tab);
            frames(&mut ctx, &mut app, 3);
        }
        let at = button(&ctx).unwrap_or_else(|| panic!("the button comes into view at height {height}"));
        ctx.input.pointer = Some(at);
        frames(&mut ctx, &mut app, 1);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        frames(&mut ctx, &mut app, 1);
        (ctx.input.released, ctx.input.down) = (true, false);
        frames(&mut ctx, &mut app, 1);
        ctx.input.pointer = None;
        frames(&mut ctx, &mut app, 4);
        assert_eq!(app.settings_frame().page(), PageId::Ocr, "at height {height}");
    }
}

// ------------------------------------------------------------------------- the "Captions and VR" page

#[test]
fn the_headsets_captions_and_the_vr_ui_are_at_the_head_of_the_page_in_vr() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    // A new profile is used in VR and on the desktop: nothing is kept away.
    for name in ["Show captions (single line)", "Show captions (multiple lines)", "Show the VR UI"] {
        assert_eq!(stage.node(Role::Switch, name).toggled(), Some(Toggled::False), "{name}");
    }
    // Where SteamVR cannot start the app, or before the core has said, its row is not shown.
    assert!(stage.find(Role::Switch, "Start with SteamVR").is_none());
    // The launcher is put back only while the VR UI is on.
    assert!(!stage.says("Reset the launcher position and size"));
    stage.app.config.write(keys::OVERLAY_VR_PANEL, true).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Show the VR UI").toggled(), Some(Toggled::True));
    assert!(stage.find(Role::Button, "Reset the launcher position and size: Reset to default").is_some(), "{:?}", stage.labels(Role::Button));

    // What SteamVR holds, and why it cannot be changed while SteamVR does not run.
    stage.app.captions.set_for_test(true, Some(SteamVr::Available { enabled: true }));
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Start with SteamVR").toggled(), Some(Toggled::True));
    stage.app.captions.set_for_test(true, Some(SteamVr::Unavailable { reason: "steamvr_not_running".into() }));
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Start with SteamVR").toggled(), Some(Toggled::False));
    assert!(stage.says("Start SteamVR to change this."));

    // Showing the translation only and voice typing are behind "More settings".
    assert!(stage.find(Role::Switch, "Voice typing mode").is_none());
    stage.open_more();
    assert_eq!(stage.node(Role::Switch, "Show only translated messages").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::Switch, "Voice typing mode").toggled(), Some(Toggled::False));
    assert!(!stage.says("Not used on the desktop"));
}

#[test]
fn on_the_desktop_alone_the_headsets_settings_are_kept_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    stage.app.config.write(keys::USAGE_ENVIRONMENT, "desktop".to_string()).expect("saved");
    stage.frames(3);
    let single = "Show captions (single line)";
    assert!(stage.find(Role::Switch, single).is_none(), "kept away until asked for");
    stage.open_more();
    assert!(stage.says("VR headset (SteamVR) · Not used on the desktop"));
    assert!(stage.find(Role::Switch, single).is_some());
    assert!(stage.find(Role::Switch, "Show the VR UI").is_some());

    // One of them on brings them back to the head of the page, whatever the use.
    stage.click(Role::Button, "More settings");
    assert!(stage.find(Role::Switch, single).is_none());
    stage.app.config.write(keys::OVERLAY_LARGE_LOG, true).expect("saved");
    stage.frames(3);
    assert!(stage.find(Role::Switch, single).is_some());
    assert_eq!(stage.node(Role::Switch, "Show captions (multiple lines)").toggled(), Some(Toggled::True));

    // A search result leads to them where they are: behind the fold, it opens the fold.
    stage.app.config.write(keys::OVERLAY_LARGE_LOG, false).expect("saved");
    stage.frames(3);
    assert!(stage.find(Role::Switch, single).is_none());
    assert!(stage.app.frame.open_setting("vr.overlay_small_log"));
    stage.frames(4);
    assert!(stage.find(Role::Switch, single).is_some(), "{:?}", stage.labels(Role::Switch));
}

#[test]
fn the_search_leaves_out_start_with_steamvr_where_steamvr_cannot_start_the_app() {
    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_config(dir.path());
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    // Before the first frame too, the search leads to no desktop caption row.
    assert!(!app.settings_frame_mut().open_setting("vr.desktop_overlay"));
    let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut app);
    }
    // No core has said that SteamVR can start the app, so the row is not drawn: a result
    // would lead nowhere, and there is none. The other rows of the page are found.
    assert!(!app.settings_frame_mut().open_setting("vr.steamvr_auto_launch"));
    // Without the realtime controller nothing can show desktop captions: their rows are not
    // drawn, and the search leads to none of them.
    for id in ["vr.desktop_overlay", "vr.desktop_overlay_position", "vr.desktop_overlay_opacity"] {
        assert!(!app.settings_frame_mut().open_setting(id), "{id}");
    }
    assert!(app.settings_frame_mut().open_setting("vr.overlay_small_log"));
    assert_eq!(app.settings_frame().page(), PageId::Vr);
}

#[test]
fn the_desktop_captions_switch_goes_to_the_realtime_controller_and_their_look_is_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    // Where the PC cannot show desktop captions, none of their rows is drawn.
    assert!(stage.find(Role::Switch, "Show captions on the desktop").is_none());
    stage.open_more();
    assert!(stage.find(Role::Slider, "Caption text size").is_none());
    stage.click(Role::Button, "More settings");

    // Where it can: the switch is at the head of the page while the app is used on the desktop.
    stage.app.desktop = Some(false);
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Show captions on the desktop").toggled(), Some(Toggled::False));
    assert!(stage.says("Clicks go through the caption to the window under it."));
    // Without a core it takes no press: the realtime controller is not asked.
    stage.click(Role::Switch, "Show captions on the desktop");
    assert!(stage.app.desktop_toggles.is_empty());

    // Their look is behind "More settings", with the saved values.
    assert!(stage.find(Role::Slider, "Caption text size").is_none());
    stage.open_more();
    assert!(stage.says("Where the captions appear"));
    assert!(stage.says("28 px"), "the saved size");
    assert!(stage.says("6 seconds"), "the saved display time");
    assert!(stage.says("60%"), "the saved darkness");
    for name in ["Caption text size", "Caption display duration", "Caption background darkness"] {
        assert!(stage.node(Role::Slider, name).is_disabled(), "{name}: no change without a core");
    }
    // Nothing the CPUI captions cannot do is offered.
    assert!(!stage.says("Hold Ctrl"));
    assert!(!stage.says("Reset the caption position and text size"));

    // Used in VR alone and off, the switch is kept behind "More settings" too.
    let mut stage = Stage::on(PageId::Vr);
    stage.app.config.write(keys::USAGE_ENVIRONMENT, "vr".to_string()).expect("saved");
    stage.app.desktop = Some(false);
    stage.frames(3);
    assert!(stage.find(Role::Switch, "Show captions on the desktop").is_none(), "{:?}", stage.labels(Role::Switch));
    stage.open_more();
    assert!(stage.find(Role::Switch, "Show captions on the desktop").is_some());
}

#[test]
fn the_look_of_the_headsets_captions_is_behind_more_settings() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    assert!(stage.find(Role::Slider, "Opacity").is_none(), "closed until asked for");
    stage.open_more();
    assert!(stage.says("Caption overlay position and look"));
    // The ten numbers of the look, each a slider named for what it sets, with the saved value.
    let sliders = stage.labels(Role::Slider);
    for name in [
        "X-axis (left-right)", "Y-axis (up-down)", "Z-axis (front-back)", "X-axis rotation", "Y-axis rotation", "Z-axis rotation",
        "Opacity", "UI scaling", "Display duration", "Fade-out duration",
    ] {
        assert!(sliders.iter().any(|slider| slider == name), "{name}: {sliders:?}");
    }
    assert!(stage.says("100%"), "the opacity and the size of a new profile");
    assert!(stage.says("5 seconds") && stage.says("2 seconds"));
    assert!(stage.says("0.00"));
    // Without a core nothing can be changed.
    assert!(stage.node(Role::Slider, "Opacity").is_disabled());

    // What is saved for the one-line overlay shows, and the other overlay has values of its own.
    let mut small = stage.app.config.read(keys::OVERLAY_SMALL_LOG_SETTINGS);
    small["opacity"] = serde_json::json!(0.35);
    small["y_rotation"] = serde_json::json!(-45.0);
    stage.app.config.write(keys::OVERLAY_SMALL_LOG_SETTINGS, small).expect("saved");
    stage.frames(3);
    assert!(stage.says("35%") && stage.says("-45°"));

    // The sample text can be sent only while an overlay is on, and the row says so.
    assert!(stage.says("Turn on the single-line or multi-line caption overlay above to send sample text."));
    let start = "Check how it looks: Send sample text to the caption overlay";
    assert!(stage.node(Role::Button, start).is_disabled());
    stage.app.config.write(keys::OVERLAY_SMALL_LOG, true).expect("saved");
    stage.frames(3);
    assert!(!stage.says("Turn on the single-line or multi-line caption overlay above"));
}

// ------------------------------------------------------------------------- the Updater page

impl Stage {
    /// Draws until the check or the fetch that runs has ended: it runs on a thread of its own.
    fn until_idle(&mut self) {
        for _ in 0..500 {
            self.frames(1);
            if !self.app.updater_page.is_busy() {
                self.frames(2);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the updater did not end");
    }

    /// Draws until the install that runs has ended. Whether it is ready, and the app is to
    /// restart: the page stays on it until the app ends.
    fn until_installed(&mut self) -> bool {
        for _ in 0..500 {
            self.frames(1);
            if self.app.updater_page.take_restart() {
                self.frames(2);
                return true;
            }
            if *self.app.updater_page.status() != UpdateStatus::Installing {
                self.frames(2);
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the install did not end");
    }

    /// Checks, and fetches the version found: its file is verified.
    fn fetch_the_offer(&mut self) {
        self.click(Role::Button, "Check for updates");
        self.until_idle();
        self.click(Role::Button, "Download 9.9.9 and check its signature");
        self.until_idle();
        assert_eq!(*self.app.updater_page.status(), UpdateStatus::Verified);
    }
}

#[test]
fn a_check_offers_the_newer_version_and_a_fetch_says_that_its_signature_holds() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let fetched = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { fetched: Arc::clone(&fetched), ..FakeUpdater::installer() });
    // The version that runs, and what an update does for this copy. Nothing was asked yet.
    assert!(stage.says("ASTAROT 0.8.0"));
    assert!(stage.says("New versions come from GitHub Releases and are installed after their signature is checked. Updating restarts ASTAROT."));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Idle);
    assert!(stage.find(Role::Button, "ASTAROT releases").is_some(), "every release, while no version was found");

    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 is available."));
    // The notes of the version found open in the browser.
    stage.click(Role::Button, "Release notes for 9.9.9");
    assert_eq!(stage.app.urls.opened(), ["https://github.com/kein5/astarot/releases/tag/v9.9.9"]);

    // The fetch starts with its own button, and ends on what it found.
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 was downloaded and its signature was verified."));
    assert!(!stage.says("not available yet"));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);
    // The version on the button is the one asked for.
    assert_eq!(*fetched.lock().unwrap(), ["9.9.9"]);
    assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_none(), "nothing more to fetch");
    // Where the file was kept, to find it.
    assert!(stage.says("Downloaded file:"));
    assert!(stage.says("ASTAROT_setup.exe"));

    // A fetch reads what is out again. When another version is out than the one on the
    // button, nothing is fetched: that version is offered, to be chosen again.
    let mut stage = Stage::on(PageId::Updater);
    let fetched = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { fetch: UpdateFetchResult::Changed { version: "9.9.10".into(), installable: true }, fetched: Arc::clone(&fetched), ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("Version 9.9.10 is out now"), "it says that the version changed");
    // It was asked for the version on the button, and answered that another one is out.
    assert_eq!(*fetched.lock().unwrap(), ["9.9.9"]);
    assert!(!stage.says("signature was verified"));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Available);
    assert!(stage.find(Role::Button, "Download 9.9.10 and check its signature").is_some());
    assert!(stage.find(Role::Button, "Release notes for 9.9.10").is_some());
}

#[test]
fn a_verified_update_is_installed_by_its_own_button_and_the_app_restarts() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let installed = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { installed: Arc::clone(&installed), ..FakeUpdater::installer() });
    // Nothing offers an install before a file was verified.
    assert!(stage.find(Role::Button, "Update to 9.9.9 and restart").is_none());
    stage.fetch_the_offer();
    // A fetch installs nothing by itself.
    assert!(installed.lock().unwrap().is_empty());
    assert!(!stage.app.updater_page.take_restart());

    stage.click(Role::Button, "Update to 9.9.9 and restart");
    assert!(stage.until_installed(), "the install is ready, and the app restarts");
    assert_eq!(*installed.lock().unwrap(), ["9.9.9"]);
    assert!(stage.says("Installing the update. ASTAROT restarts when it is done."));
    // Nothing else starts while the app restarts, and the restart is asked once.
    assert!(stage.node(Role::Button, "Check for updates").is_disabled());
    assert!(stage.find(Role::Button, "Update to 9.9.9 and restart").is_none());
    assert!(!stage.app.updater_page.take_restart());
}

#[test]
fn nothing_is_fetched_or_installed_while_a_change_of_the_channel_is_being_saved() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let installed = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater { installed: Arc::clone(&installed), ..FakeUpdater::installer() });
    let channel = UpdaterPage::CHANNEL_SETTING;
    let install = "Update to 9.9.9 and restart";

    // The stable channel's offer, being fetched while another channel is being saved: no.
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.app.updater_page.writes_for_test().hold_for_test(channel);
    stage.frames(2);
    assert!(stage.node(Role::Button, "Download 9.9.9 and check its signature").is_disabled());
    let updater = Arc::clone(&stage.app.updater);
    assert!(!stage.app.updater_page.fetch(&updater, UpdateChannel::Stable));
    // The change was refused: the stable channel's offer is the one to fetch, as before.
    stage.app.updater_page.writes_for_test().answer_for_test(channel, Some("refused"));
    stage.frames(2);
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);

    // Its file was verified, and another channel is being saved: it is not installed.
    stage.app.updater_page.writes_for_test().hold_for_test(channel);
    stage.frames(2);
    assert!(stage.node(Role::Button, install).is_disabled());
    stage.click(Role::Button, install);
    assert!(!stage.app.updater_page.install(&updater, None));
    stage.frames(2);
    assert!(installed.lock().unwrap().is_empty());
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Verified);

    // Saved: the file is the channel's before, and is no offer of the channel chosen now. The
    // channel chosen now is checked.
    stage.app.updater_page.writes_for_test().answer_for_test(channel, None);
    stage.app.config.write(keys::SELECTED_RELEASE_CHANNEL, "beta".to_owned()).expect("saved");
    stage.frames(2);
    assert!(stage.find(Role::Button, install).is_none());
    stage.until_idle();
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Available);
    assert!(stage.find(Role::Button, install).is_none());
    assert!(installed.lock().unwrap().is_empty());
}

#[test]
fn a_release_without_a_file_this_copy_installs_is_offered_to_get_from_its_page() {
    let _language = astarot_i18n::testing::use_language("en");
    let by_hand = "This version cannot be installed from this screen. Get it from its release page.";
    let fetch = "Download 9.9.9 and check its signature";

    // The check says so: no download, and the release page says where to get it.
    let mut stage = Stage::on(PageId::Updater);
    let fetched = Arc::new(std::sync::Mutex::new(Vec::new()));
    stage.app.updater = Arc::new(FakeUpdater {
        check: UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: Some("https://github.com/kein5/astarot/releases/tag/v9.9.9".into()), installable: false },
        fetched: Arc::clone(&fetched),
        ..FakeUpdater::installer()
    });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 is available."));
    assert!(stage.says(by_hand));
    assert!(stage.find(Role::Button, fetch).is_none());
    assert!(stage.find(Role::Button, "Release notes for 9.9.9").is_some());
    let updater = Arc::clone(&stage.app.updater);
    assert!(!stage.app.updater_page.fetch(&updater, UpdateChannel::Stable));
    assert!(fetched.lock().unwrap().is_empty());

    // The fetch finds out (an offer the core's check found): the same, and no failure.
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater { fetch: UpdateFetchResult::Failed { reason: "update_not_installable".into() }, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(!stage.says(by_hand));
    stage.click(Role::Button, fetch);
    stage.until_idle();
    assert!(stage.says(by_hand));
    assert!(stage.find(Role::Button, fetch).is_none());
    assert!(!stage.says("Could not"));

    // A fetch finds that another version is out, which has no file this copy installs: that
    // version is offered, to get by hand.
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater { fetch: UpdateFetchResult::Changed { version: "9.9.10".into(), installable: false }, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.click(Role::Button, fetch);
    stage.until_idle();
    assert!(stage.says("Version 9.9.10 is available."));
    assert!(stage.says(by_hand));
    assert!(stage.find(Role::Button, "Download 9.9.10 and check its signature").is_none());
    assert!(stage.find(Role::Button, "Release notes for 9.9.10").is_some());
}

#[test]
fn an_install_that_ends_while_no_frame_is_drawn_wakes_the_app_and_restarts_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater::installer());
    stage.fetch_the_offer();
    // Started from a frame, as its button does; then no frame is drawn (a minimized window).
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let wake: astarot_ui::updater_page::Wake = {
        let woken = Arc::clone(&woken);
        Arc::new(move || {
            woken.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })
    };
    let updater = Arc::clone(&stage.app.updater);
    assert!(stage.app.updater_page.install(&updater, Some(wake)));
    let until = Instant::now() + Duration::from_secs(10);
    while woken.load(std::sync::atomic::Ordering::SeqCst) == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1, "the install's end wakes the app");
    // What the app does when woken without a frame: it takes the end, and restarts once.
    stage.app.updater_page.poll_install();
    assert!(stage.app.updater_page.take_restart());
    assert!(!stage.app.updater_page.take_restart());
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Installing);
}

#[test]
fn an_install_that_fails_says_why_and_the_running_version_stays() {
    let _language = astarot_i18n::testing::use_language("en");
    for (reason, words, again) in [
        ("update_install_not_writable", "because the folder ASTAROT is in cannot be written to", "Update to 9.9.9 and restart"),
        ("update_install_holds_user_data", "also holds your settings or data", "Update to 9.9.9 and restart"),
        ("update_install_failed", "Could not install the update. The current version keeps working.", "Update to 9.9.9 and restart"),
        ("update_install_not_replaceable", "cannot replace a folder in one step", "Update to 9.9.9 and restart"),
        ("update_install_holds_other_files", "holds files or folders that are not part of the new version", "Update to 9.9.9 and restart"),
        // The file is gone from where the page showed it: it is fetched again.
        ("update_fetched_file_gone", "The downloaded file is no longer there. Download it again.", "Download 9.9.9 and check its signature"),
        // A file changed after its fetch is fetched again.
        ("update_signature_invalid", "The downloaded update's signature could not be verified", "Download 9.9.9 and check its signature"),
    ] {
        let mut stage = Stage::on(PageId::Updater);
        stage.app.updater = Arc::new(FakeUpdater { install: UpdateInstallResult::Failed { reason: reason.into() }, ..FakeUpdater::installer() });
        stage.fetch_the_offer();
        stage.click(Role::Button, "Update to 9.9.9 and restart");
        assert!(!stage.until_installed(), "{reason}: the app does not restart");
        assert!(stage.says(words), "{reason}");
        assert!(!stage.says("ASTAROT restarts when it is done"), "{reason}");
        assert!(stage.find(Role::Button, again).is_some(), "{reason}: it can be tried again");
        assert!(!stage.node(Role::Button, "Check for updates").is_disabled(), "{reason}");
    }
}

/// What only a new start of the app gets past is said for the rest of the run, and the same
/// install, which would fail the same way, is not offered again.
#[test]
fn an_install_that_needs_a_new_start_is_not_offered_again() {
    let _language = astarot_i18n::testing::use_language("en");
    for (reason, words) in [
        ("update_install_started_inside", "was started from a folder inside its own folder that the new version does not have"),
        ("update_install_replaced_meanwhile", "another ASTAROT started from the same place installed a version"),
    ] {
        let mut stage = Stage::on(PageId::Updater);
        stage.app.updater = Arc::new(FakeUpdater { install: UpdateInstallResult::Failed { reason: reason.into() }, ..FakeUpdater::installer() });
        stage.fetch_the_offer();
        stage.click(Role::Button, "Update to 9.9.9 and restart");
        assert!(!stage.until_installed(), "{reason}: the app does not restart");
        assert!(stage.says(words), "{reason}");
        assert!(stage.find(Role::Button, "Update to 9.9.9 and restart").is_none(), "{reason}: the same install is not offered again");
        assert!(!stage.node(Role::Button, "Check for updates").is_disabled(), "{reason}");
        // A check the user asks for meanwhile does not take the reason away, and what it
        // finds is not offered for download: its install would fail the same way.
        stage.click(Role::Button, "Check for updates");
        stage.until_idle();
        assert!(stage.says(words), "{reason}: still said after a check");
        assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_none(), "{reason}: nothing is offered for download");
    }
}

#[test]
fn a_fetch_that_fails_or_is_stopped_says_so_and_offers_the_version_again() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    let with_fetch = |fetch: UpdateFetchResult| -> Arc<dyn UpdateService> { Arc::new(FakeUpdater { fetch, ..FakeUpdater::installer() }) };

    stage.app.updater = with_fetch(UpdateFetchResult::Failed { reason: "update_signature_invalid".into() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("The downloaded update's signature could not be verified"));
    assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_some(), "it can be tried again");

    stage.app.updater = with_fetch(UpdateFetchResult::Cancelled);
    stage.click(Role::Button, "Download 9.9.9 and check its signature");
    stage.until_idle();
    assert!(stage.says("The download was stopped. Nothing was kept."));
    assert!(!stage.says("could not be verified"), "the failure before is no longer said");

    // Nothing newer, and a check that fails: each in its own words.
    stage.app.updater = Arc::new(FakeUpdater { check: UpdateCheckResult::UpToDate, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("You have the latest version."));
    // That nothing is newer is the stable channel's: another channel chosen has not been asked.
    stage.app.config.write(keys::SELECTED_RELEASE_CHANNEL, "beta".to_owned()).expect("saved");
    stage.until_idle();
    assert!(!stage.says("You have the latest version."));
    assert_eq!(*stage.app.updater_page.status(), UpdateStatus::Idle);
    stage.app.config.write(keys::SELECTED_RELEASE_CHANNEL, "stable".to_owned()).expect("saved");
    stage.app.updater = Arc::new(FakeUpdater { check: UpdateCheckResult::Unavailable { reason: "update_check_network".into() }, ..FakeUpdater::installer() });
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Could not check for updates. Check your network connection and try again later."));
}

#[test]
fn a_copy_that_does_not_fetch_its_updates_is_told_what_updates_it() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Updater);
    // The ZIP: it looks for updates, and the user gets the new version.
    stage.app.updater = Arc::new(FakeUpdater { mode: UpdateMode::Manual, kind: "windows_portable", ..FakeUpdater::installer() });
    stage.frames(3);
    assert!(stage.says("The ZIP version cannot update itself."));
    stage.click(Role::Button, "Check for updates");
    stage.until_idle();
    assert!(stage.says("Version 9.9.9 is available."));
    assert!(stage.find(Role::Button, "Download 9.9.9 and check its signature").is_none(), "nothing is fetched for it");
    assert!(stage.says("Update channel") && stage.says("Check for updates at start"));

    // A package manager's copy never looks: no check, and no settings of the check.
    let mut stage = Stage::on(PageId::Updater);
    stage.app.updater = Arc::new(FakeUpdater { mode: UpdateMode::PackageManager("deb".into()), kind: "package_manager", ..FakeUpdater::installer() });
    stage.frames(3);
    assert!(stage.says("installed by a package manager"));
    assert!(stage.find(Role::Button, "Check for updates").is_none());
    assert!(!stage.says("Update channel"));
}

// ------------------------------------------------------------------------- the About page

#[test]
fn the_about_page_says_what_the_app_is_and_opens_its_links() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AboutVrct);
    assert!(stage.says("Speech, Translation, Accessibility, Revoicing & OCR Toolkit"));
    assert!(stage.says("Version 0.8.0"));
    assert!(stage.says("an independent fork of VRCT"));
    assert!(stage.says("Original VRCT") && stage.says("VOICEVOX"));
    // In English the disclaimer is its own original: no fold repeats it.
    assert!(stage.says("not endorsed by VRChat"));
    assert!(stage.find(Role::Button, "English original").is_none());

    stage.click(Role::Button, "Licenses and notices");
    stage.click(Role::Button, "Original VRCT repository on GitHub");
    assert_eq!(stage.app.urls.opened(), ["https://github.com/kein5/astarot/blob/main/NOTICE.md", "https://github.com/misyaguziya/VRCT"]);
    // Under the link pressed last, its address and a button that copies it: the browser may
    // not have opened even when the system took the request.
    assert!(stage.says("https://github.com/misyaguziya/VRCT"));
    stage.click(Role::Button, "Copy the address");
    assert_eq!(stage.clipboard.as_deref(), Some("https://github.com/misyaguziya/VRCT"));
    assert!(stage.says("Copied."));
}

#[test]
fn in_another_language_the_disclaimer_keeps_its_english_original_under_a_fold() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::on(PageId::AboutVrct);
    assert!(!stage.says("not endorsed by VRChat"), "folded until asked for");
    let original = astarot_i18n::keys::config_page::about_vrct::VRCHAT_DISCLAIMER_ORIGINAL.to_string();
    stage.click(Role::Button, &original);
    assert!(stage.says("not endorsed by VRChat"));
    // The original VRCT's documentation is the Japanese one here.
    let documents = astarot_i18n::keys::config_page::about_vrct::image_links::PROJECT_LINK_DOCUMENTS.to_string();
    stage.click(Role::Button, &documents);
    assert_eq!(stage.app.urls.opened(), ["https://misyaguziya.github.io/VRCT-Docs/ja"]);
}
// ------------------------------------------------------------------------- the advanced page

/// A check of two devices that ran to its end, as the core reports it.
fn finished_check(report_text: &str) -> CheckView {
    let report = serde_json::json!({
        "devices": [{ "device": "cpu", "kind": "cpu", "name": "A CPU" }, { "device": "Vulkan0", "kind": "gpu", "name": "Radeon RX 7800 XT" }],
        "tts": { "runs": [{ "device": "cpu", "ok": true, "rtfx": 3.2 }, { "device": "Vulkan0", "ok": false, "error": "load_failed" }] },
        "asr": { "runs": [{ "device": "cpu", "ok": true, "rtfx": 8.0, "cer_to_cpu": 0.0 }, { "device": "Vulkan0", "ok": true, "rtfx": 20.5, "cer_to_cpu": 0.125 }] },
    });
    CheckView { phase: Phase::Idle, run: 1, step: None, outcome: Some("done".into()), error: None, report: Some(report), text: Some(report_text.to_owned()) }
}

#[test]
fn the_advanced_page_shows_what_is_saved_and_takes_no_change_without_a_core() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    // The message logs and where they go: the default folder while none was chosen.
    assert_eq!(stage.node(Role::Switch, "Auto save message logs").toggled(), Some(Toggled::False));
    let logs: String = stage.app.config.read(keys::PATH_LOGS);
    assert_eq!(stage.node(Role::TextInput, "Conversation log destination").value(), Some(logs.as_str()));
    // Where the settings are kept, as a path to read.
    let settings: String = stage.app.config.read(keys::PATH_CONFIG);
    assert!(stage.says(&settings));
    // Where OSC is sent, and the block length.
    assert_eq!(stage.node(Role::TextInput, "OSC IP address").value(), Some("127.0.0.1"));
    assert_eq!(stage.node(Role::TextInput, "OSC port").value(), Some("9000"));
    assert_eq!(stage.node(Role::Switch, "Use OSCQuery").toggled(), Some(Toggled::True));
    assert!(stage.says("They match VRChat's defaults"), "what the destination is for is said on the page");
    assert_eq!(stage.node(Role::ComboBox, "Conversion block length").value(), Some("Automatic"));
    assert!(stage.find(Role::Button, "Conversion block length: Time GPU again").is_some());
    assert_eq!(stage.node(Role::ComboBox, "Memory to leave for VRChat and the rest of the PC").value(), Some("4 GB"));

    // Without a core nothing takes a change: the saved values are shown, and nothing is sent.
    for (role, name) in [
        (Role::Switch, "Auto save message logs"),
        (Role::TextInput, "Conversation log destination"),
        (Role::Button, "Conversation log destination: Choose folder"),
        (Role::Button, "Conversation log destination: Reset to default"),
        (Role::Button, "Conversation log destination: Open conversation logs folder"),
        (Role::Button, "Open config file folder"),
        (Role::Button, "Run the check"),
        (Role::TextInput, "OSC IP address"),
        (Role::TextInput, "OSC port"),
        (Role::Switch, "Use OSCQuery"),
        (Role::ComboBox, "Conversion block length"),
        (Role::Button, "Conversion block length: Time GPU again"),
        (Role::ComboBox, "Memory to leave for VRChat and the rest of the PC"),
    ] {
        assert!(stage.node(role, name).is_disabled(), "{name}");
    }
    // What the check is, and that nothing is sent by itself, is said before the press.
    assert!(stage.says("Nothing is sent automatically"));
    assert!(stage.find(Role::Button, "Stop").is_none());
    assert!(stage.find(Role::Button, "Report on GitHub").is_none(), "no result before a check ran");

    // A saved folder and a saved length are shown as they are; a length the core would not
    // keep shows as Automatic.
    stage.app.config.write(keys::CONVERSATION_LOG_DIRECTORY, Some("D:\\logs".to_string())).expect("saved");
    stage.app.config.write(keys::RVC_BLOCK_MS, 60).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::TextInput, "Conversation log destination").value(), Some("D:\\logs"));
    assert_eq!(stage.node(Role::ComboBox, "Conversion block length").value(), Some("60 ms"));
    assert!(stage.find(Role::Button, "Conversion block length: Time GPU again").is_none());

    // The search finds the rows, each on this page.
    for id in ["advanced.auto_export_message_logs", "advanced.message_logs_destination", "advanced.open_config_filepath", "advanced.gpu_check", "advanced.osc_ip_address", "advanced.osc_port", "advanced.osc_query", "advanced.rvc_block_ms"] {
        let entry = SETTINGS.iter().find(|entry| entry.id == id).unwrap_or_else(|| panic!("{id} is not listed"));
        assert_eq!(entry.page, PageId::AdvancedSettings);
    }
}

#[test]
fn a_finished_gpu_check_shows_its_report_and_sends_nothing_by_itself() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    let report = "{\n  \"app_version\": \"0.8.0\"\n}";
    stage.app.advanced.gpu_mut().set_for_test(finished_check(report));
    stage.frames(3);
    // One line for each device, then all that would be sent.
    assert!(stage.says("CPU — Speech: Ran, 3.2× real time, Speech recognition: Ran, 8× real time, 0% different from the CPU"));
    assert!(stage.says("Radeon RX 7800 XT — Speech: Did not run (load_failed), Speech recognition: Ran, 20.5× real time, 13% different from the CPU"));
    assert!(stage.says("What gets sent (all of it)"));
    assert!(stage.says("\"app_version\": \"0.8.0\""));
    assert!(stage.says("with this text filled in"));
    assert!(stage.app.urls.opened().is_empty() && stage.clipboard.is_none(), "showing the result opens and copies nothing");

    // Copy puts the report on the clipboard, and says so.
    stage.click(Role::Button, "Copy");
    assert_eq!(stage.clipboard.as_deref(), Some(report));
    assert!(stage.find(Role::Button, "Copied").is_some());
    assert!(stage.app.urls.opened().is_empty());

    // Report on GitHub copies it too and opens the form with the report filled in.
    stage.clipboard = None;
    stage.click(Role::Button, "Report on GitHub");
    assert_eq!(stage.clipboard.as_deref(), Some(report));
    let opened = stage.app.urls.opened();
    assert_eq!(opened.len(), 1);
    assert!(opened[0].starts_with("https://github.com/kein5/astarot/issues/new?template=gpu_report.yml&title=GPU%20report%3A%20Radeon%20RX%207800%20XT&report=%7B%0A"), "{}", opened[0]);

    // A report too long for an address: the form alone is opened, and the page says to paste.
    let long = "x".repeat(8000);
    stage.app.advanced.gpu_mut().set_for_test(finished_check(&long));
    stage.frames(3);
    assert!(stage.says("paste it from the clipboard"));
    stage.click(Role::Button, "Report on GitHub");
    let opened = stage.app.urls.opened();
    assert_eq!(opened.last().map(String::as_str), Some("https://github.com/kein5/astarot/issues/new?template=gpu_report.yml&title=GPU%20report%3A%20Radeon%20RX%207800%20XT"));
    assert_eq!(stage.clipboard.as_deref(), Some(long.as_str()));

    // A report with a character the app's list of links rules out of an address (a backslash):
    // the form alone is opened, and the page says to paste.
    let with_backslash = "{ \"driver\": \"a\\\\b\" }";
    stage.app.advanced.gpu_mut().set_for_test(finished_check(with_backslash));
    stage.frames(3);
    assert!(stage.says("with this text filled in"));
    stage.click(Role::Button, "Report on GitHub");
    assert_eq!(stage.app.urls.opened().len(), 3);
    assert!(!stage.app.urls.opened()[2].contains("report="));
    assert!(stage.says("paste it from the clipboard"));
    assert!(!stage.says("The browser could not be opened"));

    // A check that was stopped or failed has no report: the page says how it ended.
    stage.app.advanced.gpu_mut().set_for_test(CheckView { outcome: Some("cancelled".into()), ..CheckView::default() });
    stage.frames(3);
    assert!(stage.says("Stopped before the end."));
    assert!(stage.find(Role::Button, "Report on GitHub").is_none());
    stage.app.advanced.gpu_mut().set_for_test(CheckView { outcome: Some("failed".into()), error: Some("gpu_check_no_speech_build".into()), ..CheckView::default() });
    stage.frames(3);
    assert!(stage.says("The bundled speech.cpp was not found. Reinstall the app."));
    // While one runs, its step is said and Stop is offered.
    stage.app.advanced.gpu_mut().set_for_test(CheckView { phase: Phase::Running, run: 2, step: Some("asr".into()), ..CheckView::default() });
    stage.frames(3);
    assert!(stage.says("Trying speech recognition…"));
    assert!(stage.find(Role::Button, "Stop").is_some());
}
#[test]
fn the_websocket_and_obs_rows_show_what_is_saved_and_hide_the_connection_key() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    assert_eq!(stage.node(Role::Switch, "Enable WebSocket server").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::TextInput, "WebSocket host (IPv4)").value(), Some("127.0.0.1"));
    assert_eq!(stage.node(Role::TextInput, "WebSocket port").value(), Some("2231"));
    assert_eq!(stage.node(Role::TextInput, "Certificate file").value().unwrap_or_default(), "");
    assert_eq!(stage.node(Role::Switch, "Enable OBS Browser Source").toggled(), Some(Toggled::False));
    for (name, value) in [("OBS port", "2232"), ("Max messages", "14"), ("Display duration (sec)", "60"), ("Fade-out duration (sec)", "12"), ("Font size (px)", "40"), ("Font color (#RRGGBB)", "#FFFFFF"), ("Outline thickness (px)", "3"), ("Outline color (#RRGGBB)", "#000000")] {
        let field = stage.node(Role::TextInput, name);
        assert_eq!(field.value(), Some(value), "{name}");
        assert!(field.is_disabled(), "{name}: nothing is typed without a core");
    }
    for name in ["Make a new connection key", "Choose file for \"Certificate file\"", "Choose file for \"Private key file\""] {
        assert!(stage.node(Role::Button, name).is_disabled(), "{name}");
    }

    // The URLs carry the connection key; the screen shows dots in its place.
    assert!(stage.says("ws://127.0.0.1:2231/?token=••••••••"));
    assert!(stage.says("http://127.0.0.1:2232/obs?token=••••••••"));
    assert!(!stage.says("test-token"));
    assert!(!stage.says("The OBS URL now includes a key."), "said only while the page is served");
    stage.click(Role::Button, "Copy the OBS URL");
    assert_eq!(stage.clipboard.as_deref(), Some("http://127.0.0.1:2232/obs?token=test-token"));
    assert!(stage.says("Copied"));

    // While the OBS page is served the WebSocket server cannot be turned off, and its row says so.
    assert!(!stage.says("Disable OBS Browser Source to change this"));
    stage.app.config.write(keys::OBS_BROWSER_SOURCE, true).expect("saved");
    stage.app.config.write(keys::WEBSOCKET_SERVER, true).expect("saved");
    stage.app.config.write(keys::WEBSOCKET_HOST, "192.168.1.20".to_string()).expect("saved");
    stage.frames(3);
    assert!(stage.says("Disable OBS Browser Source to change this"));
    assert!(stage.says("The OBS URL now includes a key."));
    // Beyond this PC the URLs are the encrypted ones.
    assert!(stage.says("wss://192.168.1.20:2231/?token=••••••••"));
    assert!(stage.says("https://192.168.1.20:2232/obs?token=••••••••"));
}
// ------------------------------------------------------------------------- the Device page

#[test]
fn the_device_page_shows_what_is_saved_and_opens_no_device_by_being_shown() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Device);
    // The microphone and the speaker: the core chooses them until that is turned off, and
    // nothing was found on a PC whose lists were not read.
    assert_eq!(stage.node(Role::Switch, "Microphone device: Auto select").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Switch, "Speaker device: Auto select").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Device").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Speaker device: Device").value(), Some("None found"));
    assert!(stage.find(Role::Button, "Realtime captions microphone: Change the microphone").is_none(), "recognition listens to this page's choice");

    // The lists as the core gives them, and a choice that is saved.
    stage.app.device.set_for_test(&["Windows WASAPI"], &[("mic-a", "Mic A"), ("mic-b", "Mic B")], &[("out-a", "Speaker A")], false, None);
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, "mic-b".to_string()).expect("saved");
    stage.frames(3);
    // The saved audio system is none of the list's here: it is shown as it is saved.
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Host/driver").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Device").value(), Some("Mic B"));

    // Raw internal IDs ("NoDevice" / "NoHost") returned by the core are shown as "None found",
    // never exposed as raw English identifiers.
    stage.app.device.set_for_test(&["NoHost"], &[("NoDevice", "NoDevice")], &[("NoDevice", "NoDevice")], false, None);
    stage.app.config.write(keys::SELECTED_MIC_HOST, "NoHost".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, "NoDevice".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_SPEAKER_DEVICE_ID, "NoDevice".to_string()).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Host/driver").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Microphone device: Device").value(), Some("None found"));
    assert_eq!(stage.node(Role::ComboBox, "Speaker device: Device").value(), Some("None found"));
    assert!(!stage.says("NoDevice"), "raw internal ID must not appear on screen");

    // Restore devices for the remaining assertions.
    stage.app.device.set_for_test(&["Windows WASAPI"], &[("mic-a", "Mic A"), ("mic-b", "Mic B")], &[("out-a", "Speaker A")], false, None);
    stage.app.config.write(keys::SELECTED_MIC_HOST, "NoHost".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_MIC_DEVICE_ID, "mic-b".to_string()).expect("saved");
    stage.app.config.write(keys::SELECTED_SPEAKER_DEVICE_ID, "out-a".to_string()).expect("saved");
    stage.frames(3);

    // Behind "More settings": the sensitivity, the volume check and the route.
    assert!(stage.find(Role::Switch, "Microphone sensitivity: Check volume").is_none(), "closed until asked for");
    stage.open_more();
    // By hand, by default: a slider and a field hold the threshold. VAD is no choice while it
    // cannot be used, and the page says what makes it one.
    assert_eq!(stage.node(Role::ComboBox, "Microphone sensitivity mode").value(), Some("Manual"));
    assert!(stage.says("VAD (auto): Needs a speech recognition server (speech.cpp)"));
    assert_eq!(stage.node(Role::TextInput, "Microphone sensitivity").value(), Some("300"));
    assert_eq!(stage.node(Role::Slider, "Speaker sensitivity").numeric_value(), Some(300.0));
    // No check runs: the meters are at nothing, and their switches are off.
    for (switch, meter) in [("Microphone sensitivity: Check volume", "Microphone level"), ("Speaker sensitivity: Check volume", "Speaker level")] {
        assert_eq!(stage.node(Role::Switch, switch).toggled(), Some(Toggled::False));
        assert_eq!(stage.node(Role::Meter, meter).numeric_value(), Some(0.0));
    }
    assert!(!stage.app.device.is_checking(Source::Mic) && !stage.app.device.is_checking(Source::Speaker));

    // Without a core nothing takes a change.
    for (role, name) in [
        (Role::Switch, "Microphone device: Auto select"),
        (Role::ComboBox, "Microphone device: Host/driver"),
        (Role::ComboBox, "Microphone device: Device"),
        (Role::Switch, "Speaker device: Auto select"),
        (Role::ComboBox, "Speaker device: Device"),
        (Role::ComboBox, "Microphone sensitivity mode"),
        (Role::Switch, "Microphone sensitivity: Check volume"),
        (Role::Slider, "Microphone sensitivity"),
        (Role::TextInput, "Microphone sensitivity"),
        (Role::ComboBox, "Speaker sensitivity mode"),
        (Role::Switch, "Speaker sensitivity: Check volume"),
        (Role::ComboBox, "Audio route"),
        (Role::Button, "Mute now"),
        (Role::Button, "Unmute"),
    ] {
        assert!(stage.node(role, name).is_disabled(), "{name}");
    }

    // A check that runs shows its level against the threshold's range.
    stage.app.device.set_check_for_test(Source::Mic, true, 640);
    stage.frames(3);
    assert_eq!(stage.node(Role::Switch, "Microphone sensitivity: Check volume").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::Meter, "Microphone level").numeric_value(), Some(640.0));
    assert_eq!(stage.node(Role::Meter, "Speaker level").numeric_value(), Some(0.0));

    // While the core sets the threshold, there is nothing to set here: the word says so.
    stage.app.config.write(keys::MIC_AUTOMATIC_THRESHOLD, true).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Microphone sensitivity mode").value(), Some("Auto"));
    assert!(stage.find(Role::Slider, "Microphone sensitivity").is_none());
    assert!(stage.find(Role::Slider, "Speaker sensitivity").is_some(), "the speaker's is its own");
    // VAD is a choice once it can be used, and a saved VAD switch then counts.
    stage.app.config.write(keys::SPEAKER_ENABLE_VAD, true).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Speaker sensitivity mode").value(), Some("Manual"), "saved, and not usable");
    stage.app.device.set_for_test(&["Windows WASAPI"], &[("mic-a", "Mic A"), ("mic-b", "Mic B")], &[("out-a", "Speaker A")], true, None);
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Speaker sensitivity mode").value(), Some("VAD (auto)"));
    assert!(!stage.says("VAD (auto): Needs a speech recognition server"));

    // The search finds the rows, each on this page.
    for id in ["device.mic_host_device", "device.speaker_device", "device.mic_sensitivity_mode", "device.mic_check_volume", "device.mic_threshold", "device.speaker_sensitivity_mode", "device.speaker_check_volume", "device.speaker_threshold", "device.voice_route", "device.voice_mute"] {
        let entry = SETTINGS.iter().find(|entry| entry.id == id).unwrap_or_else(|| panic!("{id} is not listed"));
        assert_eq!(entry.page, PageId::Device);
    }
}

#[test]
fn the_device_page_says_what_the_route_reports_and_leads_to_the_pages_that_set_the_rest() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Device);
    stage.open_more();
    // The route that is saved, and nothing of its mute before the core has reported it.
    assert_eq!(stage.node(Role::ComboBox, "Audio route").value(), Some("Existing external cable"));
    assert!(stage.says("This route is shared by TTS and direct voice."));
    assert!(!stage.says("Mute state not confirmed") && !stage.says("Muted"));

    // What the route reports: muted and confirmed, on a route that covers the output device.
    let route = serde_json::json!({ "phase": "muted", "observed_muted": true, "covers_direct": true, "managed": false });
    stage.app.device.set_for_test(&[], &[], &[], false, Some(route));
    stage.frames(3);
    assert!(stage.says("Muted"));
    assert!(stage.says("Mutes TTS, Talk AI's answer played into the virtual microphone and the voice sent to the selected output device."));
    // A failure of the route is said in the words of its code.
    let route = serde_json::json!({ "phase": "faulted", "error": "managed_setup_failed" });
    stage.app.device.set_for_test(&[], &[], &[], false, Some(route));
    stage.frames(3);
    assert!(stage.says("Mute control failed — silence is not confirmed"));

    // The mute sync is set on the VRChat page: the row leads there.
    stage.click(Role::Button, "VRC mic mute sync: Set up mute sync");
    assert_eq!(stage.app.opened, [PageId::Vrchat]);

    // The realtime captions listen to an input of their own: the page says which, and leads
    // to where it is chosen.
    let mut realtime = stage.app.config.read(keys::REALTIME_ASR_SETTINGS);
    realtime.mic.follow_devices = false;
    realtime.mic.follow_default = true;
    stage.app.config.write(keys::REALTIME_ASR_SETTINGS, realtime).expect("saved");
    stage.frames(3);
    assert!(stage.says("Speech recognition listens to: the system default input"));
    stage.click(Role::Button, "Realtime captions microphone: Change the microphone");
    assert_eq!(stage.app.opened, [PageId::Vrchat, PageId::Transcription]);
    assert!(stage.find(Role::Button, "Realtime captions listening: Change the output").is_none(), "the speaker's follows this page");
    // A speech recognition that runs elsewhere records this page's choice: no such row.
    stage.app.config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("Deepgram".to_string())).expect("saved");
    stage.frames(3);
    assert!(stage.find(Role::Button, "Realtime captions microphone: Change the microphone").is_none());
}
// ------------------------------------------------------------------------- the Appearance page

#[test]
fn the_appearance_page_shows_the_language_the_theme_and_how_messages_are_sent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Appearance);
    // The language of the screen and the theme, as they are saved.
    assert_eq!(stage.node(Role::ComboBox, "UI language").value(), Some("English"));
    assert_eq!(stage.node(Role::ComboBox, "Theme").value(), Some("Dark Plum"));
    assert!(stage.find(Role::TextInput, "Base").is_none(), "the user's own colors are shown with the custom theme only");
    let restart_now = astarot_i18n::keys::config_page::common::restart_offer::RESTART_NOW.to_string();
    assert!(stage.find(Role::Button, &restart_now).is_none(), "the screen is in the saved language");

    // Another language saved: switches at once with no restart offer.
    stage.app.config.write(keys::UI_LANGUAGE, "ja".to_string()).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "UI language").value(), Some("日本語"));
    assert!(stage.find(Role::Button, &restart_now).is_none(), "language switches without a restart");
    assert!(!stage.app.restart);

    // The user's own theme: its two colors, as they are saved.
    stage.app.config.write(keys::THEME, serde_json::json!({ "preset": "custom", "custom": { "base": "#14203a", "accent": "#6ea8fe" } })).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Theme").value(), Some("Custom"));
    assert_eq!(stage.node(Role::TextInput, "Base").value(), Some("#14203a"));
    assert_eq!(stage.node(Role::TextInput, "Accent").value(), Some("#6ea8fe"));
    // A preset this version does not know shows as the default one.
    stage.app.config.write(keys::THEME, serde_json::json!({ "preset": "neon", "custom": { "base": "#14203a", "accent": "#6ea8fe" } })).expect("saved");
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Theme").value(), Some("Dark Plum"));

    // Behind "More settings": how the message box sends, and the reading aids.
    assert!(stage.find(Role::ComboBox, "Send message button").is_none(), "closed until asked for");
    stage.open_more();
    assert_eq!(stage.node(Role::ComboBox, "Send message button").value(), Some("Show"));
    assert_eq!(stage.node(Role::Switch, "Show hiragana").toggled(), Some(Toggled::False));
    assert_eq!(stage.node(Role::Switch, "Show romaji").toggled(), Some(Toggled::False));
    // Without a core nothing takes a change.
    for (role, name) in [(Role::ComboBox, "UI language"), (Role::ComboBox, "Theme"), (Role::ComboBox, "Send message button"), (Role::Switch, "Show hiragana"), (Role::Switch, "Show romaji")] {
        assert!(stage.node(role, name).is_disabled(), "{name}");
    }
    for id in ["appearance.ui_language", "appearance.theme", "appearance.theme_base", "appearance.theme_accent", "appearance.send_message_button_type", "appearance.convert_message_to_hiragana", "appearance.convert_message_to_romaji"] {
        let entry = SETTINGS.iter().find(|entry| entry.id == id).unwrap_or_else(|| panic!("{id} is not listed"));
        assert_eq!(entry.page, PageId::Appearance);
    }
}

#[test]
fn the_captions_page_shows_the_font_of_the_captions_and_the_languages_no_font_can_show() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vr);
    assert_eq!(stage.node(Role::ComboBox, "Caption font").value(), Some("Automatic (the system's usual fonts)"));
    assert!(stage.node(Role::ComboBox, "Caption font").is_disabled(), "no core, no change");
    assert!(!stage.says("No installed font can show"));
    // A saved family the app does not list keeps its name.
    stage.app.config.write(keys::OVERLAY_FONT_FAMILY, "Noto Sans CJK JP".to_string()).expect("saved");
    stage.app.appearance.set_missing_for_test(&["Korean", "Thai"]);
    stage.frames(3);
    assert_eq!(stage.node(Role::ComboBox, "Caption font").value(), Some("Noto Sans CJK JP"));
    assert!(stage.says("No installed font can show Korean, Thai."));
    assert_eq!(SETTINGS.iter().find(|entry| entry.id == "vr.overlay_font_family").map(|entry| entry.page), Some(PageId::Vr));
}
#[test]
fn the_hotkeys_page_says_the_saved_keys_and_where_they_do_not_work() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Hotkeys);
    let mut saved = stage.app.config.hotkeys().hotkeys;
    saved["toggle_voice_mute"] = serde_json::json!(["Ctrl", "Shift", "M"]);
    stage.app.config.write(keys::HOTKEYS, saved).expect("hotkeys");
    stage.frames(3);
    assert!(stage.says("Hotkeys are paused while this page is open."));
    assert!(stage.says("Hotkeys do not work in this session yet. The keys you set here are saved."));
    // The two keys that stop and mute, each with its keys or "Not set", and a Clear button.
    let stop = stage.node(Role::Button, "Stop speech: Not set");
    assert!(stop.is_disabled(), "no core: nothing can be changed");
    assert!(stage.find(Role::Button, "Mute or unmute ASTAROT's audio output: Ctrl + Shift + M").is_some());
    assert!(stage.find(Role::Button, "Clear shortcut: Stop speech").is_some_and(|clear| clear.is_disabled()));
    // The keys of the window and the switches are behind "More settings".
    assert!(stage.find(Role::Button, "Toggle Translation: Not set").is_none());
    stage.click(Role::Button, "More settings");
    for name in [
        "Toggle ASTAROT visibility: Not set",
        "Toggle Translation: Not set",
        "Toggle Mic input: Not set",
        "Toggle Listening: Not set",
        "Toggle Text to speech (TTS): Not set",
        "Toggle Voice changer (RVC): Not set",
    ] {
        assert!(stage.find(Role::Button, name).is_some(), "{name}: {:?}", stage.labels(Role::Button));
    }
}
#[test]
fn talk_ai_resume_is_bound_and_shown_only_with_proxy_enabled() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Hotkeys);
    stage.click(Role::Button, "More settings");
    for (talk, proxy) in [(false, true), (true, false), (true, true), (false, true)] {
        let on = talk && proxy;
        stage.app.config.write_json(keys::EXPERIMENTAL_FEATURES, serde_json::json!({"talk_ai_conversation":talk, "talk_ai_proxy":proxy})).unwrap();
        stage.frames(3);
        assert_eq!(astarot_ui::hotkeys_page::served_actions(&stage.app.config).contains(&"talk_ai_stop"), talk);
        assert_eq!(stage.find(Role::Button, "End the Talk AI conversation: Not set").is_some(), talk);
        assert_eq!(astarot_ui::hotkeys_page::served_actions(&stage.app.config).contains(&"talk_ai_resume"), on);
        assert_eq!(stage.find(Role::Button, "Resume the proxy conversation: Not set").is_some(), on);
    }
}

// ------------------------------------------------------------------------- the Chat reading (OCR) page

/// The catalog as the core gives it: the two models chat reading uses, and one of another feature.
fn ocr_catalog() -> serde_json::Value {
    serde_json::json!({
        "catalog_version": "v1",
        "models": [
            { "id": "ppocrv6-small", "name": "PP-OCRv6 small", "target": "ocr", "total_bytes": 20_000_000u64, "license": "Apache-2.0" },
            { "id": "vrct-vox-chatbox", "name": "Chatbox detector", "target": "ocr", "total_bytes": 19_000_000u64, "license": "MIT" },
            { "id": "nllb", "name": "NLLB-200", "target": "translation", "total_bytes": 650_000_000u64, "license": "CC-BY-NC-4.0" },
        ],
    })
}

#[test]
fn the_ocr_page_says_what_keeps_chat_reading_off_and_lists_only_its_own_models() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Ocr);
    // Nothing was read yet: the status and the models say that they are being checked.
    assert!(stage.says("Checking chat reading status…"));
    assert!(stage.says("Recognition models"));
    assert_eq!(stage.node(Role::ComboBox, "Source language").value(), Some("Automatic (Japanese, English, Chinese and Latin scripts)"));
    assert!(stage.node(Role::ComboBox, "Source language").is_disabled(), "no core: nothing can be changed");

    stage.app.ocr.set_for_test(
        Some(serde_json::json!({
            "engine": true, "language_supported": true, "required_models": ["ppocrv6-small"], "missing_models": ["ppocrv6-small"],
            "detector_model": "vrct-vox-chatbox", "detector_installed": false, "capture": "ok", "window_title": "VRChat",
        })),
        Some(serde_json::json!({ "active": false, "state": "stopped", "available_sources": ["window", "vr"] })),
    );
    stage.app.ocr.downloads_mut().set_for_test(&ocr_catalog(), &serde_json::json!({}));
    stage.frames(3);
    assert!(stage.says("Chat reading is off. Download the recognition models below before turning on Chat reading (OCR)."));
    assert!(stage.says("Needed for the current source language"));
    // The model the language needs, with its license and size; not the models of other features.
    assert!(stage.says("PP-OCRv6 small"));
    assert!(!stage.says("NLLB-200"));
    assert!(!stage.says("Chatbox detector"), "the detector is under More settings");
    assert_eq!(stage.labels(Role::Button).iter().filter(|label| *label == "Review download (PP-OCRv6 small)").count(), 1);

    // The review only opens: nothing is downloaded before its consent.
    stage.click(Role::Button, "Review download (PP-OCRv6 small)");
    assert!(stage.says("PP-OCRv6 small · Apache-2.0"));
    assert!(stage.node(Role::Button, "Agree and download").is_disabled());
    stage.click(Role::Button, "Back");
    assert!(stage.find(Role::Button, "Agree and download").is_none());

    stage.open_more();
    // The detector's switch takes no press while its model is not on this PC.
    let detector = stage.node(Role::Switch, "Use the chatbox detector (recommended when installed)");
    assert_eq!(detector.toggled(), Some(Toggled::False));
    assert!(detector.is_disabled());
    assert!(stage.says("Not downloaded. Chat reading works without it"));
    assert!(stage.says("Chatbox detector") && stage.says("MIT · "), "its model, with its license and size");
    assert_eq!(stage.labels(Role::Button).iter().filter(|label| label.starts_with("Review download (")).count(), 2);
    // Both reading areas, since the headset can be read: whole, so neither can be put back.
    assert!(stage.says("On Windows, chat reading switches automatically"));
    assert_eq!(stage.node(Role::Slider, "Desktop window reading area: Left (%)").value(), Some("0%"));
    assert_eq!(stage.node(Role::Slider, "SteamVR headset reading area: Width (%)").value(), Some("100%"));
    assert!(stage.node(Role::Button, "Use the whole window").is_disabled());
    assert!(stage.node(Role::Button, "Use the whole headset view").is_disabled());
    assert_eq!(stage.node(Role::Switch, "Only read chatbox-style text").toggled(), Some(Toggled::True));
    assert_eq!(stage.node(Role::TextInput, "Window name").value(), Some("VRChat"));
    assert_eq!(stage.node(Role::Slider, "Capture interval (ms)").value(), Some("750 ms"));
    assert_eq!(stage.node(Role::Slider, "Minimum confidence").value(), Some("0.85"));
    assert_eq!(stage.node(Role::Slider, "Minimum text length").value(), Some("2"));

    // A running chat reading says what it reads and how it goes.
    stage.app.ocr.set_for_test(
        stage.app.ocr.readiness().cloned(),
        Some(serde_json::json!({ "active": true, "source": "vr", "state": "retrying", "stage": "recognition", "available_sources": ["window"] })),
    );
    stage.frames(3);
    assert!(stage.says("SteamVR headset view (left eye): Text recognition failed."));
    assert!(stage.find(Role::Slider, "SteamVR headset reading area: Width (%)").is_none(), "the headset's area only where it can be read");
}

// ------------------------------------------------------------------------- the Translation page

#[test]
fn the_translation_page_shows_the_model_on_this_pc_and_never_a_saved_key() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Translation);
    // The model in use, and what it may be used for.
    assert!(stage.says("On your PC"));
    assert_eq!(stage.node(Role::ComboBox, "Translation model").value(), Some("M2M100 418M · int8"));
    assert!(stage.says("License: MIT (commercial use allowed)"));
    assert!(stage.node(Role::ComboBox, "Translation model").is_disabled(), "no core: nothing can be changed");

    // A key is typed into a field that hides it; with none saved, the page says so and the
    // service's model waits for one.
    assert!(stage.says("No key is saved. Paste the key and press Enter."));
    assert!(stage.node(Role::PasswordInput, "DeepL API key").is_disabled());
    assert!(stage.find(Role::Button, "DeepL API key: Delete the key").is_none(), "no key to delete");
    assert!(stage.find(Role::Button, "DeepL API key: Open the API key management page").is_some());
    assert!(stage.says("Correct API key required"));

    // A key that is saved is said to be, and is not shown: the field stays empty.
    stage.app.config.update_key(keys::AUTH_KEYS, "Gemini_API", Some("gemini-secret-that-is-never-shown")).unwrap();
    stage.frames(2);
    assert!(stage.says("A key is saved. To change it, paste the new key and press Enter."));
    assert!(stage.find(Role::Button, "Gemini API key: Delete the key").is_some());
    assert!(!stage.says("gemini-secret"), "the saved key is never on the screen");
    // Also not in its field, where it would be hidden from sight but still read back.
    assert!(stage.node(Role::PasswordInput, "Gemini API key").value().is_none_or(str::is_empty), "the field is empty");

    // A server's model waits for its connection; a check that reached it says so.
    assert!(stage.says("LM Studio connection required"));
    stage.app.translation.set_for_test(None, &[(Server::LmStudio, true), (Server::Ollama, false)]);
    stage.frames(2);
    assert!(stage.says("Connected"));
    assert!(stage.says("Disconnected"));

    // The downloads list the translation models only, each with its review.
    stage.app.translation.downloads_mut().set_for_test(
        &serde_json::json!({
            "catalog_version": "v1",
            "models": [
                { "id": "m2m100-1-2b-onnx-int8", "name": "M2M100 1.2B", "target": "translation", "total_bytes": 1_200_000_000u64, "license": "MIT" },
                { "id": "ppocrv6-small", "name": "PP-OCRv6 small", "target": "ocr", "total_bytes": 20_000_000u64, "license": "Apache-2.0" },
            ],
        }),
        &serde_json::json!({}),
    );
    stage.frames(2);
    assert!(stage.says("M2M100 1.2B"));
    assert!(!stage.says("PP-OCRv6 small"));
    // The temperature is under "More settings".
    assert!(stage.find(Role::TextInput, "Temperature").is_none());
    stage.open_more();
    assert!(stage.find(Role::TextInput, "Temperature").is_some());
}

// ------------------------------------------------------------------------- the Speech recognition page

#[test]
fn the_transcription_page_lists_what_each_engine_needs_and_never_a_saved_key() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Transcription);
    // The engine is chosen among the ones the core can use; the others say what they need.
    assert!(stage.node(Role::ComboBox, "Transcription engine used for speech recognition").is_disabled(), "no core: nothing can be changed");
    assert!(stage.says("Groq Whisper: Register its API key under \"API (cloud or your own server)\" below to choose it."));
    assert!(stage.says("Custom Whisper server: Enter your server's URL under \"API (cloud or your own server)\" below to choose it."));

    // A key is typed into a field that hides it; the service's model waits for one.
    assert!(stage.node(Role::PasswordInput, "Groq Whisper API key").is_disabled());
    assert!(stage.find(Role::Button, "Groq Whisper API key: Delete the key").is_none(), "no key to delete");
    assert!(stage.find(Role::Button, "Groq Whisper API key: Open the API key management page").is_some());
    assert!(stage.find(Role::Button, "Custom Whisper server API key: Open the API key management page").is_none(), "one's own server gives no keys");
    assert!(stage.says("Correct API key required"));

    // A key that is saved is said to be, and is not shown.
    stage.app.config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, "Deepgram", Some("deepgram-secret-that-is-never-shown")).unwrap();
    stage.frames(2);
    assert!(stage.find(Role::Button, "Deepgram API key: Delete the key").is_some());
    assert!(!stage.says("deepgram-secret"), "the saved key is never on the screen");
    // Also not in its field, where it would be hidden from sight but still read back.
    assert!(stage.node(Role::PasswordInput, "Deepgram API key").value().is_none_or(str::is_empty), "the field is empty");

    // The downloads list the models of speech recognition only.
    stage.app.transcription.downloads_mut().set_for_test(
        &serde_json::json!({
            "catalog_version": "v1",
            "models": [
                { "id": "silero", "name": "Silero VAD", "target": "vad", "total_bytes": 1000, "license": "MIT" },
                { "id": "whisper-small-q8", "name": "Whisper small", "target": "asr", "total_bytes": 260_000_000u64, "license": "MIT" },
                { "id": "ppocrv6-small", "name": "PP-OCRv6 small", "target": "ocr", "total_bytes": 20_000_000u64, "license": "Apache-2.0" },
            ],
        }),
        &serde_json::json!({"downloaded":{"whisper-small-q8":{"model":"asr.gguf"}}}),
    );
    stage.frames(2);
    assert!(stage.says("Silero VAD"));
    assert!(stage.find(Role::Button, "Review download (Silero VAD)").is_some());
    assert!(stage.find(Role::Button, "Use for Mic input (Whisper small)").is_some());
    assert!(stage.find(Role::Button, "Use for Listening (Whisper small)").is_some());
    assert!(stage.find(Role::ComboBox, "Mic input's model").is_some());
    assert!(stage.says("Whisper small"));
    assert!(!stage.says("PP-OCRv6 small"));

    // The filter of Whisper's results shows while a Whisper engine is chosen.
    assert!(!stage.says("Whisper result filtering"));
    stage.app.config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("Groq_Whisper".to_owned())).unwrap();
    stage.frames(2);
    assert!(stage.says("Whisper result filtering"));
    assert_eq!(stage.node(Role::Slider, "Mic input minimum confidence").value(), Some("-0.80"));
    assert_eq!(stage.node(Role::Slider, "Listening maximum silence").value(), Some("0.60"));

    // How speech becomes messages is under "More settings".
    assert!(stage.find(Role::ComboBox, "Mic input record timeout").is_none());
    stage.open_more();
    assert_eq!(stage.node(Role::ComboBox, "Mic input record timeout").value(), Some("3"));
    assert_eq!(stage.node(Role::ComboBox, "Listening max queued messages").value(), Some("10"));
    assert!(stage.says("No words are registered."));
    assert!(stage.node(Role::Switch, "Check recognized lines before sending").is_disabled());
}
// ------------------------------------------------------------------------- the TTS page

#[test]
fn tts_model_choices_preserve_spaces_in_saved_paths() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Tts);
    stage.app.tts.downloads_mut().set_for_test(
        &serde_json::json!({"models":[
            {"id":"ja","name":"Japanese voice","target":"japanese","total_bytes":1,"license":"MIT"},
            {"id":"multi","name":"Multilingual voice","target":"multilingual","total_bytes":1,"license":"MIT"}
        ]}),
        &serde_json::json!({"downloaded":{"ja":{"model":"ja.gguf"},"multi":{"model":"multi.gguf"}}}),
    );
    for (ja, multi, ja_label, multi_label) in [
        ("ja.gguf ", " multi.gguf", "A file of your own", "A file of your own"),
        ("ja.gguf", "multi.gguf", "Japanese voice", "Multilingual voice"),
        ("  ", " ", "Not set", "Not set"),
    ] {
        stage.app.config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["japanese"]["model"] = serde_json::json!(ja);
            next["profiles"]["multilingual"]["model"] = serde_json::json!(multi);
            next
        });
        stage.frames(2);
        assert_eq!(stage.node(Role::ComboBox, "Japanese model").value(), Some(ja_label));
        assert_eq!(stage.node(Role::ComboBox, "Multilingual model").value(), Some(multi_label));
    }
}

#[test]
fn the_tts_page_shows_what_is_saved_and_reaches_no_engine_by_being_shown() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Tts);
    // What is read aloud and where it plays: the saved values, and nothing changes without a
    // core.
    assert_eq!(stage.node(Role::ComboBox, "Chat voice").value(), Some("Off / silent send"));
    assert!(stage.node(Role::ComboBox, "Chat voice").is_disabled(), "no core: nothing can be changed");
    assert!(stage.node(Role::ComboBox, "Translation to read aloud").is_disabled());
    assert!(stage.node(Role::ComboBox, "Output device").is_disabled(), "no device was listed");
    assert!(!stage.says("Choose an output device to read aloud."), "nothing is read aloud");

    // speech.cpp reads Japanese: its server and voice, and the multilingual ones.
    assert_eq!(stage.node(Role::ComboBox, "Engine that reads Japanese").value(), Some("AI voice (speech.cpp)"));
    assert_eq!(stage.node(Role::ComboBox, "Japanese server").value(), Some("Bundled server"));
    assert_eq!(stage.node(Role::TextInput, "Japanese voice name").value().unwrap_or_default(), "", "no reference recording is an empty field");
    assert_eq!(stage.node(Role::TextInput, "Multilingual voice name").value(), Some("ryan"));
    assert!(stage.find(Role::ComboBox, "Japanese model").is_some());
    assert!(stage.find(Role::ComboBox, "Multilingual model").is_some());
    assert!(stage.says("Japanese TTS: State not confirmed"));
    assert!(stage.says("Multilingual TTS: State not confirmed"));
    assert!(stage.find(Role::TextInput, "Engine URL").is_none(), "nothing is run apart");
    assert!(stage.find(Role::TextInput, "Multilingual server URL (Qwen3-TTS)").is_none());

    // Something read aloud on the external route needs an output device.
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["mode"] = serde_json::json!("original");
        voice
    });
    stage.frames(2);
    assert!(stage.says("Choose an output device to read aloud."));

    // An installed engine: its address and its check, which waits for the user.
    stage.app.config.update("VOICE_SETTINGS", |voice| {
        let mut voice = voice.clone();
        voice["japanese_engine"] = serde_json::json!("voicevox");
        voice
    });
    stage.frames(2);
    assert_eq!(stage.node(Role::TextInput, "Engine URL").value(), Some("http://127.0.0.1:50021"));
    assert!(stage.says("Press \"Check again\" to check the engine and list its voices."));
    assert!(stage.find(Role::ComboBox, "Japanese server").is_none(), "the engine reads Japanese, not speech.cpp");
    assert!(stage.node(Role::Button, "VOICEVOX: Check again").is_disabled());
    stage.click(Role::Button, "VOICEVOX website");
    assert_eq!(stage.app.urls.opened(), ["https://voicevox.hiroshiba.jp/"]);

    stage.app.tts.downloads_mut().set_for_test(&serde_json::json!({"models":[]}), &serde_json::json!({}));
    stage.frames(2);
    assert!(stage.says("No models available."));

    // The models listed are the ones that read aloud.
    stage.app.tts.downloads_mut().set_for_test(
        &serde_json::json!({
            "catalog_version": "v1",
            "models": [
                { "id": "irodori", "name": "Irodori-TTS", "target": "japanese", "total_bytes": 300_000_000u64, "license": "MIT" },
                { "id": "qwen3", "name": "Qwen3-TTS", "target": "multilingual", "total_bytes": 900_000_000u64, "license": "Apache-2.0" },
                { "id": "whisper-small-q8", "name": "Whisper small", "target": "asr", "total_bytes": 260_000_000u64, "license": "MIT" },
            ],
        }),
        &serde_json::json!({}),
    );
    stage.frames(2);
    assert!(stage.says("Irodori-TTS"));
    assert!(stage.says("Qwen3-TTS"));
    assert!(!stage.says("Whisper small"));

    // The voice route is set on the Device page.
    stage.click(Role::Button, "Audio route: Change the audio route");
    assert_eq!(stage.app.opened, [PageId::Device]);

    // The monitor and the microphone's speech are under "More settings".
    assert!(stage.find(Role::ComboBox, "Hear it on my speakers").is_none());
    stage.open_more();
    assert_eq!(stage.node(Role::ComboBox, "Hear it on my speakers").value(), Some("Off"));
    assert!(stage.node(Role::Slider, "Monitor volume").is_disabled(), "the monitor is off");
    assert_eq!(stage.node(Role::Slider, "Monitor volume").value(), Some("100%"));
    assert!(stage.node(Role::ComboBox, "Direct input while speaking").is_disabled(), "the microphone's speech is off");
}
// ------------------------------------------------------------------------- the models of one's own

#[test]
fn the_models_of_ones_own_are_listed_with_their_files_and_the_form_names_the_files_a_use_takes() {
    use astarot_ui::user_models::Use;
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::AdvancedSettings);
    assert!(stage.says("Models of your own"));
    assert!(stage.says("No models of your own are registered."));
    stage.app.uses = vec![
        Use { target: "japanese".into(), files: vec![("model".into(), ".gguf".into())] },
        Use { target: "rvc".into(), files: vec![("model".into(), ".pth".into()), ("index".into(), ".index".into())] },
    ];
    stage.app.user_models.set_for_test(&serde_json::json!({ "models": [
        { "id": "user-1", "target": "japanese", "name": "My voice", "paths": { "model": "C:\\voices\\mine.gguf" }, "total_bytes": 1073741824u64, "status": "ok" },
        { "id": "user-2", "target": "rvc", "name": "Gone voice", "paths": { "model": "C:\\voices\\gone.pth" }, "total_bytes": 10, "status": "missing" },
    ] }));
    stage.frames(3);
    assert!(stage.says("My voice") && stage.says("Gone voice"));
    assert!(stage.says("Reading Japanese · Your model · Registered"));
    assert!(stage.says("Voice changer voices · Your model · File not found"));
    assert!(stage.says("C:\\voices\\mine.gguf"));
    assert!(stage.says("File size: 1.00 GiB"));
    assert!(stage.says("The registered file cannot be found."), "what to do of a file gone");
    // Without a core nothing can be used, removed or registered.
    let use_mine = stage.find(Role::Button, "Use this model (My voice)").expect("its use");
    assert!(use_mine.is_disabled());
    assert!(stage.find(Role::Button, "Remove registration (My voice)").expect("its remove").is_disabled());
    assert!(stage.find(Role::Button, "Remove registration (Gone voice)").expect("gone remove").is_disabled());
    assert!(stage.find(Role::Button, "Register").expect("the form's button").is_disabled());
    // The form names where the use takes its files, and what the app has not checked.
    assert!(stage.says("Model file (.gguf)"));
    assert!(stage.says("This app has not checked where a registered model comes from or its license."));
}
// ------------------------------------------------------------------------- the Experimental page

#[test]
fn every_visible_feature_is_off_until_turned_on_and_says_what_turning_it_on_changes() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        use astarot_i18n::keys::config_page::experimental_features as text;
        let stage = Stage::on(PageId::ExperimentalFeatures);
        assert!(stage.says(&text::NOTICE.to_string()), "{language}");
        assert!(stage.find(Role::Switch, &text::items::talk_ai_proxy::LABEL.to_string()).is_none());
        assert!(!stage.says(&text::items::talk_ai_proxy::LEAD.to_string()));
        for (label, lead) in [
            (text::items::talk_ai_conversation::LABEL, text::items::talk_ai_conversation::LEAD),
            (text::items::saved_phrases::LABEL, text::items::saved_phrases::LEAD),
            (text::items::avatar_parameters::LABEL, text::items::avatar_parameters::LEAD),
        ] {
            let switch = stage.node(Role::Switch, &label.to_string());
            assert_eq!(switch.toggled(), Some(Toggled::False), "{language}: {label:?}");
            assert!(switch.is_disabled(), "{language}: no core, no press");
            assert!(stage.says(&lead.to_string()), "{language}: {lead:?}");
        }
        // Nothing under the switches while the features are off.
        assert!(stage.find(Role::Switch, &text::items::avatar_parameters::state::LABEL.to_string()).is_none());
        assert!(stage.find(Role::Button, &format!("{}: {}", text::items::saved_phrases::page::LABEL, astarot_i18n::keys::config_page::side_menu_labels::SAVED_PHRASES)).is_none());
    }
}

#[test]
fn the_features_turned_on_show_their_page_and_the_avatar_links_parts_and_names() {
    let _language = astarot_i18n::testing::use_language("en");
    use astarot_i18n::keys::config_page::experimental_features::items::avatar_parameters as avatar;
    let mut stage = Stage::on(PageId::ExperimentalFeatures);
    stage.app.config.set("EXPERIMENTAL_FEATURES", serde_json::json!({ "saved_phrases": true, "avatar_parameters": true })).expect("saved");
    stage.app.config.set("AVATAR_PARAMETERS", serde_json::json!({ "state": true, "controls": false, "proxy": true, "names": { "rvc": "Mine/RVC" } })).expect("saved");
    stage.frames(3);
    // The page Saved phrases adds is led to from here.
    stage.click(Role::Button, "Saved phrases page: Saved phrases");
    assert_eq!(stage.app.opened, [PageId::SavedPhrases]);

    for (label, on) in [(avatar::state::LABEL, true), (avatar::controls::LABEL, false), (avatar::proxy::LABEL, true)] {
        let expected = if on { Toggled::True } else { Toggled::False };
        assert_eq!(stage.node(Role::Switch, &label.to_string()).toggled(), Some(expected), "{label:?}");
    }
    // The names of the parts that are on, with what is saved; the controls' names are hidden.
    let names = stage.labels(Role::TextInput);
    for shown in [avatar::names::speaking::LABEL, avatar::names::rvc::LABEL, avatar::names::proxy::LABEL] {
        assert!(names.contains(&shown.to_string()), "{shown:?}: {names:?}");
    }
    assert!(!names.contains(&avatar::names::toggle_tts::LABEL.to_string()), "{names:?}");
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::TextInput && n.value() == Some("Mine/RVC")));
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::TextInput && n.value() == Some("ASTAROT/Speaking")), "the default where nothing is saved");
}

#[test]
fn the_search_catalog_lists_every_experimental_switch() {
    let ids: Vec<&str> = SETTINGS.iter().filter(|entry| entry.page == PageId::ExperimentalFeatures).map(|entry| entry.id).collect();
    assert_eq!(ids, ["experimental_features.saved_phrases", "experimental_features.talk_ai_conversation", "experimental_features.talk_ai_proxy", "experimental_features.avatar_parameters"]);
}
// ------------------------------------------------------------------------- the Voice changer page

#[test]
fn the_voice_changer_page_says_what_it_does_and_what_start_waits_for() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        use astarot_i18n::keys::{voice, voice_ui};
        let mut stage = Stage::on(PageId::Rvc);
        // Nothing was read: the state is not confirmed, and RVC is chosen by a press of its own.
        assert!(stage.says(&voice::INPUT_UNKNOWN.to_string()), "{language}");
        assert!(stage.find(Role::Button, &voice_ui::SELECT_RVC.to_string()).is_some(), "{language}");
        // The paths, the numbers and the input, each with its name.
        for name in [voice::VC_RVC_RUNTIME, voice::VC_RVC_MODEL, voice::VC_RVC_INDEX, voice::VC_RVC_PITCH, voice::VC_RVC_INDEX_RATE] {
            assert!(stage.find(Role::TextInput, &name.to_string()).is_some(), "{language}: {name:?}");
        }
        // Start waits, and says for what: here the virtual microphone, as no route is ready.
        assert!(stage.node(Role::Button, &voice::INPUT_START.to_string()).is_disabled());
        // A converting state, as the core would say it.
        stage.app.rvc.set_for_test(
            serde_json::json!({ "observation_id": "3", "active": true, "mode": "converted", "conversion_verified": true, "output_route": "device", "settings": { "mode": "converted", "engine": "rvc" } }),
            Vec::new(),
        );
        stage.app.config.set("DIRECT_VOICE_SETTINGS", serde_json::json!({ "mode": "converted", "engine": "rvc" })).expect("saved");
        stage.frames(3);
        assert!(stage.says(&voice::VC_ACTIVE.to_string()), "{language}");
        assert!(stage.find(Role::Button, &voice_ui::SELECT_RVC.to_string()).is_none(), "RVC is chosen");
        // The worker's settings are in "More settings".
        assert!(stage.find(Role::Switch, &voice::VC_RVC_HIGHPASS.to_string()).is_none());
    }
}

#[test]
fn warning_text_uses_the_failed_state_color() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::on(PageId::Vrchat);
    stage.open_more();
    let warning = "The core refused this setting.";
    stage.app.vrchat.writes_mut().refuse_for_test("vrchat.notification_vrc_sfx", warning);
    stage.frames(3);
    let bounds = stage.nodes().into_iter().find_map(|(_, node)| {
        (node.label() == Some(warning) || node.value() == Some(warning)).then(|| node.bounds()).flatten()
    }).expect("the refusal has visible text");
    let color = stage.app.theme.palette.state_failed;
    let rgb = [color.r, color.g, color.b].map(|v| (v * 255.0).round() as u32);
    let shot = stage.target.snapshot();
    let ink = (bounds.y0 as usize..bounds.y1 as usize).any(|y| {
        (bounds.x0 as usize..bounds.x1 as usize).any(|x| {
            let pixel = shot.pixels[y * shot.width as usize + x];
            [16, 8, 0].into_iter().zip(rgb).all(|(shift, expected)| ((pixel >> shift) & 255u32).abs_diff(expected) <= 4)
        })
    });
    assert!(ink, "no failed-state text in {bounds:?}");
}

#[test]
fn the_advanced_page_fits_within_default_window_without_horizontal_overflow() {
    use segal_cpui::FontConfig;

    let font_set = FontConfig::default().to_cpui_font_set();
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.write(keys::USAGE_PRESETS, vec!["all".to_owned()]).expect("all uses");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        app.settings_frame_mut().open_page(PageId::AdvancedSettings);
        let mut target = Offscreen::with_fonts(870.0, 654.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let start = Instant::now();
        for i in 1..=4u64 {
            ctx.input.time = Some(start + Duration::from_millis(i * 16));
            let _ = ctx.frame(&mut target, &mut app);
        }
        for (_, node) in ctx.accessibility().nodes {
            if matches!(node.role(), Role::Button | Role::TextInput | Role::ComboBox | Role::Switch) {
                let Some(b) = node.bounds() else { continue };
                if b.y1 > 0.0 && b.y0 < 654.0 {
                    assert!(
                        b.x1 <= 870.5,
                        "{language}: {:?} {:?} overflows 870px window: {b:?}",
                        node.role(),
                        node.label()
                    );
                }
            }
        }
        config.close();
    }
}

#[test]
fn the_advanced_page_selects_use_combobox_controls() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::on(PageId::AdvancedSettings);
    for label in ["Conversion block length", "Memory to leave for VRChat and the rest of the PC"] {
        assert!(stage.find(Role::ComboBox, label).is_some(), "missing ComboBox {label}");
    }
}

#[test]
fn cpui_wording_on_tts_ocr_saved_phrases_and_experimental_matches_cpui_reality() {
    use astarot_i18n::keys::cpui::settings as cpui_text;
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let tts = Stage::on(PageId::Tts);
        assert!(tts.says(&cpui_text::tts::DESCRIPTION.to_string()), "{language}: TTS page should show CPUI description");
        for stale in ["メイン画面で「テキスト読み上げ", "試聴する", "switch on the main screen", "Play sample"] {
            assert!(!tts.says(stale), "{language}: TTS page still mentions stale wording '{stale}'");
        }
        let ocr = Stage::on(PageId::Ocr);
        assert!(ocr.says(&cpui_text::ocr::SECTION_DESC.to_string()), "{language}: OCR page should show CPUI description");
        for stale in ["メインのメッセージログ", "メイン画面から「チャット読み取り", "main message log", "from the main screen"] {
            assert!(!ocr.says(stale), "{language}: OCR page still mentions stale wording '{stale}'");
        }
        let exp = Stage::on(PageId::ExperimentalFeatures);
        assert!(
            exp.says(&cpui_text::experimental_features::SAVED_PHRASES_DESC.to_string()),
            "{language}: Experimental page should show CPUI saved phrases description"
        );
        for stale in ["六芒星", "hexagram"] {
            assert!(!exp.says(stale), "{language}: Experimental page still mentions stale wording '{stale}'");
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_config(dir.path());
        config.set("EXPERIMENTAL_FEATURES", serde_json::json!({ "saved_phrases": true })).expect("saved");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), segal_cpui::FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        app.settings_frame_mut().open_page(PageId::SavedPhrases);
        let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let start = Instant::now();
        for i in 1..=4u64 {
            ctx.input.time = Some(start + Duration::from_millis(i * 16));
            let _ = ctx.frame(&mut target, &mut app);
        }
        let texts: Vec<String> = ctx
            .accessibility()
            .nodes
            .into_iter()
            .flat_map(|(_, n)| [n.label().map(str::to_owned), n.value().map(str::to_owned), n.description().map(str::to_owned)])
            .flatten()
            .collect();
        let lead = cpui_text::saved_phrases::LEAD.to_string();
        let unsupported = cpui_text::hotkeys::UNSUPPORTED.to_string();
        assert!(texts.iter().any(|t| t.contains(&unsupported)), "{language}: missing hotkey warning");
        assert!(texts.iter().any(|t| t.contains(&lead)), "{language}: Saved phrases page should show CPUI lead");
        for stale in ["六芒星", "メイン画面から送るとき", "hexagram", "send from the main screen"] {
            assert!(!texts.iter().any(|t| t.contains(stale)), "{language}: Saved phrases page still mentions stale wording '{stale}'");
        }
        config.close();
    }
}