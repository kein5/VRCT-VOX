//! The settings ([`src-python/config.py`]): every value in memory, checked by its key's rule when
//! it is set.
//!
//! - [`schema`] declares the keys, their defaults and their checks.
//! - `persistence.rs` keeps the values in `config.json` and the API keys in the key store
//!   ([`secrets`]): reading the file and moving aside one it cannot read, keeping the keys this
//!   version does not know and the values a newer version saved (#560), dropping the
//!   [`RETIRED_KEYS`], the migrations, [`NEWEST_SAVING_VERSION`], the lock of `config.json.lock`
//!   and the saves. Nothing else reads or writes the file for the settings.
//! - [`bootstrap`] reads the few settings needed before the settings are opened.
//!
//! [`src-python/config.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/config.py

pub mod bootstrap;
mod objects;
mod persistence;
pub(crate) mod project_file;
pub mod schema;
pub mod secrets;
pub mod window_placement;
mod service_keys;
mod translation;
mod typed;

pub use persistence::{
    Kept, LOCAL_ASR_MIGRATION_LATEST, NEWEST_SAVING_VERSION, PersistenceStatus, RETIRED_KEYS,
    SaveFailed, SaveOutcome, SaveRecovered, SecretFailed, SecretStored, UnreadableBackupNotice,
    to_python_json, version_newer,
};
pub use objects::{
    AvatarParameters, ExperimentalFeatures, MessageAffixes, MessageFormat, ROUTE_IDS, RouteSwitch, RouteSwitches, TranslationAffixes,
};
pub use service_keys::{
    AuthKeys, KEY_SERVICES, KeyServices, RecognitionServices, ServiceKeys, TRANSCRIPTION_KEY_SERVICES, TranscriptionKeys, TranslationServices,
};
pub use translation::{
    ComputeDevice, LOCAL_ENGINE, LanguageChoice, OWN_SLOT, Own, SlotsOfTab, TABS, TARGET_SLOTS, TabEngines, TabLanguages, TabSlots,
    TargetLanguages, Targets, YourLanguages,
};
pub(crate) use persistence::{random_suffix, remove_leftover_temporaries, repair_caption_permission, write_config, write_project, write_project_checked};
pub use typed::{
    AdapterConfig, AppConfig, AppearanceConfig, AudioConfig, ExperimentalConfig, FixedValues, GROUPS, HotkeyConfig, Kind, LiveSwitches,
    MessageConfig, OcrConfig, OfferedChoices, OverlayConfig, Setting, SettingValue, SpeechServerConfig, TalkAiConfig, TranscriptionConfig,
    TranslationConfig, VoiceConfig, keys,
};
/// For the key store's own file (`secrets`).
use persistence::{local_stamp, lock};

use base64::Engine;
use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

/// Settings whose change ends what the translation history may reuse.
const TRANSLATION_HISTORY_SETTINGS: [&str; 17] = [
    "ENABLE_TRANSLATION", "SELECTED_TAB_NO", "SELECTED_TRANSLATION_ENGINES", "CTRANSLATE2_WEIGHT_TYPE", "AUTH_KEYS",
    "LMSTUDIO_URL", "OLLAMA_URL", "PAPAGO_CLIENT_ID", "OPENAI_COMPATIBLE_URL", "SELECTED_PLAMO_MODEL", "SELECTED_GEMINI_MODEL", "SELECTED_OPENAI_MODEL",
    "SELECTED_GROQ_MODEL", "SELECTED_OPENROUTER_MODEL", "SELECTED_LMSTUDIO_MODEL", "SELECTED_OPENAI_COMPATIBLE_MODEL",
    "SELECTED_OLLAMA_MODEL",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) { Platform::Windows } else { Platform::Linux }
    }
}

/// The audio devices the device settings are checked against once they are listed.
pub trait DeviceLists: Send + Sync {
    fn mic_hosts(&self) -> Vec<String>;
    fn mic_devices(&self, host: &str) -> Vec<String>;
    fn speaker_devices(&self) -> Vec<String>;
}

