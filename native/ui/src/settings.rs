//! Representative Settings screen built on CPUI and `segal-cpui`.
//!
//! Reads and writes real settings directly through `astarot_core::config::Config` in-process
//! (no WebView IPC or JSON line protocol). Layout is based on the 860×640 Dark Studio PoC
//! settings prototype while keeping every control backed by real persisted settings.

mod avatar;
pub(crate) mod talk_ai;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use astarot_core::config::secrets::SECRET_SETTINGS;
use astarot_core::config::{ComputeDevice, Config, SaveOutcome, SettingValue, keys, schema};
use astarot_i18n::keys::config_page::common::compute_device as compute_text;
use astarot_i18n::keys::config_page::common::restart_offer as restart_text;
use astarot_i18n::keys::config_page::translation::llm_translation_instructions::errors as instructions_error;
use astarot_i18n::keys::config_page::advanced_settings as telemetry_text;
use astarot_i18n::keys::cpui::settings as text;
use astarot_i18n::keys::virtual_mic::entry as virtual_mic_text;
use astarot_i18n::keys::model_downloads as model_text;
use astarot_i18n::keys::vc_runtime as runtime_text;
use astarot_i18n::keys::{common_error, config_page, main_page, studio, voice_ui};
use astarot_i18n::{Key, tr};
use astarot_platform::{
    AppCommand, TalkAction, ChromeButton, ChromeInput, ChromeMetrics, ChromeWaker, Platform, TrayLabels, TrayVoice, WindowRect,
};
use cpui::{Align, App, AppControl, Appearance, FontWeight, Rect, Response, Style, Ui, Waker, Window};
use segal_cpui::{
    FontConfig, FontStrategy, PRESET_JAPANESE_FAMILIES, PackagedFont, ReadoutTone, SegalTheme, SwitchOptions,
    TitleBarActions, TitleBarButton, TitleBarConfig, TitleBarLabels, TitleBarMetrics, TitleBarPointer,
    TitleBarState, UI_SCALING_MAX, UI_SCALING_MIN, chosen_family, danger_theme, group, idle_danger_theme,
    packaged_font, scaled_switch, setting_group, setting_row_with_focus, setting_row_with_lead, lead_description,
    ToastPlacement, ToastTone, dialog, focus_when_shown, place_toasts, restart_offer, sidebar_compact_width, sidebar_width, status_readout, toast, window_border_color, window_frame,
};
use serde_json::{Value, json};

use crate::bench::BenchHooks;
use crate::core_link::CoreLink;
use crate::feature_switches::{Feature, FeatureSwitches, SwitchInputs};
use crate::hotkey_state::VisibilityPress;
use crate::model_downloads::ModelDownloads;
use crate::io_flow::{IoFlow, ProjectAction};
use crate::language_settings::LanguageSettings;
use crate::message_box::{MessageBox, SendRules};
use crate::notices::{Notice, NoticeTone, Notices, startup_failure_reason};
use crate::panel::{ControlPanel, MessageView, PanelAction, PanelContext};
use crate::quick_chat::{QuickChat, QuickChatAction, QuickChatContext, QuickChatState, quick_chat_window};
use crate::quick_settings::QuickSettings;
use crate::about_page::AboutPage;
use crate::advanced_page::AdvancedPage;
use crate::appearance_page::AppearancePage;
use crate::device_page::DevicePage;
use crate::avatar_controls::{AvatarControls, SwitchNow, Target};
use crate::experimental_page::ExperimentalPage;
use crate::hotkeys_page::HotkeysPage;
use crate::rvc_page::RvcPage;
use crate::saved_phrases_page::{PhraseSender, SavedPhrasesPage};
use crate::ocr_page::OcrPage;
use crate::transcription_page::TranscriptionPage;
use crate::tts_page::TtsPage;
use crate::translation_page::TranslationPage;
use crate::captions_page::CaptionsPage;
use crate::updater_page::UpdaterPage;
use crate::vrchat_page::VrchatPage;
use crate::runtime_setup::RuntimeSetup;
use crate::realtime::{DesktopCaptionLook, RealtimeController, RealtimePhase, RealtimeSnapshot};
use crate::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame, sections};
use crate::virtual_mic::{GuideAction, VirtualMic};
use crate::telemetry::Telemetry;
use crate::first_run::{self, FirstRun};
use crate::voice_controls::{POLL_EVERY, STOPPED_FOR, StopPhase, VoiceControls, VoiceState};

/// How long the end of the app waits for the core to answer what was typed last.
const EXIT_SAVE_WAIT: Duration = Duration::from_secs(2);
/// How long the end of the app waits at most for a change of the settings pages that the core
/// has not answered yet. The core runs a few requests at a time, and drops what still waits when
/// it stops: a change queued behind checks of servers that take long is waited for this long.
const EXIT_QUEUED_SAVE_WAIT: Duration = Duration::from_secs(12);

/// Additional UI-level sensitive keys redacted alongside `astarot_core::config::secrets::SECRET_SETTINGS`.
const EXTRA_SENSITIVE_KEYS: &[&str] = &[
    "WEBSOCKET_AUTH_TOKEN",
    "OCR_PORTAL_RESTORE_TOKEN",
];

/// Names of the window buttons, which are also their tooltips: the words of `studio.minimize`,
/// `studio.maximize`, `studio.close` and `studio.close_to_tray` in the locale files, shown in
/// the language of the UI.
pub const TITLE_BAR_MINIMIZE: Key = studio::MINIMIZE;
/// One name for both states of the button: its icon shows which one a press brings.
pub const TITLE_BAR_MAXIMIZE: Key = studio::MAXIMIZE;
pub const TITLE_BAR_CLOSE: Key = studio::CLOSE;
pub const TITLE_BAR_CLOSE_TO_TRAY: Key = studio::CLOSE_TO_TRAY;

/// The close button's name. `close_hides_to_tray` says what the button does here, so its
/// tooltip tells before the press.
pub fn title_bar_close_label(close_hides_to_tray: bool) -> Key {
    if close_hides_to_tray { TITLE_BAR_CLOSE_TO_TRAY } else { TITLE_BAR_CLOSE }
}

/// The radius Windows 11 rounds a window's corners with, in logical px.
const WINDOW_CORNER_RADIUS: f32 = 8.0;
/// The page's heading. The window is named in its title bar, so the heading names the page.
pub const PAGE_HEADING: Key = text::HEADING;

/// The Segal title bar of a window opened without the system's decorations.
struct TitleBarHost {
    title: String,
    state: TitleBarState,
    /// Lets the window chrome ask for a frame when the pointer moves over the window buttons.
    waker: Option<ChromeWaker>,
}

const UI_SCALING_SLIDER_MIN: u32 = UI_SCALING_MIN as u32;
const UI_SCALING_SLIDER_MAX: u32 = UI_SCALING_MAX as u32;
/// How far one step of the UI size slider goes, in percent (`step: 10` in `src-ui/logics/ui_configs.ts`).
const UI_SCALING_STEP: u32 = 10;
/// The UI size the app starts with, and the one "back to 100%" gives.
const UI_SCALING_DEFAULT: u32 = 100;

/// Thread-safe wake bridge for `Config::set_save_callbacks` and
/// `Config::set_unreadable_backup_callback` (callbacks only wake the UI; authoritative persistence
/// state is always queried from `Config::persistence_status()` so delayed failure threads cannot
/// overwrite a recovered state).
#[derive(Default)]
struct SaveCallbackState {
    waker: Option<Waker>,
    backup_notified: Option<PathBuf>,
}

/// Measured layout rectangles captured during the most recent frame (used by layout tests).
#[derive(Debug, Clone, Copy, Default)]
pub struct LayoutMetrics {
    /// Whether tight height / high scaling switched to a single unified root scroll container.
    pub unified_scroll: bool,
    /// Bounding rectangle of the scrollable settings body.
    pub body_rect: Rect,
    /// Bounding rectangle of the footer action & status container.
    pub footer_rect: Rect,
}

/// Snapshot of the settings currently displayed in [`SettingsApp`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsSnapshot {
    pub llm_instructions: String,
    pub font_family: String,
    pub ui_scaling: u32,
    pub foreground: bool,
    pub compute_device_key: String,
    pub compute_type: String,
    pub auto_clear_message_box: bool,
    pub show_resend_button: bool,
    pub check_software_updates: bool,
    pub save_count: u32,
    pub last_error: Option<String>,
}

/// Entry shown in the virtualized configuration overview list.
#[derive(Debug, Clone)]
struct ConfigRow {
    key: String,
    display: String,
}

/// The tray menu's words in the UI language, as the Tauri app's tray menu has them:
/// `companion.menu_main`, `companion.menu_settings`, `companion.menu_panel` and
/// `companion.menu_quit` of the locale files, and for the two voice items the names of the
/// controls they press (`voice_ui.topbar_stop`, `voice_ui.mute_row`).
pub fn tray_labels() -> TrayLabels {
    use astarot_i18n::keys::{companion, voice_ui};
    TrayLabels {
        open_main: companion::MENU_MAIN.to_string(),
        open_settings: companion::MENU_SETTINGS.to_string(),
        open_panel: companion::MENU_PANEL.to_string(),
        stop_talk: companion::MENU_TALK_AI_STOP.to_string(),
        stop_proxy: companion::MENU_TALK_AI_PROXY_STOP.to_string(),
        stop_speech: voice_ui::TOPBAR_STOP.to_string(),
        mute: voice_ui::MUTE_ROW.to_string(),
        mic_on: companion::MENU_START.to_string(),
        mic_off: companion::MENU_STOP.to_string(),
        quit: companion::MENU_QUIT.to_string(),
    }
}

/// Apply only a change the core saved. Both language selectors can lose their pending
/// requests when the core stops, and neither should have to undo a preview in that case.
pub fn apply_saved_language(ui: &mut Ui<'_>, config: &Config, applied: &mut String) -> bool {
    let saved: String = config.read(keys::UI_LANGUAGE);
    if saved == *applied {
        return false;
    }
    *applied = saved;
    astarot_i18n::switch_language(ui, applied);
    true
}

/// CPUI application hosting the representative ASTAROT Settings screen.
pub struct SettingsApp {
    config: Arc<Config>,
    platform: Platform,
    /// Shows the file and folder pickers queued for this window in `Platform::dialogs`.
    dialog_pump: crate::dialogs::DialogPump,
    theme: SegalTheme,
    font_config: FontConfig,
    appearance_initialized: bool,
    /// Whether the inbox of `Platform::commands` can wake this app yet.
    commands_waker_set: bool,
    /// The visibility hotkey: what it asked for and has not happened yet.
    visibility_hotkey: crate::hotkey_state::VisibilityToggle,
    /// What the translation and reading-aloud hotkeys last asked for, until the core answers.
    translation_hotkey: crate::hotkey_state::PendingSwitch,
    tts_hotkey: crate::hotkey_state::PendingSwitch,
    /// What the main window opens with, kept to open it again after it closed to the tray.
    main_window_options: Option<cpui::Options>,
    /// Whether the main window closed and the app stays in the tray.
    closed_to_tray: bool,
    /// The window was hidden in the tray by its host, and not shown again yet.
    hidden_in_tray: bool,
    /// Whether the main window is minimized, as CPUI tells at each turn of the app. Its pages
    /// are not seen meanwhile.
    main_minimized: bool,
    talk_indicator: talk_ai::Indicator,
    avatar: avatar::Avatar,
    /// The main window, drawn with the keyboard while still read as minimized, has woken the
    /// app once since it was minimized.
    restore_woken: bool,
    close_config_on_exit: bool,
    place_saver: Mutex<PlaceSaver>,
    bench: BenchHooks,
    title_bar: Option<TitleBarHost>,

    // Editable fields synchronized with `astarot_core::config::Config`.
    llm_instructions: String,
    persisted_llm_instructions: String,
    /// The instructions that were saved when the text in the field was first changed; None`n    /// while the field holds no change of its own.
    llm_instructions_edit_base: Option<String>,
    /// Whether the instructions' field had keyboard focus in the last frame: leaving it saves.
    llm_instructions_focused: bool,
    /// What the last frame asked for the instructions' field.
    llm_instructions_request: Option<FieldRequest>,
    /// What is wrong with the instructions typed, said under the field until they change.
    llm_instructions_problem: Option<String>,
    compute_devices: Vec<ComputeDevice>,
    compute_device_options: Vec<(String, String)>,
    selected_compute_device_key: String,
    persisted_compute_device_key: String,
    compute_type: String,
    persisted_compute_type: String,
    compute_type_options: Vec<(String, String)>,
    font_family: String,
    persisted_font_family: String,
    /// The font chosen when the app started: the one it draws with until it starts again.
    startup_font_family: String,
    font_options: Vec<(String, String)>,
    ui_scaling: u32,
    persisted_ui_scaling: u32,
    /// Whether the pointer holds the UI size slider. The size chosen while it does is saved and
    /// applied once the slider is let go, so the screen does not change size under the pointer.
    ui_scaling_held: bool,
    foreground: bool,
    auto_clear_message_box: bool,
    show_resend_button: bool,
    check_software_updates: bool,

    // Diagnostics & virtualized setting list state.
    save_state: Arc<Mutex<SaveCallbackState>>,
    active_save_failure: Option<String>,
    unreadable_backup: Option<PathBuf>,
    save_count: u32,
    status_tone: ReadoutTone,
    status_message: String,
    last_error: Option<String>,
    prev_unified_scroll: Option<bool>,
    last_layout: Option<LayoutMetrics>,
    selected_row: Option<usize>,
    config_rows: Vec<ConfigRow>,
    /// Whether the developer tools are drawn: the list of every core setting, and the buttons
    /// that save now and read the settings again.
    developer_tools: bool,

    // Optional in-process realtime audio pipeline controller (mic -> ASR -> translation -> TTS/OSC/Caption).
    realtime: Option<Arc<RealtimeController>>,
    /// The microphones offered, as (id or name, shown name).
    realtime_mic_options: Vec<(String, String)>,
    /// The microphone the select shows, and the one the core has.
    selected_mic: String,
    persisted_mic: String,
    /// Whether the microphone follows the system's default: the switch, and what the core has.
    auto_mic_select: bool,
    persisted_auto_mic_select: bool,
    realtime_translation: bool,
    realtime_chatbox: bool,
    realtime_tts: bool,
    realtime_caption_overlay: bool,

    // Optional link to the running core: its numbered state and its endpoints, for the screens.
    core_link: Option<Arc<CoreLink>>,

    /// The menu of pages, the search and the page open now. It knows nothing of this window.
    frame: SettingsFrame,

    /// The virtual microphone guide: whether a virtual cable is found, and its test sound.
    virtual_mic: VirtualMic,
    /// The one-time notice about usage data, and the setting that changes the choice.
    telemetry: Telemetry,
    /// The first-run setup, over the settings while it is open.
    first_run: FirstRun,
    /// The models offered for download, their review and consent, and the downloads that run.
    downloads: ModelDownloads,
    /// The models of one's own, under the model list.
    user_models: crate::user_models::UserModels,
    runtimes: RuntimeSetup,
    /// Stop speech and Mute, read and pressed the same way from the control panel, the tray
    /// menu and the hotkeys.
    voice: VoiceControls,
    /// What the tray menu was last told its voice items can do.
    tray_voice: Option<TrayVoice>,
    /// The control panel's six feature switches.
    switches: FeatureSwitches,
    /// The control panel's message box.
    message: MessageBox,
    /// What the core says by itself: its refusals and failures, and how far its start-up is.
    notices: Notices,
    /// The control panel's quick settings.
    quick: QuickSettings,
    /// The VRChat page of the settings.
    vrchat: VrchatPage,
    /// The "Captions and VR" page of the settings.
    captions: CaptionsPage,
    /// The Updater page of the settings, and what the check at start found.
    updater: UpdaterPage,
    /// The "About ASTAROT" page of the settings.
    about: AboutPage,
    advanced: AdvancedPage,
    /// The Device page: the microphone, the speaker, their sensitivity and the voice's route.
    device: DevicePage,
    /// The Hotkeys page: it pauses the hotkeys while it is shown.
    hotkeys_page: HotkeysPage,
    /// The Chat reading (OCR) page: its status, its models and where it reads.
    talk_ai: crate::talk_ai_page::TalkAiPage,
    ocr: OcrPage,
    translation_page: TranslationPage,
    transcription_page: TranscriptionPage,
    tts_page: TtsPage,
    /// The Voice changer (RVC) page.
    rvc: RvcPage,
    /// The Saved phrases page, and what sends a phrase for its hotkey and the control panel.
    saved_phrases: SavedPhrasesPage,
    phrase_sender: PhraseSender,
    /// The hotkey actions bound last, which change with the Saved phrases feature.
    served_bound: Vec<&'static str>,
    /// The Experimental features page, with the avatar link's parts and names.
    experimental: ExperimentalPage,
    /// What the avatar's toggles asked of the switches and the languages.
    avatar_controls: AvatarControls,
    /// The language choices were asked to be read again for the languages an avatar's toggles
    /// asked for, by how many had been asked for then: a later ask reads them again.
    avatar_language_read: Option<u64>,
    /// The page of the settings a row of the page shown asked to open: opened once the frame
    /// has drawn the page.
    page_to_open: Option<PageId>,
    /// The rows of the Appearance page the core keeps, and the font of the headset's captions.
    appearance: AppearancePage,
    /// The saved theme the screen is drawn with: another one saved is taken at the next frame.
    applied_theme: Value,
    /// The saved UI language last applied: another one saved switches the screen at once.
    applied_language: String,
    /// The last stop announced from the settings top bar (`VoiceState::stops`).
    stop_announced: Option<u64>,
    /// The control panel's language settings.
    languages: LanguageSettings,
    io_flow: IoFlow,
    project_epoch: u64,
    /// Whether the notice of a start-up that failed was shown, and put away, in this run.
    startup_failure_shown: bool,
    startup_failure_closed: bool,
    /// Wakes the app once a second while it has a tray icon, so the tray menu follows the voice
    /// also while no window draws.
    voice_clock: Option<VoiceClock>,
    model_wake: Option<mpsc::Sender<Instant>>,
    /// The control panel's screen, drawn in a window of its own ([control_panel_window]).
    panel: ControlPanel,
    /// The theme the control panel's window was last given; none while it is closed.
    panel_theme: Option<cpui::Theme>,
    /// When the control panel last drew a frame. While it is open and shown it draws at least
    /// once a second, to read the voice's state.
    panel_drawn: Option<Instant>,
    /// Whether each window was last told to stay above the others (`ENABLE_FOREGROUND`): the
    /// main window, and the control panel, none while it is closed. A window is told again only
    /// when the setting has changed since, whichever screen changed it.
    main_on_top: Option<bool>,
    panel_on_top: Option<bool>,
    /// The Quick Chat window's screen, its own message (apart from the control panel's), the
    /// theme its window was last given, and when its message was sent.
    quick_chat: QuickChat,
    quick_message: MessageBox,
    quick_chat_theme: Option<cpui::Theme>,
    quick_sent_at: Option<Instant>,
    /// The start of Mic input that waits in the switches' queue was asked for from the tray:
    /// once the core's answers are in, a blocked one opens the control panel with why.
    tray_mic_asked: bool,
    /// The main window closed for good: the app ends, whatever other window is open.
    ended: bool,
}

/// The control panel's window.
pub fn control_panel_window() -> Window {
    Window::named("control_panel")
}

/// How long a notice stays that does not stay until it is closed, as in the shipping app.
const NOTICE_STAYS: Duration = Duration::from_secs(5);
/// How long after its last frame the control panel still counts as showing its notices.
const PANEL_SHOWS_FOR: Duration = Duration::from_secs(2);
const STARTUP_FAILURE_DIALOG: &str = "startup-failure";

/// The control panel's size when it opens and the smallest it gets, in logical px.
pub const CONTROL_PANEL_SIZE: (f32, f32) = (340.0, 520.0);
const CONTROL_PANEL_MIN_SIZE: (f32, f32) = (280.0, 240.0);
/// How far the control panel's content stays from the right and the bottom edge of the work
/// area, in logical px: a gap of 12, and the system's border and title bar, which the size leaves
/// out.
const CONTROL_PANEL_GAP: (f32, f32) = (28.0, 60.0);

