//! The translation engines (#277): the keys and models of the online providers, LM Studio and
//! Ollama, the local translation, the switch, the start-up check and the translation itself
//! ([`controller.py`]: `_setTranslationEngineAuthKey`, `_setTranslationEngineModel`,
//! `_checkTranslationEngineConnection`, `setDeeplAuthKey`, `setOpenAICompatibleAuthKey`,
//! `_setEndpointCredential`, `setTranslatorLMStudioURL`, `setCtranslate2WeightType`,
//! `setEnableTranslation`, `changeToCTranslate2Process` and the engine part of `init`;
//! [`model.py`]: `getTranslate`, `getInputTranslate`, `getOutputTranslate` and the history).
//!
//! The provider clients are in `native/translation`: one unit struct per provider implementing
//! the `Api` trait, with the shared requests written once as default methods (zero-cost
//! abstraction: generics and static dispatch, no `dyn`). [`Translators::check`],
//! [`Translators::models`] and [`Translators::translate`] pass the engine named in the settings
//! to `Provider::check` and the others, which reach the provider's type with one `match` (as
//! [`translation_translator.py`] chose the client). Google Cloud Translation and Papago (NAVER Cloud Platform) are core additions
//! (#277); the Ollama URL is a core addition (`OLLAMA_URL`). The local translation is a
//! [`LocalTranslation`] given by [`super::TranslationPorts::local`]: the registered runtimes
//! ([`super::translation_registry`]), ONNX Runtime (`native/translate-onnx`) when the core is built
//! with the `onnx-translation` feature, else nothing (see "判断が要ること" 1 and 2 in
//! `docs/internals/core-integration.md`), and llama.cpp's server for the translation LLMs.
//!
//! Keys, URLs with their queries and the user's text never reach the log.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py
//! [`translation_translator.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/translation/translation_translator.py

use super::languages::LOCAL_ENGINE;
use super::routes::{Builder, OPEN, WAIT};
use crate::protocol::input::{Text, Trimmed, WeightChoice};
use super::{error, ok, Core};
use crate::errors::{DiagnosticCause, ErrorReply, UiErrorCode};
use crate::net_policy::validate_api_url;
use crate::protocol::Reply;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use astarot_translation::http::Transport;
use astarot_translation::prompt::HistoryItem;
use astarot_translation::providers::{self as providers, deepl, Access, Endpoints, Provider};
use crate::config::{AuthKeys, ComputeDevice, Setting, keys};

// ------------------------------------------------------------------------- local translation

/// What the local model is loaded with: the weight and the compute settings as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalSetup {
    /// `CTRANSLATE2_WEIGHT_TYPE` (e.g. `m2m100_418M-ct2-int8`).
    pub weight: String,
    /// `SELECTED_TRANSLATION_COMPUTE_DEVICE`.
    pub device: ComputeDevice,
    /// `SELECTED_TRANSLATION_COMPUTE_TYPE`.
    pub compute_type: String,
}

/// Why the local translation could not load or translate. Fixed values only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalError {
    /// The model of the weight is not on this PC (`MissingCTranslate2Tokenizer`).
    Missing,
    /// It is there but could not be loaded.
    LoadFailed,
    /// The GPU ran out of memory (`detectVRAMError`); the text is a fixed description.
    OutOfMemory(String),
    /// The model has no such language.
    Unsupported,
    /// Nothing loaded, or the translation failed.
    Failed,
}

/// Why a provider call failed, for the diagnostic log (#1350): the provider's own fixed code for
/// it, and the HTTP status it answered with. Never what it answered.
pub(crate) fn provider_cause(error: providers::Error) -> DiagnosticCause {
    let cause = |reason| DiagnosticCause::new("translation.provider", reason);
    match error {
        providers::Error::Http(http) => cause(http.code()),
        providers::Error::Status(status) => cause("status").with(crate::errors::Detail::HttpStatus(status)),
        providers::Error::Answer => cause("unexpected_answer"),
        providers::Error::NoModels => cause("no_models"),
        providers::Error::UnknownModel => cause("unknown_model"),
        providers::Error::UnsupportedPair => cause("unsupported_pair"),
    }
}

impl LocalError {
    /// Why a load or a translation failed, for the diagnostic log: the variant's name, never the
    /// description an out-of-memory failure holds.
    pub fn cause(&self) -> DiagnosticCause {
        let reason = match self {
            LocalError::Missing => "missing",
            LocalError::LoadFailed => "load_failed",
            LocalError::OutOfMemory(_) => "out_of_memory",
            LocalError::Unsupported => "unsupported",
            LocalError::Failed => "failed",
        };
        DiagnosticCause::new("core.translation.local", reason)
    }
}

/// Where the loaded model runs. Fixed names only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The execution provider (`cpu`, `directml`, `cuda`, ...).
    pub device: String,
    pub device_index: u32,
    /// The quantization variant (`int8`, `float16`, ...).
    pub variant: String,
    /// The device asked for and the fixed reason it could not be used, when the model runs on
    /// the CPU instead.
    pub fallback: Option<(String, &'static str)>,
}

/// The local translation model (`changeCTranslate2Model`, `translateCTranslate2`).
pub trait LocalTranslation: Send + Sync {
    /// Loads a model, dropping the one loaded before even when this fails.
    fn load(&self, setup: &LocalSetup) -> Result<(), LocalError>;
    /// What is loaded now.
    fn loaded(&self) -> Option<LocalSetup>;
    /// Translates with the loaded model; codes as the weight's language table gives them.
    fn translate(&self, text: &str, source: &str, target: &str) -> Result<String, LocalError>;
    /// Where the loaded model runs, if one is loaded.
    fn placement(&self) -> Option<Placement> {
        None
    }
    /// What is loaded and where it runs, without waiting for a translation that holds the model:
    /// `None` while it is busy. The resource budget reads this (#1971); the default can never
    /// tell.
    fn try_loaded(&self) -> Option<Option<(LocalSetup, Option<Placement>)>> {
        None
    }
    /// Whether loading `setup` would run on the CPU, as the start would decide it (a GPU
    /// without a variant for it runs a CPU variant); `None` when it cannot tell. Read by the
    /// resource budget (#1971), so it loads nothing.
    fn starts_on_cpu(&self, _setup: &LocalSetup) -> Option<bool> {
        None
    }
    /// The language table (`{"source": {name: code}, "target": ...}`) of a weight the built-in
    /// table does not have: a model the user added.
    fn languages(&self, _weight: &str) -> Option<Value> {
        None
    }
    /// Finds the user's models again: the translation catalog changed (#413).
    fn refresh(&self) {}
    /// Drops the loaded model: another kind of model is about to load (ADR-015).
    fn unload(&self) {}
}

/// No local translation in this build: nothing loads.
pub struct NoLocalTranslation;

impl super::translation_registry::LocalTranslationBackend for NoLocalTranslation {
    fn runs(&self, _weight: &str) -> bool {
        false
    }
}

impl LocalTranslation for NoLocalTranslation {
    fn load(&self, _setup: &LocalSetup) -> Result<(), LocalError> {
        Err(LocalError::Missing)
    }

    fn loaded(&self) -> Option<LocalSetup> {
        None
    }

    fn try_loaded(&self) -> Option<Option<(LocalSetup, Option<Placement>)>> {
        Some(None)
    }

    fn translate(&self, _text: &str, _source: &str, _target: &str) -> Result<String, LocalError> {
        Err(LocalError::Failed)
    }
}

/// Makes the local translation for a run (`TranslationPorts::local`).
pub type LocalTranslationSource = Arc<dyn Fn(&crate::config::Environment) -> Arc<dyn LocalTranslation> + Send + Sync>;

/// The default: every registered runtime ([`super::translation_registry::runtimes`]), ONNX
/// Runtime with the `onnx-translation` feature, else none, for the built-in models, and llama.cpp's
/// server for the translation LLMs the user added (ADR-015).
pub fn default_local_translation(env: &crate::config::Environment) -> Arc<dyn LocalTranslation> {
    Arc::new(super::translation_registry::LocalTranslationRegistry::for_run(env))
}

/// Whether a weight's local model is on this PC (`TranslationPorts::weight_available`):
/// for a translation LLM, also whether llama.cpp's server is set up.
pub fn default_weight_available(env: &crate::config::Environment, weight: &str) -> bool {
    super::translation_registry::weight_available(env, weight)
}

/// Where earlier versions found the user's own translation models, under the data folder
/// (`custom:<folder>`). Since #597 nothing in it is listed or loaded; the folder and its files
/// are left as they are.
pub const RETIRED_MODELS_DIR: &str = "translation-models";
/// The weight name earlier versions gave a model of [`RETIRED_MODELS_DIR`].
pub const RETIRED_WEIGHT_PREFIX: &str = "custom:";
/// Logged (a fixed code, never the folder's name) when the saved selection named such a model
/// and went back to the default model.
pub const RETIRED_SELECTION_RESET: &str = "translation_models_folder_retired";

/// Whether [`RETIRED_MODELS_DIR`] holds at least one folder (not one whose name starts with a
/// dot, which earlier versions never listed): the translation page then points to the
/// catalog's add form. Only this is told; folder names are the user's data.
pub fn retired_folder_used(data_dir: &std::path::Path) -> bool {
    std::fs::read_dir(data_dir.join(RETIRED_MODELS_DIR)).into_iter().flatten().filter_map(Result::ok).any(|entry| {
        entry.file_type().is_ok_and(|t| t.is_dir()) && !entry.file_name().to_string_lossy().starts_with('.')
    })
}

/// The weights the settings may name (`SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST`): the built-in
/// ones, then the engine entries the user added (`user:<id>`: ONNX folders and translation LLMs).
pub fn weight_ids(env: &crate::config::Environment) -> Vec<String> {
    super::translation_registry::weight_ids(env)
}

/// The translation compute devices for [`crate::config::Environment::compute_devices`]: the
/// CPU, and the GPU execution providers of the ONNX Runtime library the app loads.
pub fn compute_devices() -> Vec<Value> {
    #[cfg(feature = "onnx-translation")]
    {
        super::translation_onnx::compute_devices()
    }
    #[cfg(not(feature = "onnx-translation"))]
    {
        vec![crate::config::Environment::cpu_device()]
    }
}

/// [`compute_devices`] and the GPU builds of ONNX Runtime the user set up under `state_dir` that
/// need the app started again (`restart_required`). The host calls this once at start, after
/// [`crate::shipped_libraries::use_libraries`].
pub fn compute_devices_for(state_dir: &std::path::Path) -> Vec<Value> {
    with_gpu_builds(compute_devices(), state_dir)
}

/// `devices` and the devices of the GPU builds set up under `state_dir` that it lacks, which need
/// the app started again (`restart_required`). The list is asked for again after a setup.
pub fn with_gpu_builds(devices: Vec<Value>, state_dir: &std::path::Path) -> Vec<Value> {
    #[cfg(feature = "onnx-translation")]
    {
        super::translation_onnx::with_gpu_builds(devices, state_dir)
    }
    #[cfg(not(feature = "onnx-translation"))]
    {
        let _ = state_dir;
        devices
    }
}

/// The engine entries of the translation catalog that were refused (by id, never their name or
/// folder), with the fixed reason, for the log.
pub fn refused_models(env: &crate::config::Environment) -> Vec<(String, &'static str)> {
    super::translation_registry::refused(env)
}

// ------------------------------------------------------------------------- the providers

/// A provider with a key and a model list (`TRANSLATION_PROVIDER_REGISTRY`).
struct KeySpec {
    provider: Provider,
    name: &'static str,
    /// `auth_validate`: a prefix and a minimum length in characters.
    prefix: &'static str,
    min_length: usize,
    invalid: UiErrorCode,
    failed: UiErrorCode,
    model_invalid: UiErrorCode,
    list: Setting<Vec<Value>>,
    selected: Setting<Option<String>>,
}

const KEY_PROVIDERS: [KeySpec; 5] = [
    KeySpec {
        provider: Provider::Plamo,
        name: "plamo",
        prefix: "",
        min_length: 72,
        invalid: UiErrorCode::AuthPlamoLength,
        failed: UiErrorCode::AuthPlamoFailed,
        model_invalid: UiErrorCode::ModelPlamoInvalid,
        list: keys::SELECTABLE_PLAMO_MODEL_LIST,
        selected: keys::SELECTED_PLAMO_MODEL,
    },
    KeySpec {
        provider: Provider::Gemini,
        name: "gemini",
        prefix: "",
        min_length: 39,
        invalid: UiErrorCode::AuthGeminiLength,
        failed: UiErrorCode::AuthGeminiFailed,
        model_invalid: UiErrorCode::ModelGeminiInvalid,
        list: keys::SELECTABLE_GEMINI_MODEL_LIST,
        selected: keys::SELECTED_GEMINI_MODEL,
    },
    KeySpec {
        provider: Provider::OpenAi,
        name: "openai",
        prefix: "sk-",
        min_length: 164,
        invalid: UiErrorCode::AuthOpenaiInvalid,
        failed: UiErrorCode::AuthOpenaiFailed,
        model_invalid: UiErrorCode::ModelOpenaiInvalid,
        list: keys::SELECTABLE_OPENAI_MODEL_LIST,
        selected: keys::SELECTED_OPENAI_MODEL,
    },
    KeySpec {
        provider: Provider::Groq,
        name: "groq",
        prefix: "gsk",
        min_length: 40,
        invalid: UiErrorCode::AuthGroqInvalid,
        failed: UiErrorCode::AuthGroqFailed,
        model_invalid: UiErrorCode::ModelGroqInvalid,
        list: keys::SELECTABLE_GROQ_MODEL_LIST,
        selected: keys::SELECTED_GROQ_MODEL,
    },
    KeySpec {
        provider: Provider::OpenRouter,
        name: "openrouter",
        prefix: "",
        min_length: 20,
        invalid: UiErrorCode::AuthOpenrouterInvalid,
        failed: UiErrorCode::AuthOpenrouterFailed,
        model_invalid: UiErrorCode::ModelOpenrouterInvalid,
        list: keys::SELECTABLE_OPENROUTER_MODEL_LIST,
        selected: keys::SELECTED_OPENROUTER_MODEL,
    },
];

/// The model list, the selection and the model error of a provider (`_resolveEngineSpec`).
fn model_keys(provider: Provider) -> Option<(Setting<Vec<Value>>, Setting<Option<String>>, UiErrorCode)> {
    if let Some(spec) = KEY_PROVIDERS.iter().find(|s| s.provider == provider) {
        return Some((spec.list, spec.selected, spec.model_invalid));
    }
    match provider {
        Provider::OpenAiCompatible => Some((
            keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST,
            keys::SELECTED_OPENAI_COMPATIBLE_MODEL,
            UiErrorCode::ModelOpenaiCompatibleInvalid,
        )),
        Provider::LmStudio => {
            Some((keys::SELECTABLE_LMSTUDIO_MODEL_LIST, keys::SELECTED_LMSTUDIO_MODEL, UiErrorCode::ModelLmstudioInvalid))
        }
        Provider::Ollama => Some((keys::SELECTABLE_OLLAMA_MODEL_LIST, keys::SELECTED_OLLAMA_MODEL, UiErrorCode::ModelOllamaInvalid)),
        _ => None,
    }
}

/// The setting that holds the address of a provider the user runs or chooses.
fn url_key(provider: Provider) -> Option<Setting<String>> {
    match provider {
        Provider::LmStudio => Some(keys::LMSTUDIO_URL),
        Provider::Ollama => Some(keys::OLLAMA_URL),
        Provider::OpenAiCompatible => Some(keys::OPENAI_COMPATIBLE_URL),
        _ => None,
    }
}