/// What the settings need to know about the run.
#[derive(Clone)]
pub struct Environment {
    pub version: String,
    /// Where `config.json` and `logs/` live (`ASTAROT_CONFIG_DIR` or `VRCT_CONFIG_DIR`, or the
    /// app's own folder).
    pub state_dir: PathBuf,
    /// The application folder: where the installer leaves `installer_language.txt`.
    pub app_dir: PathBuf,
    /// Where weights and downloaded models live.
    pub data_dir: PathBuf,
    pub platform: Platform,
    /// The translation compute devices (`getComputeDeviceList`); the first is the default.
    pub compute_devices: Vec<Value>,
    pub devices: Option<Arc<dyn DeviceLists>>,
    /// A fixed WebSocket token for tests; otherwise a new one is made on a first start.
    pub websocket_token: Option<String>,
}

impl Environment {
    /// The CPU device as the translation settings have always listed it.
    pub fn cpu_device() -> Value {
        ComputeDevice::cpu().to_stored()
    }
}

/// What a check may read: the current values and, while `config.json` is read, the file.
pub struct Ctx<'a> {
    pub values: &'a Map<String, Value>,
    pub saved: &'a Map<String, Value>,
    pub loading: bool,
    pub env: &'a Environment,
}

static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();

impl<'a> Ctx<'a> {
    pub fn empty(env: &'a Environment) -> Self {
        let empty = EMPTY.get_or_init(Map::new);
        Ctx { values: empty, saved: empty, loading: false, env }
    }

    pub fn get(&self, name: &str) -> Value {
        self.values.get(name).cloned().unwrap_or(Value::Null)
    }

    pub fn list(&self, name: &str) -> Vec<Value> {
        self.values.get(name).and_then(Value::as_array).cloned().unwrap_or_default()
    }
}

/// A value refused by its check (`ConfigValidationError`).
#[derive(Debug, Clone, PartialEq)]
pub struct Invalid {
    pub key: String,
}

struct State {
    values: Map<String, Value>,
    history_generation: u64,
    /// What the file and the key store hold, and the saves (`persistence.rs`).
    file: persistence::FileState,
}

pub struct Config {
    env: Environment,
    keys: Vec<schema::Key>,
    state: Mutex<State>,
    file_lock: Mutex<()>,
    wake: Condvar,
    store: Arc<dyn secrets::SecretStore>,
    /// One exchange with the key store at a time.
    store_lock: Mutex<()>,
}

/// A decimal rounded to `places` as the saved settings always were (Python's `round(value, places)`):
/// the nearest decimal of the exact binary value, which differs from `(value * 10^places).round()`
/// at some ties. For a finite value.
pub fn round_decimal(value: f64, places: usize) -> f64 {
    format!("{value:.places$}").parse().unwrap_or(value)
}

/// `secrets.token_urlsafe(32)`.
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS gives random bytes");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

impl Config {
    /// Fills in the defaults, reads `config.json` and saves it back when that changes it. The
    /// keys go to the app's store ([`secrets::default_store`]).
    pub fn open(env: Environment) -> Arc<Config> {
        let store = secrets::default_store(&env);
        Self::open_with(env, store)
    }

    /// [`Config::open`] with the keys in `store`.
    pub fn open_with(env: Environment, store: Arc<dyn secrets::SecretStore>) -> Arc<Config> {
        Self::open_for_host(env, store, None)
    }

    pub(crate) fn open_for_host(
        env: Environment,
        store: Arc<dyn secrets::SecretStore>,
        quick_chat_default: Option<fn(&Value) -> Option<Value>>,
    ) -> Arc<Config> {
        let keys = schema::keys();
        let values = schema::defaults(&env);
        let version = env.version.clone();
        debug_assert!(keys.iter().all(|k| values.contains_key(k.name)), "every key has a default");
        let config = Arc::new(Config {
            env,
            keys,
            state: Mutex::new(State { values, history_generation: 0, file: persistence::FileState::new(version) }),
            file_lock: Mutex::new(()),
            wake: Condvar::new(),
            store,
            store_lock: Mutex::new(()),
        });
        let _ = fs::create_dir_all(config.env.state_dir.join("logs"));
        config.load(quick_chat_default);
        let saver = Arc::downgrade(&config);
        std::thread::Builder::new()
            .name("config_saver".into())
            .spawn(move || Self::saver(saver))
            .expect("the settings saver starts");
        config
    }

