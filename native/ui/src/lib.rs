//! CPUI views and UI state for ASTAROT.
//!
//! Calls `astarot-core` directly in-process with typed configuration APIs rather than serializing
//! requests across a WebView IPC boundary. The core's numbered state and its endpoints reach the
//! screens through [`core_link`].

pub mod about_page;
pub mod advanced_page;
pub mod appearance_page;
pub mod avatar_controls;
pub mod bench;
pub mod caption_look;
pub mod captions_page;
pub mod desktop_captions;
pub mod core_link;
pub mod device_page;
pub mod dialogs;
pub mod experimental_page;
pub mod feature_switches;
pub mod fetch_flow;
pub mod first_run;
pub mod gpu_report;
pub mod hotkey_state;
pub mod hotkeys_page;
pub mod io_flow;
pub mod language_settings;
pub mod message_box;
pub mod message_format;
pub mod model_downloads;
pub mod model_hardware;
pub mod notices;
pub mod ocr_page;
pub mod panel;
pub mod quick_chat;
pub mod quick_settings;
pub mod realtime;
pub mod runtime_setup;
pub mod rvc_page;
pub mod saved_phrases_page;
pub mod setting_rows;
pub mod settings;
pub mod settings_frame;
pub mod stream_servers;
pub mod tab_stops;
pub mod talk_ai_page;
pub mod telemetry;
pub mod transcription_page;
pub mod translation_page;
pub mod tts_page;
pub mod updater_page;
pub mod user_models;
pub mod virtual_mic;
pub mod vrchat_page;
pub mod voice_controls;

pub use core_link::{CoreError, CoreLink, Push, Reply, RequestId, RequestSlot, Watch};
pub use dialogs::DialogPump;
pub use feature_switches::{Feature, FeatureSwitches, SwitchInputs, SwitchView};
pub use panel::{ControlPanel, PanelAction, PanelContext};
pub use realtime::{MicDeviceOption, RealtimeController, RealtimePhase, RealtimeSnapshot};
pub use settings::{LayoutMetrics, SettingsApp, SettingsSnapshot};
pub use settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
pub use voice_controls::{StopPhase, VoiceControls, VoiceState};