/// The fixed address of a cloud provider (DeepL: by its key); empty for those the user places.
fn fixed_url(endpoints: &Endpoints, provider: Provider, key: &str) -> String {
    match provider {
        Provider::DeepL => deepl::base_url(&endpoints.deepl, &endpoints.deepl_free, key).to_string(),
        Provider::GoogleCloud => endpoints.google_cloud.clone(),
        Provider::Papago => endpoints.papago.clone(),
        Provider::Plamo => endpoints.plamo.clone(),
        Provider::Gemini => endpoints.gemini.clone(),
        Provider::OpenAi => endpoints.openai.clone(),
        Provider::Groq => endpoints.groq.clone(),
        Provider::OpenRouter => endpoints.openrouter.clone(),
        Provider::OpenAiCompatible | Provider::LmStudio | Provider::Ollama => String::new(),
    }
}

/// How long a listed model list is used again instead of asking (`_RECENT_SEC`).
const RECENT: Duration = Duration::from_secs(30);
/// How long the end of the run waits for the local model to stop ([`Core::close_local_translation`]):
/// llama.cpp's server is given 3 s to end. The app keeps it; tests shorten
/// [`super::TranslationPorts::local_stop_wait`].
pub(crate) const LOCAL_STOP_WAIT: Duration = Duration::from_secs(5);
/// The history kept for the chat providers (`translation_history_max_items`).
const HISTORY_ITEMS: usize = 20;

/// A provider ready to translate with: its address, its credentials and the chosen model
/// (Python's client object). The key and the Client ID are never printed.
#[derive(Clone)]
pub(crate) struct Session {
    base: String,
    key: Option<String>,
    /// Papago's Client ID.
    client_id: Option<String>,
    model: Option<String>,
}

impl Session {
    fn access(&self) -> Access<'_> {
        Access {
            base: &self.base,
            key: self.key.as_deref().unwrap_or(""),
            client_id: self.client_id.as_deref().unwrap_or(""),
            model: self.model.as_deref(),
        }
    }

    /// Whether `other` sends to the same address with the same key and Client ID. The model is
    /// not compared: choosing one keeps a session's mark too ([`Translators::choose`]).
    fn same_destination(&self, other: &Session) -> bool {
        self.base == other.base && self.key == other.key && self.client_id == other.client_id
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("key", &self.key.as_ref().map(|_| "<hidden>"))
            .field("client_id", &self.client_id.as_ref().map(|_| "<hidden>"))
            .field("model", &self.model)
            .finish()
    }
}

/// A provider that answered: the session and the models it listed (empty for the machine
/// translation APIs).
struct Connected {
    session: Session,
    models: Vec<String>,
}

/// One message of the conversation, kept for the context of the chat providers.
#[derive(Clone)]
struct Said {
    source: String,
    text: String,
    time: String,
    /// Who said it, where the game audio's voices were told apart (#1034): the session the labels
    /// belong to and the labels. Never the names the user gave them.
    voices: Option<super::messages::Voices>,
}

/// The history as the AI providers get it (#1034). The speech server labels the voices anew in
/// each session, so only one session's labels are kept: the session of the text to translate when
/// its voices were told apart, else the latest session with labels. The other sessions' messages
/// stay, without their labels.
fn labelled_history(items: &[Said], session: Option<&str>) -> Vec<HistoryItem> {
    let latest = || items.iter().rev().find_map(|s| s.voices.as_ref().filter(|v| !v.speakers.is_empty()).map(|v| v.session.as_str()));
    let kept = session.or_else(latest);
    items
        .iter()
        .map(|s| HistoryItem {
            source: s.source.clone(),
            text: s.text.clone(),
            time: s.time.clone(),
            speakers: match &s.voices {
                Some(v) if Some(v.session.as_str()) == kept => v.speakers.clone(),
                _ => Vec::new(),
            },
        })
        .collect()
}

#[derive(Default)]
struct History {
    generation: u64,
    items: Vec<Said>,
}

/// What a provider had before [`Translators::swap`] put a session in, for
/// [`Translators::restore`].
struct Previous {
    session: Option<Live>,
    recent: Option<(Instant, Vec<String>)>,
}

/// The mark of a session a save has put in and not yet stored its setting for
/// ([`Live::since`]).
const PENDING: u64 = u64::MAX;

/// A provider's session as the translations take it up, with the first generation of the
/// translation history it is the destination of (#2131).
#[derive(Clone)]
struct Live {
    session: Session,
    /// A message admitted under an older generation was admitted for the session before this one,
    /// and the history it read is not sent to this one. [`PENDING`] while
    /// the save that put the session in has not stored its setting; then the generation that
    /// setting left ([`Translators::settle`]). A save of the live session's destination keeps
    /// the mark the live session had ([`Translators::swap`]).
    since: u64,
}

/// What the translation keeps between requests.
pub(crate) struct Translators {
    transport: Transport,
    endpoints: Endpoints,
    clients: Mutex<HashMap<Provider, Live>>,
    /// How many times each provider's session was put in or dropped ([`Translators::commit`],
    /// [`Translators::forget`]). A check that read the saved address before it asked keeps what
    /// it found only when this has not moved meanwhile ([`Core::ensure_local_server`]).
    changes: Mutex<HashMap<Provider, u64>>,
    recent: Mutex<HashMap<Provider, (Instant, Vec<String>)>>,
    lmstudio_connected: AtomicBool,
    ollama_connected: AtomicBool,
    local: Arc<dyn LocalTranslation>,
    /// Loading and translating with the local model, one at a time (`_ctranslate2_lock`).
    local_lock: Mutex<()>,
    history: Mutex<History>,
    /// What the resource budget last saw loaded, and where it runs (#1971): kept for the times
    /// a translation holds the model, which the budget does not wait for.
    budget_seen: Mutex<Option<(LocalSetup, Option<Placement>)>>,
}

impl Translators {
    /// The translators of a run, from the translation's own port.
    pub(crate) fn new(ports: &super::TranslationPorts, env: &crate::config::Environment) -> Translators {
        Translators {
            transport: ports.transport.clone(),
            endpoints: ports.endpoints.clone(),
            clients: Mutex::new(HashMap::new()),
            changes: Mutex::new(HashMap::new()),
            recent: Mutex::new(HashMap::new()),
            lmstudio_connected: AtomicBool::new(false),
            ollama_connected: AtomicBool::new(false),
            local: (ports.local)(env),
            local_lock: Mutex::new(()),
            history: Mutex::new(History::default()),
            budget_seen: Mutex::new(None),
        }
    }

    // ------------------------------------------------------------ the provider calls

    // The provider is named at run time (the settings); `Provider::check` and the others turn
    // the name into the provider's static type with one `match` in `astarot_translation` and call
    // its `Api` methods directly (static dispatch, no `dyn`).

    /// Checks the key (or that the server answers) and lists the models: `setAuthKey` and the
    /// first `getModelList` of each Python client. The machine translation APIs list nothing.
    fn check(&self, provider: Provider, access: &Access<'_>) -> Result<Vec<String>, providers::Error> {
        provider.check(&self.transport, access)
    }

    /// Whether LM Studio or Ollama answers at an address.
    fn server_answers(&self, provider: Provider, base: &str) -> bool {
        provider.local() && provider.reach(&self.transport, &Access::at(base)).is_ok()
    }

    /// The models of a live session, asked again (`getModelList`); none when they cannot be read.
    fn models(&self, provider: Provider, session: &Session) -> Vec<String> {
        provider.models(&self.transport, &session.access())
    }

    /// Translates one text (`Translator.translate`). Codes as the engine's language table gives
    /// them.
    fn translate(
        &self,
        provider: Provider,
        session: &Session,
        chat: &providers::Translation<'_>,
    ) -> Result<String, providers::Error> {
        provider.translate(&self.transport, &session.access(), chat)
    }

    /// A provider checked and ready (`Translator.prepareCredential`): the saved model when the
    /// provider lists it, else the first one.
    fn connect(
        &self,
        provider: Provider,
        base: &str,
        key: Option<&str>,
        client_id: Option<&str>,
        selected: Option<&str>,
    ) -> Result<Connected, providers::Error> {
        let access = Access {
            base,
            key: key.unwrap_or(""),
            client_id: client_id.unwrap_or(""),
            model: None,
        };
        let models = self.check(provider, &access)?;
        let model = if provider.without_models() { None } else { Some(providers::choose_model(&models, selected)?) };
        let session = Session {
            base: base.to_string(),
            key: key.map(str::to_string),
            client_id: client_id.map(str::to_string),
            model,
        };
        Ok(Connected { session, models })
    }

    // ------------------------------------------------------------ what is kept

    /// The local translation's language table of a weight: the built-in one, else that of a
    /// model the user added.
    pub(crate) fn local_table(&self, weight: &str) -> Option<Value> {
        crate::languages::translation()
            .get(LOCAL_ENGINE)
            .and_then(|engine| engine.get(weight))
            .cloned()
            .or_else(|| self.local.languages(weight))
    }

    /// The local translation finds the user's models again (the translation catalog changed).
    pub(crate) fn refresh_local_models(&self) {
        self.local.refresh();
    }

    fn session(&self, provider: Provider) -> Option<Session> {
        self.clients.lock().unwrap().get(&provider).map(|live| live.session.clone())
    }

    /// The session and its mark ([`Live::since`]), read together.
    fn destination(&self, provider: Provider) -> Option<Live> {
        self.clients.lock().unwrap().get(&provider).cloned()
    }

    /// Puts in a session, marked `since` ([`Live::since`]).
    fn commit(&self, provider: Provider, connected: &Connected, since: u64) {
        self.clients.lock().unwrap().insert(provider, Live { session: connected.session.clone(), since });
        if !connected.models.is_empty() {
            self.recent.lock().unwrap().insert(provider, (Instant::now(), connected.models.clone()));
        }
        self.changed(provider);
    }

    fn forget(&self, provider: Provider) {
        self.clients.lock().unwrap().remove(&provider);
        self.recent.lock().unwrap().remove(&provider);
        self.changed(provider);
    }

    /// What the provider has now, for [`Translators::restore`].
    fn previous(&self, provider: Provider) -> Previous {
        Previous { session: self.destination(provider), recent: self.recent.lock().unwrap().get(&provider).cloned() }
    }

    /// [`Translators::commit`] of a session a save puts in, marked [`PENDING`] until the save
    /// has stored its setting ([`Translators::settle`]), giving back what the provider had
    /// before. A session for the same destination as the live one ([`Session::same_destination`])
    /// keeps the live one's mark: saving the same value again starts no new history, and a
    /// message that reads the session while that save runs still sends the history it read.
    fn swap(&self, provider: Provider, connected: &Connected) -> Previous {
        let previous = self.previous(provider);
        let since = match &previous.session {
            Some(live) if live.session.same_destination(&connected.session) => live.since,
            _ => PENDING,
        };
        self.commit(provider, connected, since);
        previous
    }

    /// Marks a session put in [`PENDING`] with `generation`, the translation history's
    /// generation once its save has stored its setting.
    fn settle(&self, provider: Provider, generation: u64) {
        if let Some(live) = self.clients.lock().unwrap().get_mut(&provider)
            && live.since == PENDING
        {
            live.since = generation;
        }
    }

    /// Sets the model of the live session, which keeps its mark.
    fn choose(&self, provider: Provider, model: &str) {
        if let Some(live) = self.clients.lock().unwrap().get_mut(&provider) {
            live.session.model = Some(model.to_string());
        }
    }

    /// [`Translators::forget`], giving back what the provider had before.
    fn take(&self, provider: Provider) -> Previous {
        let previous = self.previous(provider);
        self.forget(provider);
        previous
    }

    /// Puts back what [`Translators::swap`] replaced. It counts as a change too: a check that read
    /// the provider before the swap keeps nothing ([`Translators::changes`]).
    fn restore(&self, provider: Provider, previous: Previous) {
        let mut clients = self.clients.lock().unwrap();
        match previous.session {
            Some(session) => clients.insert(provider, session),
            None => clients.remove(&provider),
        };
        drop(clients);
        let mut recent = self.recent.lock().unwrap();
        match previous.recent {
            Some(models) => recent.insert(provider, models),
            None => recent.remove(&provider),
        };
        drop(recent);
        self.changed(provider);
    }

    fn changed(&self, provider: Provider) {
        *self.changes.lock().unwrap().entry(provider).or_default() += 1;
    }

    fn changes(&self, provider: Provider) -> u64 {
        self.changes.lock().unwrap().get(&provider).copied().unwrap_or_default()
    }

    fn connected(&self, provider: Provider) -> &AtomicBool {
        if provider == Provider::LmStudio { &self.lmstudio_connected } else { &self.ollama_connected }
    }

    /// The models of a live session: the recent list, else asked again (`RecentModelList.setModel`).
    fn models_of(&self, provider: Provider, session: &Session) -> Vec<String> {
        if let Some((_, models)) = self.recent.lock().unwrap().get(&provider).filter(|(at, _)| at.elapsed() <= RECENT) {
            return models.clone();
        }
        let models = self.models(provider, session);
        if !models.is_empty() {
            self.recent.lock().unwrap().insert(provider, (Instant::now(), models.clone()));
        }
        models
    }
}

impl Core {
    /// Sets an engine's entry of `SELECTABLE_TRANSLATION_ENGINE_STATUS`, leaving the others as
    /// they are now ([`Core::set_status_entry`]).
    pub(crate) fn set_engine_status(&self, engine: &str, available: bool) {
        self.set_status_entry(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS, engine, available);
    }