/// One timer for the in-flight model jobs. A minimized window may never repaint.
/// Earlier deadlines win, so unrelated events cannot postpone a pending poll.
fn model_timer(waker: Waker) -> Option<mpsc::Sender<Instant>> {
    let (send, receive) = mpsc::channel::<Instant>();
    std::thread::Builder::new().name("astarot-model-wake".into()).spawn(move || {
        while let Ok(mut deadline) = receive.recv() {
            loop {
                match receive.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(next) => deadline = deadline.min(next),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        waker.wake();
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    }).ok()?;
    Some(send)
}

/// Wakes the app every [POLL_EVERY] from a thread of its own, until dropped or stopped.
struct VoiceClock {
    stopped: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl VoiceClock {
    fn start(wake: impl Fn() + Send + 'static) -> Option<Self> {
        let stopped = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&stopped);
        let thread = std::thread::Builder::new()
            .name("astarot-voice-clock".into())
            .spawn(move || {
                while !seen.load(Ordering::SeqCst) {
                    std::thread::park_timeout(POLL_EVERY);
                    if !seen.load(Ordering::SeqCst) {
                        wake();
                    }
                }
            })
            .ok()?;
        Some(Self { stopped, thread: Some(thread) })
    }

    /// Stops the waking. Does not wait for the thread, which ends on its own.
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

impl Drop for VoiceClock {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the core lists and names as the chosen microphone when there is none (`NO_DEVICE` in
/// `astarot-audio-routing`; the default of `SELECTED_MIC_DEVICE`).
const NO_MIC_DEVICE: &str = "NoDevice";

/// What a field that saves by itself asks for in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldRequest {
    /// Enter: save what the field shows.
    Save,
    /// Keyboard focus leaving the field: save what was typed in it, if anything was.
    Leave,
    /// Escape: put the saved text back.
    Revert,
}

#[derive(Default)]
struct RealtimeActions {
    start_mic: bool,
    stop_mic: bool,
    refresh_mics: bool,
    translation_toggled: bool,
    chatbox_toggled: bool,
    tts_toggled: bool,
    caption_overlay_toggled: bool,
}

impl SettingsApp {
    /// Creates the Settings screen wired directly to `config` and `platform`.
    pub fn new(config: Arc<Config>, platform: Platform, font_config: FontConfig) -> Self {
        let reduced_motion = platform.accessibility.prefers_reduced_motion();
        // The theme drawn with, and the saved value it was made from: a later change is
        // compared with this one, also before the first frame.
        let (theme, applied_theme) = theme_and_saved(&config, reduced_motion);

        let save_state = Arc::new(Mutex::new(SaveCallbackState::default()));
        {
            let on_failed_state = Arc::clone(&save_state);
            let on_recovered_state = Arc::clone(&save_state);
            let on_backup_state = Arc::clone(&save_state);
            config.set_save_callbacks(
                Arc::new(move |_reason, _path| {
                    let waker = on_failed_state
                        .lock()
                        .ok()
                        .and_then(|guard| guard.waker.clone());
                    if let Some(waker) = waker {
                        waker.wake();
                    }
                }),
                Arc::new(move || {
                    let waker = on_recovered_state
                        .lock()
                        .ok()
                        .and_then(|guard| guard.waker.clone());
                    if let Some(waker) = waker {
                        waker.wake();
                    }
                }),
            );
            config.set_unreadable_backup_callback(Arc::new(move |backup_path| {
                let waker = on_backup_state.lock().ok().and_then(|mut guard| {
                    guard.backup_notified = Some(backup_path.to_path_buf());
                    guard.waker.clone()
                });
                if let Some(waker) = waker {
                    waker.wake();
                }
            }));
        }

        let applied_language = config.read(keys::UI_LANGUAGE);

        let mut app = Self {
            config,
            platform,
            dialog_pump: crate::dialogs::DialogPump::default(),
            theme,
            font_config,
            appearance_initialized: false,
            commands_waker_set: false,
            visibility_hotkey: Default::default(),
            translation_hotkey: Default::default(),
            tts_hotkey: Default::default(),
            main_window_options: None,
            closed_to_tray: false,
            hidden_in_tray: false,
            main_minimized: false,
            talk_indicator: Default::default(),
            avatar: Default::default(),
            restore_woken: false,
            close_config_on_exit: true,
            place_saver: Mutex::new(PlaceSaver::default()),
            bench: BenchHooks::from_env(),
            title_bar: None,
            llm_instructions: String::new(),
            persisted_llm_instructions: String::new(),
            llm_instructions_edit_base: None,
            llm_instructions_focused: false,
            llm_instructions_request: None,
            llm_instructions_problem: None,
            compute_devices: Vec::new(),
            compute_device_options: Vec::new(),
            selected_compute_device_key: String::new(),
            persisted_compute_device_key: String::new(),
            compute_type: String::new(),
            persisted_compute_type: String::new(),
            compute_type_options: Vec::new(),
            font_family: String::new(),
            persisted_font_family: String::new(),
            startup_font_family: String::new(),
            font_options: Vec::new(),
            ui_scaling: 100,
            persisted_ui_scaling: 100,
            ui_scaling_held: false,
            foreground: false,
            auto_clear_message_box: true,
            show_resend_button: false,
            check_software_updates: true,
            save_state,
            active_save_failure: None,
            unreadable_backup: None,
            save_count: 0,
            status_tone: ReadoutTone::Info,
            status_message: String::new(),
            last_error: None,
            prev_unified_scroll: None,
            last_layout: None,
            selected_row: None,
            config_rows: Vec::new(),
            developer_tools: false,
            realtime: None,
            realtime_mic_options: Vec::new(),
            selected_mic: String::new(),
            persisted_mic: String::new(),
            auto_mic_select: true,
            persisted_auto_mic_select: true,
            realtime_translation: false,
            realtime_chatbox: false,
            realtime_tts: false,
            realtime_caption_overlay: false,
            core_link: None,
            frame: {
                let mut frame = SettingsFrame::new();
                // Without the realtime controller there are no desktop captions either: the
                // search leaves their rows out before the first frame too.
                frame.set_absent_sections(&[sections::VOICE_ROUTE, sections::VIRTUAL_MIC, sections::VR_DESKTOP, sections::VR_DESKTOP_LOOK]);
                frame
            },
            virtual_mic: {
                // The text to speech page chooses the output device: the guide leads there.
                let mut virtual_mic = VirtualMic::new();
                virtual_mic.offer_output_setting(true);
                virtual_mic
            },
            telemetry: Telemetry::new(),
            first_run: FirstRun::new(),
            downloads: ModelDownloads::new(),
            user_models: crate::user_models::UserModels::new(),
            runtimes: RuntimeSetup::new(),
            voice: VoiceControls::new(),
            tray_voice: None,
            switches: FeatureSwitches::new(),
            message: MessageBox::new(),
            notices: Notices::new(),
            quick: QuickSettings::new(),
            vrchat: {
                // The advanced page sets where OSC is sent, and chat reading has a page of its
                // own: the VRChat page shows the way to both.
                let mut vrchat = VrchatPage::new();
                vrchat.offer_way_to(PageId::AdvancedSettings, true);
                vrchat.offer_way_to(PageId::Ocr, true);
                vrchat.offer_way_to(PageId::Tts, true);
                vrchat
            },
            captions: CaptionsPage::new(),
            updater: UpdaterPage::new(),
            about: AboutPage::new(),
            advanced: AdvancedPage::new(),
            device: DevicePage::new(),
            hotkeys_page: HotkeysPage::new(),
            talk_ai: Default::default(),
            ocr: OcrPage::new(),
            translation_page: TranslationPage::new(),
            transcription_page: TranscriptionPage::new(),
            tts_page: TtsPage::new(),
            rvc: RvcPage::new(),
            saved_phrases: SavedPhrasesPage::new(),
            phrase_sender: PhraseSender::new(),
            served_bound: Vec::new(),
            experimental: ExperimentalPage::new(),
            avatar_controls: AvatarControls::new(),
            avatar_language_read: None,
            page_to_open: None,
            appearance: AppearancePage::new(),
            applied_theme,
            applied_language,
            stop_announced: None,
            languages: LanguageSettings::new(),
            io_flow: IoFlow::new(),
            project_epoch: 0,
            startup_failure_shown: false,
            startup_failure_closed: false,
            voice_clock: None,
            model_wake: None,
            panel: ControlPanel::new(),
            panel_theme: None,
            panel_drawn: None,
            main_on_top: None,
            panel_on_top: None,
            quick_chat: QuickChat::new(),
            quick_message: MessageBox::new(),
            quick_chat_theme: None,
            quick_sent_at: None,
            tray_mic_asked: false,
            ended: false,
        };
        if crate::advanced_page::take_folder_interruption(&app.config.path()) {
            app.notices.add(Notice {
                tone: NoticeTone::Warning,
                text: astarot_i18n::keys::cpui::LOG_FOLDER_INTERRUPTED.to_string(),
                key: "log_folder_interrupted".into(),
                sticky: true,
                replaces: None,
            });
        }
        app.sync_from_config();
        app.startup_font_family = app.persisted_font_family.clone();
        let font = font_summary(&app.font_config);
        app.status_message = if app.theme.motion.reduced {
            tr!(text::status::LOADED_MOTION_REDUCED, font = font).to_string()
        } else {
            tr!(text::status::LOADED_MOTION_FULL, font = font).to_string()
        };
        app.poll_persistence_status();
        app
    }

    /// Controls whether `Config::close` is invoked on window close (disable in tests that keep
    /// using the shared `Arc<Config>` after driving frames).
    #[must_use]
    pub fn with_close_config_on_exit(mut self, close: bool) -> Self {
        self.close_config_on_exit = close;
        self
    }

    /// Says, once the window shows, that the update the last run installed when it ended could
    /// not be put in place, and that this run is the version that ran before. It stays until it
    /// is closed.
    #[must_use]
    pub fn with_update_not_installed(mut self) -> Self {
        self.notices.add(Notice {
            tone: NoticeTone::Failed,
            text: tr!(text::updater::NOT_INSTALLED).to_string(),
            key: "update_not_installed".to_owned(),
            sticky: true,
            replaces: None,
        });
        self
    }

    /// Disables opt-in benchmark environment hooks for deterministic unit/offscreen tests.
    #[must_use]
    pub fn with_bench_disabled(mut self) -> Self {
        self.bench = BenchHooks::disabled();
        self
    }

    /// Draws the developer tools under the settings: the list of every core setting with its
    /// saved value, and the buttons that save now and read the settings again. They help while
    /// the screens are being moved over; a user's screen is without them (`astarot-app` turns
    /// them on with `ASTAROT_CPUI_DEV_TOOLS=1`).
    #[must_use]
    pub fn with_developer_tools(mut self, shown: bool) -> Self {
        self.developer_tools = shown;
        self
    }

    /// Whether the developer tools are drawn. The scroll benchmark measures the list, so it
    /// brings them with it.
    pub fn shows_developer_tools(&self) -> bool {
        self.developer_tools || self.bench.measures_the_list()
    }

    /// Draws the Segal title bar titled `title` and the window's border, for a window opened
    /// without the system's decorations. What the bar needs from the OS goes through
    /// `Platform::chrome`.
    #[must_use]
    pub fn with_custom_title_bar(mut self, title: impl Into<String>) -> Self {
        self.title_bar = Some(TitleBarHost {
            title: title.into(),
            state: TitleBarState::default(),
            waker: None,
        });
        self
    }

    /// Gives the app what its main window opens with. Where no window host can hide the window
    /// (Linux), closing to the tray closes it, and the tray opens it again with these.
    #[must_use]
    pub fn with_main_window_options(mut self, options: cpui::Options) -> Self {
        self.main_window_options = Some(options);
        self
    }

    /// Whether the main window closed and the app stays in the tray.
    /// Whether the window is minimized: its pages are not seen. A minimized window may still
    /// draw, and the Hotkeys page then binds the hotkeys again, as when another page is shown.
    fn window_minimized(&self) -> bool {
        self.main_minimized
    }

    pub fn closed_to_tray(&self) -> bool {
        self.closed_to_tray
    }

    /// The main window is open: it is no longer closed to the tray. Told by the app's turn
    /// between frames when it sees the window. Not told from a frame: the frame that closes the
    /// window to the tray may be laid out once more before the window goes.
    pub fn main_window_is_open(&mut self) {
        self.closed_to_tray = false;
    }

    /// Whether closing the window keeps the app running in the tray: only where a tray icon is
    /// shown. Elsewhere closing quits.
    pub fn close_hides_to_tray(&self) -> bool {
        self.platform.tray.is_available()
    }

    /// Closes the window the one way there is: CPUI asks `close_requested`, as for Alt+F4 and the
    /// window menu.
    fn request_close(&mut self, ui: &mut Ui<'_>) {
        ui.request_close();
    }

    /// Tells the window chrome where the title bar is and returns what the pointer did on the
    /// window buttons.
    fn sync_window_chrome(&self, ui: &Ui<'_>, host: &mut TitleBarHost, theme: &SegalTheme) -> ChromeInput {
        let (window_width, _) = ui.window_size();
        let metrics = TitleBarMetrics::new(theme, window_width, ui.window_maximized(), ui.scale_factor());
        let waker = host.waker.get_or_insert_with(|| {
            let waker = ui.waker();
            Arc::new(move || waker.wake())
        });
        self.platform.chrome.sync(
            ChromeMetrics {
                bar_bottom: metrics.bar_bottom(),
                button_width: metrics.button_width,
                frame_inset: metrics.frame_inset,
                scale_factor: ui.scale_factor(),
                frame_color: {
                    let color = window_border_color(theme, ui.window_focused());
                    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
                    (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
                },
            },
            waker,
        )
    }

    /// Attaches an in-process [`RealtimeController`] so the screen renders live microphone
    /// enumeration, start/stop controls, pipeline phase/error readouts, and output toggles.
    ///
    /// The controller's core is the screen's one core, as [`SettingsApp::with_core_link`] says of
    /// a link: it is attached only when that core holds the very `Config` this screen was made
    /// with. Make the screen with [`RealtimeController::config`]. Any other controller is left
    /// out, with its link: [`SettingsApp::realtime`] and [`SettingsApp::core_link`] stay as they
    /// were, and the screen neither shows nor stops that controller. The reference handed over
    /// is dropped here, so keep one: a controller nobody holds any more stops, as always.
    #[must_use]
    pub fn with_realtime(mut self, realtime: Arc<RealtimeController>) -> Self {
        if !Arc::ptr_eq(&self.config, realtime.link().backend().core().config()) {
            return self;
        }
        let snap = realtime.snapshot();
        self.sync_realtime_fields(&snap);
        self.core_link = Some(Arc::clone(realtime.link()));
        self.realtime = Some(realtime);
        // As each frame tells it: the desktop captions' rows only where this PC can show them.
        if snap.caption_overlay_available {
            self.frame.set_absent_sections(&[]);
        } else {
            self.frame.set_absent_sections(&[sections::VR_DESKTOP, sections::VR_DESKTOP_LOOK]);
        }
        self
    }

    /// Returns the attached [`RealtimeController`], if any.
    pub fn realtime(&self) -> Option<&Arc<RealtimeController>> {
        self.realtime.as_ref()
    }

    /// Attaches the link to a running core, so the screens read the core's state and call its
    /// endpoints through it. [`SettingsApp::with_realtime`] attaches its controller's link itself;
    /// this is for a host that runs the core without the voice pipeline. Attaching sends nothing.
    ///
    /// The screen has one core: the one that holds the settings it edits, and the one it stops
    /// when it closes. So a link is attached only when
    ///
    /// - its core holds the very `Config` this screen was made with. Two `Config`s on one file
    ///   each write every setting they hold, so the one that saves last would take the other's
    ///   changes back. Make the screen with `link.backend().core().config()`.
    /// - no controller is attached, or the link is that controller's own.
    ///
    /// Any other link is left out, and [`SettingsApp::core_link`] stays as it was.
    #[must_use]
    pub fn with_core_link(mut self, link: Arc<CoreLink>) -> Self {
        let same_settings = Arc::ptr_eq(&self.config, link.backend().core().config());
        let same_core = self.realtime.as_ref().is_none_or(|realtime| Arc::ptr_eq(realtime.link(), &link));
        if same_settings && same_core {
            self.core_link = Some(link);
        }
        self
    }

    /// The VRChat page, for a test that shows the ways to other pages it does not offer yet.
    #[doc(hidden)]
    pub fn vrchat_page_mut(&mut self) -> &mut VrchatPage {
        &mut self.vrchat
    }

    /// Returns the attached [`CoreLink`], if any.
    pub fn core_link(&self) -> Option<&Arc<CoreLink>> {
        self.core_link.as_ref()
    }

    /// The frame of the settings: the page open now, the search and the folds.
    pub fn settings_frame(&self) -> &SettingsFrame {
        &self.frame
    }

    /// The frame of the settings, for opening a page or a setting from outside the screen.
    pub fn settings_frame_mut(&mut self) -> &mut SettingsFrame {
        &mut self.frame
    }

    fn sync_realtime_fields(&mut self, snap: &RealtimeSnapshot) {
        // The microphones, each once. The one in use is always among them, also when the system
        // no longer lists it, so the select can show it.
        let mut options: Vec<(String, String)> = Vec::with_capacity(snap.mic_options.len() + 1);
        for opt in &snap.mic_options {
            let key = if opt.id.is_empty() { opt.label.clone() } else { opt.id.clone() };
            if !key.is_empty() && key != NO_MIC_DEVICE && !options.iter().any(|(known, _)| known == &key) {
                options.push((key, opt.label.clone()));
            }
        }
        let active = if snap.selected_mic_id.is_empty() { snap.selected_mic_name.clone() } else { snap.selected_mic_id.clone() };
        // The core's word for "no microphone" is no microphone to offer or to show.
        let active = if active == NO_MIC_DEVICE { String::new() } else { active };
        if !active.is_empty() && !options.iter().any(|(key, _)| key == &active) {
            let label = if snap.selected_mic_name.is_empty() { active.clone() } else { snap.selected_mic_name.clone() };
            options.push((active.clone(), label));
        }
        // A microphone picked here and not yet answered stays too, under the name it had: the
        // select would otherwise show nothing while the system no longer lists it.
        let asked = snap.mic_selection_pending || self.selected_mic != self.persisted_mic;
        if asked && !self.selected_mic.is_empty() && !options.iter().any(|(key, _)| key == &self.selected_mic) {
            let label = self
                .realtime_mic_options
                .iter()
                .find(|(key, _)| key == &self.selected_mic)
                .map_or_else(|| self.selected_mic.clone(), |(_, label)| label.clone());
            options.push((self.selected_mic.clone(), label));
        }
        if options.is_empty() {
            // A select needs something to show.
            options.push((String::new(), tr!(text::voice_route::NO_MICROPHONE).to_string()));
        }
        self.realtime_mic_options = options;
        // What the core has, unless the user's own change is still on its way to it.
        if !snap.mic_selection_pending {
            if self.selected_mic == self.persisted_mic {
                self.selected_mic = active.clone();
            }
            self.persisted_mic = active;
            if self.auto_mic_select == self.persisted_auto_mic_select {
                self.auto_mic_select = snap.auto_mic_select;
            }
            self.persisted_auto_mic_select = snap.auto_mic_select;
        }
        self.realtime_translation = snap.translation_enabled;
        self.realtime_chatbox = snap.send_to_chatbox;
        self.realtime_tts = snap.tts_enabled;
        // What a hotkey or the screen asked for has arrived once the core reports it.
        self.translation_hotkey.reported(snap.translation_enabled);
        self.tts_hotkey.reported(snap.tts_enabled);
        self.realtime_caption_overlay = snap.caption_overlay_enabled;
    }

    /// Before the core is stopped for the end of the app: what was typed into a field of the
    /// advanced page and not saved yet is saved, as when the page is left, and its answers are
    /// waited for.
    fn save_typed_before_exit(&mut self) {
        if self.close_config_on_exit {
            // What was typed on the pages and not saved yet is sent as on leaving them, and the
            // core's answers are waited for before it stops.
            let link = self.core_link.clone();
            self.device.left(&self.config, link.as_deref());
            self.appearance.left(&self.config, link.as_deref());
            self.talk_ai.left(link.as_deref());
            self.ocr.left(&self.config, link.as_deref());
            self.translation_page.left(&self.config, link.as_deref());
            self.transcription_page.left(&self.config, link.as_deref());
            self.tts_page.left(&self.config, link.as_deref());
            self.saved_phrases.left(&self.config, link.as_deref());
            self.experimental.left(&self.config, link.as_deref());
            self.rvc.left(&self.config, link.as_deref());
            self.advanced.left_at_exit(&self.config, link.as_deref(), EXIT_SAVE_WAIT);
            if let Some(link) = &link {
                let until = Instant::now() + EXIT_QUEUED_SAVE_WAIT;
                let mut folder_done = false;
                loop {
                    if !folder_done {
                        folder_done = !self.advanced.poll_folder_at_exit(&self.config, link, until);
                    }
                    let others = self.device.waits(link) || self.appearance.waits(link) || self.hotkeys_page.waits(link) || self.ocr.waits(link) || self.talk_ai.waits(link) || self.translation_page.waits(link) || self.transcription_page.waits(link) || self.tts_page.waits(link) || self.saved_phrases.waits(link) || self.experimental.waits(link) || self.rvc.waits(&self.config, link);
                    if folder_done && (!others || Instant::now() >= until) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5).min(until.saturating_duration_since(Instant::now())));
                }
            }
        }
    }

    fn shutdown_on_exit(&self) {
        if let Some(clock) = &self.voice_clock {
            clock.stop();
        }
        // First: the window's last place must be in before the settings are closed.
        self.place_saver.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).finish();
        if !self.close_config_on_exit {
            return;
        }
        if let Some(ref realtime) = self.realtime {
            realtime.shutdown();
        } else if let Some(ref link) = self.core_link {
            // As long as `RealtimeController::shutdown` waits for the core. The link's core holds
            // the settings this screen edits (`with_core_link`), and saves them as it stops.
            link.shutdown(std::time::Duration::from_secs(3));
        } else {
            self.config.close();
        }
        // A core that ended before the screen closed the settings with it: they still take a
        // change, but save none after that. Asked of the settings, and after the stop: whether the
        // core has ended can turn between a look at it and the stop, and the stop saves nothing
        // once it has. What was changed on the screen since is saved here, as nothing else will,
        // and a key the store has not taken is handed to it once more.
        if self.config.holds_unsaved_change() {
            let _ = self.config.try_save_now();
        }
    }

    /// What is wrong with the instructions typed, as said under their field.
    pub fn llm_instructions_problem(&self) -> Option<&str> {
        self.llm_instructions_problem.as_deref()
    }

    /// The fonts the font select offers, as (saved name, shown name).
    pub fn font_options(&self) -> &[(String, String)] {
        &self.font_options
    }

    /// Returns a snapshot of the current UI state for testing and diagnostics.
    pub fn snapshot(&self) -> SettingsSnapshot {
        let effective_error = self
            .active_save_failure
            .as_deref()
            .map(format_save_failure_message)
            .or_else(|| self.last_error.clone());
        SettingsSnapshot {
            llm_instructions: self.llm_instructions.clone(),
            font_family: self.font_family.clone(),
            ui_scaling: self.ui_scaling,
            foreground: self.foreground,
            compute_device_key: self.selected_compute_device_key.clone(),
            compute_type: self.compute_type.clone(),
            auto_clear_message_box: self.auto_clear_message_box,
            show_resend_button: self.show_resend_button,
            check_software_updates: self.check_software_updates,
            save_count: self.save_count,
            last_error: effective_error,
        }
    }

    /// Returns the measured layout rectangles from the most recently laid-out frame (`None`
    /// before a second frame has read back the previous frame's laid-out rectangles).
    pub fn last_layout(&self) -> Option<LayoutMetrics> {
        self.last_layout
    }

    /// Returns the active Segal theme (reflecting live UI scaling and reduced-motion preference).
    pub fn theme(&self) -> &SegalTheme {
        &self.theme
    }

    /// Returns the compute devices enumerated by core (`SELECTABLE_COMPUTE_DEVICE_LIST`).
    pub fn compute_devices(&self) -> &[ComputeDevice] {
        &self.compute_devices
    }

    /// Selects an enumerated compute device by `(device, device_index)` and writes it to `Config`.
    /// Returns `false` if no enumerated device matches.
    pub fn select_compute_device(&mut self, device: &str, device_index: u32) -> bool {
        let Some(found) = self
            .compute_devices
            .iter()
            .find(|d| d.device == device && d.device_index == device_index)
        else {
            return false;
        };
        self.selected_compute_device_key = compute_device_key(found);
        self.commit_compute_device();
        true
    }

    /// Selects a compute quantization type supported by the active compute device and writes it
    /// to `Config`. Returns `false` if the type is not offered for the active device.
    pub fn select_compute_type(&mut self, compute_type: &str) -> bool {
        if !self
            .compute_type_options
            .iter()
            .any(|(value, _)| value == compute_type)
        {
            return false;
        }
        self.compute_type = compute_type.to_string();
        self.commit_compute_type();
        true
    }

    /// Returns the formatted display string for a key in the settings overview list, if present.
    pub fn config_row_display(&self, key: &str) -> Option<&str> {
        self.config_rows
            .iter()
            .find(|row| row.key == key)
            .map(|row| row.display.as_str())
    }

    /// Returns the backup path created if a malformed `config.json` was moved aside at start-up.
    pub fn unreadable_backup(&self) -> Option<&Path> {
        self.unreadable_backup.as_deref()
    }

    /// Returns the status tone and message displayed in the status bar, prioritizing any active
    /// persistence failure until core reports recovery.
    pub fn effective_status(&self) -> (ReadoutTone, String) {
        if let Some(ref reason) = self.active_save_failure {
            (ReadoutTone::Failed, format_save_failure_message(reason))
        } else {
            (self.status_tone, self.status_message.clone())
        }
    }

    /// Synchronizes UI persistence state directly from `Config::persistence_status()` so delayed
    /// background callbacks can never resurrect a stale failure warning after recovery.
    pub fn poll_persistence_status(&mut self) {
        let status = self.config.persistence_status();
        let was_failed = self.active_save_failure.is_some();
        self.active_save_failure = status.failure_reason;
        if was_failed && self.active_save_failure.is_none() {
            self.last_error = None;
            self.status_tone = ReadoutTone::Active;
            self.status_message = tr!(text::status::SAVE_RECOVERED).to_string();
        }

        let callback_backup = self
            .save_state
            .lock()
            .ok()
            .and_then(|guard| guard.backup_notified.clone());
        let backup = status.unreadable_backup.or(callback_backup);
        if backup.is_some() && self.unreadable_backup != backup {
            self.unreadable_backup = backup;
            if self.active_save_failure.is_none()
                && let Some(ref path) = self.unreadable_backup
            {
                self.status_tone = ReadoutTone::Warning;
                self.status_message = format_unreadable_backup_message(path);
            }
        }
    }

    /// Triggers an explicit synchronous save via `Config::try_save_now()` and updates the UI
    /// status according to the verified outcome.
    pub fn save_now(&mut self) -> SaveOutcome {
        let outcome = self.config.try_save_now();
        self.poll_persistence_status();
        if let Some(reason) = self.active_save_failure.clone() {
            self.status_tone = ReadoutTone::Failed;
            self.status_message = format_save_failure_message(&reason);
        } else {
            match &outcome {
                SaveOutcome::Saved => {
                    self.save_count += 1;
                    self.last_error = None;
                    self.status_tone = ReadoutTone::Active;
                    self.status_message =
                        tr!(text::developer::SAVED_NOW, saves = self.save_count).to_string();
                    self.refresh_config_rows();
                }
                SaveOutcome::LoadBlocked | SaveOutcome::Failed { .. } => {
                    // Another save already recovered core's persistence state after this call
                    // returned; keep the authoritative recovered status instead of resurrecting
                    // the stale failure.
                    self.last_error = None;
                    self.status_tone = ReadoutTone::Active;
                    self.status_message = tr!(text::status::SAVE_RECOVERED).to_string();
                    self.refresh_config_rows();
                }
            }
        }
        outcome
    }

    /// Reloads every field and the overview list from `astarot_core::config::Config`.
    pub fn sync_from_config(&mut self) {
        let appearance = self.config.appearance();
        let translation = self.config.translation();
        let messages = self.config.messages();
        let app_cfg = self.config.app();

        self.llm_instructions = translation.llm_instructions.clone();
        self.persisted_llm_instructions = translation.llm_instructions;
        self.llm_instructions_edit_base = None;
        self.llm_instructions_problem = None;

        let raw_devices = self.config.read(keys::SELECTABLE_COMPUTE_DEVICE_LIST);
        self.compute_devices = raw_devices.iter().map(ComputeDevice::from_stored).collect();
        if self.compute_devices.is_empty() {
            self.compute_devices.push(ComputeDevice::cpu());
        }
        self.compute_device_options = compute_device_options(&self.compute_devices);
        let selected_device = translation.compute_device;
        let selected_key = compute_device_key(&selected_device);
        if !self
            .compute_device_options
            .iter()
            .any(|(key, _)| key == &selected_key)
        {
            self.compute_devices.push(selected_device.clone());
            self.compute_device_options = compute_device_options(&self.compute_devices);
        }
        self.selected_compute_device_key = selected_key.clone();
        self.persisted_compute_device_key = selected_key;
        self.compute_type = translation.compute_type.clone();
        self.persisted_compute_type = translation.compute_type;
        self.compute_type_options =
            build_compute_type_options(&selected_device.compute_types, &self.compute_type);

        // A saved font that is still the core's default is no choice of the user's: the select
        // shows the first option, and nothing is written until the user picks another.
        let chosen = chosen_family(&appearance.font_family, schema::FONT_FAMILY_DEFAULT).to_string();
        self.font_family = chosen.clone();
        self.persisted_font_family = chosen;
        self.font_options = build_font_options(&self.font_family, &self.font_config.strategy);
        self.font_config = FontConfig::from_user_family(&self.font_family)
            .with_strategy(self.font_config.strategy.clone());

        let scaling = u32::try_from(appearance.ui_scaling).unwrap_or(100);
        self.ui_scaling = scaling;
        self.persisted_ui_scaling = scaling;
        // The theme and the value it is compared with come from the same read.
        self.theme = theme_of(&appearance, self.platform.accessibility.prefers_reduced_motion());
        self.applied_theme = appearance.theme.clone();

        self.foreground = appearance.foreground;
        self.auto_clear_message_box = messages.auto_clear_message_box;
        self.show_resend_button = appearance.show_resend_button;
        self.check_software_updates = app_cfg.check_software_updates;

        self.refresh_config_rows();
    }

    fn refresh_config_rows(&mut self) {
        let values = self.config.values();
        let mut rows: Vec<ConfigRow> = values
            .into_iter()
            .map(|(key, val)| {
                let formatted = format_config_value(&key, &val);
                let display = format!("{key} = {formatted}");
                ConfigRow { key, display }
            })
            .collect();
        rows.sort_by(|a, b| a.key.cmp(&b.key));
        self.config_rows = rows;
        if let Some(sel) = self.selected_row
            && sel >= self.config_rows.len()
        {
            self.selected_row = None;
        }
    }

    fn record_write_ok(&mut self, description: impl Into<String>) {
        self.last_error = None;
        self.status_tone = ReadoutTone::Active;
        self.status_message = description.into();
        self.refresh_config_rows();
    }

    fn record_write_err(&mut self, key_name: &str, detail: Key) {
        let msg = tr!(text::status::CHANGE_FAILED, setting = key_name, detail = detail.to_string())
            .to_string();
        self.last_error = Some(msg.clone());
        self.status_tone = ReadoutTone::Failed;
        self.status_message = msg;
    }

    /// Saves where the main window is (`MAIN_WINDOW_GEOMETRY`) as the Tauri app does: its outer
    /// rectangle in physical pixels, so either app opens the window where the other left it.
    /// Nothing is said when it works: the user moved a window, and did not change a setting.
    /// Handed to a thread of its own ([`PlaceSaver`]): this frame does not wait for the file.
    fn save_window_place(&mut self, rect: WindowRect) {
        self.place_saver.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).save(&self.config, rect);
    }

    /// Carries out what the instructions' field asked for in this frame, as the Tauri app's
    /// field does (`EntryWithSaveButton`): Enter and leaving the field save what is typed, and
    /// Escape puts the saved text back. Typing alone saves nothing.
    fn commit_llm_instructions(&mut self) {
        if self.llm_instructions_request.is_some() {
            // What is saved now, not what this screen once read: Enter on text equal to an older
            // save still writes it, and Escape puts the newest save back.
            self.persisted_llm_instructions = self.config.translation().llm_instructions;
        }
        match self.llm_instructions_request.take() {
            // A field nobody typed in holds nothing to save: tabbing through it must not write
            // the text it shows over instructions saved elsewhere since.
            Some(FieldRequest::Leave) if self.llm_instructions_edit_base.is_none() => {}
            // Enter is the user's own word for "save this": also for text that was not typed
            // now, when the instructions saved have changed elsewhere.
            Some(FieldRequest::Save | FieldRequest::Leave) => self.save_llm_instructions(),
            Some(FieldRequest::Revert) => {
                self.llm_instructions = self.persisted_llm_instructions.clone();
                self.llm_instructions_edit_base = None;
                self.llm_instructions_problem = None;
            }
            None => {}
        }
    }

    /// Saves the instructions typed, unless they are what is saved already. Text the core would
    /// refuse (more than one line of 500 characters) is not sent: what is wrong is said under
    /// the field, in the words of the Tauri app, and stays until the text changes.
    fn save_llm_instructions(&mut self) {
        if self.llm_instructions == self.persisted_llm_instructions {
            // Nothing of the field's own is left: the next change starts from what is saved then.
            self.llm_instructions_edit_base = None;
            return;
        }
        let count = self.llm_instructions.chars().count();
        let refused = count > schema::LLM_INSTRUCTIONS_MAX_CHARS || self.llm_instructions.chars().any(char::is_control);
        let saved = !refused
            && match self.config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, self.llm_instructions.clone()) {
                Ok(stored) => {
                    // The field shows what is saved: the core answers with the setting as it
                    // stands, which another writer may have changed in the same moment.
                    self.llm_instructions.clone_from(&stored);
                    self.persisted_llm_instructions = stored;
                    self.llm_instructions_edit_base = None;
                    true
                }
                Err(_) => false,
            };
        if saved {
            self.llm_instructions_problem = None;
            self.record_write_ok(tr!(text::status::INSTRUCTIONS_CHANGED).to_string());
        } else if count > schema::LLM_INSTRUCTIONS_MAX_CHARS {
            // The shared Tauri locale text says "500"; keep it in step with the schema limit.
            const _: () = assert!(schema::LLM_INSTRUCTIONS_MAX_CHARS == 500);
            self.llm_instructions_problem =
                Some(tr!(instructions_error::INVALID, count = count).to_string());
        } else {
            // Short enough, and still refused: a tab or another control character, which a paste
            // can bring in. Saying "make it shorter" would send the user the wrong way.
            self.llm_instructions_problem =
                Some(tr!(text::translation::INSTRUCTIONS_CONTROL_CHARACTERS).to_string());
        }
    }

    /// Saves what is typed when the screen is left (the window closes, the app quits or starts
    /// again). Nobody pressed a key for this save, so it gives way to a newer one: if the saved
    /// instructions are no longer the ones that were saved when the text here was first changed,
    /// another writer changed them after it was typed, and theirs stay saved. The text stays in
    /// the field: a window that only hides to the tray shows it again, for the user to save
    /// (Enter) or to give up (Escape, which puts the newer instructions in). Ones changed
    /// before the typing began are older than the text, which is saved.
    fn save_llm_instructions_on_leaving(&mut self) {
        // The window may be made anew, with focus nowhere: that is not the user leaving the
        // field, and must not save what this leaves unsaved.
        self.llm_instructions_focused = false;
        let Some(base) = self.llm_instructions_edit_base.clone() else {
            return;
        };
        let live = self.config.translation().llm_instructions;
        if live != base {
            self.persisted_llm_instructions = live;
            return;
        }
        // A save that is refused keeps the text in the field and what it was typed against.
        self.persisted_llm_instructions = base;
        self.save_llm_instructions();
    }

    fn commit_compute_device(&mut self) {
        if self.selected_compute_device_key == self.persisted_compute_device_key {
            return;
        }
        let Some(chosen) = self
            .compute_devices
            .iter()
            .find(|dev| compute_device_key(dev) == self.selected_compute_device_key)
            .cloned()
        else {
            return;
        };
        match self
            .config
            .write(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE, chosen)
        {
            Ok(stored) => {
                let key = compute_device_key(&stored);
                self.selected_compute_device_key = key.clone();
                self.persisted_compute_device_key = key;
                // Reconcile compute type against the newly selected device's supported types.
                let next_type = if stored.compute_types.iter().any(|t| t == &self.compute_type) {
                    self.compute_type.clone()
                } else if stored.compute_types.iter().any(|t| t == "auto") {
                    "auto".to_string()
                } else {
                    stored
                        .compute_types
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "auto".to_string())
                };
                if next_type != self.persisted_compute_type {
                    if let Ok(saved_type) = self
                        .config
                        .write(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, next_type.clone())
                    {
                        self.compute_type = saved_type.clone();
                        self.persisted_compute_type = saved_type;
                    }
                } else {
                    self.compute_type = next_type;
                }
                self.compute_type_options =
                    build_compute_type_options(&stored.compute_types, &self.compute_type);
                let device = &stored.device_name;
                self.record_write_ok(if stored.restart_required {
                    tr!(text::status::COMPUTE_DEVICE_CHANGED_RESTART, device = device).to_string()
                } else {
                    tr!(text::status::COMPUTE_DEVICE_CHANGED, device = device).to_string()
                });
            }
            Err(_) => {
                self.selected_compute_device_key = self.persisted_compute_device_key.clone();
                self.record_write_err(
                    keys::SELECTED_TRANSLATION_COMPUTE_DEVICE.name(),
                    text::status::REFUSED_COMPUTE_DEVICE,
                );
            }
        }
    }

    fn commit_compute_type(&mut self) {
        if self.compute_type == self.persisted_compute_type {
            return;
        }
        let next = self.compute_type.clone();
        match self
            .config
            .write(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, next)
        {
            Ok(stored) => {
                self.compute_type = stored.clone();
                self.persisted_compute_type = stored.clone();
                self.record_write_ok(
                    tr!(text::status::COMPUTE_TYPE_CHANGED, compute_type = stored).to_string(),
                );
            }
            Err(_) => {
                self.compute_type = self.persisted_compute_type.clone();
                self.record_write_err(
                    keys::SELECTED_TRANSLATION_COMPUTE_TYPE.name(),
                    text::status::REFUSED_COMPUTE_TYPE,
                );
            }
        }
    }

    fn commit_font_family(&mut self) {
        if self.font_family == self.persisted_font_family {
            return;
        }
        match self.config.write(keys::FONT_FAMILY, self.font_family.clone()) {
            Ok(stored) => {
                self.persisted_font_family = stored.clone();
                self.font_config = FontConfig::from_saved_family(&stored, schema::FONT_FAMILY_DEFAULT)
                    .with_strategy(self.font_config.strategy.clone());
                self.record_write_ok(
                    tr!(text::status::FONT_CHANGED, font = font_summary(&self.font_config))
                        .to_string(),
                );
            }
            Err(_) => {
                self.record_write_err(keys::FONT_FAMILY.name(), text::status::REFUSED_VALUE);
            }
        }
    }

    /// Whether the saved font is another than the one the app started with. The fonts are
    /// loaded when the app starts, so the choice shows from the next start; choosing the
    /// starting font again leaves nothing to wait for.
    pub fn font_waits_for_restart(&self) -> bool {
        self.persisted_font_family != self.startup_font_family
    }

    /// Whether the saved translation device works only once the app has started again (one
    /// set up during this run).
    pub fn compute_device_waits_for_restart(&self) -> bool {
        self.compute_devices
            .iter()
            .find(|device| compute_device_key(device) == self.persisted_compute_device_key)
            .is_some_and(|device| device.restart_required)
    }

    /// Draws the first-run setup and does what it leaves to this window: a page to open, the
    /// virtual microphone's guide, and the display settings "Next" turned on here (the desktop
    /// captions through the realtime controller, the window's size).
    fn show_first_run(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        let mic: String = self.config.read(keys::SELECTED_MIC_DEVICE);
        let desktop_captions = self
            .realtime
            .as_ref()
            .map(|realtime| realtime.snapshot())
            .filter(|snap| snap.caption_overlay_available)
            .map(|snap| snap.caption_overlay_enabled);
        let found = first_run::Found {
            mic: (!mic.trim().is_empty() && mic != "NoDevice").then_some(mic),
            virtual_mic: (self.virtual_mic.is_supported() && self.virtual_mic.status().is_some()).then(|| self.virtual_mic.cable().is_some()),
            desktop_captions,
        };
        let link = self.core_link.clone();
        let outcome = self.first_run.show(ui, theme, &self.config, link.as_deref(), &found);
        if let Some(page) = outcome.open_page {
            self.frame.open_page(page);
        }
        if outcome.open_virtual_mic_guide {
            self.virtual_mic.open_guide(ui);
        }
        if outcome.display.contains(&first_run::DisplayDefault::DesktopCaptions)
            && let Some(realtime) = &self.realtime
        {
            realtime.set_caption_overlay_enabled(true);
            self.realtime_caption_overlay = true;
        }
        if outcome.display.contains(&first_run::DisplayDefault::LargerText) && i64::from(self.ui_scaling) < first_run::LARGER_TEXT_UI_SCALING {
            self.ui_scaling = first_run::LARGER_TEXT_UI_SCALING as u32;
            self.commit_ui_scaling(ui);
        }
    }

    fn commit_ui_scaling(&mut self, ui: &mut Ui<'_>) {
        if self.ui_scaling == self.persisted_ui_scaling {
            return;
        }
        match self
            .config
            .write(keys::UI_SCALING, i64::from(self.ui_scaling))
        {
            Ok(stored) => {
                let stored_u32 = u32::try_from(stored).unwrap_or(self.ui_scaling);
                self.ui_scaling = stored_u32;
                self.persisted_ui_scaling = stored_u32;
                let (theme, applied) = theme_and_saved(&self.config, self.platform.accessibility.prefers_reduced_motion());
                self.theme = theme;
                self.applied_theme = applied;
                ui.set_theme(self.theme.to_cpui_theme());
                self.record_write_ok(
                    tr!(text::status::SCALING_CHANGED, percent = stored).to_string(),
                );
            }
            Err(_) => {
                self.record_write_err(keys::UI_SCALING.name(), text::status::REFUSED_RANGE);
            }
        }
    }
}