    pub fn environment(&self) -> &Environment {
        &self.env
    }

    pub fn path(&self) -> PathBuf {
        self.env.state_dir.join("config.json")
    }

    fn key(&self, name: &str) -> Option<&schema::Key> {
        self.keys.iter().find(|k| k.name == name)
    }

    pub fn get(&self, name: &str) -> Value {
        self.state.lock().unwrap().values.get(name).cloned().unwrap_or(Value::Null)
    }

    /// Every value, for a snapshot.
    pub fn values(&self) -> Map<String, Value> {
        self.state.lock().unwrap().values.clone()
    }

    pub fn history_generation(&self) -> u64 {
        self.state.lock().unwrap().history_generation
    }

    fn check(&self, state: &State, name: &str, value: &Value) -> Result<Value, Invalid> {
        let invalid = || Invalid { key: name.to_string() };
        let key = self.key(name).ok_or_else(invalid)?;
        if key.readonly {
            return Err(invalid());
        }
        let check = key.check.as_ref().ok_or_else(invalid)?;
        let ctx = Ctx { values: &state.values, saved: &state.file.saved, loading: state.file.loading, env: &self.env };
        check(value, &ctx).ok_or_else(invalid)
    }

    fn store(state: &mut State, name: &str, value: Value) {
        if TRANSLATION_HISTORY_SETTINGS.contains(&name) && state.values.get(name) != Some(&value) {
            state.history_generation += 1;
        }
        let old = state.values.get(name).unwrap_or(&Value::Null);
        state.file.secrets.note_change(name, old, &value);
        // Record the user's choice in the same save as the shortcut, even if another
        // hotkey edit already replaced the newer table during this run.
        if name == "HOTKEYS" && state.file.quick_chat_migration_deferred && old["open_quick_chat"] != value["open_quick_chat"] {
            state.values.insert("QUICK_CHAT_HOTKEY_MIGRATED".into(), Value::Bool(true));
            state.file.quick_chat_migration_deferred = false;
        }
        state.values.insert(name.to_string(), value);
    }

    /// Checks and stores a value, then schedules the save. Returns the value as stored.
    pub fn set(&self, name: &str, value: Value) -> Result<Value, Invalid> {
        self.set_from(name, |_| value)
    }

    /// [`Config::set`] of what `change` makes of the value as it is now: under the lock a set
    /// holds, so a value stored meanwhile is the one `change` reads, and an older one is never
    /// written back over it. Returns the value as stored.
    pub fn set_from(&self, name: &str, change: impl FnOnce(&Value) -> Value) -> Result<Value, Invalid> {
        self.set_when(name, |now| Some(change(now))).map(|stored| stored.expect("a change that always writes"))
    }

    /// [`Config::set_from`] where `change` may leave the value as it is (`None`): then nothing is
    /// stored or saved, and `Ok(None)` says so. A write made against the value it read
    /// (`/set/data/usage_presets` with the value it expects) compares under the lock it writes
    /// under, so no other set comes between.
    pub fn set_when(&self, name: &str, change: impl FnOnce(&Value) -> Option<Value>) -> Result<Option<Value>, Invalid> {
        let (immediate, serialize) = {
            let mut state = self.state.lock().unwrap();
            let Some(value) = change(state.values.get(name).unwrap_or(&Value::Null)) else {
                return Ok(None);
            };
            let stored = self.check(&state, name, &value)?;
            Self::store(&mut state, name, stored);
            state.file.newer.remove(name);
            let key = self.key(name).expect("checked above");
            (key.immediate, key.serialize)
        };
        self.flush_changed_secrets();
        if serialize {
            self.schedule_save(immediate);
        }
        Ok(Some(self.get(name)))
    }