    fn engine_status(&self, engine: &str) -> bool {
        self.config().read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS)[engine] == true
    }

    /// Stores a model list and its selection, and tells the UI.
    fn publish_models(&self, list: Setting<Vec<Value>>, selected: Setting<Option<String>>, models: &[String], choice: Option<&str>) {
        self.config().store_json(list, json!(models));
        self.config().store_json(selected, choice.map_or(Value::Null, |c| json!(c)));
        self.notify(&list.name().to_lowercase(), self.config().read_json(list));
        self.notify(&selected.name().to_lowercase(), self.config().read_json(selected));
    }

    fn connect(
        &self,
        provider: Provider,
        base: &str,
        key: Option<&str>,
        selected: Option<&str>,
    ) -> Result<Connected, providers::Error> {
        self.translation.connect(provider, base, key, None, selected)
    }

    // ------------------------------------------------------------ keys and models

    /// Puts in the session a checked key made, then runs `save`, which saves the key (and what
    /// goes with it), under the credential lock. Saving a key starts a new translation history
    /// (`TRANSLATION_HISTORY_SETTINGS`), so the session comes in first: a message admitted from
    /// then on reads it and does not send its text with the previous key (AR-05 in
    /// `docs/spec/atomicity.md`, #2125). When `save` fails (`false`), the previous session comes
    /// back, and `false` says so; `save` puts back what it wrote before it failed. Until the save
    /// has stored its settings, the session is marked [`PENDING`], and then with the generation
    /// they left: a message admitted before does not send it the history it read (#2131).
    fn swap_then_save(&self, provider: Provider, connected: &Connected, save: impl FnOnce() -> bool) -> bool {
        let previous = self.translation.swap(provider, connected);
        if save() {
            self.translation.settle(provider, self.config().history_generation());
            return true;
        }
        self.translation.restore(provider, previous);
        false
    }

    /// [`Core::swap_then_save`] for a save that leaves `engine` without a session: deleting its
    /// key, alone or with the OpenAI-compatible URL. The session goes first, so a message
    /// admitted once the save started a new translation history does not send its text with the
    /// deleted key or to the URL before (AR-05 in `docs/spec/atomicity.md`, #2126); with no
    /// session it checks the engine again under the credential lock, after the save
    /// ([`Core::ensure_translator`]). When `save` fails (`false`), the previous session comes back.
    pub(super) fn drop_then_save(&self, engine: &str, save: impl FnOnce() -> bool) -> bool {
        let Some(provider) = Provider::from_engine(engine) else { return save() };
        let previous = self.translation.take(provider);
        if save() {
            return true;
        }
        self.translation.restore(provider, previous);
        false
    }

    /// [`Core::swap_then_save`] of a key alone.
    fn save_checked_key(&self, provider: Provider, key: &str, connected: &Connected) -> bool {
        self.swap_then_save(provider, connected, || self.config().update_key(keys::AUTH_KEYS, provider.engine(), Some(key)).is_ok())
    }

    /// `setDeeplAuthKey`.
    fn set_deepl_key(&self, Text(key): Text) -> Reply {
        let engine = "DeepL_API";
        let current = || self.config().read_json(keys::AUTH_KEYS)[engine].clone();
        if ![36, 39].contains(&key.chars().count()) {
            return error(UiErrorCode::AuthDeeplLength, current());
        }
        let base = fixed_url(&self.translation.endpoints, Provider::DeepL, &key);
        let Ok(connected) = self.connect(Provider::DeepL, &base, Some(&key), None) else {
            self.step("DeepL: the key was not accepted");
            return error(UiErrorCode::AuthDeeplFailed, current());
        };
        let _guard = self.credential_lock.lock().unwrap();
        if !self.save_checked_key(Provider::DeepL, &key, &connected) {
            return Reply::status(500, "Internal error");
        }
        self.set_engine_status(engine, true);
        self.update_translation_engine_and_list();
        ok(json!(key))
    }

    /// Google Cloud Translation (core only): checked like DeepL's key, saved when accepted. A key
    /// is any text without spaces; its format is Google's to change.
    fn set_google_cloud_key(&self, Trimmed(key): Trimmed) -> Reply {
        let engine = Provider::GoogleCloud.engine();
        let current = || self.config().read_json(keys::AUTH_KEYS)[engine].clone();
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            return error(UiErrorCode::AuthGoogleCloudInvalid, current());
        }
        let base = fixed_url(&self.translation.endpoints, Provider::GoogleCloud, &key);
        let Ok(connected) = self.connect(Provider::GoogleCloud, &base, Some(&key), None) else {
            self.step("Google Cloud Translation: the key was not accepted");
            return error(UiErrorCode::AuthGoogleCloudFailed, current());
        };
        let _guard = self.credential_lock.lock().unwrap();
        if !self.save_checked_key(Provider::GoogleCloud, &key, &connected) {
            return Reply::status(500, "Internal error");
        }
        self.set_engine_status(engine, true);
        self.update_translation_engine_and_list();
        ok(json!(key))
    }

    /// Papago's Client ID (core only). Like the URL of the OpenAI-compatible endpoint, it
    /// changes only while no secret is saved: the secret is checked with the ID.
    fn set_papago_client_id(&self, data: &Value) -> Reply {
        let current = || self.config().read_json(keys::PAPAGO_CLIENT_ID);
        let id = match data {
            Value::String(text) => text.trim().to_string(),
            _ => return error(UiErrorCode::AuthPapagoInvalid, current()),
        };
        if id.is_empty() || id.chars().any(char::is_whitespace) {
            return error(UiErrorCode::AuthPapagoInvalid, current());
        }
        let _guard = self.credential_lock.lock().unwrap();
        if current() == json!(id) {
            return ok(current());
        }
        if self.config().read(keys::AUTH_KEYS).has(Provider::Papago.engine()) {
            return error(UiErrorCode::CredentialReentryRequired, current());
        }
        if self.config().write_json(keys::PAPAGO_CLIENT_ID, json!(id)).is_err() {
            return error(UiErrorCode::AuthPapagoInvalid, current());
        }
        ok(current())
    }

    /// Papago's Client Secret (core only), checked with the saved Client ID.
    fn set_papago_key(&self, Trimmed(secret): Trimmed) -> Reply {
        let engine = Provider::Papago.engine();
        let current = || self.config().read_json(keys::AUTH_KEYS)[engine].clone();
        let client_id = self.config().read(keys::PAPAGO_CLIENT_ID);
        if secret.is_empty() || secret.chars().any(char::is_whitespace) || client_id.is_empty() {
            return error(UiErrorCode::AuthPapagoInvalid, current());
        }
        let base = fixed_url(&self.translation.endpoints, Provider::Papago, &secret);
        let Ok(connected) = self.translation.connect(Provider::Papago, &base, Some(&secret), Some(&client_id), None) else {
            self.step("Papago: the Client ID and secret were not accepted");
            return error(UiErrorCode::AuthPapagoFailed, current());
        };
        let _guard = self.credential_lock.lock().unwrap();
        if self.config().read(keys::PAPAGO_CLIENT_ID) != client_id {
            return error(UiErrorCode::AuthPapagoFailed, current());
        }
        if !self.save_checked_key(Provider::Papago, &secret, &connected) {
            return Reply::status(500, "Internal error");
        }
        self.set_engine_status(engine, true);
        self.update_translation_engine_and_list();
        ok(json!(secret))
    }

    /// `_setTranslationEngineAuthKey`.
    fn set_registry_key(&self, spec: &KeySpec, Text(key): Text) -> Reply {
        let engine = spec.provider.engine();
        let current = || self.config().read_json(keys::AUTH_KEYS)[engine].clone();
        if !key.starts_with(spec.prefix) || key.chars().count() < spec.min_length {
            return error(spec.invalid, current());
        }
        let previous = self.config().read_json(spec.selected);
        let base = fixed_url(&self.translation.endpoints, spec.provider, &key);
        let connected = match self.connect(spec.provider, &base, Some(&key), previous.as_str()) {
            Ok(connected) => connected,
            Err(failure) => {
                self.step("Translation provider: the key was not accepted");
                self.log().diagnostic(spec.failed, &provider_cause(failure));
                return error(spec.failed, current());
            }
        };
        let _guard = self.credential_lock.lock().unwrap();
        if self.config().read_json(spec.selected) != previous {
            return error(spec.failed, current());
        }
        if !self.save_checked_key(spec.provider, &key, &connected) {
            return Reply::status(500, "Internal error");
        }
        self.set_engine_status(engine, true);
        self.publish_models(spec.list, spec.selected, &connected.models, connected.session.model.as_deref());
        self.update_translation_engine_and_list();
        ok(json!(key))
    }

    /// `_setTranslationEngineModel` (and `setOpenAICompatibleModel`). The model must be one the
    /// live session lists, which may be asked again, so the session is read under the credential
    /// lock and put back under it only while no save or delete has put in or dropped a session
    /// since. Otherwise theirs stands: a deleted key's session does not come back (#2054). The
    /// catalog's use of an entry chooses the model outside the key's lock key. The choice starts a
    /// new translation history (`TRANSLATION_HISTORY_SETTINGS`), so the session with the model
    /// comes in first: a message admitted from then on does not send its text to the model before
    /// (AR-05 in `docs/spec/atomicity.md`, #2126). Storing the choice does not fail, so nothing is
    /// put back.
    pub(super) fn set_model(&self, provider: Provider, Text(model): Text) -> Reply {
        let (_, selected, invalid) = model_keys(provider).expect("a provider with models");
        let refused = || error(invalid, self.config().read_json(selected));
        let (session, before) = {
            let _guard = self.credential_lock.lock().unwrap();
            (self.translation.session(provider), self.translation.changes(provider))
        };
        let Some(session) = session else { return refused() };
        if !self.translation.models_of(provider, &session).contains(&model) {
            return refused();
        }
        let _guard = self.credential_lock.lock().unwrap();
        if self.translation.changes(provider) != before {
            return refused();
        }
        self.translation.choose(provider, &model);
        self.config().store_json(selected, json!(model));
        ok(self.config().read_json(selected))
    }

    /// `setOpenAICompatibleAuthKey`.
    fn set_compatible_key(&self, Trimmed(key): Trimmed) -> Reply {
        let engine = "OpenAI_Compatible";
        let current = || self.config().read_json(keys::AUTH_KEYS)[engine].clone();
        if key.is_empty() {
            return error(UiErrorCode::AuthOpenaiCompatibleInvalid, current());
        }
        let url = self.config().read(keys::OPENAI_COMPATIBLE_URL);
        let previous = self.config().read_json(keys::SELECTED_OPENAI_COMPATIBLE_MODEL);
        let Ok(connected) = self.connect(Provider::OpenAiCompatible, &url, Some(&key), previous.as_str()) else {
            self.step("OpenAI-compatible endpoint: the key was not accepted");
            return error(UiErrorCode::AuthOpenaiCompatibleFailed, current());
        };
        let _guard = self.credential_lock.lock().unwrap();
        if self.config().read(keys::OPENAI_COMPATIBLE_URL) != url
            || self.config().read_json(keys::SELECTED_OPENAI_COMPATIBLE_MODEL) != previous
        {
            return error(UiErrorCode::AuthOpenaiCompatibleFailed, current());
        }
        if !self.save_checked_key(Provider::OpenAiCompatible, &key, &connected) {
            return Reply::status(500, "Internal error");
        }
        self.publish_compatible(&connected);
        ok(json!(key))
    }

    /// The rest of `_commitOpenAICompatibleCandidate` once the key's session is in and the key
    /// saved ([`Core::swap_then_save`]), under the credential lock: the engine, its models and
    /// the selection, told to the UI.
    fn publish_compatible(&self, connected: &Connected) {
        self.set_engine_status("OpenAI_Compatible", true);
        self.publish_models(
            keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST,
            keys::SELECTED_OPENAI_COMPATIBLE_MODEL,
            &connected.models,
            connected.session.model.as_deref(),
        );
        self.update_translation_engine_and_list();
    }

    /// `_setEndpointCredential` for the OpenAI-compatible endpoint: the URL and the key are
    /// checked together before either is saved.
    pub(super) fn set_compatible_key_and_url(&self, data: &Value) -> Reply {
        let engine = "OpenAI_Compatible";
        let current_key = || self.config().read_json(keys::AUTH_KEYS)[engine].clone();
        let failed = || error(UiErrorCode::AuthOpenaiCompatibleFailed, current_key());
        let Some(object) =
            data.as_object().filter(|o| o.len() == 2 && o.contains_key("url") && o.contains_key("auth_key"))
        else {
            return failed();
        };
        let url = match &object["url"] {
            Value::String(text) => text.trim().to_string(),
            _ => return error(UiErrorCode::ConnectionOpenaiCompatibleUrlInvalid, self.config().read_json(keys::OPENAI_COMPATIBLE_URL)),
        };
        if validate_api_url(&url, false).is_err() {
            return error(UiErrorCode::ConnectionOpenaiCompatibleUrlInvalid, self.config().read_json(keys::OPENAI_COMPATIBLE_URL));
        }
        let key = match &object["auth_key"] {
            Value::Null => None,
            Value::String(text) => Some(text.trim().to_string()).filter(|k| !k.is_empty()),
            _ => return failed(),
        };
        let snapshot = || {
            (
                self.config().read_json(keys::OPENAI_COMPATIBLE_URL),
                self.config().read(keys::AUTH_KEYS).get(engine).map(str::to_owned),
                self.config().read_json(keys::SELECTED_OPENAI_COMPATIBLE_MODEL),
            )
        };
        let previous = {
            let _guard = self.credential_lock.lock().unwrap();
            snapshot()
        };
        let connected = match &key {
            Some(key) => match self.connect(Provider::OpenAiCompatible, &url, Some(key), previous.2.as_str()) {
                Ok(connected) => Some(connected),
                Err(failure) => {
                    self.step("OpenAI-compatible endpoint: the key was not accepted");
                    self.log().diagnostic(UiErrorCode::AuthOpenaiCompatibleFailed, &provider_cause(failure));
                    return failed();
                }
            },
            None => None,
        };
        let _guard = self.credential_lock.lock().unwrap();
        if snapshot() != previous {
            return failed();
        }
        // The URL starts a new translation history as the key does, so both are saved after the
        // session changes, and a failed save of the key puts the URL back.
        let save = |key: Option<&str>| {
            if self.config().write_json(keys::OPENAI_COMPATIBLE_URL, json!(url)).is_err() {
                return false;
            }
            if self.config().update_key(keys::AUTH_KEYS, engine, key).is_ok() {
                return true;
            }
            let _ = self.config().write_json(keys::OPENAI_COMPATIBLE_URL, previous.0.clone());
            false
        };
        if let (Some(key), Some(connected)) = (&key, &connected) {
            if !self.swap_then_save(Provider::OpenAiCompatible, connected, || save(Some(key))) {
                return Reply::status(500, "Internal error");
            }
            self.publish_compatible(connected);
        } else {
            // `delOpenAICompatibleAuthKey` with the URL, under the same hold of the credential
            // lock: the session goes, then the URL and the key are saved (#2126).
            if !self.drop_then_save(engine, || save(None)) {
                return Reply::status(500, "Internal error");
            }
            self.key_deleted(engine, Some((keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST, keys::SELECTED_OPENAI_COMPATIBLE_MODEL)));
        }
        ok(json!({ "url": url, "auth_key": key }))
    }

    // ------------------------------------------------------------ LM Studio and Ollama

    /// What LM Studio or Ollama answers at an address, asked apart from the live session: `None`
    /// when no server answers there, else the models it lists (perhaps none).
    fn ask_local_server(&self, provider: Provider, base: &str) -> Option<Vec<String>> {
        if !self.translation.server_answers(provider, base) {
            return None;
        }
        Some(self.translation.models(provider, &Session { base: base.to_string(), key: None, client_id: None, model: None }))
    }

    /// `setLMStudioClientURL` / `checkOllamaClient`: keeps what [`Core::ask_local_server`] found
    /// at `base`, a session there when a server answered, else none. It runs under the credential
    /// lock, except at start-up, before the requests that save or check the address run (they
    /// wait for start-up to end).
    fn keep_local_server(&self, provider: Provider, base: &str, answer: Option<&[String]>) {
        match answer {
            Some(models) => {
                // The saved address, where the messages admitted under this generation go.
                let session = Session { base: base.to_string(), key: None, client_id: None, model: None };
                let since = self.config().history_generation();
                self.translation.commit(provider, &Connected { session, models: models.to_vec() }, since);
            }
            None => self.translation.forget(provider),
        }
        self.translation.connected(provider).store(answer.is_some(), Ordering::SeqCst);
    }

    /// The models of the live session, asked again (the model list's read), which the model
    /// choice then takes as recent. The read takes turns with a save and a check of the address
    /// under the server's lock key, so the list an old server gave never stands for a new one's.
    fn local_server_models(&self, provider: Provider) -> Vec<String> {
        match self.translation.session(provider) {
            Some(session) => {
                let models = self.translation.models(provider, &session);
                if !models.is_empty() {
                    self.translation.recent.lock().unwrap().insert(provider, (Instant::now(), models.clone()));
                }
                models
            }
            None => Vec::new(),
        }
    }

    /// Forgets a local server's models and selection after a failed connection, and tells the UI.
    fn local_server_failed(&self, provider: Provider) {
        let (list, selected, _) = model_keys(provider).expect("a provider with models");
        self.set_engine_status(provider.engine(), false);
        self.publish_models(list, selected, &[], None);
        self.update_translation_engine_and_list();
    }

    /// Chooses the saved model when the server lists it, else the first, for the live session.
    fn choose_server_model(&self, provider: Provider, models: &[String]) -> String {
        let (_, selected, _) = model_keys(provider).expect("a provider with models");
        let saved = self.config().read(selected).unwrap_or_default();
        let choice = if models.contains(&saved) { saved } else { models[0].clone() };
        self.translation.choose(provider, &choice);
        choice
    }

    /// The models a server listed, a selection and the engine list, for the live session.
    /// `false` when it listed no model.
    fn local_server_ready(&self, provider: Provider, models: &[String]) -> bool {
        let (list, selected, _) = model_keys(provider).expect("a provider with models");
        self.set_engine_status(provider.engine(), true);
        self.config().store_json(list, json!(models));
        self.notify(&list.name().to_lowercase(), self.config().read_json(list));
        if models.is_empty() {
            return false;
        }
        let choice = self.choose_server_model(provider, models);
        self.config().store_json(selected, json!(choice));
        self.notify(&selected.name().to_lowercase(), self.config().read_json(selected));
        self.update_translation_engine_and_list();
        true
    }

    /// `_checkTranslationEngineConnection`, at the saved address.
    fn check_local_server(&self, provider: Provider) -> Reply {
        let code =
            if provider == Provider::LmStudio { UiErrorCode::ConnectionLmstudioFailed } else { UiErrorCode::ConnectionOllamaFailed };
        let base = self.config().read(url_key(provider).expect("a server the user runs"));
        let answer = self.ask_local_server(provider, &base);
        // Kept under the credential lock, as a check at first use keeps its own
        // ([`Core::ensure_local_server`]). The saved address is still `base`: saving another
        // takes turns with this check (#2020).
        let _guard = self.credential_lock.lock().unwrap();
        self.keep_local_server(provider, &base, answer.as_deref());
        if answer.is_some_and(|models| self.local_server_ready(provider, &models)) {
            return ok(json!(true));
        }
        self.local_server_failed(provider);
        error(code, json!(false))
    }

    /// `setTranslatorLMStudioURL`, and the same for Ollama (core only): the address is saved only
    /// when a server answers there with a model. Plain HTTP only to this PC and the LAN. The new
    /// address is asked apart from the live session, which it replaces only once a server there
    /// lists a model: a refused address leaves the saved one, the session, its models and the
    /// selection as they were, so that a mistyped address does not stop a server that works.
    fn set_server_url(&self, provider: Provider, data: &Value) -> Reply {
        let key = url_key(provider).expect("a server the user runs");
        let code =
            if provider == Provider::LmStudio { UiErrorCode::ConnectionLmstudioUrlInvalid } else { UiErrorCode::ConnectionOllamaUrlInvalid };
        let invalid = |core: &Core| error(code, core.config().read_json(key));
        let url = match data {
            Value::String(text) => text.trim().to_string(),
            _ => return invalid(self),
        };
        if validate_api_url(&url, false).is_err() {
            return invalid(self);
        }
        let session = Session { base: url.clone(), key: None, client_id: None, model: None };
        let answered = self.translation.server_answers(provider, &url);
        let models = if answered { self.translation.models(provider, &session) } else { Vec::new() };
        if models.is_empty() {
            return invalid(self);
        }
        // The address, the session and its models change together, as a key's do. The session
        // comes in before the address is saved: saving it starts a new translation history
        // (`TRANSLATION_HISTORY_SETTINGS`), and a message admitted from then on is to read the
        // new session, not send its text to the old server. The session is marked pending until
        // then, so a message admitted before does not send it the history it read (#2131); one
        // for the address saved now keeps its mark ([`Translators::swap`]). A failed save does not
        // bring back the session before (below), so what the swap gives back is not kept.
        let _guard = self.credential_lock.lock().unwrap();
        self.translation.swap(provider, &Connected { session, models: models.clone() });
        self.translation.connected(provider).store(true, Ordering::SeqCst);
        if self.config().write_json(key, json!(url)).is_err() {
            // Not reached: the setting's check (`valid_saved_api_url`) takes every address the
            // check above took. Were it reached, the server would be left unconnected rather
            // than live under an address that was not saved.
            self.translation.forget(provider);
            self.translation.connected(provider).store(false, Ordering::SeqCst);
            self.local_server_failed(provider);
            return invalid(self);
        }
        self.local_server_ready(provider, &models);
        self.translation.settle(provider, self.config().history_generation());
        ok(self.config().read_json(key))
    }

    // ------------------------------------------------------------ the local translation

    /// The local model's settings as saved now.
    fn local_setup(&self) -> LocalSetup {
        let config = self.config();
        LocalSetup {
            weight: config.read(keys::CTRANSLATE2_WEIGHT_TYPE),
            device: config.read(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE),
            compute_type: config.read(keys::SELECTED_TRANSLATION_COMPUTE_TYPE),
        }
    }

    fn load_local(&self) -> Result<(), LocalError> {
        let _guard = self.translation.local_lock.lock().unwrap_or_else(|e| e.into_inner());
        let loaded = self.translation.local.load(&self.local_setup());
        self.record_local_for_budget();
        loaded
    }

    /// What is loaded now and where it runs, kept for the resource budget right after a load
    /// (#1971): a translation that starts at once holds the model before the budget reads it.
    fn record_local_for_budget(&self) {
        let now = self.translation.local.loaded().map(|setup| (setup, self.translation.local.placement()));
        *self.translation.budget_seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = now;
        // The switches' answer follows now, not only at the next line the core sends.
        self.readiness_watch().poke();
    }

    /// Stops the local model at the end of the run (#1341), on every registered runtime: the
    /// llama.cpp server of a translation LLM ([`super::translation_llama::LlamaTranslation`]),
    /// which otherwise runs until the last `Arc<Core>` is dropped, and the ONNX model. A translation that runs keeps the model until it ends (one
    /// request may take two minutes), so the end of the run waits
    /// [`super::TranslationPorts::local_stop_wait`] ([`LOCAL_STOP_WAIT`]) at most and the stop
    /// finishes on its own thread after that.
    pub(crate) fn close_local_translation(&self) {
        let local = Arc::clone(&self.translation.local);
        let (done, stopped) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("local_translation_stop".into()).spawn(move || {
            local.unload();
            let _ = done.send(());
        });
        if spawned.is_err() || stopped.recv_timeout(self.services().translation.local_stop_wait).is_err() {
            self.step("shutdown: the local translation did not stop in time");
        }
    }

    /// Writes where the local model runs to the log and, when the chosen device could not be
    /// used and the model runs on the CPU instead, tells the UI (never silent).
    fn report_local_placement(&self) {
        let Some(placement) = self.translation.local.placement() else { return };
        self.step(&format!("Translation: the local model runs on {} ({})", placement.device, placement.variant));
        if let Some((requested, reason)) = placement.fallback {
            self.step(&format!("Translation: {requested} could not be used ({reason}); running on the CPU"));
            // A notice, not an error: translation is on and works, on the CPU.
            self.notify(
                "translation_compute_device_fallback",
                json!({ "requested": requested, "used": placement.device, "variant": placement.variant, "reason": reason }),
            );
        }
    }

    /// `setCtranslate2WeightType`: a weight under a non-commercial licence needs the user's
    /// confirmation, unless it is already the selected one.
    pub(super) fn set_weight_type(&self, WeightChoice { weight, accepted }: WeightChoice) -> Reply {
        let config = self.config();
        let selected = config.read(keys::CTRANSLATE2_WEIGHT_TYPE);
        if !accepted && super::lifecycle::non_commercial(&weight) && weight != selected {
            return error(
                UiErrorCode::WeightCtranslate2LicenseConsentRequired,
                json!({ "weight_type": weight, "selected": selected }),
            );
        }
        // Python let a refused weight raise: 500.
        if config.write_json(keys::CTRANSLATE2_WEIGHT_TYPE, json!(weight)).is_err() {
            return Reply::status(500, "Internal error");
        }
        if accepted && super::lifecycle::non_commercial(&weight) {
            let _ = config.write(keys::CTRANSLATE2_LICENSE_NOTICE_SHOWN, true);
        }
        self.update_translation_engine_and_list();
        ok(config.read_json(keys::CTRANSLATE2_WEIGHT_TYPE))
    }

    /// `setEnableTranslation`.
    fn enable_translation(&self) -> Reply {
        let config = self.config();
        if config.read(keys::ENABLE_TRANSLATION) {
            return ok(json!(true));
        }
        // Safe mode counts it as on while its model loads (#1971).
        let _start = self.budget_start(super::readiness::Feature::Translation);
        if !self.translation_loads_local() {
            // A connected provider does not need the local model.
            let _ = config.write(keys::ENABLE_TRANSLATION, true);
            return ok(json!(true));
        }
        if self.translation.local.loaded().as_ref() == Some(&self.local_setup()) {
            let _ = config.write(keys::ENABLE_TRANSLATION, true);
            return ok(config.read_json(keys::ENABLE_TRANSLATION));
        }
        match self.load_local() {
            Ok(()) => {
                let _ = config.write(keys::ENABLE_TRANSLATION, true);
                self.report_local_placement();
            }
            Err(LocalError::OutOfMemory(message)) => {
                self.step("Translation: the GPU ran out of memory while loading the model");
                self.notify_error(
                    super::run_endpoint("error_translation_enable_vram_overflow"),
                    ErrorReply::new(UiErrorCode::TranslationVramEnable, json!(message)),
                );
                let _ = config.write(keys::ENABLE_TRANSLATION, false);
                self.notify_error(
                    super::run_endpoint("enable_translation"),
                    ErrorReply::new(UiErrorCode::TranslationDisabledVram, json!(false)),
                );
                let _ = self.load_local();
            }
            Err(LocalError::Missing) => return error(UiErrorCode::TranslationModelMissing, json!(false)),
            Err(failure) => {
                self.step("Translation: the local model could not be loaded");
                self.log().diagnostic(UiErrorCode::TranslationModelLoadFailed, &failure.cause());
                return error(UiErrorCode::TranslationModelLoadFailed, json!(false));
            }
        }
        ok(config.read_json(keys::ENABLE_TRANSLATION))
    }

    /// `changeToCTranslate2Process`: after a provider failed, the tab's engine becomes the local
    /// one and the provider counts as unavailable, unless the selection changed meanwhile.
    pub(crate) fn fall_back_to_local(&self, snapshot: &super::messages::Snapshot) {
        let _guard = self.language_lock.lock().unwrap();
        let config = self.config();
        let tab = config.read(keys::SELECTED_TAB_NO);
        let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
        if tab != snapshot.tab
            || engines.engine(&tab) != snapshot.engine
            || *config.read(keys::SELECTED_YOUR_LANGUAGES).tab(&tab) != snapshot.your
            || *config.read(keys::SELECTED_TARGET_LANGUAGES).tab(&tab) != snapshot.target
        {
            return;
        }
        let engine = engines.engine(&tab).to_owned();
        self.set_engine_status(&engine, false);
        engines.set(&tab, LOCAL_ENGINE);
        let _ = config.write(keys::SELECTED_TRANSLATION_ENGINES, engines);
        self.fallback_unsupported_languages(&tab, LOCAL_ENGINE);
        let selectable = self.selectable_translation_engines();
        self.notify("selected_translation_engines", config.read_json(keys::SELECTED_TRANSLATION_ENGINES));
        self.notify("translation_engines", json!(selectable));
    }

    // ------------------------------------------------------------ translating

    /// `getLanguageCode`: the engine's codes for the source and the target, or `None` when
    /// it lacks either.
    fn language_codes(
        &self,
        engine: &str,
        weight: &str,
        country: &str,
        source: &str,
        target: &str,
    ) -> Option<(String, String)> {
        let entry = if engine == LOCAL_ENGINE {
            self.translation.local_table(weight)?
        } else {
            crate::languages::translation().get(engine)?.clone()
        };
        let mut target = target.to_string();
        if engine == "DeepL_API" {
            if target == "English" {
                let american = ["United States", "Canada", "Philippines"].contains(&country);
                target = if american { "English American" } else { "English British" }.into();
            } else if target == "Portuguese" {
                target = if country == "Portugal" { "Portuguese European" } else { "Portuguese Brazilian" }.into();
            }
        }
        let source = entry["source"].get(source)?.as_str()?.to_string();
        let target = entry["target"].get(&target)?.as_str()?.to_string();
        Some((source, target))
    }

    /// The source languages of an engine, for the prompt (`supported_languages`).
    fn supported_languages(engine: &str) -> Vec<String> {
        crate::languages::translation()
            .get(engine)
            .and_then(|e| e["source"].as_object())
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// One try with one engine (`Translator.translate`). `history`: what [`Core::history_for`]
    /// read for a message admitted under `generation`.
    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &self,
        engine: &str,
        weight: &str,
        source: Option<&str>,
        target: &str,
        country: &str,
        text: &str,
        history: &[HistoryItem],
        generation: u64,
        speakers: &[String],
    ) -> Attempt {
        if source == Some(target) {
            return Attempt::Text(text.to_string());
        }
        let Some(source) = source else { return Attempt::Unsupported };
        let Some((source, target)) = self.language_codes(engine, weight, country, source, target) else {
            return Attempt::Unsupported;
        };
        if engine == LOCAL_ENGINE {
            // A translation that panicked must not keep the next ones from running.
            let _guard = self.translation.local_lock.lock().unwrap_or_else(|e| e.into_inner());
            let Some(mut setup) = self.translation.local.loaded() else { return Attempt::Failed };
            if setup.weight != weight {
                // The message's weight, even if a newer one is selected already.
                setup.weight = weight.to_string();
                let loaded = self.translation.local.load(&setup);
                self.record_local_for_budget();
                if loaded.is_err() {
                    return Attempt::Failed;
                }
            }
            return match self.translation.local.translate(text, &source, &target) {
                Ok(text) => Attempt::Text(text),
                Err(LocalError::OutOfMemory(message)) => Attempt::OutOfMemory(message),
                Err(LocalError::Unsupported) => Attempt::Unsupported,
                Err(_) => Attempt::Failed,
            };
        }
        let Some(provider) = Provider::from_engine(engine) else { return Attempt::Failed };
        // An engine left unchecked at start-up is checked on its first use (#457).
        if self.translation.session(provider).is_none() && !self.ensure_translator(engine) {
            return Attempt::Failed;
        }
        let Some(Live { session, since }) = self.translation.destination(provider) else { return Attempt::Failed };
        // The history was read before the session, outside the credential lock that a save
        // changing where the messages go holds, so such a save may have put this session in
        // meanwhile. The history then went to the destination before, and it is not sent here
        // (#2131). The mark is read with the session and compared before the history goes out,
        // and the pair does not change between (AE-02 in `docs/spec/atomicity.md`).
        let history = if since <= generation { history } else { &[] };
        let supported = Self::supported_languages(engine);
        let glossary = self.translation_glossary(text);
        // What the user asks the AI providers for besides the text (#392); the others ignore it.
        let config = self.config();
        let temperature = config.read(keys::LLM_TRANSLATION_TEMPERATURE).parse::<f64>().ok();
        let instructions = config.read(keys::LLM_TRANSLATION_INSTRUCTIONS);
        let request = providers::Translation {
            text,
            source: &source,
            target: &target,
            supported_languages: &supported,
            history,
            glossary: &glossary,
            temperature,
            instructions: &instructions,
            speakers,
        };
        match self.translation.translate(provider, &session, &request) {
            Ok(text) => Attempt::Text(text),
            // Papago translates only some pairs of its languages directly.
            Err(providers::Error::UnsupportedPair) => Attempt::Unsupported,
            Err(_) => {
                // Decision 58: the provider's name, as Python's `errorLogging(provider=...)`.
                self.step_with("Translation: the provider failed", &json!({ "provider": engine }));
                Attempt::Failed
            }
        }
    }

    /// The conversation history the chat providers get (`getTranslationHistory`), if the
    /// translation still goes where the message was admitted to.
    /// `session`: the session of the text to translate, when its voices were told apart (#1034).
    fn history_for(&self, engine: &str, generation: u64, session: Option<&str>) -> Vec<HistoryItem> {
        let config = self.config();
        let mut history = self.translation.history.lock().unwrap();
        let current = config.history_generation();
        if history.generation != current {
            history.items.clear();
            history.generation = current;
        }
        let selected = self.delivery_inputs().engine == engine;
        if !config.read(keys::ENABLE_TRANSLATION) || !selected || generation != current {
            return Vec::new();
        }
        labelled_history(&history.items, session)
    }

    /// `addTranslationHistory`: kept only while translation is on and the destination is the
    /// one the message was admitted to.
    /// `voices`: who said it (#1034), the labels and their session; never the names the user gave them.
    pub(crate) fn add_history(
        &self,
        source: &str,
        text: &str,
        voices: Option<&super::messages::Voices>,
        snapshot: &super::messages::Snapshot,
    ) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let config = self.config();
        let mut history = self.translation.history.lock().unwrap();
        let current = config.history_generation();
        if history.generation != current {
            history.items.clear();
            history.generation = current;
        }
        if !config.read(keys::ENABLE_TRANSLATION)
            || !snapshot.translation_enabled
            || snapshot.history_generation != current
        {
            return;
        }
        let time = crate::local_time::message_time(&crate::local_time::now());
        let voices = voices.filter(|v| !v.speakers.is_empty()).cloned();
        history.items.push(Said { source: source.to_string(), text: text.to_string(), time, voices });
        let excess = history.items.len().saturating_sub(HISTORY_ITEMS);
        history.items.drain(..excess);
    }

    /// Initializes translation engines for direct in-process use: runs the same start-up
    /// engine check as the backend and loads the local translation model when available.
    pub fn prepare_translation(&self) -> Map<String, Value> {
        let weight = self.config().read(keys::CTRANSLATE2_WEIGHT_TYPE);
        let local_available = (self.services.translation.weight_available)(&weight);
        let status = self.check_translation_engines(local_available);
        self.config().store_json(
            keys::SELECTABLE_TRANSLATION_ENGINE_STATUS,
            Value::Object(status.clone()),
        );
        if local_available {
            let _guard = self.translation.local_lock.lock().unwrap_or_else(|e| e.into_inner());
            if self.translation.local.loaded().is_none() {
                let setup = self.local_setup();
                let _ = self.translation.local.load(&setup);
                self.record_local_for_budget();
            }
        }
        status
    }

    /// Executes a single in-process text translation using the configured engine and weight
    /// (falling back to the local translation engine on error, matching the message pipeline).
    pub fn translate_text(
        &self,
        engine: &str,
        weight: &str,
        source: Option<&str>,
        target: &str,
        country: &str,
        text: &str,
    ) -> Result<Translated, String> {
        self.translate(engine, weight, source, target, country, text, None, 0)
    }

    /// `getTranslate`: the selected engine, then the local translation when it failed or
    /// lacked the languages. `Err` only when the GPU ran out of memory. `voices`: who spoke `text`
    /// (#1034), for the AI providers' prompt.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn translate(
        &self,
        engine: &str,
        weight: &str,
        source: Option<&str>,
        target: &str,
        country: &str,
        text: &str,
        voices: Option<&super::messages::Voices>,
        generation: u64,
    ) -> Result<Translated, String> {
        let voices = voices.filter(|v| !v.speakers.is_empty());
        let history = self.history_for(engine, generation, voices.map(|v| v.session.as_str()));
        let speakers = voices.map(|v| v.speakers.as_slice()).unwrap_or(&[]);
        let empty = |attempt: Attempt| match attempt {
            Attempt::Text(t) if t.trim().is_empty() && !text.trim().is_empty() => Attempt::Failed,
            other => other,
        };
        let first = empty(self.attempt(engine, weight, source, target, country, text, &history, generation, speakers));
        let primary_failed = match first {
            Attempt::Text(t) => return Ok(Translated { text: t, success: true, provenance: "translated" }),
            Attempt::OutOfMemory(message) => return Err(message),
            Attempt::Failed => true,
            Attempt::Unsupported => false,
        };
        let mut fallback = Attempt::Failed;
        for _ in 0..20 {
            fallback = self.attempt(LOCAL_ENGINE, weight, source, target, country, text, &[], generation, &[]);
            match fallback {
                Attempt::Text(_) | Attempt::Unsupported | Attempt::OutOfMemory(_) => break,
                Attempt::Failed if self.translation.local.loaded().is_none() => break,
                Attempt::Failed => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        match empty(fallback) {
            Attempt::Text(t) => Ok(Translated { text: t, success: true, provenance: "translated" }),
            Attempt::OutOfMemory(message) => Err(message),
            Attempt::Unsupported if !primary_failed => {
                Ok(Translated { text: text.to_string(), success: true, provenance: "unsupported" })
            }
            Attempt::Unsupported => {
                self.step_with("Translation failed and the local model cannot translate this language pair", &json!({ "provider": engine }));
                Ok(Translated { text: text.to_string(), success: false, provenance: "failed" })
            }
            Attempt::Failed => {
                // Decision 58: the engine lacked the pair and the local model failed too (Python
                // logged the local failure once). A provider failure was logged as it failed.
                if !primary_failed {
                    self.step_with("Translation: the engine lacks the language pair and the local model failed", &json!({ "provider": engine }));
                }
                Ok(Translated { text: text.to_string(), success: false, provenance: "failed" })
            }
        }
    }
}

enum Attempt {
    Text(String),
    Unsupported,
    Failed,
    OutOfMemory(String),
}

/// One translation of a message (`getTranslate` with provenance).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translated {
    pub text: String,
    pub success: bool,
    /// "translated", "unsupported" or "failed".
    pub provenance: &'static str,
}