impl App for SettingsApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.check_project_stop();
        if let Some(imported) = self.io_flow.poll_files() {
            self.panel.saved_project(imported);
        }
        if let Some(controller) = &self.realtime {
            if self.io_flow.finish_switch(controller) || self.io_flow.files_pending() {
                ui.request_repaint_after(Duration::from_millis(30));
            }
        }
        if ui.window() == talk_ai::window() {
            self.talk_frame(ui, true);
            return;
        }
        if ui.window() == control_panel_window() {
            self.control_panel_ui(ui);
            return;
        }
        if ui.window() == quick_chat_window() {
            self.quick_chat_ui(ui);
            return;
        }
        // A replacement screen may return without drawing a band.
        self.talk_indicator.begin_main_frame();
        let render_start = Instant::now();
        let (is_new_frame, should_quit) = self.bench.begin_frame(ui);
        self.poll_persistence_status();

        if !self.appearance_initialized {
            self.appearance_initialized = true;
            let waker = ui.waker();
            if let Ok(mut guard) = self.save_state.lock() {
                guard.waker = Some(waker.clone());
            }
            if let Some(ref link) = self.core_link {
                link.set_waker(waker.clone());
            }
            if let Some(ref realtime) = self.realtime {
                realtime.set_waker(waker);
            }
            // Re-poll after registering the waker so notifications arriving between the start of
            // `ui()` and waker registration are reflected on this first frame.
            self.poll_persistence_status();
            let cpui_theme = self.theme.to_cpui_theme();
            ui.set_themes(cpui_theme, cpui_theme);
            ui.set_appearance(Appearance::Dark);
            // A window made anew (the settings shown again from the tray) has not been told
            // yet, whatever the one before it was told.
            self.main_on_top = None;
        }
        // Always on top as it is saved now: the control panel's quick setting changes it too.
        let on_top: bool = self.config.read(keys::ENABLE_FOREGROUND);
        if self.main_on_top != Some(on_top) {
            self.main_on_top = Some(on_top);
            self.foreground = on_top;
            ui.set_always_on_top(on_top);
        }

        if should_quit {
            self.shutdown_on_exit();
            ui.quit();
            return;
        }

        // A window drawn with the keyboard after it was minimized is back: the app's next turn
        // reads so. CPUI runs `update` on a wake, not when the window comes back. Once for each
        // time it was minimized: a wake also redraws the window, and a minimized window that
        // still draws would otherwise wake the app again and again.
        if self.main_minimized && ui.window_focused() && !std::mem::replace(&mut self.restore_woken, true) {
            ui.waker().wake();
        }
        // The visibility hotkey minimizes here, where there is a window to ask.
        if self.visibility_hotkey.frame() {
            ui.minimize_window();
        }

        let realtime_snap = self.realtime.as_ref().map(|rt| rt.snapshot());
        if let Some(ref snap) = realtime_snap {
            self.sync_realtime_fields(snap);
        }
        // The desktop captions follow their settings, also while the settings page is not shown.
        if let Some(realtime) = &self.realtime {
            realtime.set_desktop_caption_look(DesktopCaptionLook::from_config(&self.config));
        }
        let mut realtime_actions = RealtimeActions::default();

        let theme = self.theme;
        let voice_wait = self.read_voice();
        let voice_ended = self.core_link.as_ref().is_some_and(|link| link.exit_code().is_some());
        if let Some(wait) = voice_wait.filter(|_| !voice_ended) {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let voice_ready = self.core_link.as_deref().is_some_and(CoreLink::is_ready);
        let voice_state = self.voice.state().clone();
        let config_path_text = self.config.path().display().to_string();
        let page_heading = PAGE_HEADING.to_string();
        // The top bar follows a setup even after the user leaves Advanced.
        if let Some(link) = &self.core_link
            && let Some(wait) = self.runtimes.poll(link, Instant::now())
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let waits_for_restart = self.font_waits_for_restart()
            || self.compute_device_waits_for_restart()
            || self.runtimes.waits_for_restart();
        let settings_file = tr!(text::developer::SETTINGS_FILE, path = config_path_text).to_string();
        let mut clicked_save = false;
        let mut clicked_reload = false;
        let mut stop_speech_clicked = false;
        let mut toggle_mute_clicked = false;
        let mut foreground_changed = false;
        let mut auto_clear_changed = false;
        let mut show_resend_changed = false;
        let mut clicked_row: Option<usize> = None;
        let mut list_response: Option<Response> = None;

        // Every other row of the developer tools' list of settings is raised to the surface, and
        // the chosen one takes the selection's fill, as a navigation rail's does.
        let stripe = theme.palette.surface;
        let selected_bg = theme.palette.selected;
        let row_count = self.config_rows.len();
        let developer_tools = self.shows_developer_tools();
        let scaling_display = format_scaling_label(self.ui_scaling, theme.ui_scaling_percent);
        let (status_tone, status_message) = self.effective_status();
        let show_footer = developer_tools
            || self.active_save_failure.is_some()
            || self.last_error.is_some()
            || matches!(status_tone, ReadoutTone::Warning | ReadoutTone::Failed);

        // Switch to a single unified root scroll container whenever vertical room is tight relative
        // to the active UI scale (for example 400×300 at any 40..=200% scale, or high scaling on
        // compact windows) so the settings body can never collapse to zero height.
        let (win_w, win_h) = ui.window_size();
        // The title bar and the window's border are not room for the settings.
        let mut title_bar = self.title_bar.take();
        let chrome_input = title_bar.as_mut().map(|host| self.sync_window_chrome(ui, host, &theme));
        if let Some(rect) = chrome_input.as_ref().and_then(|input| input.moved_to) {
            self.save_window_place(rect);
        }
        let chrome_height = title_bar.as_ref().map_or(0.0, |_| {
            let metrics = TitleBarMetrics::new(&theme, win_w, ui.window_maximized(), ui.scale_factor());
            metrics.content_top() + 2.0 * metrics.frame_inset
        });
        let close_hides_to_tray = self.close_hides_to_tray();
        let win_h = win_h - chrome_height;
        let scale_factor = theme.ui_scaling_percent as f32 / 100.0;
        let use_unified_scroll = win_h < (360.0 * scale_factor).max(400.0);

        let mut body_rect = Rect::default();
        let mut footer_rect = Rect::default();

        // The frame draws the menu, the search and the page; this screen draws the page's content.
        let mut frame = std::mem::take(&mut self.frame);
        let frame_config = Arc::clone(&self.config);
        let frame_core = self.core_link.clone();
        // While the microphone can be stopped, keep its page in the menu regardless of the uses
        // picked so the Stop button remains reachable.
        let kept_pages: &[PageId] = if realtime_snap.as_ref().is_some_and(stop_is_offered) {
            &[PageId::Transcription]
        } else {
            &[]
        };
        // Whether a virtual cable is needed here is read once, whichever page is open: the
        // search then finds the guide from any page. Reading it plays nothing.
        if let Some(link) = self.core_link.clone()
            && self.virtual_mic.status().is_none()
        {
            self.virtual_mic.poll(&link, Instant::now());
        }
        // The sections this run does not draw: the search leaves their settings out.
        let mut absent_sections = Vec::new();
        if !crate::hotkeys_page::proxy_enabled(&self.config) {
            absent_sections.push(sections::HOTKEYS_PROXY);
        }
        if realtime_snap.is_none() {
            absent_sections.push(sections::VOICE_ROUTE);
        }
        if !self.virtual_mic.is_supported() {
            absent_sections.push(sections::VIRTUAL_MIC);
        }
        // The desktop captions' rows are drawn only where this PC can show them.
        if !realtime_snap.as_ref().is_some_and(|snap| snap.caption_overlay_available) {
            absent_sections.extend([sections::VR_DESKTOP, sections::VR_DESKTOP_LOOK]);
        }
        // "Start with SteamVR" exists only where SteamVR can start the app: asked once, on any
        // page, so that the search leads to the row only where it is drawn.
        if let Some(link) = &self.core_link {
            self.captions.poll_support(link);
        }
        if self.captions.steamvr_supported() != Some(true) {
            absent_sections.push(sections::VR_STEAMVR);
        }
        // A check or a fetch of an update that runs is looked at on any page, and so is what
        // the core's check at start found: the Updater page shows it when it is opened.
        if let Some(wait) = self.updater.poll(self.core_link.as_deref(), &self.config) {
            ui.request_repaint_after(wait);
        }
        // An update that is ready restarts the app, as the user's press on its button asked:
        // the restart, once the core has stopped, puts it in place.
        if self.updater.take_restart() {
            self.platform.commands.send(AppCommand::Restart);
        }
        // The check, the update channel and the check at start exist only for copies that look
        // for updates.
        if !matches!(self.platform.updater.mode(), astarot_platform::UpdateMode::Install | astarot_platform::UpdateMode::Manual) {
            absent_sections.push(sections::UPDATER_CHECK);
            absent_sections.push(sections::UPDATER_SETTINGS);
        }
        // The filter of Whisper's results is drawn only while a Whisper engine is chosen.
        let whisper = self.config.transcription().engine.as_deref().is_some_and(|engine| crate::transcription_page::WHISPER_ENGINES.contains(&engine));
        if !whisper {
            absent_sections.push(sections::TRANSCRIPTION_FILTER);
        }
        let frame_cx = FrameContext {
            theme: &theme,
            config: &frame_config,
            core: frame_core.as_deref(),
            width: win_w,
            in_scroll: use_unified_scroll,
            absent_sections: &absent_sections,
            kept_pages,
        };

        let wide_mute = win_w > 1100.0 * scale_factor;
        let current_page = frame.page();
        let mut stop_announced = self.stop_announced;

        let mut actions = |ui: &mut Ui<'_>| {
            render_voice_actions(ui, &theme, voice_ready, &voice_state, wide_mute, &mut stop_speech_clicked, &mut toggle_mute_clicked);
        };
        let mut content = |ui: &mut Ui<'_>| {
        if use_unified_scroll {
            let (_, body_resp) = ui.column().fill().children_with_response(|ui| {
                self.talk_frame(ui, false);
                // CPUI skips offscreen controls in Tab order. Keep the two voice actions
                // in view while the heading, notice and settings scroll together.
                ui.row().w_fill().px(12.0).py(6.0).bg(theme.palette.canvas).children(&mut actions);
                let (_, area) = ui.scroll()
                    .fill()
                    .p(12.0)
                    .gap(6.0)
                    .bg(theme.palette.canvas)
                    .children_with_response(|ui| {
                        render_settings_top_bar(
                            ui,
                            &theme,
                            &page_heading,
                            current_page,
                            waits_for_restart,
                            &voice_state,
                            &mut stop_announced,
                            |_| {},
                        );
                        if developer_tools {
                            ui.text(&settings_file)
                                .mono()
                                .text_size(theme.typography.description)
                                .text_color(theme.palette.secondary_text)
                                .truncate();
                        }

                        frame.show(ui, &frame_cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                        self.render_settings_body(
                            ui,
                            page,
                            &theme,
                            &scaling_display,
                            stripe,
                            selected_bg,
                            row_count,
                            developer_tools,
                            realtime_snap.as_ref(),
                            &mut realtime_actions,
                            &mut foreground_changed,
                            &mut auto_clear_changed,
                            &mut show_resend_changed,
                            &mut clicked_row,
                            &mut list_response,
                        );
                        });

                        if show_footer {
                            let (_, f_resp) =
                                ui.column().w_fill().gap(6.0).children_with_response(|ui| {
                                    render_footer_bar(
                                        ui,
                                        &theme,
                                        self.save_count,
                                        &scaling_display,
                                        row_count,
                                        developer_tools,
                                        status_tone,
                                        &status_message,
                                        &mut clicked_save,
                                        &mut clicked_reload,
                                    );
                                });
                            footer_rect = f_resp.rect();
                        }
                    });
                frame.end_host_scroll(ui, &area);
            });
            body_rect = body_resp.rect();
        } else {
            ui.column()
                .fill()
                .p(12.0)
                .gap(6.0)
                .bg(theme.palette.canvas)
                .children(|ui| {
                    self.talk_frame(ui, false);
                    render_settings_top_bar(
                        ui,
                        &theme,
                        &page_heading,
                        current_page,
                        waits_for_restart,
                        &voice_state,
                        &mut stop_announced,
                        &mut actions,
                    );

                    let (_, body_resp) = ui.column().fill().children_with_response(|ui| {
                        // The menu and the page scroll on their own inside the frame.
                        ui.column().fill().gap(6.0).children(|ui| {
                            if developer_tools {
                                ui.text(&settings_file)
                                    .mono()
                                    .text_size(theme.typography.description)
                                    .text_color(theme.palette.secondary_text)
                                    .truncate();
                            }

                            frame.show(ui, &frame_cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                            self.render_settings_body(
                                ui,
                                page,
                                &theme,
                                &scaling_display,
                                stripe,
                                selected_bg,
                                row_count,
                                developer_tools,
                                realtime_snap.as_ref(),
                                &mut realtime_actions,
                                &mut foreground_changed,
                                &mut auto_clear_changed,
                                &mut show_resend_changed,
                                    &mut clicked_row,
                                &mut list_response,
                            );
                            });
                        });
                    });
                    body_rect = body_resp.rect();

                    if show_footer {
                        let (_, f_resp) = ui.column().w_fill().gap(6.0).children_with_response(|ui| {
                            render_footer_bar(
                                ui,
                                &theme,
                                self.save_count,
                                &scaling_display,
                                row_count,
                                developer_tools,
                                status_tone,
                                &status_message,
                                &mut clicked_save,
                                &mut clicked_reload,
                            );
                        });
                        footer_rect = f_resp.rect();
                    }
                });
        }
        };
        let window_actions = match title_bar.as_mut() {
            Some(host) => {
                let input = chrome_input.unwrap_or_default();
                let button = |button: ChromeButton| match button {
                    ChromeButton::Minimize => TitleBarButton::Minimize,
                    ChromeButton::Maximize => TitleBarButton::Maximize,
                    ChromeButton::Close => TitleBarButton::Close,
                };
                let minimize = TITLE_BAR_MINIMIZE.to_string();
                let maximize = TITLE_BAR_MAXIMIZE.to_string();
                let close = title_bar_close_label(close_hides_to_tray).to_string();
                let config = TitleBarConfig {
                    title: &host.title,
                    labels: TitleBarLabels { minimize: &minimize, maximize: &maximize, close: &close },
                    native_pointer: input.native_pointer.then(|| TitleBarPointer {
                        hovered: input.hovered.map(button),
                        pressed: input.pressed.map(button),
                    }),
                    corner_radius: if input.rounded_corners { WINDOW_CORNER_RADIUS } else { 0.0 },
                };
                let ((), mut actions) = window_frame(ui, &theme, config, &mut host.state, content);
                // A right click on the caption, which only the OS saw.
                if let Some((x, y)) = input.window_menu {
                    ui.show_window_menu(x, y);
                }
                for clicked in input.clicked {
                    match clicked {
                        ChromeButton::Minimize => actions.minimize = true,
                        // Each click toggles: two since the last frame leave the window as it is.
                        ChromeButton::Maximize => actions.toggle_maximize ^= true,
                        ChromeButton::Close => actions.close = true,
                    }
                }
                actions
            }
            None => {
                content(ui);
                TitleBarActions::default()
            }
        };
        self.title_bar = title_bar;
        self.frame = frame;
        self.stop_announced = stop_announced;
        if stop_speech_clicked {
            if let Some(link) = self.core_link.clone() {
                self.voice.press_stop(&link, Instant::now());
                self.read_voice();
            }
            ui.request_repaint();
        }
        if toggle_mute_clicked {
            self.apply_command(AppCommand::ToggleMute);
            ui.request_repaint();
        }
        let frame_layout = self.frame.layout();
        let rail_width = if frame_layout.menu.w > 0.0 {
            frame_layout.menu.x + frame_layout.menu.w
        } else if frame_layout.compact {
            sidebar_compact_width(&theme)
        } else {
            sidebar_width(&theme)
        };
        place_toasts(ui, &theme, ToastPlacement::Settings, rail_width, frame_layout.page.y.max(0.0));
        // A row of the page led to another page: it is shown from the next frame, whichever of
        // the two layouts drew the page.
        if let Some(page) = self.page_to_open.take() {
            if page != PageId::Transcription || self.frame.page() != PageId::TalkAi
                || !self.frame.open_setting(crate::transcription_page::rows::LISTENING_MODEL)
            {
                self.frame.open_page(page);
            }
            ui.request_repaint();
        }
        if self.frame.take_config_written() {
            self.refresh_config_rows();
        }
        // A theme the core saved since the last frame is the one to draw with.
        // The theme and the value it is compared with come from one read: a theme saved
        // between two reads would otherwise be marked as drawn while another is drawn.
        let appearance = self.config.appearance();
        if appearance.theme != self.applied_theme {
            self.theme = theme_of(&appearance, self.platform.accessibility.prefers_reduced_motion());
            self.applied_theme = appearance.theme;
            ui.set_theme(self.theme.to_cpui_theme());
            ui.request_repaint();
        }
        if apply_saved_language(ui, &self.config, &mut self.applied_language) {
            self.platform.tray.set_labels(tray_labels());
            // Only the option labels are cached. Reloading all settings would discard edits.
            self.font_options = build_font_options(&self.font_family, &self.font_config.strategy);
            self.compute_device_options = compute_device_options(&self.compute_devices);
            if let Some(device) = self.compute_devices.iter().find(|device| compute_device_key(device) == self.selected_compute_device_key) {
                self.compute_type_options = build_compute_type_options(&device.compute_types, &self.compute_type);
            }
        }

        if let Some(prev_unified) = self.prev_unified_scroll
            && prev_unified == use_unified_scroll
            && body_rect.h > 0.0
        {
            self.last_layout = Some(LayoutMetrics {
                unified_scroll: prev_unified,
                body_rect,
                footer_rect,
            });
        } else {
            self.last_layout = None;
        }
        self.prev_unified_scroll = Some(use_unified_scroll);

        // Apply mutations directly against `astarot_core::config::Config`.
        self.commit_llm_instructions();
        self.commit_compute_device();
        self.commit_compute_type();
        self.commit_font_family();
        // A slider saves when it is let go (DESIGN.md): a step by the keyboard or by assistive
        // technology holds nothing, and is saved at once.
        if !self.ui_scaling_held {
            self.commit_ui_scaling(ui);
        }

        if foreground_changed {
            match self.config.write(keys::ENABLE_FOREGROUND, self.foreground) {
                Ok(stored) => {
                    self.foreground = stored;
                    self.main_on_top = Some(stored);
                    ui.set_always_on_top(stored);
                    self.record_write_ok(if stored {
                        tr!(text::status::FOREGROUND_ON).to_string()
                    } else {
                        tr!(text::status::FOREGROUND_OFF).to_string()
                    });
                }
                Err(_) => self.record_write_err(keys::ENABLE_FOREGROUND.name(), text::status::REFUSED_UPDATE),
            }
        }
        if auto_clear_changed {
            match self
                .config
                .write(keys::AUTO_CLEAR_MESSAGE_BOX, self.auto_clear_message_box)
            {
                Ok(stored) => {
                    self.auto_clear_message_box = stored;
                    self.record_write_ok(if stored {
                        tr!(text::status::AUTO_CLEAR_ON).to_string()
                    } else {
                        tr!(text::status::AUTO_CLEAR_OFF).to_string()
                    });
                }
                Err(_) => {
                    self.record_write_err(keys::AUTO_CLEAR_MESSAGE_BOX.name(), text::status::REFUSED_UPDATE)
                }
            }
        }
        if show_resend_changed {
            match self
                .config
                .write(keys::SHOW_RESEND_BUTTON, self.show_resend_button)
            {
                Ok(stored) => {
                    self.show_resend_button = stored;
                    self.record_write_ok(if stored {
                        tr!(text::status::RESEND_BUTTON_ON).to_string()
                    } else {
                        tr!(text::status::RESEND_BUTTON_OFF).to_string()
                    });
                }
                Err(_) => {
                    self.record_write_err(keys::SHOW_RESEND_BUTTON.name(), text::status::REFUSED_UPDATE)
                }
            }
        }
        if let Some(i) = clicked_row {
            self.selected_row = Some(i);
        }
        if clicked_save {
            let _ = self.save_now();
        }
        if clicked_reload {
            self.sync_from_config();
            ui.set_theme(self.theme.to_cpui_theme());
            self.record_write_ok(tr!(text::developer::RELOADED).to_string());
        }

        // Started or stopped here, Mic input takes no start that waited for the core's first
        // answers: it would undo what was asked last.
        if realtime_actions.start_mic || realtime_actions.stop_mic {
            self.switches.forget_queued(Feature::MicInput);
            self.tray_mic_asked = false;
        }
        if let Some(ref realtime) = self.realtime {
            if realtime_actions.start_mic {
                realtime.start_mic_pipeline();
            }
            if realtime_actions.stop_mic {
                realtime.stop_mic_pipeline();
            }
            if realtime_actions.refresh_mics {
                realtime.refresh_mic_devices();
            }
            // The switch first: with it on, the select is disabled and has nothing to say.
            if self.auto_mic_select != self.persisted_auto_mic_select {
                self.persisted_auto_mic_select = self.auto_mic_select;
                realtime.set_auto_mic_select(self.auto_mic_select);
            } else if self.selected_mic != self.persisted_mic {
                self.persisted_mic = self.selected_mic.clone();
                if !self.selected_mic.is_empty() {
                    realtime.select_mic_device(&self.selected_mic);
                }
            }
            // The hotkeys start from what the screen asked for until the core answers it.
            if realtime_actions.translation_toggled {
                self.switches.note_asked(Feature::Translation, self.realtime_translation, Instant::now());
                self.translation_hotkey.ask(self.realtime_translation, Instant::now());
                realtime.set_translation_enabled(self.realtime_translation);
            }
            if realtime_actions.chatbox_toggled {
                realtime.set_send_to_chatbox(self.realtime_chatbox);
            }
            if realtime_actions.tts_toggled {
                self.switches.note_asked(Feature::Tts, self.realtime_tts, Instant::now());
                self.tts_hotkey.ask(self.realtime_tts, Instant::now());
                realtime.set_tts_enabled(self.realtime_tts);
            }
            if realtime_actions.caption_overlay_toggled {
                realtime.set_caption_overlay_enabled(self.realtime_caption_overlay);
            }
        }

        if window_actions.minimize {
            ui.minimize_window();
        }
        if window_actions.toggle_maximize {
            ui.set_window_maximized(!ui.window_maximized());
        }
        if window_actions.close {
            self.request_close(ui);
        }

        // The virtual microphone guide, over the settings while it is open. It keeps looking for
        // a cable and takes its test's answer whichever page is open under it.
        if self.virtual_mic.is_open()
            && let Some(link) = self.core_link.clone()
        {
            if let Some(wait) = self.virtual_mic.poll(&link, Instant::now()) {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            let action = self.virtual_mic.show_guide(ui, &theme, Some(&link), self.platform.urls.as_ref());
            if action == Some(GuideAction::OpenTtsSettings) {
                self.frame.open_page(PageId::Tts);
            }
        }

        // The one-time notice about usage data: asked of the core once it is ready, and shown
        // over the settings while an answer is pending. Nothing is sent before the answer.
        if let Some(link) = self.core_link.clone() {
            self.telemetry.poll(&link);
            self.telemetry.show_notice(ui, &theme, Some(&link));
            // The first-run setup opens by itself once, after the notice is settled.
            self.first_run.poll(&link, self.telemetry.is_settled());
        }
        if self.first_run.is_open() {
            self.show_first_run(ui, &theme);
        }

        // What the core says by itself: its notices show here unless the control panel is open
        // and shows them, and a start-up that failed is said over the settings.
        if let Some(link) = self.core_link.clone() {
            self.hear_notices(&link);
            // A panel that is minimized draws nothing and takes no notice: they show here then.
            let panel_wait = self.panel_drawn.and_then(|drawn| PANEL_SHOWS_FOR.checked_sub(drawn.elapsed()));
            match panel_wait {
                // Left to the panel for now. Looked at again when its time is up: a panel that
                // was minimized meanwhile has taken nothing, and the notices then show here.
                Some(wait) => ui.request_repaint_after(wait.max(Duration::from_millis(16))),
                None => self.show_notices(ui),
            }
            self.show_startup_failure(ui, &theme, &link);
        }

        // After everything that may have asked for a picker in this frame.
        self.dialog_pump.pump(ui, self.platform.dialogs.as_ref());

        if self
            .bench
            .end_frame(ui, render_start, is_new_frame, list_response.as_ref(), row_count)
        {
            self.shutdown_on_exit();
            ui.quit();
        }
    }

    /// The one place that decides what closing the window does: the close button, Alt+F4, the
    /// system menu and the taskbar all end here. With a tray icon the window hides and the app
    /// keeps running; otherwise it shuts down.
    fn close_requested(&mut self, window: Window) -> bool {
        if window == talk_ai::window() {
            if let Some(link) = &self.core_link {
                link.control_talk_ai(TalkAction::Stop, self.talk_indicator.pill_generation);
            }
            return false;
        }
        if window == quick_chat_window() {
            // Closes by itself, as Esc closes it: what is typed stays for the next time.
            self.quick_chat_closed();
            return true;
        }
        if window != Window::MAIN {
            // The control panel closes by itself: the app and the main window go on. What is
            // typed in its message box stays; VRChat's typing indicator goes with the panel.
            self.panel_theme = None;
            self.panel_drawn = None;
            self.panel_on_top = None;
            self.io_flow.forget();
            if let Some(link) = self.core_link.clone() {
                self.message.left(&link);
            }
            return true;
        }
        // Closing the window leaves the field too: what is typed is saved, as on leaving it.
        // So is what is typed on the advanced page, also when the app stays in the tray.
        self.save_llm_instructions_on_leaving();
        self.downloads.set_catalog_visible(false);
        self.advanced.left(&self.config, self.core_link.as_deref());
        self.talk_ai.left(self.core_link.as_deref());
        self.ocr.left(&self.config, self.core_link.as_deref());
        self.translation_page.left(&self.config, self.core_link.as_deref());
        self.transcription_page.left(&self.config, self.core_link.as_deref());
        self.tts_page.left(&self.config, self.core_link.as_deref());
        self.rvc.left(&self.config, self.core_link.as_deref());
        self.saved_phrases.left(&self.config, self.core_link.as_deref());
        self.experimental.left(&self.config, self.core_link.as_deref());
        // A volume check stops with the window: no device stays open for a meter nobody sees.
        // What is typed on the Device and Appearance pages is sent as on leaving them.
        self.device.left(&self.config, self.core_link.as_deref());
        self.appearance.left(&self.config, self.core_link.as_deref());
        // The hotkeys paused for their page work again, also while the window is hidden.
        self.hotkeys_page.left(&self.config, self.core_link.as_deref(), self.platform.hotkeys.as_ref());
        if self.close_hides_to_tray() {
            if self.platform.chrome.hide_window() {
                // Hidden in the tray, the window may still draw: its Hotkeys page does not
                // pause the hotkeys again until it is shown.
                self.hidden_in_tray = true;
                return false;
            }
            if self.main_window_options.is_some() {
                // No window host hides it: the window closes, the app stays, and the tray opens
                // the window again. The next window sets itself up as the first one did.
                self.closed_to_tray = true;
                self.appearance_initialized = false;
                return true;
            }
        }
        // Closing for good: nothing stays in the tray, and no other window keeps the app.
        self.closed_to_tray = false;
        self.ended = true;
        self.save_typed_before_exit();
        self.shutdown_on_exit();
        true
    }

    /// Runs when the app starts, when it is woken and after a window closes, also while no
    /// window draws: carries out what the OS side left in `Platform::commands`.
    fn update(&mut self, app: &mut AppControl<'_>) {
        // Asked here and not in `ui`: a minimized window draws no frame on Windows.
        let minimized = app.is_window_minimized(Window::MAIN);
        if minimized && !self.main_minimized {
            // Minimized again: its next return asks for a turn again.
            self.restore_woken = false;
        }
        self.main_minimized = minimized;
        self.visibility_hotkey.observe(self.main_minimized);
        if !self.commands_waker_set {
            self.commands_waker_set = true;
            self.advanced.set_folder_waker(app.waker());
            let waker = app.waker();
            self.platform.commands.set_waker(Arc::new(move || waker.wake()));
        }
        // While the window is hidden in the tray, or closed with the app in the tray, no page is
        // seen: a change of a hotkey that was on its way is waited for here, and the hotkeys are
        // bound again once it is answered; a volume check that was being started as the window
        // went is stopped from here once it is answered.
        if self.hidden_in_tray || self.closed_to_tray || self.window_minimized() {
            self.downloads.set_catalog_visible(false);
            self.hotkeys_page.left(&self.config, self.core_link.as_deref(), self.platform.hotkeys.as_ref());
            self.device.left(&self.config, self.core_link.as_deref());
            // A phrase typed on the Saved phrases page is saved as on leaving it: no frame of the
            // page notices that it went.
            self.saved_phrases.left(&self.config, self.core_link.as_deref());
            // A name typed on the Experimental features page is saved as on leaving it: no frame
            // of the page notices that it went.
            self.experimental.left(&self.config, self.core_link.as_deref());
        }
        if app.windows().contains(&Window::MAIN) {
            self.main_window_is_open();
        }
        // With a tray icon the voice is read every second, also while no window draws: the
        // tray menu's Stop speech and Mute then say what a press would do now.
        if self.voice_clock.is_none() && self.core_link.is_some() && self.platform.tray.is_available() {
            let waker = app.waker();
            self.voice_clock = VoiceClock::start(move || waker.wake());
        }
        // The voice's answers first, so that a command reads the state as the core has it; the
        // presses that waited are made only after the commands, below.
        self.read_voice();
        // Also while no window draws: a stop of the GPU check pressed before the check ran is
        // sent, and a folder of the logs saved with "Open" is opened once it is taken.
        if let Some(link) = self.core_link.clone() {
            let now = Instant::now();
            let _ = self.advanced.poll_away(&link, now);
            let recognition = self.transcription_page.poll_background(&link, &self.config, now);
            let speech = self.tts_page.poll_background(&link, &self.config, now);
            let catalog = if self.downloads.has_workflow() {
                self.downloads.poll_with(&link, Some(&self.config), now)
            } else { None };
            let talk = self.update_talk(app);
            let switching = self.realtime.as_ref()
                .is_some_and(|controller| self.io_flow.finish_switch(controller))
                .then_some(Duration::from_millis(30));
            if let Some(wait) = [recognition, speech, catalog, talk, switching].into_iter().flatten().min() {
                if self.model_wake.is_none() {
                    self.model_wake = model_timer(app.waker());
                }
                if let Some(timer) = &self.model_wake {
                    if timer.send(now + wait.max(Duration::from_millis(16))).is_err() && talk.is_some() {
                        link.stop_talk_ai();
                    }
                } else if talk.is_some() {
                    link.stop_talk_ai();
                }
            } else {
                self.model_wake = None;
            }
        }
        // Also while no window draws (a minimized one draws no frame): an install that has ended
        // woke the app, and a ready one restarts it as the user's press asked, as in a frame.
        self.updater.poll_install();
        if self.updater.take_restart() {
            self.platform.commands.send(AppCommand::Restart);
        }
        for command in self.platform.commands.drain() {
            match self.apply_command(command) {
                CommandEffect::None => {}
                CommandEffect::FocusMainWindow => app.focus_window(Window::MAIN),
                CommandEffect::ReopenMainWindow => {
                    if let Some(options) = &self.main_window_options {
                        app.open_window(Window::MAIN, options.clone());
                    }
                }
                CommandEffect::OpenControlPanel => {
                    let panel = control_panel_window();
                    if app.windows().contains(&panel) {
                        app.focus_window(panel);
                    } else {
                        // The new window has not been told to stay on top. Forgotten here and
                        // not only where the panel closes: a frame drawn after the close was
                        // asked for tells the closing window again.
                        self.panel_on_top = None;
                        app.open_window(panel, self.control_panel_options());
                    }
                }
                CommandEffect::OpenQuickChat => {
                    let window = quick_chat_window();
                    // The field takes the keyboard in the window's next frame, also when the
                    // window was open behind another one.
                    self.quick_chat.opened();
                    if app.windows().contains(&window) {
                        app.focus_window(window);
                    } else {
                        self.quick_chat_theme = None;
                        app.open_window(window, self.quick_chat_options());
                    }
                }
                CommandEffect::Quit => {
                    app.quit();
                    return;
                }
            }
        }
        // After the commands: a press that waited for the core's first answers is carried out
        // here, and a second press already in the inbox takes it back before it is sent.
        self.sync_talk_band(app.is_window_visible(Window::MAIN));
        self.sync_voice();
        // A window closed to the tray leaves no window open and the app running. That holds
        // until the window is seen open again: a window asked for is not open yet when this
        // turn ends, and one that could not be made leaves the tray able to ask again.
        // Once the main window closed for good the core is stopped, so the app ends although
        // the control panel may still be open.
        if self.ended || (app.windows().is_empty() && !self.closed_to_tray) {
            app.quit();
        }
    }
}