    /// Stores several values only if every one passes (`setSelectedLanguages`).
    pub fn set_many(&self, pairs: &[(&str, Value)]) -> Result<(), Invalid> {
        let mut immediate = false;
        let mut serialize = false;
        {
            let mut state = self.state.lock().unwrap();
            let mut checked = Vec::new();
            for (name, value) in pairs {
                checked.push((*name, self.check(&state, name, value)?));
            }
            for (name, value) in checked {
                let key = self.key(name).expect("checked above");
                immediate |= key.immediate;
                serialize |= key.serialize;
                Self::store(&mut state, name, value);
                state.file.newer.remove(name);
            }
        }
        self.flush_changed_secrets();
        if serialize {
            self.schedule_save(immediate);
        }
        Ok(())
    }

    /// Stores a value without its check, for state the backend computes itself.
    pub fn put(&self, name: &str, value: Value) {
        let serialize = self.key(name).is_some_and(|k| k.serialize);
        {
            let mut state = self.state.lock().unwrap();
            Self::store(&mut state, name, value);
            state.file.newer.remove(name);
        }
        self.flush_changed_secrets();
        if serialize {
            self.schedule_save(false);
        }
    }

    /// Stores what `change` makes of a value, without its check, for state the backend computes
    /// itself from the value as it is now: under the lock a set holds, so a set made meanwhile is
    /// neither lost nor overwritten. Returns the value as stored.
    pub fn update(&self, name: &str, change: impl FnOnce(&Value) -> Value) -> Value {
        let serialize = self.key(name).is_some_and(|k| k.serialize);
        let stored = {
            let mut state = self.state.lock().unwrap();
            let value = change(state.values.get(name).unwrap_or(&Value::Null));
            Self::store(&mut state, name, value.clone());
            state.file.newer.remove(name);
            value
        };
        self.flush_changed_secrets();
        if serialize {
            self.schedule_save(self.key(name).is_some_and(|k| k.immediate));
        }
        stored
    }

    /// Changes one service's key (`AUTH_KEYS` or `TRANSCRIPTION_AUTH_KEYS`) without overwriting
    /// another's (`updateCredential`). A service that takes no key in `setting` is refused, and
    /// nothing changes.
    pub fn update_key<S: KeyServices>(&self, setting: Setting<ServiceKeys<S>>, service: &str, key: Option<&str>) -> Result<(), Invalid> {
        let mut saved = self.read(setting);
        if !saved.set(service, key) {
            return Err(Invalid { key: setting.name().to_string() });
        }
        self.write(setting, saved).map(|_| ())
    }

    /// `revalidate_selected_models`: a saved model no longer offered moves to the first offered.
    pub fn revalidate_selected_models(&self) {
        for (selected, list) in [
            ("SELECTED_PLAMO_MODEL", "SELECTABLE_PLAMO_MODEL_LIST"),
            ("SELECTED_GEMINI_MODEL", "SELECTABLE_GEMINI_MODEL_LIST"),
            ("SELECTED_OPENAI_MODEL", "SELECTABLE_OPENAI_MODEL_LIST"),
            ("SELECTED_GROQ_MODEL", "SELECTABLE_GROQ_MODEL_LIST"),
            ("SELECTED_OPENROUTER_MODEL", "SELECTABLE_OPENROUTER_MODEL_LIST"),
            ("SELECTED_LMSTUDIO_MODEL", "SELECTABLE_LMSTUDIO_MODEL_LIST"),
            ("SELECTED_OPENAI_COMPATIBLE_MODEL", "SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST"),
            ("SELECTED_OLLAMA_MODEL", "SELECTABLE_OLLAMA_MODEL_LIST"),
            ("SELECTED_GROQ_WHISPER_MODEL", "SELECTABLE_GROQ_WHISPER_MODEL_LIST"),
            ("SELECTED_OPENAI_WHISPER_MODEL", "SELECTABLE_OPENAI_WHISPER_MODEL_LIST"),
            ("SELECTED_CUSTOM_WHISPER_MODEL", "SELECTABLE_CUSTOM_WHISPER_MODEL_LIST"),
            ("SELECTED_DEEPGRAM_MODEL", "SELECTABLE_DEEPGRAM_MODEL_LIST"),
        ] {
            let current = self.get(selected);
            let offered = self.get(list);
            let Some(offered) = offered.as_array() else { continue };
            if !offered.is_empty() && !current.is_null() && !offered.contains(&current) {
                let _ = self.set(selected, offered[0].clone());
            }
        }
    }
}