// ------------------------------------------------------------------------- start-up

/// What the start-up check found for one engine.
struct Checked {
    available: bool,
    models: Option<(Vec<String>, Option<String>)>,
    connected: Option<Connected>,
    /// Not checked yet (#457): no tab uses the engine, and checking it would reach a server
    /// outside the user's machine. `available` then only says that its credentials are saved;
    /// it is checked when a tab selects it or a translation needs it ([`Core::ensure_translator`]).
    deferred: bool,
}

impl Checked {
    const NONE: Checked = Checked { available: false, models: None, connected: None, deferred: false };
}

/// What a check of an engine with a key connects with, read from the settings at one moment:
/// the engine's key, the OpenAI-compatible endpoint's address, Papago's client ID and the chosen
/// model. A check at first use connects with exactly these and keeps what it found only while the
/// settings still hold them ([`Core::ensure_keyed_engine`]).
#[derive(Clone, Debug, PartialEq)]
struct KeyedBasis {
    key: Option<String>,
    url: String,
    client_id: String,
    selected: Value,
}

impl Core {
    /// The start-up check (`check_translation_engine` in `init`). The engines a tab uses, the
    /// local translation, and LM Studio or Ollama at a loopback address are checked at the same
    /// time, then the results are applied in order. The others are not contacted at start-up
    /// (#457): an engine with saved credentials stays selectable and is checked when it is
    /// selected. A key is never removed: a failed check cannot tell a refused key from a
    /// network that is down.
    pub(crate) fn check_translation_engines(&self, local_available: bool) -> Map<String, Value> {
        let config = self.config();
        let engines: Vec<String> = config
            .read_json(keys::SELECTABLE_TRANSLATION_ENGINE_LIST)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_string))
            .collect();
        let in_use = self.translation_engines_in_use();
        let keys = config.read(keys::AUTH_KEYS);
        let results: Vec<(String, Checked)> = std::thread::scope(|scope| {
            let handles: Vec<_> = engines
                .iter()
                .map(|engine| {
                    let keys = &keys;
                    let checked_now = in_use.contains(engine) || !self.reaches_outside(engine);
                    scope.spawn(move || {
                        let checked = if checked_now {
                            self.check_engine(engine, keys, local_available)
                        } else {
                            self.deferred_engine(engine, keys)
                        };
                        (engine.clone(), checked)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut status = Map::new();
        for engine in &engines {
            let checked = results.iter().find(|(e, _)| e == engine).map(|(_, c)| c);
            let available = checked.is_some_and(|c| c.available);
            status.insert(engine.clone(), json!(available));
            self.apply_checked(engine, checked);
        }
        status
    }

    /// Keeps what a check found: the session, the models and the selection.
    fn apply_checked(&self, engine: &str, checked: Option<&Checked>) {
        let config = self.config();
        match (checked, Provider::from_engine(engine)) {
            (Some(Checked { deferred: true, .. }), _) => {}
            (Some(Checked { available: true, models, connected, .. }), Some(provider)) => {
                if let Some(connected) = connected {
                    // Made with the saved settings, where the messages admitted under this
                    // generation go.
                    self.translation.commit(provider, connected, config.history_generation());
                }
                if let (Some((models, choice)), Some((list, selected, _))) = (models, model_keys(provider)) {
                    config.store_json(list, json!(models));
                    config.store_json(selected, choice.as_ref().map_or(Value::Null, |c| json!(c)));
                }
            }
            (_, Some(provider))
                if matches!(provider, Provider::LmStudio | Provider::OpenAiCompatible | Provider::Ollama) =>
            {
                let (list, selected, _) = model_keys(provider).expect("a provider with models");
                config.store_json(list, json!([]));
                let _ = config.write_json(selected, Value::Null);
            }
            _ => {}
        }
    }

    /// The engines selected in some tab.
    fn translation_engines_in_use(&self) -> std::collections::HashSet<String> {
        self.config().read(keys::SELECTED_TRANSLATION_ENGINES).iter().map(|(_, engine)| engine.to_owned()).collect()
    }

    /// Whether checking an engine sends anything off the user's machine: every cloud API, and
    /// LM Studio, Ollama or the OpenAI-compatible endpoint at an address that is not loopback.
    fn reaches_outside(&self, engine: &str) -> bool {
        let Some(provider) = Provider::from_engine(engine) else { return false };
        match url_key(provider) {
            Some(key) => !crate::net_policy::is_loopback_url(&self.config().read(key)),
            None => true,
        }
    }

    /// An engine left unchecked at start-up: selectable when its credentials are saved. LM
    /// Studio and Ollama have none and need their models, so they wait for a check.
    fn deferred_engine(&self, engine: &str, keys: &AuthKeys) -> Checked {
        let Some(provider) = Provider::from_engine(engine) else { return Checked::NONE };
        let config = self.config();
        let key = keys.has(engine);
        let available = match provider {
            Provider::LmStudio | Provider::Ollama => false,
            Provider::OpenAiCompatible => key && !config.read(keys::OPENAI_COMPATIBLE_URL).is_empty(),
            Provider::Papago => key && !config.read(keys::PAPAGO_CLIENT_ID).is_empty(),
            _ => key,
        };
        Checked { available, deferred: true, ..Checked::NONE }
    }

    /// Makes sure an engine left unchecked at start-up has been checked (#457): connects with
    /// the saved credentials, keeps the session and tells the UI the models. `false` when the
    /// engine cannot be used; it is then no longer selectable.
    pub(crate) fn ensure_translator(&self, engine: &str) -> bool {
        if engine == LOCAL_ENGINE {
            return true;
        }
        let Some(provider) = Provider::from_engine(engine) else { return false };
        if self.translation.session(provider).is_some() {
            return true;
        }
        if provider.local() {
            return self.ensure_local_server(engine, provider);
        }
        self.ensure_keyed_engine(engine, provider)
    }

    /// [`Core::ensure_translator`] for an engine with a key. It runs on a translation's thread or
    /// under the tabs' request, not under the key's lock key, so the key may be saved again or
    /// deleted while it connects (RV-03 in `docs/spec/atomicity.md`). It connects with the
    /// settings read under the credential lock, apart from any live session, and keeps what it
    /// found under that lock only while the settings are still those and no save has put in or
    /// dropped a session since. Otherwise theirs stands: a deleted key does not come back. The
    /// session there then is one a save made with the saved key, as a delete drops the session
    /// with the key, even one another check of the engine put in meanwhile.
    fn ensure_keyed_engine(&self, engine: &str, provider: Provider) -> bool {
        let read = || (self.keyed_basis(engine, provider, &self.config().read(keys::AUTH_KEYS)), self.translation.changes(provider));
        let before = {
            let _guard = self.credential_lock.lock().unwrap();
            // A save may have put a session in since the caller looked.
            if self.translation.session(provider).is_some() {
                return true;
            }
            if !self.engine_status(engine) {
                return false;
            }
            read()
        };
        let checked = self.check_keyed(provider, &before.0);
        let _guard = self.credential_lock.lock().unwrap();
        if read() != before {
            return self.translation.session(provider).is_some();
        }
        self.keep_checked(engine, provider, &checked)
    }

    /// The settings a check of `engine` connects with now ([`KeyedBasis`]).
    fn keyed_basis(&self, engine: &str, provider: Provider, keys: &AuthKeys) -> KeyedBasis {
        let config = self.config();
        KeyedBasis {
            key: keys.get(engine).filter(|k| !k.is_empty()).map(str::to_string),
            url: if provider == Provider::OpenAiCompatible { config.read(keys::OPENAI_COMPATIBLE_URL) } else { String::new() },
            client_id: if provider == Provider::Papago { config.read(keys::PAPAGO_CLIENT_ID) } else { String::new() },
            selected: model_keys(provider).map_or(Value::Null, |(_, selected, _)| config.read_json(selected)),
        }
    }

    /// Keeps what a check at first use found: the engine's status, the session, the models and
    /// the selection, which the UI is told. Whether the engine can be used.
    fn keep_checked(&self, engine: &str, provider: Provider, checked: &Checked) -> bool {
        self.set_engine_status(engine, checked.available);
        self.apply_checked(engine, Some(checked));
        if let Some((list, selected, _)) = model_keys(provider) {
            self.notify(&list.name().to_lowercase(), self.config().read_json(list));
            self.notify(&selected.name().to_lowercase(), self.config().read_json(selected));
        }
        checked.available
    }

    /// [`Core::ensure_translator`] for LM Studio or Ollama. It runs on a translation's thread or
    /// under the tabs' request, not under the server's lock key, so a new address may be saved,
    /// or the saved one checked, meanwhile (#2020). The saved address is asked apart from the
    /// live session, and what the server answered is kept under the credential lock only while
    /// that address is still the saved one and no save or check has put in or dropped a session
    /// since. Otherwise theirs stands, with what they told the UI.
    fn ensure_local_server(&self, engine: &str, provider: Provider) -> bool {
        let key = url_key(provider).expect("a server the user runs");
        let saved = || (self.config().read(key), self.translation.changes(provider));
        let before = {
            let _guard = self.credential_lock.lock().unwrap();
            // A save may have put a session in since the caller looked.
            if self.translation.session(provider).is_some() {
                return true;
            }
            saved()
        };
        let base = before.0.as_str();
        let answer = if base.is_empty() { None } else { self.ask_local_server(provider, base) };
        let _guard = self.credential_lock.lock().unwrap();
        if saved() != before {
            return self.translation.session(provider).is_some();
        }
        let checked = if base.is_empty() {
            // No address: nothing was asked, and there is no session to drop.
            Checked::NONE
        } else {
            self.keep_local_server(provider, base, answer.as_deref());
            answer.map_or(Checked::NONE, |models| self.local_server_checked(provider, models))
        };
        self.keep_checked(engine, provider, &checked)
    }

    fn check_engine(&self, engine: &str, keys: &AuthKeys, local_available: bool) -> Checked {
        let none = Checked::NONE;
        if engine == LOCAL_ENGINE {
            return Checked { available: local_available, ..none };
        }
        // An engine without a client. The web translators Python let through (every request
        // failed) are not in the list any more (`languages::RETIRED_WEB_TRANSLATORS`).
        let Some(provider) = Provider::from_engine(engine) else { return none };
        if provider.local() {
            // At start-up only: the requests that save or check the address wait for start-up to
            // end, so what the server answered is kept as it comes. A check at first use is
            // [`Core::ensure_local_server`].
            let url = self.config().read(url_key(provider).expect("a server the user runs"));
            if url.is_empty() {
                return none;
            }
            let answer = self.ask_local_server(provider, &url);
            self.keep_local_server(provider, &url, answer.as_deref());
            return answer.map_or(none, |models| self.local_server_checked(provider, models));
        }
        self.check_keyed(provider, &self.keyed_basis(engine, provider, keys))
    }

    /// Connects an engine with a key with the settings in `basis`, apart from any live session.
    fn check_keyed(&self, provider: Provider, basis: &KeyedBasis) -> Checked {
        let none = Checked::NONE;
        let Some(key) = basis.key.as_deref() else { return none };
        let selected = basis.selected.as_str();
        let connected = match provider {
            Provider::OpenAiCompatible => {
                if basis.url.is_empty() {
                    return none;
                }
                self.connect(provider, &basis.url, Some(key), selected)
            }
            Provider::Papago => {
                if basis.client_id.is_empty() {
                    return none;
                }
                let base = fixed_url(&self.translation.endpoints, provider, key);
                self.translation.connect(provider, &base, Some(key), Some(&basis.client_id), None)
            }
            _ => {
                let base = fixed_url(&self.translation.endpoints, provider, key);
                self.connect(provider, &base, Some(key), selected)
            }
        };
        match connected {
            Ok(connected) => {
                let models = (!provider.without_models())
                    .then(|| (connected.models.clone(), connected.session.model.clone()));
                Checked { available: true, models, connected: Some(connected), deferred: false }
            }
            Err(_) => {
                self.step("Translation engine check failed; the saved key is kept");
                none
            }
        }
    }

    /// LM Studio or Ollama answered with `models` at start-up or at first use, and its session is
    /// kept: usable only with a model.
    fn local_server_checked(&self, provider: Provider, models: Vec<String>) -> Checked {
        if models.is_empty() {
            return Checked::NONE;
        }
        let choice = self.choose_server_model(provider, &models);
        Checked { available: true, models: Some((models, Some(choice))), ..Checked::NONE }
    }
}

// ------------------------------------------------------------------------- endpoints

/// Every request that saves or deletes a key, a URL or a model choice of a translation service,
/// or checks LM Studio or Ollama, waits for start-up to end (`WAIT`). Start-up checks the engines
/// with the settings it read first and keeps what it found without the credential lock, so a
/// save that ran meanwhile was overwritten (RV-14 in `docs/spec/atomicity.md`, #2056). The reads
/// answer from the start.
pub(crate) fn add(b: &mut Builder<'_>) {
    b.command("/set/data/deepl_auth_key", WAIT, |core, key| core.set_deepl_key(key));
    for (index, spec) in KEY_PROVIDERS.iter().enumerate() {
        b.command(&format!("/set/data/{}_auth_key", spec.name), WAIT, move |core, key| {
            core.set_registry_key(&KEY_PROVIDERS[index], key)
        });
        let provider = spec.provider;
        b.command(&format!("/set/data/selected_{}_model", spec.name), WAIT, move |core, model| {
            core.set_model(provider, model)
        });
    }

    // The official machine translation APIs (core only, #277).
    b.command("/set/data/google_cloud_auth_key", WAIT, |core, key| core.set_google_cloud_key(key));
    b.with("/set/data/papago_client_id", WAIT, |core, data| core.set_papago_client_id(data));
    b.command("/set/data/papago_auth_key", WAIT, |core, secret| core.set_papago_key(secret));

    b.with("/get/data/connected_lmstudio", OPEN, |core, _| {
        ok(json!(core.translation.lmstudio_connected.load(Ordering::SeqCst)))
    });
    b.with("/run/lmstudio_connection", WAIT, |core, _| core.check_local_server(Provider::LmStudio));
    b.with("/get/data/selectable_lmstudio_model_list", OPEN, |core, _| {
        ok(json!(core.local_server_models(Provider::LmStudio)))
    });
    b.command("/set/data/selected_lmstudio_model", WAIT, |core, model| core.set_model(Provider::LmStudio, model));
    b.with("/set/data/lmstudio_url", WAIT, |core, data| core.set_server_url(Provider::LmStudio, data));

    b.command("/set/data/openai_compatible_auth_key", WAIT, |core, key| core.set_compatible_key(key));
    b.with("/set/data/openai_compatible_auth_key_and_url", WAIT, |core, data| core.set_compatible_key_and_url(data));
    b.command("/set/data/selected_openai_compatible_model", WAIT, |core, model| core.set_model(Provider::OpenAiCompatible, model));

    b.with("/get/data/connected_ollama", OPEN, |core, _| {
        ok(json!(core.translation.ollama_connected.load(Ordering::SeqCst)))
    });
    b.with("/run/ollama_connection", WAIT, |core, _| core.check_local_server(Provider::Ollama));
    b.with("/get/data/selectable_ollama_model_list", OPEN, |core, _| {
        ok(json!(core.local_server_models(Provider::Ollama)))
    });
    b.command("/set/data/selected_ollama_model", WAIT, |core, model| core.set_model(Provider::Ollama, model));
    // Core only: where Ollama runs (Python always used localhost:11434).
    b.with("/set/data/ollama_url", WAIT, |core, data| core.set_server_url(Provider::Ollama, data));

    b.command("/set/data/selected_ctranslate2_weight_type", OPEN, |core, choice| core.set_weight_type(choice));
    b.with("/set/enable/translation", WAIT, |core, _| core.enable_translation());
}

/// What the Python tests of the translation checked against the Python tables and the UI, held
/// against the core's own tables, so that the checks outlive `src-python/models/translation/`.
#[cfg(test)]
mod tests {
    use super::*;

    // RV-03 (1) in `docs/spec/atomicity.md`, #2054: choosing a model put back the session it had
    // read once the model was checked, even when the key was deleted meanwhile, and the deleted
    // key's session came back for the translations. The catalog's use of an entry chooses the
    // model outside the key's lock key, so a delete can run between. The session here has no
    // recent model list, so the choice asks the endpoint, which holds it until the key is gone.
    #[test]
    fn choosing_a_model_does_not_bring_back_a_session_whose_key_was_deleted() {
        use std::io::{Read, Write};
        let dir = tempfile::tempdir().unwrap();
        let services = super::super::Services::default().with(|s| s.translation.transport = astarot_translation::http::loopback_only());
        let core = super::super::test_support::core(dir.path(), services);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
        let (provider, engine) = (Provider::OpenAiCompatible, Provider::OpenAiCompatible.engine());
        core.config().update_key(keys::AUTH_KEYS, engine, Some("k")).unwrap();
        let session = Session { base, key: Some("k".into()), client_id: None, model: None };
        core.translation.commit(provider, &Connected { session, models: Vec::new() }, 0);
        let reply = std::thread::scope(|scope| {
            let choice = scope.spawn(|| core.set_model(provider, Text("m".into())));
            // The choice asks the endpoint for its models: held here until the key is deleted.
            listener.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                    Err(error) => panic!("the choice did not ask for the models: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                head.push(byte[0]);
            }
            let models = (keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST, keys::SELECTED_OPENAI_COMPATIBLE_MODEL);
            assert_eq!(core.delete_translation_key(engine, Some(models)).status, 200);
            let body = r#"{"data":[{"id":"m"}]}"#;
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(answer.as_bytes()).unwrap();
            choice.join().unwrap()
        });
        assert_ne!(reply.status, 200, "the model was chosen for the deleted key's session");
        assert!(core.translation.session(provider).is_none(), "the deleted key's session came back");
        assert_eq!(core.config().read_json(keys::SELECTED_OPENAI_COMPATIBLE_MODEL), Value::Null);
    }

    /// A secret store that notes, as a translation key reaches it or is deleted from it, the key
    /// of that provider's session at that moment. The settings write or delete a key here after
    /// they stored the change, which started a new translation history
    /// (`TRANSLATION_HISTORY_SETTINGS`).
    #[derive(Default)]
    struct SessionAtSave {
        entries: Mutex<HashMap<String, String>>,
        core: Mutex<std::sync::Weak<Core>>,
        /// The key written, and the key of the provider's session then.
        seen: Mutex<Vec<(String, Option<String>)>>,
        /// The entry deleted, and the key of the provider's session then.
        deleted: Mutex<Vec<(String, Option<String>)>>,
    }

    impl SessionAtSave {
        /// The key of the session of the provider whose translation key `entry` holds, when it is
        /// one.
        fn session_now(&self, entry: &str) -> Option<Option<String>> {
            let core = self.core.lock().unwrap().upgrade()?;
            let provider = entry.strip_prefix("AUTH_KEYS/").and_then(Provider::from_engine)?;
            Some(core.translation.session(provider).and_then(|s| s.key))
        }
    }

    impl crate::config::secrets::SecretStore for SessionAtSave {
        fn kind(&self) -> &'static str {
            "memory"
        }
        fn read(&self, entry: &str) -> Result<Option<String>, crate::config::secrets::StoreError> {
            Ok(self.entries.lock().unwrap().get(entry).cloned())
        }
        fn write(&self, entry: &str, value: &str) -> Result<(), crate::config::secrets::StoreError> {
            if let Some(session) = self.session_now(entry) {
                self.seen.lock().unwrap().push((value.to_string(), session));
            }
            self.entries.lock().unwrap().insert(entry.to_string(), value.to_string());
            Ok(())
        }
        fn delete(&self, entry: &str) -> Result<(), crate::config::secrets::StoreError> {
            if let Some(session) = self.session_now(entry) {
                self.deleted.lock().unwrap().push((entry.to_string(), session));
            }
            self.entries.lock().unwrap().remove(entry);
            Ok(())
        }
    }

    #[test]
    fn a_cloud_start_between_the_stop_check_and_commit_rejects_the_local_plan() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), Default::default());
        let config = core.config();
        let cloud = Provider::OpenAiCompatible.engine();
        let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
        engines.set("1", cloud);
        engines.set("2", LOCAL_ENGINE);
        config.store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines);
        core.set_engine_status(cloud, true);
        core.set_engine_status(LOCAL_ENGINE, false);
        let mut plan = core.default_project().duplicate("Local".into());
        plan.tab = "2".into();
        let saved = core.save_project(plan).unwrap();
        let epoch = core.delivery_epoch();

        // Hold the commit after its stop check until the old tab has started.
        let languages = core.language_lock.lock().unwrap();
        let applying = Arc::clone(&core);
        let candidate = saved.clone();
        let switch = std::thread::spawn(move || applying.select_project(candidate, epoch));
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.language_lock.waiting() == 0 {
            assert!(!switch.is_finished() && Instant::now() < deadline, "plan did not reach the commit");
            std::thread::yield_now();
        }
        core.enable_translation();
        assert!(config.read(keys::ENABLE_TRANSLATION));
        drop(languages);
        assert!(!switch.join().unwrap(), "the old tab started during the switch");
        assert_eq!(core.active_project(), None);
        assert_eq!(core.delivery_epoch(), epoch);

        // In the other order the start must check the new tab's missing model.
        config.write(keys::ENABLE_TRANSLATION, false).unwrap();
        assert!(core.select_project(saved, epoch));
        core.enable_translation();
        assert!(!config.read(keys::ENABLE_TRANSLATION));
    }

    #[test]
    fn applying_a_cloud_tab_bypasses_the_missing_local_model_without_changing_defaults() {
        use super::super::readiness::LocalTranslation as Readiness;
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), Default::default());
        let config = core.config();
        let cloud = Provider::OpenAiCompatible.engine();
        let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
        engines.set("1", LOCAL_ENGINE);
        engines.set("2", cloud);
        config.store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines);
        let weight = config.read(keys::CTRANSLATE2_WEIGHT_TYPE);
        config.store_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT, json!({ (weight): false }));
        core.set_engine_status(cloud, true);
        core.set_engine_status(LOCAL_ENGINE, false);
        assert!(core.translation_loads_local());
        assert!(matches!(core.readiness_inputs().translation, Readiness::Missing { .. }));
        let mut plan = core.default_project().duplicate("Cloud".into());
        plan.tab = "2".into();
        let saved = core.save_project(plan).unwrap();
        assert!(core.select_project(saved, core.delivery_epoch()));
        assert!(!core.translation_loads_local());
        assert_eq!(core.readiness_inputs().translation, Readiness::Ready);
        core.enable_translation();
        assert!(config.read(keys::ENABLE_TRANSLATION));
        assert_eq!(config.read(keys::SELECTED_TAB_NO), "1");
    }

    /// The services of a core whose providers are stand-ins on `fake`.
    fn faked(fake: &astarot_translation::fake::FakeProviders) -> super::super::Services {
        super::super::Services::default().with(|s| {
            s.translation.transport = astarot_translation::http::loopback_only();
            s.translation.endpoints = astarot_translation::providers::Endpoints::all_at(&fake.url());
        })
    }

    /// A session of `provider` made with an older key, as a save before would have left it.
    fn older_session(core: &Core, provider: Provider, base: String) {
        let session = Session { base, key: Some("older".into()), client_id: None, model: Some("older".into()) };
        core.translation.commit(provider, &Connected { session, models: vec!["older".into()] }, 0);
    }

    // #2125, AR-05 in `docs/spec/atomicity.md`: a key's save stored the key first, which started
    // a new translation history, and put in the new key's session after it. A message admitted
    // between them read the older key's session and sent its text with that key, and its answer
    // stayed in the new history. Each save now puts in the session before it stores the key, so
    // when the key reaches the secret store (after the settings stored it) the session is the new
    // key's.
    #[test]
    fn a_key_s_session_is_in_before_the_key_is_saved() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        let deepl = format!("{}:fx", "d".repeat(36));
        let groq = format!("gsk{}", "q".repeat(40));
        fake.key("/deepl-free", &deepl).key("/google-cloud", "google-key").key("/papago", "client-1:papago-secret");
        fake.key("/groq/v1", &groq).models("/groq/v1", &["llama"]);
        fake.key("/compatible/v1", "compatible-key").models("/compatible/v1", &["mistral"]);
        let moved = FakeProviders::start();
        moved.key("/compatible/v1", "moved-key").models("/compatible/v1", &["mistral"]);
        let store = Arc::new(SessionAtSave::default());
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core_with_store(dir.path(), faked(&fake), store.clone());
        *store.core.lock().unwrap() = Arc::downgrade(&core);
        core.config().write_json(keys::PAPAGO_CLIENT_ID, json!("client-1")).unwrap();
        core.config().write_json(keys::OPENAI_COMPATIBLE_URL, json!(fake.url_of("/compatible/v1"))).unwrap();
        for provider in [Provider::DeepL, Provider::GoogleCloud, Provider::Papago, Provider::Groq, Provider::OpenAiCompatible] {
            older_session(&core, provider, fake.url());
        }
        let groq_spec = KEY_PROVIDERS.iter().find(|s| s.provider == Provider::Groq).unwrap();
        let saves: [(&str, Box<dyn Fn() -> Reply>); 6] = [
            ("DeepL", Box::new(|| core.set_deepl_key(Text(deepl.clone())))),
            ("Google Cloud", Box::new(|| core.set_google_cloud_key(Trimmed("google-key".into())))),
            ("Papago", Box::new(|| core.set_papago_key(Trimmed("papago-secret".into())))),
            ("Groq", Box::new(|| core.set_registry_key(groq_spec, Text(groq.clone())))),
            ("OpenAI-compatible", Box::new(|| core.set_compatible_key(Trimmed("compatible-key".into())))),
            (
                "OpenAI-compatible with its URL",
                Box::new(|| {
                    let pair = json!({ "url": moved.url_of("/compatible/v1"), "auth_key": "moved-key" });
                    core.set_compatible_key_and_url(&pair)
                }),
            ),
        ];
        for (name, save) in saves {
            let before = store.seen.lock().unwrap().len();
            assert_eq!(save().status, 200, "{name}");
            let seen = store.seen.lock().unwrap()[before..].to_vec();
            assert!(!seen.is_empty(), "{name}: the key did not reach the store");
            for (key, session) in seen {
                assert_eq!(session.as_deref(), Some(key.as_str()), "{name}: the key was saved before its session came in");
            }
        }
    }

    // #2125: when the key's save itself fails, the session it put in goes and the one before
    // comes back with its models, and nothing else changes: the engine, its models and the
    // selection stay, and the URL saved with the key is put back. The save fails only when the
    // setting's check refuses it, which no request brings about: here the saved keys are not a
    // table.
    #[test]
    fn a_key_whose_save_fails_brings_back_the_session_before() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        let groq = format!("gsk{}", "q".repeat(40));
        fake.key("/groq/v1", &groq).models("/groq/v1", &["llama"]);
        let moved = FakeProviders::start();
        moved.key("/compatible/v1", "moved-key").models("/compatible/v1", &["mistral"]);
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), faked(&fake));
        let saved_url = json!(fake.url_of("/compatible/v1"));
        core.config().write_json(keys::OPENAI_COMPATIBLE_URL, saved_url.clone()).unwrap();
        for provider in [Provider::Groq, Provider::OpenAiCompatible] {
            older_session(&core, provider, fake.url());
        }
        core.config().put(keys::AUTH_KEYS.name(), Value::Null);
        let settings = |core: &Core| {
            let config = core.config();
            (
                config.read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS),
                config.read_json(keys::SELECTABLE_GROQ_MODEL_LIST),
                config.read_json(keys::SELECTED_GROQ_MODEL),
                config.read_json(keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST),
                config.read_json(keys::SELECTED_OPENAI_COMPATIBLE_MODEL),
                config.read_json(keys::OPENAI_COMPATIBLE_URL),
                config.get(keys::AUTH_KEYS.name()),
            )
        };
        let before = settings(&core);
        let groq_spec = KEY_PROVIDERS.iter().find(|s| s.provider == Provider::Groq).unwrap();
        let pair = json!({ "url": moved.url_of("/compatible/v1"), "auth_key": "moved-key" });
        let saves: [(Provider, Box<dyn Fn() -> Reply>); 2] = [
            (Provider::Groq, Box::new(|| core.set_registry_key(groq_spec, Text(groq.clone())))),
            (Provider::OpenAiCompatible, Box::new(|| core.set_compatible_key_and_url(&pair))),
        ];
        for (provider, save) in saves {
            assert_eq!(save().status, 500, "{provider:?}");
            let session = core.translation.session(provider).expect("the session before came back");
            assert_eq!((session.base, session.key.as_deref()), (fake.url(), Some("older")), "{provider:?}");
            let recent = core.translation.recent.lock().unwrap().get(&provider).map(|(_, models)| models.clone());
            assert_eq!(recent, Some(vec!["older".to_string()]), "{provider:?}: the models before came back");
            assert_eq!(settings(&core), before, "{provider:?}: a setting changed");
        }
        assert!(!moved.seen_under("/compatible/v1").is_empty(), "the pair was checked before its save failed");
    }

    // #2126, AR-05 in `docs/spec/atomicity.md`: deleting a translation key stored the deletion
    // first, which started a new translation history, and dropped the key's session after it. A
    // message admitted between them read the session and sent its text with the deleted key.
    // Saving the OpenAI-compatible URL with an empty key saved the URL, let the credential lock
    // go, and deleted the key and its session only then, so a message admitted between sent its
    // text to the URL before. The session now goes first, so when the deletion reaches the secret
    // store (after the settings stored it) the provider has no session.
    #[test]
    fn a_key_s_session_is_gone_before_the_key_is_deleted() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        let moved = FakeProviders::start();
        let store = Arc::new(SessionAtSave::default());
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core_with_store(dir.path(), faked(&fake), store.clone());
        *store.core.lock().unwrap() = Arc::downgrade(&core);
        core.config().write_json(keys::OPENAI_COMPATIBLE_URL, json!(fake.url_of("/compatible/v1"))).unwrap();
        for provider in [Provider::DeepL, Provider::Groq, Provider::OpenAiCompatible] {
            core.config().update_key(keys::AUTH_KEYS, provider.engine(), Some("older")).unwrap();
            older_session(&core, provider, fake.url());
        }
        let groq = (keys::SELECTABLE_GROQ_MODEL_LIST, keys::SELECTED_GROQ_MODEL);
        let deletes: [(Provider, Box<dyn Fn() -> Reply>); 3] = [
            (Provider::DeepL, Box::new(|| core.delete_translation_key("DeepL_API", None))),
            (Provider::Groq, Box::new(|| core.delete_translation_key("Groq_API", Some(groq)))),
            (
                Provider::OpenAiCompatible,
                Box::new(|| core.set_compatible_key_and_url(&json!({ "url": moved.url_of("/compatible/v1"), "auth_key": "" }))),
            ),
        ];
        let mut early = Vec::new();
        for (provider, delete) in deletes {
            let before = store.deleted.lock().unwrap().len();
            assert_eq!(delete().status, 200, "{provider:?}");
            let deleted = store.deleted.lock().unwrap()[before..].to_vec();
            assert!(!deleted.is_empty(), "{provider:?}: the deletion did not reach the store");
            early.extend(deleted.into_iter().filter(|(_, session)| session.is_some()).map(|(entry, _)| entry));
            assert!(core.translation.session(provider).is_none(), "{provider:?}: the session stayed");
            assert_eq!(core.config().read_json(keys::AUTH_KEYS)[provider.engine()], Value::Null, "{provider:?}");
        }
        assert!(early.is_empty(), "deleted while the key's session was in: {early:?}");
        assert_eq!(core.config().read_json(keys::OPENAI_COMPATIBLE_URL), json!(moved.url_of("/compatible/v1")));
    }

    // #2126: when deleting the key fails, the session dropped for it comes back with its models,
    // and nothing else changes: the engine, its models and the selection stay, and a URL saved
    // with the empty key is put back. The delete fails only when the setting's check refuses it,
    // which no request brings about: here the saved keys are not a table.
    #[test]
    fn a_key_whose_delete_fails_brings_back_its_session() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        let moved = FakeProviders::start();
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), faked(&fake));
        core.config().write_json(keys::OPENAI_COMPATIBLE_URL, json!(fake.url_of("/compatible/v1"))).unwrap();
        for provider in [Provider::Groq, Provider::OpenAiCompatible] {
            older_session(&core, provider, fake.url());
        }
        core.config().put(keys::AUTH_KEYS.name(), Value::Null);
        let settings = |core: &Core| {
            let config = core.config();
            (
                config.read_json(keys::SELECTABLE_TRANSLATION_ENGINE_STATUS),
                config.read_json(keys::SELECTABLE_GROQ_MODEL_LIST),
                config.read_json(keys::SELECTED_GROQ_MODEL),
                config.read_json(keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST),
                config.read_json(keys::SELECTED_OPENAI_COMPATIBLE_MODEL),
                config.read_json(keys::OPENAI_COMPATIBLE_URL),
                config.get(keys::AUTH_KEYS.name()),
            )
        };
        let before = settings(&core);
        let groq = (keys::SELECTABLE_GROQ_MODEL_LIST, keys::SELECTED_GROQ_MODEL);
        let deletes: [(Provider, Box<dyn Fn() -> Reply>); 2] = [
            (Provider::Groq, Box::new(|| core.delete_translation_key("Groq_API", Some(groq)))),
            (
                Provider::OpenAiCompatible,
                Box::new(|| core.set_compatible_key_and_url(&json!({ "url": moved.url_of("/compatible/v1"), "auth_key": null }))),
            ),
        ];
        for (provider, delete) in deletes {
            assert_eq!(delete().status, 500, "{provider:?}");
            let session = core.translation.session(provider).expect("the session before came back");
            assert_eq!((session.base, session.key.as_deref()), (fake.url(), Some("older")), "{provider:?}");
            let recent = core.translation.recent.lock().unwrap().get(&provider).map(|(_, models)| models.clone());
            assert_eq!(recent, Some(vec!["older".to_string()]), "{provider:?}: the models before came back");
            assert_eq!(settings(&core), before, "{provider:?}: a setting changed");
        }
    }

    // #2126, AR-05: choosing a model stored the choice first, which started a new translation
    // history, and put in the session with the model after it. A message admitted between them
    // read the session and sent its text to the model before. The session with the model now
    // comes in first. The test holds the settings while the choice runs (`Config::update` keeps
    // their lock while its change runs), so the choice waits to store itself, and the session
    // has the new model by then.
    #[test]
    fn a_model_s_session_is_in_before_the_choice_is_stored() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let provider = Provider::Groq;
        let session = Session { base: "http://127.0.0.1:9".into(), key: Some("k".into()), client_id: None, model: Some("older".into()) };
        core.translation.commit(provider, &Connected { session, models: vec!["older".into(), "newer".into()] }, 0);
        let model = || core.translation.session(provider).and_then(|s| s.model);
        let (seen, reply) = std::thread::scope(|scope| {
            let mut choice = None;
            let mut seen = None;
            core.config().update(keys::ENABLE_TRANSLATION.name(), |value| {
                choice = Some(scope.spawn(|| core.set_model(provider, Text("newer".into()))));
                let deadline = Instant::now() + Duration::from_secs(10);
                while model().as_deref() != Some("newer") && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
                seen = model();
                value.clone()
            });
            (seen, choice.expect("the choice ran").join().unwrap())
        });
        assert_eq!(seen.as_deref(), Some("newer"), "the choice was stored before the session with the model came in");
        assert_eq!(reply.status, 200);
        assert_eq!(core.config().read_json(keys::SELECTED_GROQ_MODEL), json!("newer"));
    }

    /// A message of the conversation history, as it went to the server before.
    const EARLIER: &str = "said before the destination changed";

    /// Translates with `engine` in the selected tab, with translation on, and puts one message in
    /// the conversation history under the generation now, which it gives back.
    fn with_history(core: &Core, engine: &str) -> u64 {
        let config = core.config();
        let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
        engines.set(&config.read(keys::SELECTED_TAB_NO), engine);
        config.store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines);
        config.store_json(keys::ENABLE_TRANSLATION, json!(true));
        let generation = config.history_generation();
        let mut history = core.translation.history.lock().unwrap();
        history.generation = generation;
        history.items = vec![Said { source: "chat".into(), text: EARLIER.into(), time: "12:00".into(), voices: None }];
        generation
    }

    /// One try of a message admitted under `generation`, with the history it read.
    fn attempt_with(core: &Core, engine: &str, history: &[HistoryItem], generation: u64) -> bool {
        let attempt = core.attempt(engine, "", Some("Japanese"), "English", "United States", "now", history, generation, &[]);
        matches!(attempt, Attempt::Text(_))
    }

    /// Whether a request under `prefix` carried the history.
    fn carried(fake: &astarot_translation::fake::FakeProviders, prefix: &str) -> bool {
        fake.seen_under(prefix).iter().any(|seen| seen.body.to_string().contains(EARLIER))
    }

    // #2131, AR-01 in `docs/spec/atomicity.md`: a translation reads the conversation history, then
    // the provider's session, and sends the history with the text, apart from the credential lock
    // that a save changing where the messages go holds. When such a save ran between the two
    // reads, the history of the generation before, which went to the server before, was sent to
    // the new one. The test runs the save between the reads, as a message's thread can meet it,
    // then a check of the saved server, which puts in a session there again. A message admitted
    // after the save sends its history to the new server.
    #[test]
    fn the_history_read_before_a_new_server_is_saved_is_not_sent_there() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        fake.models("/lmstudio/v1", &["m"]);
        let moved = FakeProviders::start();
        moved.models("/lmstudio/v1", &["m"]);
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), faked(&fake));
        let (provider, engine) = (Provider::LmStudio, Provider::LmStudio.engine());
        assert_eq!(core.set_server_url(provider, &json!(fake.url_of("/lmstudio/v1"))).status, 200);
        let generation = with_history(&core, engine);
        let history = core.history_for(engine, generation, None);
        assert_eq!(history.len(), 1, "the message read the history");
        assert_eq!(core.set_server_url(provider, &json!(moved.url_of("/lmstudio/v1"))).status, 200);
        assert!(attempt_with(&core, engine, &history, generation), "the new server translated");
        assert!(!carried(&moved, "/lmstudio/v1"), "the history read before the save went to the new server");
        assert_eq!(core.check_local_server(provider).status, 200);
        assert!(attempt_with(&core, engine, &history, generation));
        assert!(!carried(&moved, "/lmstudio/v1"), "the history read before the save went to the server checked after it");

        let generation = with_history(&core, engine);
        let history = core.history_for(engine, generation, None);
        assert!(attempt_with(&core, engine, &history, generation));
        assert!(carried(&moved, "/lmstudio/v1"), "a message admitted after the save sent no history");

        let third = FakeProviders::start();
        third.models("/lmstudio/v1", &["m"]);
        assert_eq!(core.set_server_url(provider, &json!(third.url_of("/lmstudio/v1"))).status, 200);
        let generation = with_history(&core, engine);
        let history = core.history_for(engine, generation, None);
        assert!(attempt_with(&core, engine, &history, generation));
        assert!(carried(&third, "/lmstudio/v1"), "a message admitted after a save with no check after it sent no history");
    }

    /// A secret store that runs `during` once, when a translation key reaches it: after the
    /// settings stored the key, which started a new translation history, and before the save
    /// that wrote it has ended.
    #[derive(Default)]
    struct During {
        entries: Mutex<HashMap<String, String>>,
        during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl crate::config::secrets::SecretStore for During {
        fn kind(&self) -> &'static str {
            "memory"
        }
        fn read(&self, entry: &str) -> Result<Option<String>, crate::config::secrets::StoreError> {
            Ok(self.entries.lock().unwrap().get(entry).cloned())
        }
        fn write(&self, entry: &str, value: &str) -> Result<(), crate::config::secrets::StoreError> {
            let during = if entry.starts_with("AUTH_KEYS/") { self.during.lock().unwrap().take() } else { None };
            if let Some(during) = during {
                during();
            }
            self.entries.lock().unwrap().insert(entry.to_string(), value.to_string());
            Ok(())
        }
        fn delete(&self, entry: &str) -> Result<(), crate::config::secrets::StoreError> {
            self.entries.lock().unwrap().remove(entry);
            Ok(())
        }
    }

    // #2131: the session a save puts in is in before the save stores its settings (AR-05), so a
    // message that read the history before it could send that history to the new session while
    // the save ran. The test translates, with the history read before, while the
    // OpenAI-compatible endpoint's URL and key are saved: the session is the new one then, and
    // the history does not go to it.
    #[test]
    fn the_history_read_before_a_save_is_not_sent_to_the_session_it_put_in_while_it_runs() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        fake.key("/compatible/v1", "older-key").models("/compatible/v1", &["m"]);
        let moved = FakeProviders::start();
        moved.key("/compatible/v1", "moved-key").models("/compatible/v1", &["m"]);
        let store = Arc::new(During::default());
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core_with_store(dir.path(), faked(&fake), store.clone());
        let engine = Provider::OpenAiCompatible.engine();
        core.config().write_json(keys::OPENAI_COMPATIBLE_URL, json!(fake.url_of("/compatible/v1"))).unwrap();
        assert_eq!(core.set_compatible_key(Trimmed("older-key".into())).status, 200);
        let generation = with_history(&core, engine);
        let history = core.history_for(engine, generation, None);
        assert_eq!(history.len(), 1, "the message read the history");
        let translated = Arc::new(Mutex::new(None));
        let (during_core, during_translated) = (Arc::clone(&core), Arc::clone(&translated));
        *store.during.lock().unwrap() = Some(Box::new(move || {
            *during_translated.lock().unwrap() = Some(attempt_with(&during_core, engine, &history, generation));
        }));
        let pair = json!({ "url": moved.url_of("/compatible/v1"), "auth_key": "moved-key" });
        assert_eq!(core.set_compatible_key_and_url(&pair).status, 200);
        assert_eq!(*translated.lock().unwrap(), Some(true), "the new session translated while the save ran");
        assert!(!carried(&moved, "/compatible/v1"), "the history read before the save went to the session it put in");

        let generation = with_history(&core, engine);
        let history = core.history_for(engine, generation, None);
        assert!(attempt_with(&core, engine, &history, generation));
        assert!(carried(&moved, "/compatible/v1"), "a message admitted after the save sent no history");
    }

    // #2131: a save of the same value starts no new generation, and a message admitted before it
    // sends its history to the session the save put in, which goes where the messages went.
    #[test]
    fn saving_the_same_destination_again_keeps_the_history() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        fake.models("/lmstudio/v1", &["m"]);
        fake.key("/compatible/v1", "k").models("/compatible/v1", &["m"]);
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), faked(&fake));
        let server = json!(fake.url_of("/lmstudio/v1"));
        assert_eq!(core.set_server_url(Provider::LmStudio, &server).status, 200);
        core.config().write_json(keys::OPENAI_COMPATIBLE_URL, json!(fake.url_of("/compatible/v1"))).unwrap();
        assert_eq!(core.set_compatible_key(Trimmed("k".into())).status, 200);
        let pair = json!({ "url": fake.url_of("/compatible/v1"), "auth_key": "k" });
        let saves: [(Provider, &str, Box<dyn Fn() -> Reply>); 2] = [
            (Provider::LmStudio, "/lmstudio/v1", Box::new(|| core.set_server_url(Provider::LmStudio, &server))),
            (Provider::OpenAiCompatible, "/compatible/v1", Box::new(|| core.set_compatible_key_and_url(&pair))),
        ];
        for (provider, prefix, save) in saves {
            let engine = provider.engine();
            let generation = with_history(&core, engine);
            let history = core.history_for(engine, generation, None);
            assert_eq!(save().status, 200, "{provider:?}");
            assert_eq!(core.config().history_generation(), generation, "{provider:?}: the same value started a new history");
            assert!(attempt_with(&core, engine, &history, generation), "{provider:?}");
            assert!(carried(&fake, prefix), "{provider:?}: the history did not go to the same destination");
        }
    }

    // #2131: a save of the same destination keeps the session's mark while it runs, so a message
    // that reads the session then still sends the history it read; a save of another destination
    // marks its session pending until it has stored its setting. The test holds the settings while
    // the LM Studio URL is saved (`Config::update` keeps their lock while its change runs), so the
    // save waits to store the URL after it put its session in.
    #[test]
    fn a_save_of_the_same_destination_keeps_the_mark_while_it_runs() {
        use astarot_translation::fake::FakeProviders;
        let fake = FakeProviders::start();
        fake.models("/lmstudio/v1", &["m"]);
        let moved = FakeProviders::start();
        moved.models("/lmstudio/v1", &["m"]);
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), faked(&fake));
        let provider = Provider::LmStudio;
        assert_eq!(core.set_server_url(provider, &json!(fake.url_of("/lmstudio/v1"))).status, 200);
        let since = core.translation.destination(provider).expect("a session").since;
        assert_ne!(since, PENDING);
        let mark_while_saving = |url: String| {
            let before = core.translation.changes(provider);
            std::thread::scope(|scope| {
                let mut save = None;
                let mut mark = None;
                core.config().update(keys::ENABLE_TRANSLATION.name(), |value| {
                    save = Some(scope.spawn(|| core.set_server_url(provider, &json!(url))));
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while core.translation.changes(provider) == before && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    mark = core.translation.destination(provider).map(|live| live.since);
                    value.clone()
                });
                assert_eq!(save.expect("the save ran").join().unwrap().status, 200);
                mark
            })
        };
        assert_eq!(mark_while_saving(fake.url_of("/lmstudio/v1")), Some(since), "saving the same server again marked its session pending");
        assert_eq!(mark_while_saving(moved.url_of("/lmstudio/v1")), Some(PENDING), "saving another server did not mark its session pending");
    }

    // #2131: what a save compares to keep the live session's mark. Another model keeps it, as
    // choosing one does; another address, key or Client ID marks the session pending.
    #[test]
    fn a_session_for_the_same_destination_keeps_its_mark() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let provider = Provider::OpenAiCompatible;
        let live = Session { base: "http://127.0.0.1:9".into(), key: Some("k".into()), client_id: None, model: Some("m".into()) };
        let put_in = |session: Session| {
            core.translation.commit(provider, &Connected { session: live.clone(), models: Vec::new() }, 3);
            core.translation.swap(provider, &Connected { session, models: Vec::new() });
            core.translation.destination(provider).expect("a session").since
        };
        assert_eq!(put_in(live.clone()), 3, "the same session");
        assert_eq!(put_in(Session { model: Some("other".into()), ..live.clone() }), 3, "another model");
        assert_eq!(put_in(Session { base: "http://127.0.0.1:10".into(), ..live.clone() }), PENDING, "another address");
        assert_eq!(put_in(Session { key: Some("other".into()), ..live.clone() }), PENDING, "another key");
        assert_eq!(put_in(Session { key: None, ..live.clone() }), PENDING, "no key");
        assert_eq!(put_in(Session { client_id: Some("c".into()), ..live.clone() }), PENDING, "another Client ID");
    }

    #[test]
    fn a_provider_s_failure_is_logged_by_its_fixed_code_and_status_only() {
        use astarot_translation::http::HttpError;
        let causes: Vec<String> = [
            providers::Error::Http(HttpError::Timeout),
            providers::Error::Status(401),
            providers::Error::Answer,
            providers::Error::NoModels,
            providers::Error::UnknownModel,
            providers::Error::UnsupportedPair,
        ]
        .into_iter()
        .map(|error| provider_cause(error).to_string())
        .collect();
        assert_eq!(
            causes,
            [
                "translation.provider: timeout",
                "translation.provider: status (http 401)",
                "translation.provider: unexpected_answer",
                "translation.provider: no_models",
                "translation.provider: unknown_model",
                "translation.provider: unsupported_pair",
            ]
        );
    }
    use crate::languages::{translation, DEFAULT_TRANSLATION_WEIGHT, TRANSLATION_WEIGHTS};

    fn said(source: &str, text: &str, voices: Option<(&str, &[&str])>) -> Said {
        Said {
            source: source.into(),
            text: text.into(),
            time: "12:34".into(),
            voices: voices.map(|(session, speakers)| super::super::messages::Voices {
                session: session.into(),
                speakers: speakers.iter().map(|s| s.to_string()).collect(),
                voiced_ms: None,
                hint: String::new(),
            }),
        }
    }

    fn labels(history: &[HistoryItem]) -> Vec<String> {
        history.iter().map(|h| format!("{}:{}", h.text, h.speakers.join(","))).collect()
    }

    #[test]
    fn only_one_listening_session_s_labels_reach_the_prompt() {
        // #1034: the speech server labels the voices anew in each session, so "A" of an earlier
        // session may be another voice. Its messages stay, without their labels.
        let items = [
            said("speaker", "before", Some(("s1", &["A"]))),
            said("mic", "mine", None),
            said("speaker", "after", Some(("s2", &["A", "B"]))),
            said("speaker", "unheard", None),
        ];
        // The text to translate came from the second session.
        assert_eq!(labels(&labelled_history(&items, Some("s2"))), ["before:", "mine:", "after:A,B", "unheard:"]);
        // ... or from the first one, still running somewhere else.
        assert_eq!(labels(&labelled_history(&items, Some("s1"))), ["before:A", "mine:", "after:", "unheard:"]);
        // A text without labels (typed, the microphone): the latest session with labels.
        assert_eq!(labels(&labelled_history(&items, None)), ["before:", "mine:", "after:A,B", "unheard:"]);
        // Nothing told apart: nothing labelled.
        let plain = [said("chat", "hi", None), said("mic", "yo", None)];
        assert_eq!(labels(&labelled_history(&plain, None)), ["hi:", "yo:"]);
    }

    #[test]
    fn the_prompt_lists_the_languages_the_contract_recorded() {
        // The contract recorded each Python client's `supported_languages`; the core passes its
        // own table's names, which must be the same, in the same order. Read when the test runs,
        // so that the file is no input of the core's build.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../translation/tests/contract/providers.json");
        let contract: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("the contract")).unwrap();
        let recorded = contract["supported_languages"].as_object().unwrap();
        assert!(!recorded.is_empty());
        for (engine, names) in recorded {
            let names: Vec<String> = names.as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
            assert_eq!(Core::supported_languages(engine), names, "{engine}");
        }
    }

    fn ui_weight_rows() -> Vec<serde_json::Value> {
        let contract: serde_json::Value = serde_json::from_str(include_str!("../../../../tests/contracts/ui.json")).unwrap();
        contract["weights"].as_array().unwrap().clone()
    }

    #[test]
    fn the_ui_names_each_weight_as_the_download_catalog_names_its_model() {
        let rows = ui_weight_rows();
        let names: std::collections::HashMap<_, _> = rows.iter().map(|row| {
            let name = row["name"].as_str().unwrap();
            assert!(name.ends_with(" · int8"), "{name}");
            (row["id"].as_str().unwrap(), name)
        }).collect();
        let mut checked = 0;
        for entry in astarot_ops::downloads::catalog::translation_models() {
            let Some((weight, variant)) = super::super::translation_onnx::weight_of_catalog_id(&entry.id) else { continue };
            if variant.name() == "int8" {
                assert_eq!(names[weight], entry.name, "{weight}");
                checked += 1;
            }
        }
        assert!(checked > 0, "the shipped catalog names at least one built-in model");
    }

    // CT-11 (docs/spec/contracts.md): the default translation weight allows commercial use, and the
    // UI lists each weight with the core's license and default.
    #[test]
    fn the_ui_lists_the_weights_with_their_licenses_and_default() {
        // `test_ui_weight_list_matches_backend_licenses` of the Python tests.
        let rows = ui_weight_rows();
        let ids: Vec<_> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
        assert_eq!(ids, TRANSLATION_WEIGHTS);
        for (id, row) in ids.iter().zip(&rows) {
            let license = if super::super::lifecycle::non_commercial(id) { "CC-BY-NC-4.0" } else { "MIT" };
            assert_eq!(row["license"], license, "{id}");
            assert_eq!(row["is_default"], *id == DEFAULT_TRANSLATION_WEIGHT, "{id}");
        }
        assert!(!super::super::lifecycle::non_commercial(DEFAULT_TRANSLATION_WEIGHT), "the default allows commercial use");
    }

    /// `FAIRSEQ_LANGUAGE_CODES["m2m100"]` of transformers' M2M100 tokenizer.
    const M2M100_CODES: [&str; 100] = [
        "af", "am", "ar", "ast", "az", "ba", "be", "bg", "bn", "br", "bs", "ca", "ceb", "cs", "cy", "da", "de", "el", "en",
        "es", "et", "fa", "ff", "fi", "fr", "fy", "ga", "gd", "gl", "gu", "ha", "he", "hi", "hr", "ht", "hu", "hy", "id",
        "ig", "ilo", "is", "it", "ja", "jv", "ka", "kk", "km", "kn", "ko", "lb", "lg", "ln", "lo", "lt", "lv", "mg", "mk",
        "ml", "mn", "mr", "ms", "my", "ne", "nl", "no", "ns", "oc", "or", "pa", "pl", "ps", "pt", "ro", "ru", "sd", "si",
        "sk", "sl", "so", "sq", "sr", "ss", "su", "sv", "sw", "ta", "th", "tl", "tn", "tr", "uk", "ur", "uz", "vi", "wo",
        "xh", "yi", "yo", "zh", "zu",
    ];

    #[test]
    fn every_m2m100_code_is_a_language_of_the_model() {
        // `M2M100LanguageMappingTests` of the Python tests.
        let local = &translation()[LOCAL_ENGINE];
        for weight in ["m2m100_418M-ct2-int8", "m2m100_1.2B-ct2-int8"] {
            for side in ["source", "target"] {
                for (language, code) in local[weight][side].as_object().unwrap() {
                    assert!(M2M100_CODES.contains(&code.as_str().unwrap()), "{weight} {side} {language}: {code}");
                }
            }
        }
        let m2m100 = &local["m2m100_418M-ct2-int8"]["source"];
        for (language, code) in [("Javanese", "jv"), ("Burmese", "my"), ("Japanese", "ja"), ("Filipino", "tl")] {
            assert_eq!(m2m100[language], code, "{language}");
        }
        // M2M100 lacks these; NLLB has them, which is why changing the weight checks the languages again.
        for language in ["Basque", "Telugu"] {
            assert!(m2m100.get(language).is_none(), "{language}");
            assert!(local["nllb-200-distilled-600M-ct2-int8"]["source"].get(language).is_some(), "{language}");
        }
    }
}