/// What is left for CPUI to do after [`SettingsApp::apply_command`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandEffect {
    None,
    /// Bring the main window to the front with the keyboard, restoring it if minimized.
    FocusMainWindow,
    /// Open the main window again after it closed to the tray.
    ReopenMainWindow,
    /// Open the control panel's window, or bring it to the front when it is open.
    OpenControlPanel,
    /// Open the Quick Chat window with the keyboard in its field, or bring it to the front.
    OpenQuickChat,
    /// Close every window and end the window loop.
    Quit,
}

impl SettingsApp {
    /// The hotkey actions (the names in `HOTKEYS`) this screen can carry out. Only these are
    /// bound: a key bound for nothing would be taken from every other program for no effect.
    pub const SERVED_HOTKEYS: [&'static str; 13] = crate::hotkeys_page::SERVED;


    /// Carries out the hotkey action `action`, as pressing the control on the screen does.
    fn press_hotkey(&mut self, action: &str) -> CommandEffect {
        if let Some(control) = TalkAction::from_hotkey(action) {
            if let Some(link) = &self.core_link {
                link.control_talk_ai(control, link.talk_ai().generation);
            }
            return CommandEffect::None;
        }
        match action {
            // Minimizes the window, or brings back the window this key minimized. A second
            // press before the window was minimized takes the first one back.
            "toggle_vrct_visibility" => match self.visibility_hotkey.press(self.main_minimized) {
                VisibilityPress::Restore => self.apply_command(AppCommand::ShowMainWindow),
                VisibilityPress::Minimize | VisibilityPress::Cancel => CommandEffect::None,
            },
            // The core answers a switch a moment later: a press in between starts from what
            // the press before it asked for, so two presses flip the switch twice.
            "toggle_translation" => {
                if let Some(realtime) = &self.realtime {
                    let now = Instant::now();
                    let on = self.translation_hotkey.press(realtime.snapshot().translation_enabled, now);
                    realtime.set_translation_enabled(on);
                    // The panel's switch waits for the same answer.
                    self.switches.note_asked(Feature::Translation, on, now);
                }
                CommandEffect::None
            }
            "toggle_tts" => {
                if let Some(realtime) = &self.realtime {
                    let now = Instant::now();
                    let on = self.tts_hotkey.press(realtime.snapshot().tts_enabled, now);
                    realtime.set_tts_enabled(on);
                    self.switches.note_asked(Feature::Tts, on, now);
                }
                CommandEffect::None
            }
            // The same presses as the control panel's two buttons and the tray menu's two items.
            "stop_voice" => self.apply_command(AppCommand::StopSpeech),
            "toggle_voice_mute" => self.apply_command(AppCommand::ToggleMute),
            // The same presses as the control panel's switches, with their rules: a switch that
            // misses something is not turned on, and the panel shows why.
            "toggle_transcription_send" => self.press_switch(Feature::MicInput),
            "toggle_transcription_receive" => self.press_switch(Feature::Listening),
            "toggle_rvc" => self.press_switch(Feature::Rvc),
            "open_quick_chat" => CommandEffect::OpenQuickChat,
            // A saved phrase's key: the phrase is sent as typed text, or its audio plays.
            phrase if crate::saved_phrases_page::slot_number(phrase).is_some() => {
                if self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE))
                    && !crate::saved_phrases_page::slot_of(&self.config.read_json(keys::SAVED_PHRASES), phrase).text.trim().is_empty()
                {
                    self.notices.add(Notice {
                        tone: NoticeTone::Warning,
                        text: astarot_i18n::keys::cpui::LOG_FOLDER_PENDING.to_string(),
                        key: "log_folder_pending".into(),
                        sticky: false,
                        replaces: None,
                    });
                } else if let Some(link) = self.core_link.clone() {
                    self.phrase_sender.send(&self.config, &link, phrase, &mut self.notices);
                }
                CommandEffect::None
            }
            // An action this screen does not serve is never bound; one that arrives anyway does
            // nothing.
            _ => CommandEffect::None,
        }
    }

    /// A feature switch pressed by its hotkey: the same press as on the control panel, with the
    /// state of this moment. Asks for no window.
    fn press_switch(&mut self, feature: Feature) -> CommandEffect {
        if let Some(link) = self.core_link.clone() {
            let now = Instant::now();
            let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
            let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
            // The answers that came since the panel last drew, so the press starts from them.
            self.switches.poll(&link, now, &inputs);
            self.press_switch_with(feature, &link, &inputs, now);
        }
        CommandEffect::None
    }

    /// Presses a switch, and tells the hotkeys of Translation and Text to speech what was asked:
    /// a hotkey pressed before the core answers then starts from it, and takes a start back
    /// where it would otherwise ask for it a second time.
    fn press_switch_with(&mut self, feature: Feature, link: &CoreLink, inputs: &SwitchInputs<'_>, now: Instant) {
        if self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE))
            && self.switches.view(feature, inputs, now).starts_capture()
        {
            self.notices.add(Notice {
                tone: NoticeTone::Warning,
                text: astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string(),
                key: "log_folder_capture_pending".into(),
                sticky: false,
                replaces: None,
            });
            return;
        }
        let pressed = self.switches.press(feature, link, self.realtime.as_deref(), inputs, now);
        // Mic input's start that waited and was taken back, from wherever: the tray no longer
        // asked for it.
        if feature == Feature::MicInput && !self.switches.is_queued(Feature::MicInput) {
            self.tray_mic_asked = false;
        }
        if !pressed {
            return;
        }
        match (feature, self.switches.asked_of(feature)) {
            (Feature::Translation, Some(target)) => self.translation_hotkey.ask(target, now),
            (Feature::Tts, Some(target)) => self.tts_hotkey.ask(target, now),
            _ => {}
        }
    }

    /// Makes the press that waited for the core's first answers, once they are in.
    fn press_queued_switch(&mut self, link: &CoreLink, inputs: &SwitchInputs<'_>, now: Instant) {
        for feature in self.switches.take_queued(inputs, now) {
            self.press_switch_with(feature, link, inputs, now);
        }
    }

    /// Stop speech and Mute as the core has them now, for the control panel and the tray menu.
    pub fn voice(&self) -> &VoiceControls {
        &self.voice
    }

    fn check_project_stop(&mut self) {
        if let Some(controller) = &self.realtime {
            let epoch = controller.backend().core().delivery_epoch();
            if self.project_epoch != epoch {
                self.project_epoch = epoch;
                self.tray_mic_asked = false;
                self.translation_hotkey = Default::default();
                self.tts_hotkey = Default::default();
                self.switches.cancel_project_starts();
            }
        }
    }

    /// [Self::read_voice], then the presses that waited for the core's first answers, once they
    /// are in. Returns how long until there is something to do again, or nothing without a core.
    pub fn sync_voice(&mut self) -> Option<Duration> {
        self.check_project_stop();
        let wait = self.read_voice();
        self.press_waiting();
        wait
    }

    /// Takes what the core answered about the voice, reads its state again when that is a
    /// second old, and tells the tray menu what its two voice items can do. Makes no press: a
    /// command in the inbox may still take back one that waits. Returns how long until there is
    /// something to do again, or nothing without a core.
    fn read_voice(&mut self) -> Option<Duration> {
        let link = self.core_link.clone()?;
        let now = Instant::now();
        self.hear_notices(&link);
        self.voice.poll(&link, now);
        let mut tray_voice = self.voice.state().tray_voice(link.is_ready());
        let talk = link.talk_ai();
        if talk.allows(TalkAction::Stop) {
            tray_voice.talk = Some((talk.generation, talk.mode == Some(crate::core_link::talk_ai::Mode::Proxy)));
        }
        // The menu's Mic input says what a press does, once the core is ready to take it.
        // A start on its way counts as on: a press then takes it back, as the panel's switch does.
        tray_voice.mic_input = self.realtime.as_ref().filter(|_| link.is_ready()).map(|realtime| {
            let snap = realtime.snapshot();
            snap.mic_active || snap.mic_request_pending || snap.phase == RealtimePhase::Starting
        });
        if self.tray_voice != Some(tray_voice) {
            self.tray_voice = Some(tray_voice);
            self.platform.tray.set_voice(Some(tray_voice));
        }
        Some(self.voice.next_poll(now))
    }

    /// Makes the presses that waited for the core's first answers, once they are in. Only after
    /// the inbox's commands: a second press there takes a waiting one back before it is sent.
    fn press_waiting(&mut self) {
        let Some(link) = self.core_link.clone() else { return };
        let now = Instant::now();
        // A switch pressed by its hotkey is answered here too, with no panel open: the voice
        // changer's start goes on once the core has named the microphone to convert.
        if self.switches.is_waiting() {
            let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
            let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
            self.switches.poll(&link, now, &inputs);
            // The tray's Mic input waits in the switch's own queue, so that a second press from
            // anywhere takes it back. Once the answers are in, a blocked one is not pressed: the
            // control panel opens with why, as nothing else shows it for a press from the tray.
            let mut mic_blocked = false;
            if self.tray_mic_asked && self.switches.is_known() {
                self.tray_mic_asked = false;
                // The press that waits makes the switch look on its way: the reason is read as
                // the switch would show it without that press.
                if self.switches.block_unqueued(Feature::MicInput, &inputs, now).is_some() {
                    self.switches.forget_queued(Feature::MicInput);
                    mic_blocked = true;
                }
            }
            self.press_queued_switch(&link, &inputs, now);
            // Said after the other presses that waited: each of them may show its own reason,
            // and the panel opened for the tray's press shows Mic input's.
            if mic_blocked {
                self.switches.explain(Feature::MicInput);
                self.platform.commands.send(AppCommand::OpenControlPanel);
            }
        }
    }

    /// Reads what the core said by itself since the last look. Why Chat reading did not start
    /// comes that way: it takes the place of the switch's own, vaguer refusal.
    fn hear_notices(&mut self, link: &CoreLink) {
        self.notices.poll(link);
        self.phrase_sender.poll(link, &mut self.notices);
        // The saved phrases' keys are bound while their feature is on, and only then.
        let served = crate::hotkeys_page::served_actions(&self.config);
        if self.served_bound != served {
            if !self.served_bound.is_empty() {
                self.hotkeys_page.rebind(&self.config, self.platform.hotkeys.as_ref());
            }
            self.served_bound = served;
        }
        if self.notices.heard("/run/enable_ocr_capture") {
            self.switches.dismiss_refusal(Feature::ChatReading);
        }
        self.follow_avatar(link);
    }

    /// Does what the avatar's toggles asked for: sets the translation switch, the text to speech
    /// switch and the single-line captions to their toggles' values with the same presses as the
    /// control panel's, once each has settled, and chooses the languages asked for.
    fn follow_avatar(&mut self, link: &CoreLink) {
        self.avatar_controls.hear(link, crate::avatar_controls::controls_on(&self.config));
        // Dropped languages (another avatar, the controls turned off) take their read with them,
        // also when nothing else waits.
        if !self.avatar_controls.has_language() {
            self.avatar_language_read = None;
        }
        if !self.avatar_controls.is_waiting() || !link.is_ready() {
            return;
        }
        let now = Instant::now();
        let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
        let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
        self.switches.poll(link, now, &inputs);
        // The single-line captions are set as by the captions page's own switch, through its row:
        // one change on its way at a time, whoever asked for it, and a refusal shows under the row
        // as for a press of it.
        let captions_writes = self.captions.writes_mut();
        captions_writes.poll(link);
        let captions_changing = captions_writes.is_pending(crate::captions_page::SMALL_LOG_ROW);
        let captions_on: bool = self.config.read(keys::OVERLAY_SMALL_LOG);
        let switches = &self.switches;
        let presses = self.avatar_controls.presses(|target| match target {
            Target::Translation | Target::Tts => {
                let feature = if target == Target::Translation { Feature::Translation } else { Feature::Tts };
                // Before the core's first answers the switches cannot be pressed for good: the
                // value waits here, where a change of avatar drops it.
                let view = switches.view(feature, &inputs, now);
                SwitchNow { on: view.on, changing: view.pending || !switches.is_known() }
            }
            Target::Captions => SwitchNow { on: captions_on, changing: captions_changing },
        });
        for target in presses {
            match target {
                Target::Translation => self.press_switch_with(Feature::Translation, link, &inputs, now),
                Target::Tts => self.press_switch_with(Feature::Tts, link, &inputs, now),
                Target::Captions => {
                    let change = crate::core_link::endpoint::set_enabled("overlay_small_log", !captions_on);
                    self.captions.writes_mut().send(link, crate::captions_page::SMALL_LOG_ROW, &change, None);
                }
            }
        }
        // The languages are chosen once their choices are read again: another screen may have
        // changed the preset in use since they were read. A language asked for later is read
        // for again, and an earlier read on its way is dropped.
        let asks = self.avatar_controls.language_asks();
        if self.avatar_controls.has_language() && self.avatar_language_read != Some(asks) {
            self.languages.refresh();
            self.avatar_language_read = Some(asks);
        }
        let _ = self.languages.poll(link, now);
        if self.languages.is_fresh()
            && self.avatar_language_read == Some(asks)
            && let Some((yours, key)) = self.avatar_controls.take_language()
        {
            // The language chosen already is not written again: the core takes a written
            // language as a change, and stops the microphone's speech in progress for it.
            let current = self.languages.view().and_then(|view| if yours { Some(view.yours) } else { view.targets.into_iter().next().map(|(key, _)| key) });
            let unchanged = current.as_deref() == Some(key.as_str());
            let asked = unchanged || if yours { self.languages.set_yours(link, &key) } else { self.languages.set_target(link, 0, &key) };
            // A change still on its way takes no other: this one is asked again next time.
            if !asked && self.languages.view().is_some_and(|view| view.languages.iter().any(|(known, _)| *known == key)) {
                self.avatar_controls.keep_language(yours, key);
            }
            // The next language is chosen from choices read again after this one.
            self.avatar_language_read = None;
        }
    }

    /// A core that ended before it was ever ready did not start: says how its start-up ended
    /// and what to do, with the two ways on, starting again and quitting. Shown once; put away,
    /// it stays away for this run, and the panel goes on saying that the core is gone.
    fn show_startup_failure(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: &CoreLink) {
        let failed = link.exit_code().filter(|_| !self.notices.was_ready());
        let Some(exit_code) = failed.filter(|_| !self.startup_failure_closed) else {
            return;
        };
        if !ui.is_dialog_open(STARTUP_FAILURE_DIALOG) {
            if self.startup_failure_shown {
                // Closed by Escape or a press outside.
                self.startup_failure_closed = true;
                return;
            }
            self.startup_failure_shown = true;
            ui.open_dialog(STARTUP_FAILURE_DIALOG);
        }
        let (mut retry, mut quit) = (false, false);
        let title = tr!(common_error::BACKEND_STARTUP_TITLE).to_string();
        dialog(ui, theme, STARTUP_FAILURE_DIALOG, &title, |ui| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                ui.text(startup_failure_reason(exit_code));
                ui.text(tr!(common_error::BACKEND_STARTUP_NEXT)).text_size(theme.typography.description);
                ui.row().w_fill().gap(theme.spacing.small).justify_end().children(|ui| {
                    quit = ui.button(tr!(common_error::BACKEND_STARTUP_QUIT)).outline().clicked();
                    let again = ui.button(tr!(common_error::BACKEND_STARTUP_RETRY)).primary().response();
                    focus_when_shown(ui, &again);
                    retry = again.clicked();
                });
            });
        });
        // Starting again is a quit followed by a new run, as for a setting that needs one.
        if retry {
            self.platform.commands.send(AppCommand::Restart);
        } else if quit {
            self.platform.commands.send(AppCommand::Quit);
        }
    }

    /// Shows the notices that wait, in the window being drawn. Each keeps the place of an
    /// earlier one about the same thing; one that tells of a failure that lasts stays until it
    /// is closed.
    fn show_notices(&mut self, ui: &mut Ui<'_>) {
        for Notice { tone, text, key, sticky, replaces } in self.notices.take() {
            if let Some(replaced) = replaces {
                ui.close_toast(replaced);
            }
            let tone = match tone {
                NoticeTone::Warning => ToastTone::Warning,
                NoticeTone::Failed => ToastTone::Failed,
                NoticeTone::Success => ToastTone::Success,
            };
            let shown = toast(ui, tone, text).key(key);
            if sticky {
                shown.persistent();
            } else {
                shown.duration(NOTICE_STAYS);
            }
        }
    }

    /// What the control panel's window opens with: the main window's look, in the panel's size
    /// and with the system's title bar, so it can be moved and closed as any window. It opens in
    /// the bottom right corner of the primary monitor's work area, beside the tray, where that is
    /// known; elsewhere the system places it.
    pub fn control_panel_options(&self) -> cpui::Options {
        let mut options = self.main_window_options.clone().unwrap_or_default();
        options.title = astarot_i18n::keys::cpui::PANEL_WINDOW.to_string();
        options.size = CONTROL_PANEL_SIZE;
        options.min_size = Some(CONTROL_PANEL_MIN_SIZE);
        options.max_size = None;
        options.position = self.platform.chrome.work_area().map(|area| area.bottom_right(CONTROL_PANEL_SIZE, CONTROL_PANEL_GAP));
        options.decorations = true;
        options.integrated_title_bar = false;
        options.fullscreen = false;
        options.resizable = true;
        options
    }

    /// What the Quick Chat window opens with: the main window's look, above every other window,
    /// out of the taskbar, with the keyboard, in the middle of the primary monitor's work area
    /// where that is known.
    fn quick_chat_options(&self) -> cpui::Options {
        let mut options = self.main_window_options.clone().unwrap_or_default();
        options.title = astarot_i18n::keys::cpui::CHAT_WINDOW.to_string();
        options.size = crate::quick_chat::SIZE;
        options.min_size = Some(crate::quick_chat::MIN_SIZE);
        options.max_size = None;
        options.position = self.platform.chrome.work_area().map(|area| area.centre(crate::quick_chat::SIZE));
        options.decorations = true;
        options.integrated_title_bar = false;
        options.fullscreen = false;
        options.resizable = true;
        // Above a game, even one in full screen; the window takes no place in the taskbar.
        options.always_on_top = true;
        options.skip_taskbar = true;
        options.focused = true;
        options
    }

    /// The Quick Chat window has closed: its message box is left.
    fn quick_chat_closed(&mut self) {
        self.quick_chat_theme = None;
        self.quick_chat.closed();
        if let Some(link) = self.core_link.clone() {
            self.quick_message.left(&link);
        }
    }

    /// Whether the Quick Chat window is still waiting for the core's answer to its message.
    pub fn quick_chat_sending(&self) -> bool {
        self.quick_message.is_sending()
    }

    /// What is typed in the Quick Chat window.
    pub fn quick_chat_draft(&self) -> &str {
        &self.quick_message.text
    }

    /// A frame of the Quick Chat window.
    fn quick_chat_ui(&mut self, ui: &mut Ui<'_>) {
        let cpui_theme = self.theme.to_cpui_theme();
        if self.quick_chat_theme != Some(cpui_theme) {
            self.quick_chat_theme = Some(cpui_theme);
            ui.set_themes(cpui_theme, cpui_theme);
            ui.set_appearance(Appearance::Dark);
        }
        let link = self.core_link.clone();
        let rules = SendRules::from_settings(&self.config.read(keys::SEND_MESSAGE_BUTTON_TYPE), self.config.read(keys::AUTO_CLEAR_MESSAGE_BOX));
        // The answer to the message on its way. Taken, it is cleared from the field where the
        // settings say so; refused, it stays there with the reason.
        if let Some(link) = &link
            && let Some(handled) = self.quick_message.poll(link)
        {
            self.quick_sent_at = None;
            if handled && rules.clear_on_send {
                self.quick_message.text.clear();
            }
        }
        let now = Instant::now();
        let ready = link.as_ref().is_some_and(|link| link.is_ready());
        let failure = self.quick_message.failure().map(str::to_owned);
        let state = if self.quick_message.is_sending() {
            // The answer is looked for in the frames that follow.
            ui.request_repaint_after(Duration::from_millis(50));
            match self.quick_sent_at {
                Some(sent) if now.saturating_duration_since(sent) >= crate::quick_chat::UNCONFIRMED_AFTER => QuickChatState::Unconfirmed,
                _ => QuickChatState::Sending,
            }
        } else if !ready {
            // The window says so until the core is ready, and sees when it is.
            ui.request_repaint_after(Duration::from_millis(250));
            QuickChatState::NotReady
        } else if self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE)) {
            ui.request_repaint_after(Duration::from_millis(50));
            QuickChatState::WaitingForLogs
        } else if let Some(failure) = failure.as_deref() {
            QuickChatState::Refused(failure)
        } else {
            QuickChatState::Idle
        };
        let theme = self.theme;
        let mut draft = std::mem::take(&mut self.quick_message.text);
        let actions = self.quick_chat.show(ui, &QuickChatContext { theme: &theme, enter_sends: rules.enter_sends, state }, &mut draft);
        self.quick_message.text = draft;
        for action in actions {
            match action {
                QuickChatAction::Send => {
                    // The field is emptied once the core has taken the message, not before: a
                    // message it does not take stays where it was typed.
                    let keep = SendRules { clear_on_send: false, ..rules };
                    if let Some(link) = &link
                        && self.quick_message.submit(link, keep)
                    {
                        self.quick_sent_at = Some(now);
                    }
                    ui.request_repaint();
                }
                QuickChatAction::Close => {
                    self.quick_chat_closed();
                    ui.close_window();
                    return;
                }
            }
        }
    }

    /// A frame of the control panel's window.
    fn control_panel_ui(&mut self, ui: &mut Ui<'_>) {
        // The panel's window has a theme of its own: it follows the settings also while it is
        // open, so a UI size changed in the settings shows here without opening it again.
        let cpui_theme = self.theme.to_cpui_theme();
        if self.panel_theme != Some(cpui_theme) {
            self.panel_theme = Some(cpui_theme);
            ui.set_themes(cpui_theme, cpui_theme);
            ui.set_appearance(Appearance::Dark);
        }
        // Always on top holds for the panel as for the main window, as it is saved now.
        let on_top: bool = self.config.read(keys::ENABLE_FOREGROUND);
        if self.panel_on_top != Some(on_top) {
            self.panel_on_top = Some(on_top);
            ui.set_always_on_top(on_top);
        }
        // While the panel shows the voice, it reads it: a frame is drawn when the next read or
        // the next change of the stop's words is due.
        let voice_wait = self.read_voice();
        let now = Instant::now();
        self.panel_drawn = Some(now);
        let link = self.core_link.clone();
        let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
        let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
        // The switches read their state while the panel shows them, and only then. A press that
        // waited for the core's first answers is made after the inbox's commands, not here
        // ([`Self::press_waiting`]): a second press there takes it back first.
        let switch_wait = link.as_ref().map(|link| {
            self.switches.poll(link, now, &inputs);
            self.switches.next_poll(now)
        });
        // The answers are in and a press waits for them: the app's next turn makes it.
        if self.switches.has_queued() && self.switches.is_known() {
            self.platform.commands.wake();
        }
        // A core that has ended is read no more: no frame is asked for on its account.
        let ended = link.as_ref().is_some_and(|link| link.exit_code().is_some());
        if let Some(wait) = [voice_wait, switch_wait].into_iter().flatten().min().filter(|_| !ended) {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let theme = self.theme;
        let ready = link.as_ref().is_some_and(|link| link.is_ready());
        let views = if link.is_some() { self.switches.views(&inputs, now) } else { Vec::new() };
        // A refusal of a switch pressed here, or what the voice pipeline last failed with (a
        // text to speech that could not start). A start the user took back is no failure.
        let switch_refusal = self.switches.refusal().map(|refusal| refusal.words()).or_else(|| {
            realtime_snap.as_ref().and_then(|snap| snap.last_error.clone()).filter(|error| !error.contains("tts_enable_cancelled"))
        });
        // The message box sends through the core, by the saved rules for Enter and the button.
        if let Some(link) = &link {
            self.message.poll(link);
            self.message.receive_held(link);
        }
        // Both rules as the core has them now: another screen may have changed them since.
        let rules = SendRules::from_settings(&self.config.read(keys::SEND_MESSAGE_BUTTON_TYPE), self.config.read(keys::AUTO_CLEAR_MESSAGE_BOX));
        let failure = self.message.failure().map(str::to_owned);
        let waiting_for_logs = self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE));
        if waiting_for_logs {
            ui.request_repaint_after(Duration::from_millis(50));
        }
        let message = link.as_ref().map(|_| MessageView { rules, waiting_for_logs, sending: self.message.is_sending(), failure: failure.as_deref() });
        let quick = link.as_ref().map(|link| {
            self.quick.poll(link);
            self.quick.view(link, realtime_snap.as_ref())
        });
        let quick_refusal = self.quick.refusal().map(str::to_owned);
        // The language settings are read while the panel is open, and again after each change.
        if let Some(link) = &link
            && let Some(wait) = self.languages.poll(link, now)
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        let languages = self.languages.view();
        // The inputs and outputs keep the times of each message the core reports, and read the
        // routes and the GPUs' memory only while their section is open.
        let flow = link.as_ref().map(|link| {
            let refresh = self.io_flow.refresh_due(now);
            if let Some(wait) = self.io_flow.poll(link, now, self.panel.is_flow_open()) {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            let mut view = self.io_flow.view();
            if let Some(controller) = &self.realtime && ready {
                view.projects = Some(self.io_flow.projects(controller, self.panel.is_flow_open(), refresh));
            }
            view
        });
        let language_refusal = self.languages.refusal().map(str::to_owned);
        // The saved phrases with words or audio, while their feature is on.
        let phrases: Vec<crate::panel::PhraseButton> = if crate::saved_phrases_page::is_on(&self.config) {
            crate::saved_phrases_page::SLOTS
                .iter()
                .zip(crate::saved_phrases_page::slots(&self.config))
                .filter(|(_, slot)| !slot.text.trim().is_empty() || slot.audio.is_some())
                .map(|(id, slot)| crate::panel::PhraseButton { waiting_for_logs: waiting_for_logs && !slot.text.trim().is_empty(), slot: *id, label: crate::saved_phrases_page::button_label(&slot), audio: slot.audio.is_some() })
                .collect()
        } else {
            Vec::new()
        };
        let mut draft = std::mem::take(&mut self.message.text);
        let actions = self.panel.show(
            ui,
            &PanelContext {
                theme: &theme,
                ready,
                ended: link.as_ref().is_some_and(|link| link.exit_code().is_some()),
                startup_step: self.notices.startup_step(),
                talk: link.as_ref().map(|link| link.talk_ai()),
                voice: self.voice.state(),
                switches: &views,
                explained: self.switches.explained(),
                switch_refusal: switch_refusal.as_deref(),
                message,
                languages: languages.as_ref(),
                language_refusal: language_refusal.as_deref(),
                quick,
                quick_refusal: quick_refusal.as_deref(),
                flow: flow.as_ref(),
                phrases: &phrases,
            },
            &mut draft,
        );
        self.message.text = draft;
        // The notices show where the user is: on the panel while it is open.
        self.show_notices(ui);
        for action in actions {
            match action {
                PanelAction::Files(action) => {
                    if let Some(controller) = &self.realtime {
                        self.io_flow.files(controller, action);
                    }
                    ui.request_repaint();
                }
                PanelAction::SaveProject(project) => {
                    if let Some(controller) = &self.realtime && let Some(saved) = self.io_flow.save(controller, *project) {
                        self.panel.saved_project(saved);
                    }
                    ui.request_repaint();
                }
                PanelAction::ApplyProject(_) | PanelAction::StopAll => {
                    if let Some(controller) = &self.realtime {
                        let candidate = if let PanelAction::ApplyProject(project) = action {
                            ProjectAction::Apply(project)
                        } else {
                            ProjectAction::StopAll
                        };
                        self.io_flow.switch(controller, candidate);
                        // Start background polling even if this was the panel's last frame.
                        ui.waker().wake();
                    }
                    ui.request_repaint();
                }
                PanelAction::Toggle(feature) => {
                    if let Some(link) = &link {
                        self.press_switch_with(feature, link, &inputs, now);
                    }
                    ui.request_repaint();
                }
                PanelAction::ToggleMuteSync => {
                    if let Some(link) = &link {
                        self.quick.toggle_mute_sync(link);
                    }
                    ui.request_repaint();
                }
                // The language settings: each press asks the core for one change.
                PanelAction::SetPreset(_)
                | PanelAction::SetYourLanguage(_)
                | PanelAction::SetTargetLanguage(..)
                | PanelAction::AddTarget
                | PanelAction::RemoveTarget
                | PanelAction::SwapLanguages
                | PanelAction::SetTranslator(_) => {
                    if let Some(link) = &link {
                        match &action {
                            PanelAction::SetPreset(preset) => self.languages.set_preset(link, *preset),
                            PanelAction::SetYourLanguage(key) => self.languages.set_yours(link, key),
                            PanelAction::SetTargetLanguage(target, key) => self.languages.set_target(link, *target, key),
                            PanelAction::AddTarget => self.languages.set_target_count(link, true),
                            PanelAction::RemoveTarget => self.languages.set_target_count(link, false),
                            PanelAction::SwapLanguages => self.languages.swap(link),
                            PanelAction::SetTranslator(id) => self.languages.set_engine(link, id),
                            _ => false,
                        };
                    }
                    ui.request_repaint();
                }
                PanelAction::ToggleCaptionOverlay => {
                    // The same switch as on the speech recognition page, with the core's value.
                    if let (Some(realtime), Some(on)) = (&self.realtime, quick.and_then(|quick| quick.caption_overlay)) {
                        realtime.set_caption_overlay_enabled(!on);
                    }
                    ui.request_repaint();
                }
                PanelAction::ToggleForeground => {
                    // The setting the appearance page has: saved, and taken up by each window
                    // in its next frame.
                    let on: bool = self.config.read(keys::ENABLE_FOREGROUND);
                    if self.config.write(keys::ENABLE_FOREGROUND, !on).is_err() {
                        self.record_write_err(keys::ENABLE_FOREGROUND.name(), text::status::REFUSED_UPDATE);
                    }
                    ui.request_repaint();
                }
                PanelAction::SendMessage => {
                    if let Some(link) = &link {
                        self.message.submit(link, rules);
                    }
                    ui.request_repaint();
                }
                PanelAction::SendPhrase(slot) => {
                    if let Some(link) = &link {
                        self.phrase_sender.send(&self.config, link, slot, &mut self.notices);
                    }
                    ui.request_repaint();
                }
                PanelAction::MessageEdited => {
                    if let Some(link) = &link {
                        self.message.edited(link, now);
                    }
                }
                PanelAction::MessageLeft => {
                    if let Some(link) = &link {
                        self.message.left(link);
                    }
                }
                // The settings open on the page that provides what the switch misses.
                PanelAction::OpenSettingsPage(page) => {
                    self.frame.open_page(page);
                    self.platform.commands.send(AppCommand::OpenSettings);
                }
                PanelAction::Talk(control, generation) => {
                    self.apply_command(AppCommand::Talk(control, generation));
                }
                PanelAction::StopSpeech => {
                    // The panel shows the stop's state, so its press is sent only while offered.
                    if let Some(link) = self.core_link.clone() {
                        self.voice.press_stop(&link, Instant::now());
                        self.read_voice();
                    }
                    ui.request_repaint();
                }
                PanelAction::ToggleMute => {
                    self.apply_command(AppCommand::ToggleMute);
                    ui.request_repaint();
                }
                // The app's turn between frames carries these out, as it does for the tray.
                PanelAction::OpenSettings => self.platform.commands.send(AppCommand::OpenSettings),
                PanelAction::Quit => self.platform.commands.send(AppCommand::Quit),
                PanelAction::Close => {
                    self.panel_theme = None;
                    self.panel_drawn = None;
                    self.panel_on_top = None;
                    self.io_flow.forget();
                    if let Some(link) = &link {
                        self.message.left(link);
                    }
                    ui.close_window();
                }
            }
        }
    }

    /// Whether the visibility hotkey waits for a frame to minimize the window.
    pub fn minimize_requested(&self) -> bool {
        self.visibility_hotkey.pending()
    }

    /// Carries out one command from `Platform::commands` as far as this screen can, and says
    /// what CPUI has to do for the rest.
    pub fn apply_command(&mut self, command: AppCommand) -> CommandEffect {
        self.check_project_stop();
        match command {
            // The settings live in this window until they get one of their own.
            AppCommand::ShowMainWindow | AppCommand::OpenSettings => {
                // Shown on purpose: a minimize that still waits for its frame is taken back.
                self.visibility_hotkey.shown();
                self.hidden_in_tray = false;
                if self.closed_to_tray {
                    // Still closed until the window is seen open ([`Self::main_window_is_open`]).
                    return CommandEffect::ReopenMainWindow;
                }
                if self.platform.chrome.show_window() {
                    // The window host shows and raises it itself (a window hidden in the tray).
                    CommandEffect::None
                } else {
                    CommandEffect::FocusMainWindow
                }
            }
            AppCommand::MainWindowShown => {
                // Shown by the OS side already: only the minimize that waits is taken back.
                self.visibility_hotkey.shown();
                self.hidden_in_tray = false;
                CommandEffect::None
            }
            AppCommand::Quit => {
                // As closing the window: what is typed in the instructions' field is saved first.
                self.save_llm_instructions_on_leaving();
                self.save_typed_before_exit();
                self.shutdown_on_exit();
                CommandEffect::Quit
            }
            AppCommand::Restart => {
                // Only marks the request: this screen ends as for a quit. Whatever runs the window
                // loop reads the mark once the loop has returned and starts the app again.
                self.platform.commands.mark_restart();
                self.save_llm_instructions_on_leaving();
                self.save_typed_before_exit();
                self.shutdown_on_exit();
                CommandEffect::Quit
            }
            AppCommand::OpenControlPanel => CommandEffect::OpenControlPanel,
            AppCommand::OpenQuickChat => CommandEffect::OpenQuickChat,
            // Pressed from the tray menu or by a hotkey: the same press as the control panel's
            // button, with the state of this moment. Before the core is ready, or without one,
            // there is nothing to press.
            AppCommand::Talk(action, generation) => {
                if let Some(link) = &self.core_link {
                    link.control_talk_ai(action, generation);
                }
                CommandEffect::None
            }
            AppCommand::StopSpeech => {
                if let Some(link) = self.core_link.clone() {
                    self.voice.press_stop_unseen(&link, Instant::now());
                    self.read_voice();
                }
                CommandEffect::None
            }
            AppCommand::ToggleMute => {
                if let Some(link) = self.core_link.clone() {
                    self.voice.toggle_mute(&link);
                    self.read_voice();
                }
                CommandEffect::None
            }
            // The tray menu's Mic input: the same press as the control panel's switch and its
            // hotkey, with their rules.
            // When the switch cannot turn on, the control panel opens with why and where to set
            // it up: nothing else shows it when the press came from the tray.
            AppCommand::ToggleMicInput => {
                if let Some(link) = self.core_link.clone() {
                    let now = Instant::now();
                    let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
                    let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
                    self.switches.poll(&link, now, &inputs);
                    let queued = self.switches.is_queued(Feature::MicInput);
                    // Blocked once the answers are in: the panel opens with why. A start that
                    // waits is taken back by the press below instead, as from anywhere else.
                    if !queued && self.switches.is_known() && self.switches.view(Feature::MicInput, &inputs, now).block.is_some() {
                        self.switches.explain(Feature::MicInput);
                        return CommandEffect::OpenControlPanel;
                    }
                    // The switch's own press: on, or on its way, it stops at once; off before the
                    // core's first answers, the start waits in the switch's queue, and a second
                    // press from the tray, the panel or a hotkey takes it back.
                    self.press_switch_with(Feature::MicInput, &link, &inputs, now);
                    // A start the tray made wait opens the panel if it turns out blocked.
                    self.tray_mic_asked = !queued && self.switches.is_queued(Feature::MicInput);
                    return CommandEffect::None;
                }
                CommandEffect::None
            }
            AppCommand::Hotkey(action) => self.press_hotkey(&action.0),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_settings_body(
        &mut self,
        ui: &mut Ui<'_>,
        page: &mut PageUi<'_>,
        theme: &SegalTheme,
        scaling_display: &str,
        stripe: cpui::Color,
        selected_bg: cpui::Color,
        row_count: usize,
        developer_tools: bool,
        realtime_snap: Option<&RealtimeSnapshot>,
        realtime_actions: &mut RealtimeActions,
        foreground_changed: &mut bool,
        auto_clear_changed: &mut bool,
        show_resend_changed: &mut bool,
        clicked_row: &mut Option<usize>,
        list_response: &mut Option<Response>,
    ) {
        // Surface any unreadable-config backup notice prominently above the form groups.
        if let Some(ref backup_path) = self.unreadable_backup {
            let notice = format_unreadable_backup_message(backup_path);
            status_readout(ui, theme, ReadoutTone::Warning, &notice);
        }

        // What speech recognition still needs on this PC, pointing straight to the model section
        // below. If first-run setup is still suggested, keep a quiet button to reopen it.
        if page.id() == PageId::Transcription
            && self.core_link.as_ref().is_some_and(|link| link.is_ready())
            && let first_run::Recognition::NeedsSetup { model, vad } = first_run::recognition_of(&self.config)
        {
            let guidance = match (model, vad) {
                (true, true) => text::transcription::SETUP_NEEDS_BOTH,
                (true, false) => text::transcription::SETUP_NEEDS_MODEL,
                (false, true) => text::transcription::SETUP_NEEDS_VAD,
                (false, false) => text::transcription::CHOOSE_ENGINE,
            };
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                if (model || vad) && self.config.transcription().engine.is_none() {
                    ui.text(tr!(text::transcription::CHOOSE_ENGINE)).text_size(theme.typography.description);
                }
                status_readout(ui, theme, ReadoutTone::Warning, &guidance.to_string());
                if self.first_run.is_suggested() {
                    let words = tr!(studio::SETUP_FIRST_RUN_OPEN).to_string();
                    let button = ui.button(&words).outline().response();
                    page.tab_stop(&button);
                    if button.clicked() {
                        self.first_run.open();
                    }
                }
            });
        }

        // Realtime audio pipeline controls & status (only when attached in-process), on the speech
        // recognition page.
        if let Some(snap) = realtime_snap.filter(|_| page.id() == PageId::Transcription) {
            page.section(ui, sections::VOICE_ROUTE, |ui, page| {
            setting_group(
                ui,
                theme,
                &tr!(text::voice_route::TITLE).to_string(),
                |ui| {
                    let phase_tone = match snap.phase {
                        RealtimePhase::Listening | RealtimePhase::Translated => ReadoutTone::Active,
                        RealtimePhase::Error => ReadoutTone::Failed,
                        RealtimePhase::Initializing
                        | RealtimePhase::Starting
                        | RealtimePhase::Stopping => ReadoutTone::Warning,
                        RealtimePhase::Idle | RealtimePhase::Stopped => ReadoutTone::Info,
                    };
                    let on_or_off = |on: bool| {
                        if on { main_page::STATE_TEXT_ENABLED } else { main_page::STATE_TEXT_DISABLED }
                    };
                    let caption_label = if !snap.caption_overlay_available {
                        text::voice_route::CAPTION_UNSUPPORTED
                    } else if snap.caption_overlay_open {
                        text::voice_route::CAPTION_OPEN
                    } else if snap.caption_overlay_enabled {
                        text::voice_route::CAPTION_WAITING
                    } else {
                        on_or_off(false)
                    };
                    let summary = tr!(
                        text::voice_route::SUMMARY,
                        state = snap.phase.label().to_string(),
                        utterances = snap.utterance_count,
                        captions = caption_label.to_string(),
                        chatbox = on_or_off(snap.send_to_chatbox).to_string(),
                        tts = on_or_off(snap.tts_enabled).to_string(),
                    )
                    .to_string();
                    status_readout(ui, theme, phase_tone, &summary);

                    if let Some(ref err) = snap.last_error {
                        status_readout(
                            ui,
                            theme,
                            ReadoutTone::Failed,
                            &tr!(text::voice_route::ERROR, error = err).to_string(),
                        );
                    }
                    if let Some(ref note) = snap.mute_sync_notice {
                        status_readout(
                            ui,
                            theme,
                            ReadoutTone::Warning,
                            &tr!(text::voice_route::MUTE_SYNC_NOTICE, notice = note).to_string(),
                        );
                    }
                    if let Some(ref note) = snap.caption_overlay_note {
                        status_readout(
                            ui,
                            theme,
                            ReadoutTone::Warning,
                            &tr!(text::voice_route::CAPTION_OVERLAY_NOTICE, notice = note).to_string(),
                        );
                    }
                    if !snap.latest_original.is_empty() || !snap.latest_translation.is_empty() {
                        let preview = if snap.latest_translation.is_empty() {
                            tr!(text::voice_route::LATEST_RECOGNITION, text = &snap.latest_original)
                                .to_string()
                        } else {
                            tr!(
                                text::voice_route::LATEST_TRANSLATION,
                                translation = &snap.latest_translation,
                                original = &snap.latest_original,
                            )
                            .to_string()
                        };
                        status_readout(ui, theme, ReadoutTone::Info, &preview);
                    }

                    let waiting_for_logs = self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE));
                    let desc: &str = &if waiting_for_logs && !snap.mic_active {
                        astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string()
                    } else {
                        tr!(text::voice_route::START_STOP_DESCRIPTION).to_string()
                    };
                    setting_row_with_focus(
                        ui,
                        theme,
                        &tr!(text::voice_route::START_STOP).to_string(),
                        Some(desc),
                        |ui| {
                            let mut focused = false;
                            ui.row().gap(6.0).items_center().children(|ui| {
                                let can_start = snap.ready
                                    && !waiting_for_logs
                                    && !snap.mic_active
                                    && !matches!(
                                        snap.phase,
                                        RealtimePhase::Starting | RealtimePhase::Stopping
                                    );
                                let start_resp = ui
                                    .button(tr!(text::voice_route::START))
                                    .primary()
                                    .disabled(!can_start)
                                    .aria_description(desc)
                                    .response();
                                if can_start && start_resp.clicked() {
                                    realtime_actions.start_mic = true;
                                }
                                // Nothing to stop while idle: as the Tauri app's stop button.
                                // A request still on its way counts as something to stop,
                                // whatever the phase says: only "stop" takes a start back.
                                let can_stop = stop_is_offered(snap);
                                let stop_resp = ui.with_theme(segal_cpui::danger_theme(&ui.theme(), theme), |ui| ui
                                    .button(tr!(text::voice_route::STOP))
                                    .outline()
                                    .disabled(!can_stop)
                                    .aria_description(desc)
                                    .response());
                                if stop_resp.clicked() {
                                    realtime_actions.stop_mic = true;
                                }
                                let refresh_resp = ui
                                    .button(tr!(text::voice_route::REFRESH_DEVICES))
                                    .aria_description(desc)
                                    .response();
                                if refresh_resp.clicked() {
                                    realtime_actions.refresh_mics = true;
                                }
                                // A search result lands on the first of the three that can be
                                // pressed now.
                                let target = if can_start { &start_resp } else if can_stop { &stop_resp } else { &refresh_resp };
                                // Tab's stops in their order, without the ones that cannot be
                                // pressed; the result's target among them.
                                for (pressable, response) in [(can_start, &start_resp), (can_stop, &stop_resp), (true, &refresh_resp)] {
                                    if std::ptr::eq(response, target) {
                                        page.reveal_target(ui, "voice_route.start_stop", response);
                                    } else if pressable {
                                        page.tab_stop(response);
                                    }
                                }
                                focused = start_resp.focused()
                                    || stop_resp.focused()
                                    || refresh_resp.focused();
                            });
                            focused
                        },
                    );

                    // As on the Tauri app's Device page: a switch of its own for the automatic
                    // choice, and the microphone's select, which cannot be changed while the
                    // switch is on and then shows the microphone in use.
                    let desc: &str = &tr!(text::voice_route::AUTO_MIC_SELECT_DESCRIPTION).to_string();
                    let label: &str = &tr!(text::voice_route::AUTO_MIC_SELECT).to_string();
                    setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                        let response = scaled_switch(ui, theme, &mut self.auto_mic_select, "", SwitchOptions { name: Some(label), description: Some(desc), ..SwitchOptions::default() });
                        page.reveal_target(ui, "voice_route.auto_mic_select", &response);
                        response.focused()
                    });
                    let desc: &str = &tr!(text::voice_route::MICROPHONE_DESCRIPTION).to_string();
                    let label: &str = &tr!(text::voice_route::MICROPHONE).to_string();
                    setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                        let response = ui
                            .select(&mut self.selected_mic, &self.realtime_mic_options)
                            .w_fill()
                            .disabled(self.auto_mic_select)
                            .aria_label(label)
                            .aria_description(desc)
                            .response();
                        // While the automatic choice is on the select takes no keyboard: the
                        // result then lands on the section's head, as before.
                        if !self.auto_mic_select {
                            page.reveal_target(ui, "voice_route.microphone", &response);
                        }
                        response.focused()
                    });

                    let desc: &str = &tr!(text::voice_route::OUTPUTS_DESCRIPTION).to_string();
                    setting_row_with_focus(
                        ui,
                        theme,
                        &tr!(text::voice_route::OUTPUTS).to_string(),
                        Some(desc),
                        |ui| {
                            let mut focused = false;
                            ui.column().w_fill().gap(4.0).children(|ui| {
                                let r1 = scaled_switch(
                                    ui,
                                    theme,
                                    &mut self.realtime_translation,
                                    tr!(text::voice_route::TRANSLATION),
                                    SwitchOptions { description: Some(desc), ..SwitchOptions::default() },
                                );
                                page.reveal_target(ui, "voice_route.outputs", &r1);
                                if r1.changed() {
                                    realtime_actions.translation_toggled = true;
                                }
                                let r2 = scaled_switch(
                                    ui,
                                    theme,
                                    &mut self.realtime_chatbox,
                                    tr!(text::voice_route::CHATBOX),
                                    SwitchOptions { description: Some(desc), ..SwitchOptions::default() },
                                );
                                if r2.changed() {
                                    realtime_actions.chatbox_toggled = true;
                                }
                                let r3 = scaled_switch(
                                    ui,
                                    theme,
                                    &mut self.realtime_caption_overlay,
                                    tr!(text::voice_route::CAPTION_OVERLAY),
                                    SwitchOptions { description: Some(desc), ..SwitchOptions::default() },
                                );
                                if r3.changed() {
                                    realtime_actions.caption_overlay_toggled = true;
                                }
                                let r4 = scaled_switch(ui, theme, &mut self.realtime_tts, tr!(main_page::TTS), SwitchOptions { description: Some(desc), ..SwitchOptions::default() });
                                if r4.changed() {
                                    realtime_actions.tts_toggled = true;
                                }
                                for response in [&r2, &r3, &r4] {
                                    page.tab_stop(response);
                                }
                                focused =
                                    r1.focused() || r2.focused() || r3.focused() || r4.focused();
                            });
                            focused
                        },
                    );
                },
            );
            });
        }

        // The rest of the speech recognition page: the engine, the models, the APIs, and how
        // speech becomes messages. Showing it asks no service and turns no microphone on.
        if page.id() == PageId::Transcription {
            let link = self.core_link.clone();
            let now = Instant::now();
            // A window hidden in the tray or minimized may still draw: its page is not seen. It
            // reads nothing then, and reads again once it is seen.
            if self.hidden_in_tray || self.window_minimized() {
                self.transcription_page.left(&self.config, link.as_deref());
            } else if let Some(link) = &link
                && let Some(wait) = self.transcription_page.poll(link, &self.config, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.transcription_page.show(ui, theme, page, &self.config, link.as_deref(), self.platform.urls.as_ref(), now);
        } else {
            // Another page is shown: a key or an address that was typed is saved, and any
            // in-flight download/apply workflow keeps progressing in the background.
            self.transcription_page.left(&self.config, self.core_link.as_deref());
        }

        // Set by the "restart now" button of a row whose change waits for a restart.
        let mut restart_clicked = false;

        // Group 1: IME text input, translation prompt & enumerated compute devices, on the translation page
        if page.id() == PageId::Translation {
        // The model that translates on this PC comes first, then its device, then the APIs and
        // servers. Showing the page reads what the core keeps and asks no service.
        let translation_link = self.core_link.clone();
        let translation_now = Instant::now();
        // A window hidden in the tray or minimized may still draw: its page is not seen. It
        // reads nothing then, and reads again once it is seen.
        if self.hidden_in_tray || self.window_minimized() {
            self.translation_page.left(&self.config, translation_link.as_deref());
        } else if let Some(link) = &translation_link
            && let Some(wait) = self.translation_page.poll(link, translation_now)
        {
            ui.request_repaint_after(wait.max(Duration::from_millis(16)));
        }
        self.translation_page.show_local(ui, theme, page, &self.config, translation_link.as_deref());
        page.section(ui, sections::TRANSLATION, |ui, page| {
        setting_group(ui, theme, &tr!(text::translation::TITLE).to_string(), |ui| {
            let desc: &str = &tr!(text::translation::INSTRUCTIONS_DESCRIPTION).to_string();
            let label: &str = &tr!(config_page::translation::llm_translation_instructions::LABEL).to_string();
            setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                let mut focused = false;
                ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                    let response = ui
                        .text_input(&mut self.llm_instructions)
                        .placeholder(tr!(text::translation::INSTRUCTIONS_PLACEHOLDER))
                        .w_fill()
                        .aria_label(label)
                        .aria_description(desc)
                        .response();
                    page.reveal_target(ui, "translation.instructions", &response);
                    focused = response.focused();
                    if response.changed() {
                        // A problem is about the text it was said of.
                        self.llm_instructions_problem = None;
                        // Typed back to what is saved, the field holds nothing of its own again.
                        let live = self.config.translation().llm_instructions;
                        if self.llm_instructions == live {
                            self.llm_instructions_edit_base = None;
                        } else if self.llm_instructions_edit_base.is_none() {
                            self.llm_instructions_edit_base = Some(live);
                        }
                    }
                    // CPUI takes the keyboard out of the field on Escape, in the same frame.
                    if (focused || response.lost_focus()) && ui.key_pressed(cpui::Key::Escape) {
                        self.llm_instructions_request = Some(FieldRequest::Revert);
                    } else if response.submitted() {
                        self.llm_instructions_request = Some(FieldRequest::Save);
                    } else if self.llm_instructions_focused && !focused {
                        self.llm_instructions_request = Some(FieldRequest::Leave);
                    }
                    if self.llm_instructions_request.is_some() {
                        // The request is carried out after this frame is drawn: draw the next
                        // one at once, so the text put back or the problem said is seen.
                        ui.request_repaint();
                    }
                    self.llm_instructions_focused = focused;
                    if let Some(problem) = &self.llm_instructions_problem {
                        ui.text(problem).text_sm().text_color(theme.palette.state_failed);
                    }
                });
                focused
            });

            let desc: &str = &tr!(text::translation::COMPUTE_DEVICE_DESCRIPTION).to_string();
            let label: &str = &tr!(config_page::translation::translation_compute_device::LABEL).to_string();
            let waits = self.compute_device_waits_for_restart();
            setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                let mut focused = false;
                ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                    let response = ui
                        .select(&mut self.selected_compute_device_key, &self.compute_device_options)
                        .w_fill()
                        .aria_label(label)
                        .aria_description(desc)
                        .response();
                    page.reveal_target(ui, "translation.compute_device", &response);
                    focused = response.focused();
                    if waits {
                        focused |= restart_offer_row(ui, theme, page, desc, &mut restart_clicked);
                    }
                });
                focused
            });

            let desc: &str = &tr!(text::translation::COMPUTE_TYPE_DESCRIPTION).to_string();
            let label: &str = &tr!(compute_text::LABEL_TYPE).to_string();
            setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                let response = ui.select(&mut self.compute_type, &self.compute_type_options).w_fill().aria_label(label).aria_description(desc).response();
                page.reveal_target(ui, "translation.compute_type", &response);
                response.focused()
            });
        });
        });
        self.translation_page.show_rest(ui, theme, page, &self.config, translation_link.as_deref(), self.platform.urls.as_ref(), translation_now);
        } else if self.llm_instructions_focused {
            self.llm_instructions_focused = false;
            self.llm_instructions_request = Some(FieldRequest::Leave);
            ui.request_repaint();
        }

        if page.id() != PageId::Translation {
            // Another page is shown: what was typed on the Translation page is saved, and
            // nothing more is read.
            self.translation_page.left(&self.config, self.core_link.as_deref());
        }

        // The Appearance page starts with the language of the screen and the theme.
        if page.id() == PageId::Appearance {
            let link = self.core_link.clone();
            if let Some(link) = &link {
                self.appearance.poll(link, false);
            }
            restart_clicked |= self.appearance.show_look(ui, theme, page, &self.config, link.as_deref());
        } else {
            // Also on the captions' page, which shows the caption font: a color typed on the
            // Appearance page is saved as on any other page.
            self.appearance.left(&self.config, self.core_link.as_deref());
        }

        // Group 2: Display, font strategy & behavior, on the appearance page
        if page.id() == PageId::Appearance {
        page.section(ui, sections::DISPLAY, |ui, page| {
        setting_group(ui, theme, &tr!(text::display::TITLE).to_string(), |ui| {
            let desc: &str = &tr!(text::display::FONT_DESCRIPTION).to_string();
            let label: &str = &tr!(config_page::appearance::font_family::LABEL).to_string();
            let waits = self.font_waits_for_restart();
            setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                let mut focused = false;
                ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                    let response = ui.select(&mut self.font_family, &self.font_options).w_fill().aria_label(label).aria_description(desc).response();
                    page.reveal_target(ui, "display.font", &response);
                    focused = response.focused();
                    if waits {
                        focused |= restart_offer_row(ui, theme, page, desc, &mut restart_clicked);
                    }
                });
                focused
            });

            let desc: &str = &tr!(text::display::SCALING_DESCRIPTION).to_string();
            let label: &str = &tr!(config_page::appearance::ui_size::LABEL).to_string();
            setting_row_with_focus(ui, theme, label, Some(desc), |ui| {
                let mut focused = false;
                // A sibling can overflow on the first layout pass. Bound the row by the window too.
                const MIN_TRACK_WITH_VALUE: f32 = 160.0;
                let room = ui.window_size().0 - sidebar_compact_width(theme) - theme.spacing.small
                    - 2.0 * (12.0 + theme.spacing.medium);
                let row = Style::row().w_fill().max_w(room.max(MIN_TRACK_WITH_VALUE)).flex_wrap().gap(theme.spacing.small).items_center();
                ui.container(row).children(|ui| {
                    // Keep the track and its value together. Wrap Reset before it squeezes out the track.
                    let track = Style::row().w_fill().min_w(MIN_TRACK_WITH_VALUE).gap(theme.spacing.small).items_center();
                    ui.container(track).children(|ui| {
                        let mut slider_val = self
                            .ui_scaling
                            .clamp(UI_SCALING_SLIDER_MIN, UI_SCALING_SLIDER_MAX);
                        let said = format!("{slider_val} %");
                        let slider_resp = ui
                            .slider(
                                &mut slider_val,
                                UI_SCALING_SLIDER_MIN..=UI_SCALING_SLIDER_MAX,
                            )
                            // 10% at a time, as the Tauri app's slider and the log's A− and A＋.
                            .step(UI_SCALING_STEP)
                            .aria_label(label)
                            // What a screen reader says for the value: the percentage, as the
                            // Tauri app's slider says it.
                            .aria_value(&said)
                            .aria_description(desc)
                            .response();
                        page.reveal_target(ui, "display.scaling", &slider_resp);
                        if slider_resp.changed() {
                            self.ui_scaling = onto_ui_scaling_steps(self.ui_scaling, slider_val);
                            // The words for the value were made before the slider took the
                            // change: draw again at once, so that they follow the number.
                            ui.request_repaint();
                        }
                        self.ui_scaling_held = slider_resp.pressed();
                        // While the slider is held, the size it will give when let go.
                        let held_display = self.ui_scaling_held.then(|| format!("{}%", self.ui_scaling));
                        ui.text(held_display.as_deref().unwrap_or(scaling_display))
                            .text_align(Align::End)
                            .text_color(theme.palette.secondary_text);
                        focused = slider_resp.focused();
                    });
                    // The way back from a size too small or too large to work with.
                    let reset_resp = ui
                        .button(tr!(text::display::SCALING_RESET))
                        .small()
                        .disabled(self.ui_scaling == UI_SCALING_DEFAULT)
                        .aria_description(desc)
                        .response();
                    if reset_resp.clicked() {
                        self.ui_scaling = UI_SCALING_DEFAULT;
                    }
                    if self.ui_scaling != UI_SCALING_DEFAULT {
                        page.tab_stop(&reset_resp);
                    }
                    focused |= reset_resp.focused();
                });
                focused
            });

            // One row each, the item's name on the left and its switch in the control's place,
            // in the order of the Tauri app's pages. The switch carries no text of its own, so
            // it is named for assistive technology by the row.
            let mut switch_row = |ui: &mut Ui<'_>, id: &str, label: Key, desc: Option<Key>, value: &mut bool, changed: &mut bool| {
                let label = label.to_string();
                let desc = desc.map(|desc| desc.to_string());
                setting_row_with_focus(ui, theme, &label, desc.as_deref(), |ui| {
                    let response = scaled_switch(ui, theme, value, "", SwitchOptions { name: Some(&label), description: desc.as_deref(), ..SwitchOptions::default() });
                    page.reveal_target(ui, id, &response);
                    if response.changed() {
                        *changed = true;
                    }
                    response.focused()
                });
            };
            switch_row(ui, "display.foreground", text::display::FOREGROUND, None, &mut self.foreground, foreground_changed);
            switch_row(
                ui,
                "display.resend_button",
                config_page::appearance::show_resend_button::LABEL,
                Some(text::display::RESEND_BUTTON_DESCRIPTION),
                &mut self.show_resend_button,
                show_resend_changed,
            );
            switch_row(
                ui,
                "display.auto_clear",
                config_page::others::auto_clear_the_message_box::LABEL,
                None,
                &mut self.auto_clear_message_box,
                auto_clear_changed,
            );
        });
        });
        } else if self.ui_scaling_held {
            self.ui_scaling_held = false;
            ui.request_repaint();
        }

        // How the message box sends and the reading aids, behind the page's "More settings".
        if page.id() == PageId::Appearance {
            let link = self.core_link.clone();
            self.appearance.show_more(ui, theme, page, &self.config, link.as_deref());
        }

        // The Device page: what the app listens to, and the route of its own voice. It reads
        // the lists of devices; a device is opened only by the page's volume check, on a press.
        if page.id() == PageId::Device {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.device.poll(link, Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            if let Some(open) = self.device.show(ui, theme, page, &self.config, link.as_deref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: a threshold that was typed is saved, and a volume check
            // that runs is stopped.
            self.device.left(&self.config, self.core_link.as_deref());
        }

        // The Hotkeys page: the hotkeys are paused while it is shown, and bound again as saved
        // when another page is shown.
        if page.id() == PageId::Hotkeys && !self.hidden_in_tray && !self.window_minimized() {
            let link = self.core_link.clone();
            if let Some(link) = &link {
                self.hotkeys_page.poll(link);
            }
            self.hotkeys_page.show(ui, theme, page, &self.config, link.as_deref(), self.platform.hotkeys.as_ref());
            // The page's button opens Quick Chat as its hotkey does.
            if self.hotkeys_page.take_open_quick_chat() {
                self.platform.commands.send(AppCommand::OpenQuickChat);
            }
        } else if page.id() == PageId::SavedPhrases && !self.hidden_in_tray && !self.window_minimized() {
            // The Saved phrases page: each phrase, its audio and its key. The hotkeys are paused
            // while it is shown, as on the Hotkeys page.
            let link = self.core_link.clone();
            if let Some(link) = &link {
                self.hotkeys_page.poll(link);
                if let Some(wait) = self.saved_phrases.poll(link, self.platform.dialogs.as_ref(), Instant::now()) {
                    ui.request_repaint_after(wait);
                }
            }
            self.saved_phrases.show(ui, theme, page, &self.config, link.as_deref(), self.platform.dialogs.as_ref(), &mut self.hotkeys_page, self.platform.hotkeys.as_ref());
        } else {
            self.hotkeys_page.left(&self.config, self.core_link.as_deref(), self.platform.hotkeys.as_ref());
        }
        if page.id() != PageId::SavedPhrases {
            // Another page is shown: a phrase typed and not saved yet is saved, as on leaving it.
            self.saved_phrases.left(&self.config, self.core_link.as_deref());
        }

        // Talk AI stays out of navigation until its consent and stop controls ship.
        if page.id() == PageId::TalkAi && !self.hidden_in_tray && !self.window_minimized() {
            if let Some(open) = self.talk_ai.show(ui, theme, page, &self.config, self.core_link.as_deref(), self.platform.dialogs.as_ref()) {
                self.page_to_open = Some(open);
            }
        } else {
            self.talk_ai.left(self.core_link.as_deref());
        }

        // The Chat reading (OCR) page: what chat reading does and what keeps it from running,
        // read only while the page is seen. A model is downloaded only from its review. A
        // window hidden in the tray may still draw: its page is not seen, and is not read.
        if page.id() == PageId::Ocr && !self.hidden_in_tray {
            let link = self.core_link.clone();
            let now = Instant::now();
            if let Some(link) = &link
                && let Some(wait) = self.ocr.poll(link, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.ocr.show(ui, theme, page, &self.config, link.as_deref(), self.platform.urls.as_ref(), now);
        } else {
            // Another page is shown: a window name that was typed is saved, and nothing more
            // is read.
            self.ocr.left(&self.config, self.core_link.as_deref());
        }

        // The VRChat page: whether messages can arrive, and how the app works with VRChat.
        if page.id() == PageId::Vrchat {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.vrchat.poll(link, &self.config, Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            if let Some(open) = self.vrchat.show(ui, theme, page, &self.config, link.as_deref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: what was typed into a message format is saved, as when
            // the keyboard leaves its editor.
            self.vrchat.left(&self.config, self.core_link.as_deref());
        }

        // The version that runs, whether a newer one is out, and fetching it.
        if page.id() == PageId::Updater {
            let link = self.core_link.clone();
            self.updater.show(ui, theme, page, &self.config, link.as_deref(), &self.platform.updater, self.platform.urls.as_ref());
        }

        // What the app is, where it comes from, and the notices it owes.
        if page.id() == PageId::AboutVrct {
            let version = self.platform.updater.current_version().to_owned();
            self.about.show(ui, theme, page, &version, self.platform.urls.as_ref());
        }

        // The captions of the headset, starting with SteamVR, and the VR UI.
        if page.id() == PageId::Vr {
            let link = self.core_link.clone();
            let now = Instant::now();
            if let Some(link) = &link
                && let Some(wait) = self.captions.poll(link, &self.config, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            // The desktop captions, where this PC can show them: their switch goes through the
            // realtime controller, as the voice route's does.
            let desktop = self
                .realtime
                .as_ref()
                .map(|realtime| realtime.snapshot())
                .filter(|snap| snap.caption_overlay_available)
                .map(|snap| snap.caption_overlay_enabled);
            self.captions.show(ui, theme, page, &self.config, link.as_deref(), desktop, now);
            if let Some(on) = self.captions.take_desktop_toggle()
                && let Some(realtime) = &self.realtime
            {
                realtime.set_caption_overlay_enabled(on);
                self.realtime_caption_overlay = on;
            }
            // The font of the headset's captions, among the fonts the app offers.
            if let Some(link) = &link {
                self.appearance.poll(link, true);
            }
            // The app's fonts, with the caption font that is saved: not the app's own font,
            // which may be one no caption was set to.
            let families = build_font_options(&self.config.read(keys::OVERLAY_FONT_FAMILY), &self.font_config.strategy);
            self.appearance.show_caption_font(ui, theme, page, &self.config, link.as_deref(), &families);
        } else {
            self.appearance.left_captions();
            // Shown anew, the page reads again what SteamVR holds.
            self.captions.left();
        }

        // The text to speech page: what is read aloud and where it plays, then the virtual
        // microphone's row, the engines, the models and the monitor. Showing it plays nothing and
        // changes no route; an installed engine is reached only when the user asks.
        if page.id() == PageId::Tts {
            let link = self.core_link.clone();
            let now = Instant::now();
            // A window hidden in the tray or minimized may still draw: its page is not seen. It
            // reads nothing then, and reads again once it is seen.
            if self.hidden_in_tray || self.window_minimized() {
                self.tts_page.left(&self.config, link.as_deref());
            } else if let Some(link) = &link
                && let Some(wait) = self.tts_page.poll(link, &self.config, now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.tts_page.show_main(ui, theme, page, &self.config, link.as_deref());
            // The virtual microphone: its row is shown only where a virtual cable is needed
            // (Windows). The row reads the cables; nothing plays before the guide's own button is
            // pressed.
            if let Some(link) = &link {
                if let Some(wait) = self.virtual_mic.poll(link, now) {
                    ui.request_repaint_after(wait.max(Duration::from_millis(16)));
                }
                if self.virtual_mic.is_supported() {
                    page.section(ui, sections::VIRTUAL_MIC, |ui, _| {
                        setting_group(ui, theme, &tr!(virtual_mic_text::LABEL).to_string(), |ui| {
                            let label: &str = &tr!(virtual_mic_text::LABEL).to_string();
                            setting_row_with_focus(ui, theme, label, None, |ui| self.virtual_mic.show_entry(ui, theme));
                        });
                    });
                }
            }
            self.tts_page.show_engines(ui, theme, page, &self.config, link.as_deref());
            if let Some(open) = self.tts_page.show_rest(ui, theme, page, &self.config, link.as_deref(), self.platform.urls.as_ref(), now) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: a voice name or an address that was typed is saved, and any
            // in-flight download/apply workflow keeps progressing.
            self.tts_page.left(&self.config, self.core_link.as_deref());
        }

        // The advanced page starts with the message logs.
        if page.id() == PageId::AdvancedSettings {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.advanced.poll(link, self.platform.dialogs.as_ref(), Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            self.advanced.show_head(ui, theme, page, &self.config, link.as_deref(), self.platform.dialogs.as_ref());
        } else {
            // Another page is shown: what was typed into a field is saved, as when the keyboard
            // leaves it. A GPU check whose start or stop waits for the core is still looked after.
            self.advanced.left(&self.config, self.core_link.as_deref());
            if let Some(link) = self.core_link.clone()
                && let Some(wait) = self.advanced.poll_away(&link, Instant::now())
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
        }

        // Keep usage data above the settings folder so its wrapped hint fits below the sentence.
        if page.id() == PageId::AdvancedSettings {
            page.section(ui, sections::TELEMETRY, |ui, page| {
                setting_group(ui, theme, &tr!(telemetry_text::SECTION_LABEL_TELEMETRY).to_string(), |ui| {
                    let link = self.core_link.clone();
                    // The answers that came are taken before the row is drawn: what was read of
                    // the contents shows in the frame its answer woke, with no other event needed.
                    if let Some(link) = &link {
                        self.telemetry.poll(link);
                    }
                    let label: &str = &tr!(telemetry_text::telemetry::LABEL).to_string();
                    // What is sent stays on screen under the row's name; what each event carries
                    // and what is never sent are the hint after that sentence (DESIGN.md: what
                    // leaves the PC), as the Tauri app's row has them.
                    let lead: &str = &tr!(telemetry_text::telemetry::LEAD).to_string();
                    let details: &str = &tr!(telemetry_text::telemetry::DESC).to_string();
                    let described = lead_description(lead, details);
                    setting_row_with_lead(ui, theme, label, lead, details, |ui| {
                        // The switch is a stop of Tab also where it has scrolled out of view,
                        // and what a search result leads to.
                        self.telemetry.show_setting(ui, theme, link.as_deref(), &described, &mut |ui, switch| page.reveal_target(ui, "usage_data.send", switch))
                    });
                });
            });
        }

        // The settings folder, the GPU report, where OSC is sent, and the voice changer's block length.
        if page.id() == PageId::AdvancedSettings {
            let link = self.core_link.clone();
            self.advanced.show_rest(ui, theme, page, &self.config, link.as_deref(), self.platform.urls.as_ref(), self.platform.dialogs.as_ref());
        }

        // The models offered for download, on the advanced page. The list only reads the catalog
        // and the state: a download starts from its review alone, after the consent.
        self.downloads.set_catalog_visible(
            page.id() == PageId::AdvancedSettings && !self.hidden_in_tray && !self.closed_to_tray && !self.window_minimized(),
        );
        if page.id() == PageId::AdvancedSettings {
            page.section(ui, sections::MODEL_DOWNLOADS, |ui, page| {
                setting_group(ui, theme, &tr!(model_text::TITLE).to_string(), |ui| {
                    let now = Instant::now();
                    let link = self.core_link.clone();
                    if let Some(link) = &link
                        && let Some(wait) = self.downloads.poll_with(link, Some(&self.config), now)
                    {
                        ui.request_repaint_after(wait.max(Duration::from_millis(16)));
                    }
                    self.downloads.use_devices(&self.config);
                    self.downloads.show_with_config(ui, theme, Some(&self.config), link.as_deref(), self.platform.urls.as_ref(), now, &mut |control| page.tab_stop(control));
                });
            });
            // The models of one's own: registered under a name, used next to the catalog's.
            // Showing them only reads the registrations.
            let now = Instant::now();
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.user_models.poll(link, self.platform.dialogs.as_ref(), now)
            {
                ui.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
            let uses = self.downloads.uses().to_vec();
            self.user_models.show(ui, theme, page, &self.config, link.as_deref(), &uses, self.platform.dialogs.as_ref(), now);
            // The runtimes the features run on, in a section of their own under the models, so
            // that the search leads to them and not to the top of the models. The same rule
            // holds: the list only reads, and a setup starts from its review alone.
            page.section(ui, sections::RUNTIME_SETUP, |ui, page| {
                setting_group(ui, theme, &tr!(runtime_text::WARNING_TITLE).to_string(), |ui| {
                    self.runtimes.show(ui, theme, link.as_deref(), self.platform.urls.as_ref(), now, &mut |control| page.tab_stop(control));
                });
            });
        }

        // The Experimental features page: each feature's switch, and the avatar link's parts
        // and names while it is on.
        if page.id() == PageId::ExperimentalFeatures {
            let link = self.core_link.clone();
            if let Some(link) = &link {
                self.experimental.poll(link);
            }
            if let Some(open) = self.experimental.show(ui, theme, page, &self.config, link.as_deref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // Another page is shown: a name typed and not saved yet is saved, as on leaving it.
            self.experimental.left(&self.config, self.core_link.as_deref());
        }
        // The Voice changer (RVC) page: its state is read while it is shown, and nothing starts
        // but by its Start.
        if page.id() == PageId::Rvc && !self.hidden_in_tray && !self.window_minimized() {
            let link = self.core_link.clone();
            if let Some(link) = &link
                && let Some(wait) = self.rvc.poll(link, &self.config, self.platform.dialogs.as_ref(), Instant::now())
            {
                ui.request_repaint_after(wait);
            }
            if let Some(open) = self.rvc.show(ui, theme, page, &self.config, link.as_deref(), self.platform.dialogs.as_ref()) {
                self.page_to_open = Some(open);
            }
        } else {
            // A change kept while the conversation was starting is sent from here once it can be.
            self.rvc.left(&self.config, self.core_link.as_deref());
            if self.rvc.holds() {
                ui.request_repaint_after(Duration::from_millis(100));
            }
        }
        // The control panel's switch and the hotkey start the voice changer with the input the
        // page chose.
        self.switches.set_rvc_source(self.rvc.chosen_source());

        // A page this screen has nothing for yet says so.
        if !page.has_content() {
            page.pending(ui);
        }

        if restart_clicked {
            // The same request the OS side makes: the app ends as for a quit and starts again.
            // Nothing restarts by itself.
            self.platform.commands.send(AppCommand::Restart);
        }

        // Developer tools: the virtualized list of all real core settings.
        if !developer_tools {
            return;
        }
        let selected = self.selected_row;
        let selected_label = selected
            .and_then(|i| self.config_rows.get(i))
            .map(|r| r.key.clone())
            .unwrap_or_else(|| tr!(text::developer::NONE_SELECTED).to_string());
        ui.text(tr!(
            text::developer::LIST_SUMMARY,
            total = row_count,
            selected = selected_label,
        ))
        .text_size(theme.typography.description)
        .text_color(theme.palette.description_text);

        let resp = ui
            .list(row_count)
            .row_height(28.0)
            .h(170.0)
            .show(|ui, i| {
                let bg = if selected == Some(i) {
                    selected_bg
                } else if i % 2 == 1 {
                    stripe
                } else {
                    theme.palette.canvas
                };
                ui.row()
                    .fill()
                    .px(10.0)
                    .gap(10.0)
                    .items_center()
                    .bg(bg)
                    .children(|ui| {
                        let name = tr!(astarot_i18n::keys::cpui::SELECT_NAMED, name = &self.config_rows[i].key).to_string();
                        if ui.button(tr!(text::developer::SELECT)).small().aria_label(&name).clicked() {
                            *clicked_row = Some(i);
                        }
                        ui.text(&self.config_rows[i].display)
                            .mono()
                            .text_size(theme.typography.readout)
                            .truncate();
                    });
            });
        *list_response = Some(resp);
    }
}

/// Under a row's control while its change waits for the app to start again: the badge and the
/// button that restarts now, in the shipping UI's words. Says whether the button has the
/// keyboard focus, and sets `clicked` when it is pressed.
fn restart_offer_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, description: &str, clicked: &mut bool) -> bool {
    let badge = tr!(restart_text::BADGE).to_string();
    let restart_now = tr!(restart_text::RESTART_NOW).to_string();
    let response = restart_offer(ui, theme, &badge, &restart_now, Some(description));
    page.tab_stop(&response);
    if response.clicked() {
        *clicked = true;
    }
    response.focused()
}

fn render_voice_actions(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    voice_ready: bool,
    voice: &VoiceState,
    wide_mute: bool,
    stop_speech_clicked: &mut bool,
    toggle_mute_clicked: &mut bool,
) {
    let group_name = voice_ui::STOP_ACTIONS.to_string();
    let group_style = Style::row().flex_wrap().gap(theme.spacing.small).items_center();
    group(ui, group_style, &group_name, |ui| {
        let can_stop = voice_ready && voice.can_stop();
        let stop_scope = voice.stop_scope().to_string();
        let idle = !voice.stop_offered();
        let scoped = if can_stop {
            danger_theme(&ui.theme(), theme)
        } else {
            idle_danger_theme(&ui.theme(), theme)
        };
        let stop = ui.with_theme(scoped, |ui| {
            ui.button(voice.stop_words())
                .small()
                .outline()
                .aria_label(voice.stop_name())
                .when(idle, |button| button.aria_value(&stop_scope))
                .tooltip(&stop_scope)
                .response()
        });
        if stop.clicked() && can_stop {
            *stop_speech_clicked = true;
        }

        let mute_name = voice_ui::MUTE_ROW.to_string();
        let mute_scope = voice.mute_scope().to_string();
        let mut pressed = voice.muted();
        let words = match (wide_mute, voice.muted()) {
            (true, true) => format!("{mute_name} · {}", voice_ui::TOPBAR_MUTED),
            (true, false) => mute_name.clone(),
            (false, true) => voice_ui::TOPBAR_MUTED.to_string(),
            (false, false) => voice_ui::MUTE_SHORT.to_string(),
        };
        let mute = ui
            .toggle(&mut pressed, words)
            .small()
            .outline()
            .disabled(!voice_ready || voice.resume_blocked())
            .aria_label(&mute_name)
            .tooltip(&mute_scope)
            .response();
        if mute.changed() {
            *toggle_mute_clicked = true;
        }
    });
}

/// The settings window's top bar (`DESIGN.md`): Stop speech, Mute, and the immediate-apply or
/// restart-pending notice beside the page heading.
#[allow(clippy::too_many_arguments)]
fn render_settings_top_bar(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page_heading: &str,
    current_page: PageId,
    waits_for_restart: bool,
    voice: &VoiceState,
    stop_announced: &mut Option<u64>,
    actions: impl FnOnce(&mut Ui<'_>),
) {
    ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
        ui.row()
            .w_fill()
            .flex_wrap()
            .gap(theme.spacing.small)
            .items_center()
            .children(|ui| {
                ui.heading(page_heading)
                    .text_size(theme.typography.heading)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.palette.text);

                actions(ui);

                // Every settings page except About says changes apply at once; while a change waits
                // for a restart, every page says so instead (`DESIGN.md`).
                if waits_for_restart || current_page != PageId::AboutVrct {
                    let notice = if waits_for_restart {
                        tr!(voice_ui::APPLIES_AFTER_RESTART).to_string()
                    } else {
                        tr!(voice_ui::APPLIES_NOW).to_string()
                    };
                    let color = if waits_for_restart {
                        theme.palette.state_warning
                    } else {
                        theme.palette.secondary_text
                    };
                    ui.text(&notice)
                        .text_size(theme.typography.description)
                        .text_color(color)
                        .aria_label(&notice);
                }
            });

        if voice.stop_phase() == StopPhase::Stopped && *stop_announced != Some(voice.stops()) {
            *stop_announced = Some(voice.stops());
            toast(ui, ToastTone::Info, tr!(voice_ui::TOPBAR_STOPPED_ANNOUNCE))
                .key(("settings-voice-stop", voice.stops()))
                .duration(STOPPED_FOR);
        }
        if let Some(refusal) = voice.refusal() {
            status_readout(ui, theme, ReadoutTone::Failed, &refusal.words());
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_footer_bar(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    save_count: u32,
    scaling_display: &str,
    row_count: usize,
    developer_tools: bool,
    status_tone: ReadoutTone,
    status_message: &str,
    clicked_save: &mut bool,
    clicked_reload: &mut bool,
) {
    if developer_tools {
        ui.row()
            .w_fill()
            .flex_wrap()
            .gap(theme.spacing.small)
            .items_center()
            .children(|ui| {
                if ui.button(tr!(text::developer::SAVE_NOW)).primary().small().clicked() {
                    *clicked_save = true;
                }
                if ui.button(tr!(text::developer::RELOAD)).small().clicked() {
                    *clicked_reload = true;
                }
                ui.text(tr!(
                    text::developer::COUNTERS,
                    saves = save_count,
                    scale = scaling_display,
                    total = row_count,
                ))
                .text_size(theme.typography.readout)
                .text_color(theme.palette.description_text);
            });
    }

    // Always: what was last changed, and a save that failed or a settings file set aside.
    status_readout(ui, theme, status_tone, status_message);
}

/// Builds the theme the settings name: the colors of `THEME` (a preset or the user's own two),
/// the sizes of `UI_SCALING` and the reduced-motion preference. A `THEME` that names no theme
/// this version knows gives the default one.
pub fn theme_from_config(config: &Config, reduced_motion: bool) -> SegalTheme {
    theme_and_saved(config, reduced_motion).0
}

/// [`theme_from_config`], and the `THEME` it was built from: both from one read, so that what is
/// drawn and what it is compared with are the same.
fn theme_and_saved(config: &Config, reduced_motion: bool) -> (SegalTheme, Value) {
    let appearance = config.appearance();
    (theme_of(&appearance, reduced_motion), appearance.theme)
}

/// The theme of the appearance settings that were read.
fn theme_of(appearance: &astarot_core::config::AppearanceConfig, reduced_motion: bool) -> SegalTheme {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let custom = &appearance.theme["custom"];
    SegalTheme::for_setting(&text(&appearance.theme["preset"]), &text(&custom["base"]), &text(&custom["accent"]))
        .with_ui_scaling(appearance.ui_scaling)
        .with_reduced_motion(reduced_motion)
}

/// Saves the main window's place away from the UI thread.
///
/// `MAIN_WINDOW_GEOMETRY` is a setting the core writes to the file at once, on the thread that
/// changes it, and that write waits for the file's lock and for the disk. A frame must not: the
/// window would stop drawing while it is being moved about. In the Tauri app the write runs on
/// the core's request thread for the same reason.
///
/// One thread takes the places in order and saves only the newest it finds waiting. A failed
/// save is reported as every failed save is, through the core's own notice.
#[derive(Default)]
struct PlaceSaver {
    places: Option<mpsc::Sender<WindowRect>>,
    /// Hears from the thread once it has saved everything and ended.
    ended: Option<mpsc::Receiver<()>>,
}

/// How long quitting waits for the window's last place to be saved. A save takes milliseconds;
/// one held up by the file's lock or the disk must not keep the microphone and the captions
/// from being stopped, so after this the app goes on quitting and that place may be lost.
const PLACE_SAVE_WAIT: Duration = Duration::from_secs(2);

impl PlaceSaver {
    fn save(&mut self, config: &Arc<Config>, rect: WindowRect) {
        let places = self.places.get_or_insert_with(|| {
            let (sender, receiver) = mpsc::channel::<WindowRect>();
            let config = Arc::clone(config);
            let (ending, ended) = mpsc::channel::<()>();
            self.ended = Some(ended);
            std::thread::spawn(move || {
                while let Ok(mut rect) = receiver.recv() {
                    while let Ok(newer) = receiver.try_recv() {
                        rect = newer;
                    }
                    let place = json!({ "x_pos": rect.x, "y_pos": rect.y, "width": rect.width, "height": rect.height });
                    // Refused only for a value that is no rectangle, which this one is.
                    let _ = config.write(keys::MAIN_WINDOW_GEOMETRY, place);
                }
                let _ = ending.send(());
            });
            sender
        });
        // The thread ends only when this sender is dropped, so the place is always taken.
        let _ = places.send(rect);
    }

    /// Waits until every place handed over is saved, [PLACE_SAVE_WAIT] at most. Called before
    /// the settings are closed, so a window moved just before the app quits is still found
    /// there the next time.
    fn finish(&mut self) {
        self.places = None;
        if let Some(ended) = self.ended.take() {
            let _ = ended.recv_timeout(PLACE_SAVE_WAIT);
        }
    }
}

/// The size the slider's move from `old` to `new` gives. The slider goes by [`UI_SCALING_STEP`]
/// from where it is, so from a size saved between two steps (115) it would stay between them
/// (125, 135). The move ends on a step instead: the next one in the direction moved.
pub fn onto_ui_scaling_steps(old: u32, new: u32) -> u32 {
    let below = new / UI_SCALING_STEP * UI_SCALING_STEP;
    let above = below + UI_SCALING_STEP;
    if below == new {
        new
    } else if new > old {
        // Never back past where the slider was: a small move up (115 to 116) goes to 120.
        if below > old { below } else { above }
    } else if above < old {
        above
    } else {
        below
    }
}

/// Whether "stop" can be pressed: while the microphone runs, is starting or stopping, or a
/// request to start or stop it is still on its way.
pub fn stop_is_offered(snap: &RealtimeSnapshot) -> bool {
    snap.backend_exit_code.is_none()
        && (snap.mic_active
            || snap.mic_request_pending
            || matches!(snap.phase, RealtimePhase::Starting | RealtimePhase::Stopping))
}

/// Formats the applied UI scaling label, distinguishing out-of-range saved values from the
/// clamped value applied to [`SegalTheme`].
pub fn format_scaling_label(saved: u32, applied: i64) -> String {
    if i64::from(saved) == applied {
        format!("{applied}%")
    } else {
        tr!(text::display::SCALING_CLAMPED, applied = applied, saved = saved).to_string()
    }
}

/// Formats a persistence failure reason reported by `Config::persistence_status`.
pub fn format_save_failure_message(reason: &str) -> String {
    if reason == "load_failed" {
        tr!(text::status::SAVE_BLOCKED).to_string()
    } else {
        tr!(text::status::SAVE_FAILED, reason = reason).to_string()
    }
}

/// Formats the warning banner shown when a malformed `config.json` was moved aside at start-up.
pub fn format_unreadable_backup_message(backup_path: &Path) -> String {
    tr!(text::status::UNREADABLE_BACKUP, path = backup_path.display().to_string()).to_string()
}

/// The fonts the text is drawn with, for the status line: in the order the font set puts them,
/// so the first one named is the one seen. A font file is named by its file name alone.
pub fn font_summary(font: &FontConfig) -> String {
    let packaged = packaged_font(&font.strategy).map(|packaged| match packaged {
        PackagedFont::Embedded => tr!(text::fonts::BUNDLED).to_string(),
        PackagedFont::File { file_name, .. } => file_name,
    });
    match (&font.user_family, packaged) {
        (Some(family), Some(packaged)) => {
            tr!(text::fonts::THEN, first = family, second = packaged).to_string()
        }
        (Some(family), None) => tr!(text::fonts::OS_PREFERRED, family = family).to_string(),
        (None, Some(packaged)) => packaged,
        (None, None) => tr!(text::fonts::OS_DEFAULT).to_string(),
    }
}

/// The name the list of fonts shows for the font the app is packaged with.
pub fn packaged_font_label(strategy: &FontStrategy) -> Option<String> {
    Some(match packaged_font(strategy)? {
        PackagedFont::Embedded => tr!(text::fonts::PACKAGED).to_string(),
        PackagedFont::File { family, .. } => {
            tr!(text::fonts::PACKAGED_FAMILY, family = family).to_string()
        }
    })
}

fn compute_device_key(device: &ComputeDevice) -> String {
    format!("{}:{}:{}", device.device, device.device_index, device.device_name)
}

/// The devices offered, each under the name the Tauri app shows
/// (`computeDeviceOptions.ts`): the processor is "CPU", a GPU keeps its own name, devices of
/// one name are told apart by a number, and a device that works only after a restart says so.
pub fn compute_device_options(devices: &[ComputeDevice]) -> Vec<(String, String)> {
    let shown = |name: &str| if name.eq_ignore_ascii_case("cpu") { "CPU".to_string() } else { name.to_string() };
    let mut seen: Vec<(&str, usize)> = Vec::new();
    devices
        .iter()
        .map(|device| {
            let name = device.device_name.as_str();
            let mut label = shown(name);
            if devices.iter().filter(|other| other.device_name == name).count() > 1 {
                let index = match seen.iter_mut().find(|(seen_name, _)| *seen_name == name) {
                    Some((_, next)) => {
                        *next += 1;
                        *next - 1
                    }
                    None => {
                        seen.push((name, 1));
                        0
                    }
                };
                label = format!("{label}:{index}");
            }
            if device.restart_required {
                label = tr!(compute_text::AFTER_RESTART, device = &label).to_string();
            }
            (compute_device_key(device), label)
        })
        .collect()
}

/// From the smallest model to the most precise, as the Tauri app orders them.
const COMPUTE_TYPE_ORDER: [&str; 10] = [
    "auto",
    "int4",
    "int8",
    "int8_bfloat16",
    "int8_float16",
    "int8_float32",
    "bfloat16",
    "float16",
    "int16",
    "float32",
];

/// The precisions offered, named as the Tauri app names them (`computeDeviceOptions.ts`): in the
/// order of [`COMPUTE_TYPE_ORDER`], "auto" as 「自動」, and the two ends saying which way they lean.
/// A saved precision the device does not list stays in the list, marked as the current setting.
fn build_compute_type_options(
    supported: &[String],
    current: &str,
) -> Vec<(String, String)> {
    let ordered: Vec<&str> =
        COMPUTE_TYPE_ORDER.into_iter().filter(|id| supported.iter().any(|t| t == id)).collect();
    let last = ordered.len().saturating_sub(1);
    let mut options: Vec<(String, String)> = ordered
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let label = if index == 0 && *id == "auto" {
                tr!(compute_text::TYPE_TEMPLATE_AUTO).to_string()
            } else if index == 1 {
                tr!(compute_text::TYPE_TEMPLATE_LOW, type_name = *id).to_string()
            } else if index == last {
                tr!(compute_text::TYPE_TEMPLATE_HIGH, type_name = *id).to_string()
            } else {
                (*id).to_string()
            };
            ((*id).to_string(), label)
        })
        .collect();
    if options.is_empty() {
        options.push(("auto".to_string(), tr!(compute_text::TYPE_TEMPLATE_AUTO).to_string()));
    }
    if !current.is_empty() && !options.iter().any(|(v, _)| v == current) {
        options.push((current.to_string(), tr!(text::CURRENT_VALUE, value = current).to_string()));
    }
    options
}

/// The fonts offered. The first, saved as an empty name, is "no font chosen": the packaged font
/// when the app has one, otherwise the system's Japanese fonts. The core's default family is
/// left out: saved, it reads as "not chosen" again, so it could not be picked.
fn build_font_options(current_family: &str, strategy: &FontStrategy) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = PRESET_JAPANESE_FAMILIES
        .iter()
        .filter(|family| **family != schema::FONT_FAMILY_DEFAULT)
        .map(|family| match (family.is_empty(), packaged_font_label(strategy)) {
            (true, Some(packaged)) => (String::new(), packaged),
            _ => ((*family).to_string(), font_family_label(family)),
        })
        .collect();
    let trimmed = current_family.trim();
    if !trimmed.is_empty() && !options.iter().any(|(v, _)| v == trimmed) {
        options.push((trimmed.to_string(), tr!(text::CURRENT_VALUE, value = trimmed).to_string()));
    }
    options
}

/// The name of a preset font family in the list of choices. A family without a note is shown
/// by its own name, which is the same in every language.
fn font_family_label(family: &str) -> String {
    let key = match family {
        "" => text::fonts::DEFAULT,
        "Yu Gothic UI" => text::fonts::YU_GOTHIC_UI,
        "BIZ UDGothic" => text::fonts::BIZ_UDGOTHIC,
        "Meiryo" => text::fonts::MEIRYO,
        _ => return family.to_string(),
    };
    key.to_string()
}

fn is_sensitive_key(key: &str) -> bool {
    SECRET_SETTINGS.contains(&key) || EXTRA_SENSITIVE_KEYS.contains(&key)
}

fn format_config_value(key: &str, value: &Value) -> String {
    if is_sensitive_key(key) {
        return "<redacted>".to_string();
    }
    let raw = match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("\"{s}\""),
        Value::Array(arr) => format!("[{} items]", arr.len()),
        Value::Object(map) => format!("{{{} keys}}", map.len()),
    };
    const MAX_CHARS: usize = 80;
    if raw.chars().count() > MAX_CHARS {
        let truncated: String = raw.chars().take(MAX_CHARS).collect();
        format!("{truncated}…")
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_deadline_wakes_the_app_without_a_window_frame() {
        let (send, receive) = mpsc::channel();
        let timer = model_timer(Waker::new(move || { let _ = send.send(()); })).unwrap();
        timer.send(Instant::now() + Duration::from_secs(60)).unwrap();
        timer.send(Instant::now()).unwrap();
        receive.recv_timeout(Duration::from_secs(5)).expect("the earlier deadline woke update");
    }

    #[test]
    fn a_move_of_the_size_slider_never_goes_back_past_where_it_was() {
        // Up: the next step above the old size, also for a move smaller than a step.
        assert_eq!(onto_ui_scaling_steps(115, 116), 120);
        assert_eq!(onto_ui_scaling_steps(115, 125), 120);
        assert_eq!(onto_ui_scaling_steps(115, 157), 150);
        assert_eq!(onto_ui_scaling_steps(111, 119), 120);
        // Down: the next step below it.
        assert_eq!(onto_ui_scaling_steps(115, 114), 110);
        assert_eq!(onto_ui_scaling_steps(115, 105), 110);
        assert_eq!(onto_ui_scaling_steps(119, 111), 110);
        assert_eq!(onto_ui_scaling_steps(115, 63), 70);
        // On a step already: as it is.
        assert_eq!((onto_ui_scaling_steps(120, 130), onto_ui_scaling_steps(120, 110)), (130, 110));
        for (old, new) in [(115, 116), (115, 114), (41, 49), (199, 191)] {
            let moved = onto_ui_scaling_steps(old, new);
            assert_eq!(moved % UI_SCALING_STEP, 0);
            assert_eq!(moved > old, new > old, "{old} -> {new} gave {moved}");
        }
    }

    #[test]
    fn devices_and_precisions_are_named_as_the_tauri_app_names_them() {
        let _language = astarot_i18n::testing::use_language("ja");
        let device = |name: &str, kind: &str, index: u32, restart: bool| ComputeDevice {
            device_name: name.to_string(),
            device: kind.to_string(),
            device_index: index,
            restart_required: restart,
            ..ComputeDevice::cpu()
        };
        let devices = [
            device("cpu", "cpu", 0, false),
            device("NVIDIA GPU (CUDA)", "cuda", 0, false),
            device("NVIDIA GPU (CUDA)", "cuda", 1, true),
        ];
        let labels: Vec<String> = compute_device_options(&devices).into_iter().map(|(_, label)| label).collect();
        // The processor is "CPU"; two devices of one name are numbered; a device that waits for
        // a restart says so. Never the engine's own identifiers.
        assert_eq!(labels, ["CPU", "NVIDIA GPU (CUDA):0", "NVIDIA GPU (CUDA):1（再起動後に使えます）"]);

        let types = |list: &[&str], current: &str| -> Vec<(String, String)> {
            build_compute_type_options(&list.iter().map(|t| (*t).to_string()).collect::<Vec<_>>(), current)
        };
        let pair = |id: &str, label: &str| (id.to_string(), label.to_string());
        // From the smallest to the most precise, whatever order the device lists them in.
        assert_eq!(
            types(&["float32", "auto", "float16", "int8"], "auto"),
            [
                pair("auto", "自動"),
                pair("int8", "int8（精度が悪く、処理は早い）"),
                pair("float16", "float16"),
                pair("float32", "float32（精度が良く、処理は遅い）"),
            ]
        );
        assert_eq!(types(&[], ""), [pair("auto", "自動")]);
        // A saved precision the device does not list is kept, marked.
        assert_eq!(types(&["auto"], "int8"), [pair("auto", "自動"), pair("int8", "int8（現在の設定）")]);
    }
    use crate::realtime::{MicDeviceOption, RealtimePhase, RealtimeSnapshot};
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Config, Environment, Platform as CorePlatform};

    fn settings_for_test() -> (tempfile::TempDir, SettingsApp) {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.8.0-ui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, MemoryStore::new());
        let app = SettingsApp::new(config, Platform::noop("0.8.0-ui-test", false), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        (dir, app)
    }

    #[test]
    fn stale_usage_choices_cannot_replace_a_newer_selection() {
        use crate::settings_frame::usage::{Environment, Purpose, Usage, save_environment, save_purposes};

        let (_dir, app) = settings_for_test();
        let config = &app.config;
        let shown = Usage::read(config);
        let picked = shown.picked().unwrap();
        assert!(save_environment(config, shown.environment, Environment::Vr));
        assert!(save_purposes(config, picked, &[Purpose::Translation, Purpose::Nonverbal]));

        assert!(!save_environment(config, shown.environment, Environment::Desktop));
        assert!(!save_purposes(config, picked, &[Purpose::All]));
        assert_eq!(config.read(keys::USAGE_ENVIRONMENT), "vr");
        assert_eq!(config.read(keys::USAGE_PRESETS), ["translation", "nonverbal"]);
    }

    #[test]
    fn a_language_change_translates_cached_choices_without_reloading_edits() {
        let _language = astarot_i18n::testing::use_language("en");
        let (_dir, mut app) = settings_for_test();
        app.compute_devices[0].restart_required = true;
        app.llm_instructions = "draft".to_string();
        app.font_family = "My font".to_string();
        let mut ctx = cpui::Context::new(app.theme.to_cpui_theme());
        let mut target = cpui::Offscreen::new(900.0, 800.0, 1.0).unwrap();
        app.config.write(keys::UI_LANGUAGE, "ja".to_string()).unwrap();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(app.font_options.iter().any(|(_, label)| label == "My font（現在の設定）"));
        assert!(app.compute_device_options[0].1.contains("再起動後"));
        assert_eq!(app.compute_type_options[0].1, "自動");
        assert_eq!(app.llm_instructions, "draft");
        assert_eq!(app.font_family, "My font");
    }

    #[test]
    fn auto_mic_select_uses_auto_choice_so_saved_device_can_still_be_pinned() {
        let _language = astarot_i18n::testing::use_language("ja");
        let (_dir, mut app) = settings_for_test();

        // Auto mic select is ON while saved SELECTED_MIC_DEVICE_ID is already Mic B (and OS default
        // is Mic A). The dropdown must display Auto so picking Mic B registers as a selection change.
        let snap = RealtimeSnapshot {
            ready: true,
            phase: RealtimePhase::Idle,
            mic_active: false,
            translation_enabled: false,
            send_to_chatbox: false,
            tts_enabled: false,
            tts_generation: 0,
            caption_overlay_enabled: false,
            caption_overlay_open: false,
            caption_overlay_available: false,
            caption_glyph_rendering: false,
            caption_overlay_note: None,
            caption_updates: 0,
            auto_mic_select: true,
            mic_selection_pending: false,
            mic_request_pending: false,
            selected_mic_id: "mic:b".to_string(),
            selected_mic_name: "Mic B".to_string(),
            mic_options: vec![
                MicDeviceOption {
                    id: "mic:a".to_string(),
                    label: "Mic A".to_string(),
                },
                MicDeviceOption {
                    id: "mic:b".to_string(),
                    label: "Mic B".to_string(),
                },
            ],
            latest_original: String::new(),
            latest_translation: String::new(),
            latest_caption: String::new(),
            utterance_count: 0,
            mute_sync_notice: None,
            last_error: None,
            backend_exit_code: None,
        };

        // "Stop" is offered while there is something to stop: a running microphone, one that is
        // starting or stopping, and a request still on its way whatever the phase says.
        assert!(!stop_is_offered(&snap), "idle: nothing to stop");
        assert!(stop_is_offered(&RealtimeSnapshot { mic_active: true, ..snap.clone() }));
        assert!(stop_is_offered(&RealtimeSnapshot { phase: RealtimePhase::Starting, ..snap.clone() }));
        assert!(stop_is_offered(&RealtimeSnapshot { phase: RealtimePhase::Stopping, ..snap.clone() }));
        for phase in [RealtimePhase::Error, RealtimePhase::Stopped] {
            assert!(!stop_is_offered(&RealtimeSnapshot { phase, ..snap.clone() }));
            assert!(
                stop_is_offered(&RealtimeSnapshot { phase, mic_request_pending: true, ..snap.clone() }),
                "a start still on its way can be taken back"
            );
        }
        // An ended backend takes no request: there is nothing a press could stop.
        for phase in [RealtimePhase::Starting, RealtimePhase::Stopping] {
            assert!(!stop_is_offered(&RealtimeSnapshot { phase, backend_exit_code: Some(0), ..snap.clone() }));
        }

        app.sync_realtime_fields(&snap);
        // The switch is on, and the select shows the microphone in use, which it also offers.
        assert!(app.auto_mic_select && app.persisted_auto_mic_select);
        assert_eq!((app.selected_mic.as_str(), app.persisted_mic.as_str()), ("mic:b", "mic:b"));
        assert_eq!(
            app.realtime_mic_options,
            [("mic:a".to_string(), "Mic A".to_string()), ("mic:b".to_string(), "Mic B".to_string())],
            "the microphones only: the automatic choice is the switch, not an entry of the list"
        );

        // The user turns the switch off: that differs from what the core has, so it is sent.
        app.auto_mic_select = false;
        assert_ne!(app.auto_mic_select, app.persisted_auto_mic_select);
        // While that change is on its way, what the core still says does not undo it.
        let pending = RealtimeSnapshot { mic_selection_pending: true, ..snap.clone() };
        app.sync_realtime_fields(&pending);
        assert!(!app.auto_mic_select);
        // Once the core has it, the screen follows the core again.
        app.persisted_auto_mic_select = false;
        let manual = RealtimeSnapshot { auto_mic_select: false, ..snap.clone() };
        app.sync_realtime_fields(&manual);
        assert!(!app.auto_mic_select && !app.persisted_auto_mic_select);
        app.selected_mic = "mic:a".to_string();
        assert_ne!(app.selected_mic, app.persisted_mic, "a microphone picked by hand is sent too");
        // A microphone picked and not yet answered stays in the select, under its name, when
        // the system stops listing it.
        let name_a = app.realtime_mic_options.iter().find(|(key, _)| key == "mic:a").expect("mic:a is listed").1.clone();
        let unlisted = RealtimeSnapshot {
            mic_selection_pending: true,
            mic_options: manual.mic_options.iter().filter(|opt| opt.id != "mic:a").cloned().collect(),
            ..manual.clone()
        };
        assert_ne!(unlisted.selected_mic_id, "mic:a", "not the one in use");
        app.sync_realtime_fields(&unlisted);
        assert_eq!(app.selected_mic, "mic:a");
        assert!(app.realtime_mic_options.contains(&("mic:a".to_string(), name_a)), "{:?}", app.realtime_mic_options);

        // A microphone in use that the system no longer lists stays in the select.
        let gone = RealtimeSnapshot {
            selected_mic_id: "mic:z".to_string(),
            selected_mic_name: "Mic Z".to_string(),
            ..manual
        };
        let mut other = SettingsApp::new(app.config.clone(), Platform::noop("0.8.0-ui-test", false), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        other.sync_realtime_fields(&gone);
        assert!(other.realtime_mic_options.contains(&("mic:z".to_string(), "Mic Z".to_string())));
        assert_eq!(other.selected_mic, "mic:z");
        // With no microphone at all the select still has an entry to show.
        // As the core says it: one entry and a chosen name that both mean "no device".
        let none = RealtimeSnapshot {
            selected_mic_id: String::new(),
            selected_mic_name: "NoDevice".to_string(),
            mic_options: vec![MicDeviceOption { id: String::new(), label: "NoDevice".to_string() }],
            ..gone
        };
        other.sync_realtime_fields(&none);
        assert_eq!(other.realtime_mic_options, [(String::new(), "マイクが見つかりません".to_string())]);
    }
}