impl Core {
    /// Whether turning translation on loads the local model, for the resource budget (#1971).
    /// Whether turning translation on would run the local model on the CPU: as the start
    /// decides it where the runtime can tell, else the device the settings name (#1971).
    pub(crate) fn local_translation_starts_on_cpu(&self) -> bool {
        let setup = self.local_setup();
        // A model of the same setup still loaded is used again as it is (`enable_translation`):
        // where it runs now counts, also on the CPU after a GPU that failed.
        if let Some((loaded, Some(placement))) = self.local_loaded_now()
            && loaded == setup
        {
            return placement.device == "cpu";
        }
        self.translation.local.starts_on_cpu(&setup).unwrap_or(setup.device.device == "cpu")
    }

    pub(crate) fn translation_loads_local(&self) -> bool {
        // As `enable_translation` decides: only a connected provider of the tab, with the local
        // model unavailable, turns translation on without loading the local model.
        let engine = self.delivery_inputs().engine;
        !(engine != LOCAL_ENGINE && self.engine_status(&engine) && !self.engine_status(LOCAL_ENGINE))
    }

    /// The local translation model loaded now, when it runs on the CPU: its weight, for the
    /// resource budget (#1971). A model stays loaded while the tab changes to another
    /// translator, so it is read here rather than from the selected tab.
    pub(crate) fn local_translation_on_cpu(&self) -> Option<String> {
        let (loaded, placement) = self.local_loaded_now()?;
        let on_cpu = placement.map_or(loaded.device.device == "cpu", |placement| placement.device == "cpu");
        on_cpu.then_some(loaded.weight)
    }

    /// Whether the local translation model loaded now runs on a GPU, where its memory is not
    /// measured (#1925).
    pub(crate) fn local_translation_off_cpu(&self) -> bool {
        self.local_loaded_now().is_some_and(|(loaded, placement)| placement.map_or(loaded.device.device != "cpu", |placement| placement.device != "cpu"))
    }

    /// What is loaded now and where it runs, without waiting for a translation in progress
    /// (#1971): while one holds the model, what was seen before it, which it cannot change.
    fn local_loaded_now(&self) -> Option<(LocalSetup, Option<Placement>)> {
        let mut seen = self.translation.budget_seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(now) = self.translation.local.try_loaded() {
            *seen = now;
        }
        seen.clone()
    }
}