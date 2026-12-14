//! The translation engines through the IPC surface (#277): keys checked with the provider,
//! model choices, LM Studio and Ollama, the OpenAI-compatible endpoint, the start-up check, the
//! local model's weight and licence, and turning translation on. The behaviours are those of
//! [`controller.py`] (`_setTranslationEngineAuthKey`, `_setTranslationEngineModel`,
//! `_checkTranslationEngineConnection`, `setDeeplAuthKey`, `_setEndpointCredential`,
//! `setTranslatorLMStudioURL`, `setCtranslate2WeightType`, `setEnableTranslation`, `init`).
//!
//! Every provider is a stand-in on a loopback port (`astarot_translation::fake`); nothing leaves
//! this PC. The local model is a stand-in too.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

mod common;

use common::{error_code, Setup, Ui};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use astarot_core::controller::translation::{LocalError, LocalSetup, LocalTranslation};
use astarot_core::controller::Services;
use astarot_translation::fake::FakeProviders;
use astarot_translation::http;
use astarot_translation::providers::Endpoints;

/// A local model that loads as told and translates to `local:<target>:<text>`.
#[derive(Default)]
pub struct FakeLocal {
    pub fails_with: Mutex<Option<LocalError>>,
    pub loaded: Mutex<Option<LocalSetup>>,
    pub loads: Mutex<usize>,
    /// A target language whose translation panics (a bug in an engine).
    pub panics_for: Mutex<Option<String>>,
    /// What every translation answers instead of `local:<target>:<text>`.
    pub answer: Mutex<Option<Result<String, LocalError>>>,
    /// How long each translation takes.
    pub delay: Mutex<Option<std::time::Duration>>,
    pub translations: Mutex<usize>,
}

impl LocalTranslation for FakeLocal {
    fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
        *self.loads.lock().unwrap() += 1;
        *self.loaded.lock().unwrap() = None;
        if let Some(error) = self.fails_with.lock().unwrap().clone() {
            return Err(error);
        }
        *self.loaded.lock().unwrap() = Some(setup.clone());
        Ok(())
    }

    fn loaded(&self) -> Option<LocalSetup> {
        self.loaded.lock().unwrap().clone()
    }

    fn translate(&self, text: &str, _source: &str, target: &str) -> Result<String, LocalError> {
        if self.panics_for.lock().unwrap().as_deref() == Some(target) {
            panic!("a bug in the translation engine");
        }
        *self.translations.lock().unwrap() += 1;
        let delay = *self.delay.lock().unwrap();
        if let Some(delay) = delay {
            std::thread::sleep(delay);
        }
        if let Some(answer) = self.answer.lock().unwrap().clone() {
            return answer;
        }
        Ok(format!("local:{target}:{text}"))
    }
}

fn services(fake: &FakeProviders, local: Arc<FakeLocal>) -> Services {
    Services::default().with(|s| {
        s.adapters.osc = common::fake_osc::factory(false).0;
        s.translation.transport = http::loopback_only();
        s.translation.endpoints = Endpoints::all_at(&fake.url());
        s.translation.local = Arc::new(move |_| local.clone() as Arc<dyn LocalTranslation>);
        s.secret_store = common::shared_vault().system_source();
    })
}

fn start(fake: &FakeProviders, saved: Value) -> (Ui, Arc<FakeLocal>) {
    let local = Arc::new(FakeLocal::default());
    let ui = Ui::with(Setup { saved: Some(saved), services: services(fake, Arc::clone(&local)), ..Setup::default() });
    ui.ready();
    (ui, local)
}

fn refused(ui: &Ui, endpoint: &str, data: Value) -> (String, Value) {
    let answer = ui.request(endpoint, Some(data));
    assert_eq!(answer["status"], 400, "{endpoint}: {answer}");
    (error_code(&answer).to_string(), answer["result"]["data"].clone())
}

fn process_log(ui: &Ui) -> String {
    ui.flush_log();
    std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default()
}

fn openai_key() -> String {
    format!("sk-{}", "k".repeat(170))
}

// CT-30 (docs/spec/contracts.md): an accepted or a refused key stays out of the log.
#[test]
fn a_deepl_key_is_saved_only_when_deepl_accepts_it() {
    let fake = FakeProviders::start();
    let good = format!("{}:fx", "d".repeat(36));
    fake.key("/deepl-free", &good);
    let (ui, _) = start(&fake, json!({}));

    assert_eq!(refused(&ui, "/set/data/deepl_auth_key", json!("short")), ("AUTH_DEEPL_LENGTH".into(), Value::Null));
    let mark = ui.send("/set/data/deepl_auth_key", Some(json!(good)));
    let answer = ui.wait_endpoint(mark, "/set/data/deepl_auth_key");
    assert_eq!(answer["status"], 200, "{answer}");
    let engines = ui.wait_endpoint(mark, "/run/translation_engines");
    assert!(engines["result"].as_array().unwrap().contains(&json!("DeepL_API")), "{engines}");
    // The key went to the free API's translate endpoint in a header.
    let check = fake.seen_under("/deepl-free").pop().unwrap();
    assert_eq!(check.header("authorization"), Some(format!("DeepL-Auth-Key {good}").as_str()));

    // A key DeepL refuses keeps the saved one.
    let refused_key = format!("{}:fx", "x".repeat(36));
    assert_eq!(refused(&ui, "/set/data/deepl_auth_key", json!(refused_key)), ("AUTH_DEEPL_FAILED".into(), json!(good)));

    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("AUTH_KEYS", "DeepL_API"), json!(good));
    let log = process_log(&ui);
    assert!(!log.contains(&good) && !log.contains(&refused_key), "a key reached the log");
    ui.stop();
}

#[test]
fn a_provider_key_brings_its_models_and_a_model_must_be_one_it_lists() {
    let fake = FakeProviders::start();
    let key = openai_key();
    fake.key("/openai/v1", &key).models("/openai/v1", &["gpt-4o-mini", "gpt-4o", "whisper-1"]);
    let (ui, _) = start(&fake, json!({ "SELECTED_OPENAI_MODEL": "gpt-4o-mini" }));

    // The format is checked before anything is sent.
    assert_eq!(refused(&ui, "/set/data/openai_auth_key", json!("sk-short")).0, "AUTH_OPENAI_INVALID");
    assert!(fake.seen_under("/openai").is_empty());

    let mark = ui.send("/set/data/openai_auth_key", Some(json!(key)));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/openai_auth_key")["status"], 200);
    assert_eq!(ui.wait_endpoint(mark, "/run/selectable_openai_model_list")["result"], json!(["gpt-4o", "gpt-4o-mini"]));
    assert_eq!(
        ui.wait_endpoint(mark, "/run/selected_openai_model")["result"],
        "gpt-4o-mini",
        "the saved choice is kept"
    );

    assert_eq!(ui.ok("/set/data/selected_openai_model", Some(json!("gpt-4o"))), "gpt-4o");
    assert_eq!(
        refused(&ui, "/set/data/selected_openai_model", json!("whisper-1")),
        ("MODEL_OPENAI_INVALID".into(), json!("gpt-4o"))
    );

    // A key the provider refuses changes nothing.
    let other = format!("sk-{}", "z".repeat(170));
    assert_eq!(refused(&ui, "/set/data/openai_auth_key", json!(other)), ("AUTH_OPENAI_FAILED".into(), json!(key)));
    // A provider without a live client cannot choose a model.
    assert_eq!(
        refused(&ui, "/set/data/selected_groq_model", json!("llama")),
        ("MODEL_GROQ_INVALID".into(), Value::Null)
    );

    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(ui.kept_key("AUTH_KEYS", "OpenAI_API"), json!(key));
    assert_eq!(file["SELECTED_OPENAI_MODEL"], "gpt-4o");
    assert!(!process_log(&ui).contains(&key));
    ui.stop();
}

#[test]
fn lm_studio_and_ollama_are_connected_and_lost_with_their_models() {
    let fake = FakeProviders::start();
    fake.models("/lmstudio/v1", &["qwen", "llama"]).models("/ollama", &["gemma3"]);
    let (ui, _) = start(&fake, json!({}));
    assert_eq!(ui.ok("/get/data/connected_lmstudio", None), false);

    let url = fake.url_of("/lmstudio/v1");
    let mark = ui.send("/set/data/lmstudio_url", Some(json!(url)));
    let answer = ui.wait_endpoint(mark, "/set/data/lmstudio_url");
    assert_eq!(answer["result"], json!(url));
    assert_eq!(ui.wait_endpoint(mark, "/run/selectable_lmstudio_model_list")["result"], json!(["llama", "qwen"]));
    assert_eq!(ui.wait_endpoint(mark, "/run/selected_lmstudio_model")["result"], "llama");
    assert_eq!(ui.ok("/get/data/connected_lmstudio", None), true);
    assert_eq!(ui.ok("/get/data/selectable_lmstudio_model_list", None), json!(["llama", "qwen"]));
    assert_eq!(ui.ok("/set/data/selected_lmstudio_model", Some(json!("qwen"))), "qwen");

    // The server goes away: the check fails and the models are forgotten.
    fake.down("/lmstudio/v1", true);
    let mark = ui.send("/run/lmstudio_connection", None);
    let answer = ui.wait_endpoint(mark, "/run/lmstudio_connection");
    assert_eq!((error_code(&answer), &answer["result"]["data"]), ("CONNECTION_LMSTUDIO_FAILED", &json!(false)));
    assert_eq!(ui.wait_endpoint(mark, "/run/selectable_lmstudio_model_list")["result"], json!([]));
    assert_eq!(ui.wait_endpoint(mark, "/run/selected_lmstudio_model")["result"], Value::Null);
    assert_eq!(ui.ok("/get/data/connected_lmstudio", None), false);
    // A public address over plain HTTP is refused before anything is sent.
    assert_eq!(
        refused(&ui, "/set/data/lmstudio_url", json!("http://example.com/v1")).0,
        "CONNECTION_LMSTUDIO_URL_INVALID"
    );

    // Ollama: the address Python always used, until the user chooses another (core only).
    assert_eq!(ui.ok("/get/data/ollama_url", None), "http://localhost:11434");
    for public in ["http://example.com:11434", "http://100.64.0.1:11434", "ftp://192.168.1.2/"] {
        assert_eq!(
            refused(&ui, "/set/data/ollama_url", json!(public)),
            ("CONNECTION_OLLAMA_URL_INVALID".into(), json!("http://localhost:11434")),
            "{public}"
        );
    }
    let url = fake.url_of("/ollama");
    let mark = ui.send("/set/data/ollama_url", Some(json!(format!(" {url} "))));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/ollama_url")["result"], json!(url));
    assert_eq!(ui.wait_endpoint(mark, "/run/selected_ollama_model")["result"], "gemma3");
    let mark = ui.send("/run/ollama_connection", None);
    assert_eq!(ui.wait_endpoint(mark, "/run/ollama_connection")["result"], true);
    assert_eq!(ui.ok("/get/data/connected_ollama", None), true);
    // A server without a model counts as failed.
    fake.models("/ollama", &[]);
    assert_eq!(refused(&ui, "/run/ollama_connection", Value::Null), ("CONNECTION_OLLAMA_FAILED".into(), json!(false)));
    // An address where nothing answers is not saved.
    let closed = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    assert_eq!(
        refused(&ui, "/set/data/ollama_url", json!(format!("http://127.0.0.1:{closed}"))),
        ("CONNECTION_OLLAMA_URL_INVALID".into(), json!(url))
    );
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["OLLAMA_URL"], json!(url));
    ui.stop();
}

/// A new address of LM Studio or Ollama is asked apart from the live connection: where nothing
/// answers, or where a server lists no model, the request is refused and the saved address, the
/// connection, its models and the selection stay, with no notice that empties them. Only an
/// address where a server lists a model replaces the connection.
#[test]
fn a_new_server_address_replaces_the_connection_only_when_a_server_there_lists_a_model() {
    let fake = FakeProviders::start();
    fake.models("/lmstudio/v1", &["qwen", "llama"]).models("/ollama", &["gemma3"]);
    // Servers at other ports: one that answers with no model, and one to move to.
    let empty = FakeProviders::start();
    empty.models("/lmstudio/v1", &[]).models("/ollama", &[]);
    let other = FakeProviders::start();
    other.models("/ollama", &["phi4"]);
    let (ui, _) = start(&fake, json!({}));
    let closed = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();

    for (name, prefix, models, model) in
        [("lmstudio", "/lmstudio/v1", json!(["llama", "qwen"]), "llama"), ("ollama", "/ollama", json!(["gemma3"]), "gemma3")]
    {
        let url = fake.url_of(prefix);
        let set = format!("/set/data/{name}_url");
        let (list, selected) = (format!("/run/selectable_{name}_model_list"), format!("/run/selected_{name}_model"));
        let mark = ui.send(&set, Some(json!(url)));
        assert_eq!(ui.wait_endpoint(mark, &set)["result"], json!(url));
        assert_eq!(ui.wait_endpoint(mark, &selected)["result"], model);

        let code = format!("CONNECTION_{}_URL_INVALID", name.to_uppercase());
        for candidate in [format!("http://127.0.0.1:{closed}{prefix}"), empty.url_of(prefix)] {
            let mark = ui.send(&set, Some(json!(candidate)));
            let answer = ui.wait_endpoint(mark, &set);
            assert_eq!((error_code(&answer), &answer["result"]["data"]), (code.as_str(), &json!(url)), "{candidate}");
            assert_eq!(ui.on(mark, &list), Vec::<Value>::new(), "{candidate}: the models are not emptied");
            assert_eq!(ui.on(mark, &selected), Vec::<Value>::new(), "{candidate}: the selection is not emptied");
            assert_eq!(ui.ok(&format!("/get/data/connected_{name}"), None), true, "{candidate}");
            assert_eq!(ui.ok(&format!("/get/data/selectable_{name}_model_list"), None), models, "{candidate}");
            assert_eq!(ui.ok(&format!("/get/data/selected_{name}_model"), None), model, "{candidate}");
        }
    }

    // An address where a server lists a model replaces the connection.
    let other = other.url_of("/ollama");
    let mark = ui.send("/set/data/ollama_url", Some(json!(other)));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/ollama_url")["result"], json!(other));
    assert_eq!(ui.wait_endpoint(mark, "/run/selectable_ollama_model_list")["result"], json!(["phi4"]));
    assert_eq!(ui.wait_endpoint(mark, "/run/selected_ollama_model")["result"], "phi4");
    assert_eq!(ui.ok("/get/data/selectable_ollama_model_list", None), json!(["phi4"]));

    ui.ok("/run/shutdown", None);
    let saved = ui.saved();
    assert_eq!(saved["LMSTUDIO_URL"], json!(fake.url_of("/lmstudio/v1")));
    assert_eq!(saved["OLLAMA_URL"], json!(other));
    ui.stop();
}

/// A check of the saved address of LM Studio or Ollama and the saving of a new one take turns
/// (#2020). The saved address here takes connections and never answers, so its check fails when
/// the read gives up (0.2 s in the app, at least 2 s on the tests' transport,
/// `http::loopback_only`). A new address sent right behind the check was saved and connected
/// meanwhile on another worker, and the failing check then dropped that connection: the save
/// had answered success, and nothing was connected. The save now waits for the check, and the
/// connection it puts in stays.
#[test]
fn a_check_of_the_old_address_does_not_drop_the_connection_a_new_one_put_in() {
    // Never accepted: a connection is taken by the system and never answered.
    let silent = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let silent = format!("http://127.0.0.1:{}", silent.local_addr().unwrap().port());
    let fake = FakeProviders::start();
    fake.models("/lmstudio/v1", &["qwen"]).models("/ollama", &["phi4"]);
    for (name, prefix, model) in [("lmstudio", "/lmstudio/v1", "qwen"), ("ollama", "/ollama", "phi4")] {
        let (ui, _) = start(&fake, json!({ format!("{}_URL", name.to_uppercase()): format!("{silent}{prefix}") }));
        assert_eq!(ui.ready()[format!("/get/data/connected_{name}")], false, "{name}");
        let (check, save, url) = (format!("/run/{name}_connection"), format!("/set/data/{name}_url"), fake.url_of(prefix));
        let mark = ui.send(&check, None);
        ui.send(&save, Some(json!(url)));
        let checked = ui.wait_endpoint(mark, &check);
        let saved = ui.wait_endpoint(mark, &save);
        let failed = format!("CONNECTION_{}_FAILED", name.to_uppercase());
        assert_eq!((error_code(&checked), &checked["result"]["data"]), (failed.as_str(), &json!(false)), "{name}");
        assert_eq!((&saved["status"], &saved["result"]), (&json!(200), &json!(url)), "{name}");
        let answered = |endpoint: &str| ui.lines().iter().skip(mark).position(|l| l["endpoint"] == endpoint).expect("answered");
        assert!(answered(&check) < answered(&save), "{name}: the save waits for the check");
        assert_eq!(ui.ok(&format!("/get/data/connected_{name}"), None), true, "{name}: the new connection stays");
        assert_eq!(ui.ok(&format!("/get/data/selected_{name}_model"), None), model, "{name}");
        ui.ok("/run/shutdown", None);
        assert_eq!(ui.saved()[format!("{}_URL", name.to_uppercase())], json!(url), "{name}");
        ui.stop();
    }
}

/// What [`Scripted`] does with one connection.
#[derive(Clone, Copy)]
enum Step {
    /// Closes it without answering: the request fails at once.
    Close,
    /// Tells the test that it came, then waits until the test lets it go, at most `for_at_most`,
    /// and answers, or closes it without answering when `answers` is false.
    Hold { answers: bool, for_at_most: Duration },
}

/// A stand-in LM Studio and Ollama on a loopback port, which does with each connection, in the
/// order they come, the next step the test scripted, and answers when none is left. Every
/// answer lists one model, `old`: `data[].id` for LM Studio's `/models`, `models[].name` for
/// Ollama's `/api/tags`, and Ollama's root needs only the 200.
struct Scripted {
    url: String,
    steps: Arc<Mutex<VecDeque<Step>>>,
    came: mpsc::Receiver<()>,
    /// What lets each held connection go on, in the order they came.
    held: Arc<Mutex<VecDeque<mpsc::Sender<()>>>>,
    /// The connections that came.
    connections: Arc<AtomicUsize>,
}

impl Scripted {
    fn start(prefix: &str, steps: &[Step]) -> Scripted {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://127.0.0.1:{}{prefix}", listener.local_addr().unwrap().port());
        let steps = Arc::new(Mutex::new(steps.iter().copied().collect::<VecDeque<_>>()));
        let (came_tx, came) = mpsc::channel();
        let held = Arc::new(Mutex::new(VecDeque::new()));
        let (script, queue) = (Arc::clone(&steps), Arc::clone(&held));
        let connections = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&connections);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                counted.fetch_add(1, Ordering::SeqCst);
                let step = script.lock().unwrap().pop_front();
                // Queued here, as the connections come, so that they go on in that order.
                let released = matches!(step, Some(Step::Hold { .. })).then(|| {
                    let (release, released) = mpsc::channel::<()>();
                    queue.lock().unwrap().push_back(release);
                    released
                });
                let came_tx = came_tx.clone();
                std::thread::spawn(move || {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
                        head.push(byte[0]);
                    }
                    let answers = match step {
                        None => true,
                        Some(Step::Close) => false,
                        Some(Step::Hold { answers, for_at_most }) => {
                            let _ = came_tx.send(());
                            let _ = released.expect("queued when it came").recv_timeout(for_at_most);
                            answers
                        }
                    };
                    if answers {
                        let body = r#"{"data":[{"id":"old"}],"models":[{"name":"old"}]}"#;
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body.as_bytes()));
                    }
                });
            }
        });
        Scripted { url, steps, came, held, connections }
    }

    /// Scripts the next connections.
    fn then(&self, steps: &[Step]) {
        self.steps.lock().unwrap().extend(steps.iter().copied());
    }

    /// Waits until a held connection came.
    fn wait_held(&self, what: &str) {
        self.came.recv_timeout(common::TIMEOUT).unwrap_or_else(|_| panic!("{what} did not reach the server"));
    }

    /// Lets the held connection that came first go on, past any that stopped waiting.
    fn release(&self) {
        while let Some(release) = self.held.lock().unwrap().pop_front() {
            if release.send(()).is_ok() {
                return;
            }
        }
    }

    /// How many connections came.
    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// The servers that can be checked at first use, with the stand-in's models and its prefix.
const LOCAL_SERVERS: [(&str, &str, &str, &str); 2] =
    [("lmstudio", "LMStudio", "/lmstudio/v1", "qwen"), ("ollama", "Ollama", "/ollama", "phi4")];

/// A tab's engine, chosen: the request is sent, not waited for.
fn choose_engine(ui: &Ui, engine: &str) -> usize {
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!(engine);
    ui.send("/set/data/selected_translation_engines", Some(engines))
}

/// A tab that chooses LM Studio or Ollama checks the saved address first (#457), under the
/// tabs' request, not under the server's lock key. A new address saved meanwhile was connected,
/// and the check of the old one then dropped that connection and its model on failing: the save
/// had answered success, and the tab fell back as if the server could not be used (#2020, the
/// first of the two paths PR #2021 left). The check now keeps what it found only while the
/// address it asked is still the saved one. The old address here takes the check and is held
/// until the new one is saved, then closed: the order does not hang on timing.
#[test]
fn a_check_at_first_use_does_not_drop_the_connection_a_new_address_put_in() {
    let fake = FakeProviders::start();
    for (name, engine, prefix, model) in LOCAL_SERVERS {
        fake.models(prefix, &[model]);
        // The start-up check fails at once, so that the tab's choice checks the address again.
        let old = Scripted::start(prefix, &[Step::Close]);
        let (ui, _) = start(&fake, json!({ format!("{}_URL", name.to_uppercase()): old.url.clone() }));
        assert_eq!(ui.ready()[format!("/get/data/connected_{name}")], false, "{name}");
        old.then(&[Step::Hold { answers: false, for_at_most: common::TIMEOUT }]);
        let mark = choose_engine(&ui, engine);
        old.wait_held("the check at first use");
        let (save, url) = (format!("/set/data/{name}_url"), fake.url_of(prefix));
        assert_eq!(ui.ok(&save, Some(json!(url))), json!(url), "{name}: the save does not wait for the check");
        old.release();
        let chosen = ui.wait_endpoint(mark, "/set/data/selected_translation_engines");
        assert_eq!(chosen["result"]["1"], engine, "{name}: the tab keeps the server: {chosen}");
        assert_eq!(ui.ok(&format!("/get/data/connected_{name}"), None), true, "{name}: the new connection stays");
        assert_eq!(ui.ok(&format!("/get/data/selected_{name}_model"), None), model, "{name}");
        assert_eq!(ui.ok(&format!("/get/data/selectable_{name}_model_list"), None), json!([model]), "{name}");
        ui.ok("/run/shutdown", None);
        assert_eq!(ui.saved()[format!("{}_URL", name.to_uppercase())], json!(url), "{name}");
        ui.stop();
    }
}

/// A check at first use that began before a check of the same address keeps nothing when that
/// check ended first: the later answer stands. Here the server answers the check at first use
/// only after it went away for the check from the settings, which answered that it failed; the
/// check at first use must not put the connection back behind that answer.
#[test]
fn a_check_at_first_use_keeps_nothing_when_a_check_from_the_settings_ended_first() {
    let fake = FakeProviders::start();
    for (name, engine, prefix, _) in LOCAL_SERVERS {
        let server = Scripted::start(prefix, &[Step::Close]);
        let (ui, _) = start(&fake, json!({ format!("{}_URL", name.to_uppercase()): server.url.clone() }));
        assert_eq!(ui.ready()[format!("/get/data/connected_{name}")], false, "{name}");
        server.then(&[Step::Hold { answers: true, for_at_most: common::TIMEOUT }, Step::Close]);
        let mark = choose_engine(&ui, engine);
        server.wait_held("the check at first use");
        let check = format!("/run/{name}_connection");
        let failed = format!("CONNECTION_{}_FAILED", name.to_uppercase());
        assert_eq!(refused(&ui, &check, Value::Null), (failed, json!(false)), "{name}");
        server.release();
        let chosen = ui.wait_endpoint(mark, "/set/data/selected_translation_engines");
        assert_eq!(chosen["result"]["1"], "CTranslate2", "{name}: the tab falls back as the check said: {chosen}");
        assert_eq!(ui.ok(&format!("/get/data/connected_{name}"), None), false, "{name}: the connection stays dropped");
        assert_eq!(ui.ok(&format!("/get/data/selected_{name}_model"), None), Value::Null, "{name}");
        ui.stop();
    }
}

/// A tab that chooses an engine whose key was saved but not checked at start-up checks the key
/// first (#457), under the tabs' request, not under the key's lock key. A delete of the key
/// meanwhile then lost: the check kept the session it had made with the deleted key, offered the
/// engine again and kept the tab on it, which then sent its translations with that key (RV-03 (1)
/// in `docs/spec/atomicity.md`, #2054). The check now keeps what it found only while the key it
/// used is still the saved one. Groq's address here holds the check until the key is deleted.
#[test]
fn a_check_at_first_use_does_not_bring_back_a_key_deleted_meanwhile() {
    let fake = FakeProviders::start();
    let groq = Scripted::start("/groq/v1", &[Step::Hold { answers: true, for_at_most: common::TIMEOUT }]);
    let key = format!("gsk{}", "q".repeat(40));
    let mut services = services(&fake, Arc::new(FakeLocal::default()));
    services.translation.endpoints.groq = groq.url.clone();
    let ui = Ui::with(Setup { saved: Some(json!({ "AUTH_KEYS": { "Groq_API": key } })), services, ..Setup::default() });
    let offered = ui.ready()["/get/data/selectable_translation_engines"].clone();
    assert!(offered.as_array().unwrap().contains(&json!("Groq_API")), "{offered}");
    let mark = choose_engine(&ui, "Groq_API");
    groq.wait_held("the check at first use");
    assert_eq!(ui.ok("/delete/data/groq_auth_key", None), Value::Null, "the delete does not wait for the check");
    groq.release();
    let chosen = ui.wait_endpoint(mark, "/set/data/selected_translation_engines");
    assert_eq!(chosen["result"]["1"], "CTranslate2", "the tab falls back: {chosen}");
    let offered = ui.ok("/get/data/selectable_translation_engines", None);
    assert!(!offered.as_array().unwrap().contains(&json!("Groq_API")), "the deleted key's engine came back: {offered}");
    assert_eq!(ui.ok("/get/data/selectable_groq_model_list", None), json!([]), "the check's models came back");
    assert_eq!(ui.ok("/get/data/selected_groq_model", None), Value::Null);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("AUTH_KEYS", "Groq_API"), Value::Null);
    ui.stop();
}

/// Two checks of an engine at first use can run at once: the tab's that chose it, and a message's
/// that needs it before that one ended. The tab's kept its session, the key was deleted, and the
/// message's check, which then found its key gone, answered that the engine was ready because a
/// session was there: the delete had kept the session made with the deleted key, and the message
/// sent its translation with that key (#2054). The delete now drops the session with the key.
/// Groq's address here holds both checks, the tab's until the test lets it go, then the
/// message's until the key is deleted; nothing may reach Groq after them.
#[test]
fn a_message_s_check_does_not_send_with_a_key_deleted_after_another_check_kept_it() {
    let fake = FakeProviders::start();
    let hold = Step::Hold { answers: true, for_at_most: common::TIMEOUT };
    let groq = Scripted::start("/groq/v1", &[hold, hold]);
    let key = format!("gsk{}", "q".repeat(40));
    let mut services = services(&fake, Arc::new(FakeLocal::default()));
    services.translation.endpoints.groq = groq.url.clone();
    let ui = Ui::with(Setup { saved: Some(json!({ "AUTH_KEYS": { "Groq_API": key } })), services, ..Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    let chosen = choose_engine(&ui, "Groq_API");
    groq.wait_held("the tab's check");
    let sent = ui.send("/run/send_message_box", Some(json!({ "id": "m1", "message": "hello" })));
    groq.wait_held("the message's check");
    groq.release();
    assert_eq!(ui.wait_endpoint(chosen, "/set/data/selected_translation_engines")["result"]["1"], "Groq_API");
    assert_eq!(ui.ok("/delete/data/groq_auth_key", None), Value::Null);
    groq.release();
    ui.wait_endpoint(sent, "/run/send_message_box");
    assert_eq!(groq.connections(), 2, "a translation went to Groq with the deleted key");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("AUTH_KEYS", "Groq_API"), Value::Null);
    ui.stop();
}

/// Reading the model list of LM Studio or Ollama asks the live connection, and the model choice
/// takes the list it gave as recent for 30 s. The read ran apart from a save of a new address, so
/// the list of the old server, asked before the save and given after it, stood for the new one's,
/// and a model of the new server was refused (the second path PR #2021 left). The read now takes
/// turns with the save. The old server holds the read until the save answered, or for 0.5 s
/// when the save waits for the read, within the 2 s the tests' transport waits for an answer.
#[test]
fn a_model_list_read_of_the_old_server_does_not_stand_for_a_new_one() {
    let fake = FakeProviders::start();
    for (name, _, prefix, model) in LOCAL_SERVERS {
        fake.models(prefix, &[model]);
        let old = Scripted::start(prefix, &[]);
        let (ui, _) = start(&fake, json!({ format!("{}_URL", name.to_uppercase()): old.url.clone() }));
        assert_eq!(ui.ready()[format!("/get/data/selected_{name}_model")], "old", "{name}");
        old.then(&[Step::Hold { answers: true, for_at_most: Duration::from_millis(500) }]);
        let list = format!("/get/data/selectable_{name}_model_list");
        let mark = ui.send(&list, None);
        old.wait_held("the model list's read");
        let (save, url) = (format!("/set/data/{name}_url"), fake.url_of(prefix));
        ui.send(&save, Some(json!(url)));
        assert_eq!(ui.wait_endpoint(mark, &save)["result"], json!(url), "{name}");
        old.release();
        assert_eq!(ui.wait_endpoint(mark, &list)["result"], json!(["old"]), "{name}");
        let answered = |endpoint: &str| ui.lines().iter().skip(mark).position(|l| l["endpoint"] == endpoint).expect("answered");
        assert!(answered(&list) < answered(&save), "{name}: the save waits for the read");
        assert_eq!(ui.ok(&format!("/set/data/selected_{name}_model"), Some(json!(model))), model, "{name}: the new server's model");
        ui.stop();
    }
}

#[test]
fn a_saved_ollama_url_is_checked_at_start_up_and_a_public_one_is_dropped() {
    let fake = FakeProviders::start();
    fake.models("/ollama", &["qwen"]);
    let (ui, _) = start(&fake, json!({ "OLLAMA_URL": fake.url_of("/ollama"), "SELECTED_OLLAMA_MODEL": "qwen" }));
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/connected_ollama"], true);
    assert_eq!(snapshot["/get/data/selected_ollama_model"], "qwen");
    ui.stop();

    // Plain HTTP to a public host is not kept from a hand-edited file, and the UI is told.
    let (ui, _) = start(&fake, json!({ "OLLAMA_URL": "http://ollama.example.com:11434" }));
    assert_eq!(ui.ready()["/get/data/ollama_url"], "");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["OLLAMA_URL"], "");
    ui.stop();
}

/// Start-up checks LM Studio and Ollama at the saved address without the server's lock key and
/// keeps what it found as it comes. A new address saved while it asked the old one was connected,
/// and start-up then put the old server's connection back under the new address (RV-14 in
/// `docs/spec/atomicity.md`, #2056). The save now waits for start-up to end. The old server holds
/// start-up's check here; the save is not answered while it holds, and then runs after start-up.
/// A read of the model list sent after the save takes its turn after it: it answers the new
/// server's list, not the empty one of the connection start-up had not put in yet. The 0.5 s
/// given to the save before letting the check go only decides whether a save or a read that does
/// not wait would be caught; one that waits is never answered meanwhile. Both stay within the 2 s
/// the tests' transport waits for an answer.
#[test]
fn a_new_address_saved_during_start_up_waits_for_it_and_stands() {
    let fake = FakeProviders::start();
    for (name, engine, prefix, model) in LOCAL_SERVERS {
        fake.models(prefix, &[model]);
        let old = Scripted::start(prefix, &[Step::Hold { answers: true, for_at_most: common::TIMEOUT }]);
        let local = Arc::new(FakeLocal::default());
        let saved = json!({ format!("{}_URL", name.to_uppercase()): old.url.clone() });
        let ui = Ui::with(Setup { saved: Some(saved), services: services(&fake, local), ..Setup::default() });
        old.wait_held("start-up's check");
        let (save, url) = (format!("/set/data/{name}_url"), fake.url_of(prefix));
        let mark = ui.send(&save, Some(json!(url)));
        let list = format!("/get/data/selectable_{name}_model_list");
        ui.send(&list, None);
        std::thread::sleep(Duration::from_millis(500));
        assert!(ui.on(mark, &save).is_empty(), "{name}: the save ran during start-up: {:?}", ui.on(mark, &save));
        assert!(ui.on(mark, &list).is_empty(), "{name}: the read went before the save: {:?}", ui.on(mark, &list));
        old.release();
        ui.ready();
        let answer = ui.wait_endpoint(mark, &save);
        assert_eq!(answer["result"], json!(url), "{name}: {answer}");
        assert_eq!(ui.wait_endpoint(mark, &list)["result"], json!([model]), "{name}: the read after the save");
        assert_eq!(ui.ok(&format!("/get/data/connected_{name}"), None), true, "{name}");
        assert_eq!(ui.ok(&list, None), json!([model]), "{name}: the new server's models");
        assert_eq!(ui.ok(&format!("/get/data/selected_{name}_model"), None), model, "{name}");
        let offered = ui.ok("/get/data/selectable_translation_engines", None);
        assert!(offered.as_array().unwrap().contains(&json!(engine)), "{name}: {offered}");
        ui.ok("/run/shutdown", None);
        assert_eq!(ui.saved()[format!("{}_URL", name.to_uppercase())], json!(url), "{name}");
        ui.stop();
    }
}

/// The URLs the HTTP client cannot read as written (PR #2015): brackets around a host that is not
/// IPv6, and text after `]` without `:`. They are refused when saved, before the server is asked,
/// so the saved URL and the live connection stay. The forms name the stand-in's own address and
/// port, so that the refusal is the rule's, not an absent server's. A saved one is dropped at
/// start-up like any URL that fails the check, and the UI is told.
#[test]
fn a_url_the_client_cannot_read_is_refused_when_saved_and_the_connection_stays() {
    let fake = FakeProviders::start();
    fake.models("/ollama", &["gemma3"]);
    let (ui, _) = start(&fake, json!({}));
    let url = fake.url_of("/ollama");
    let mark = ui.send("/set/data/ollama_url", Some(json!(url)));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/ollama_url")["result"], json!(url));
    assert_eq!(ui.wait_endpoint(mark, "/run/selected_ollama_model")["result"], "gemma3");
    let port = url.trim_start_matches("http://127.0.0.1:").trim_end_matches("/ollama").to_string();

    let unreadable = [
        format!("http://[127.0.0.1]:{port}/ollama"),
        format!("http://[::1]{port}/ollama"),
        "http://[::1]x/ollama".to_string(),
        format!("https://[example.com]:{port}/ollama"),
        format!("http://127.0.0.1:{port}/ollama#"),
        format!("http://127.0.0.1:{port}/ollama\u{7f}"),
        format!("http://127.0.0.1:{port}/\u{80}ollama"),
        format!("http://\u{212a}.local:{port}/ollama"),
    ];
    let compatible = ui.ok("/get/data/openai_compatible_url", None);
    for bad in &unreadable {
        assert_eq!(
            refused(&ui, "/set/data/ollama_url", json!(bad)),
            ("CONNECTION_OLLAMA_URL_INVALID".into(), json!(url)),
            "{bad}"
        );
        assert_eq!(ui.ok("/get/data/connected_ollama", None), true, "{bad}");
        assert_eq!(ui.ok("/get/data/selected_ollama_model", None), "gemma3", "{bad}");
        let shape = refused(&ui, "/set/data/openai_compatible_auth_key_and_url", json!({ "url": bad, "auth_key": null }));
        assert_eq!(shape, ("CONNECTION_OPENAI_COMPATIBLE_URL_INVALID".into(), compatible.clone()), "{bad}");
    }
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["OLLAMA_URL"], json!(url));
    ui.stop();

    // One saved before the check refused it is emptied at the start, and the user is asked to set
    // it again: a bracket form, and an empty fragment, which Python saved as well.
    for saved in [&unreadable[0], &unreadable[4]] {
        let (ui, _) = start(&fake, json!({ "OLLAMA_URL": saved }));
        assert_eq!(ui.ready()["/get/data/ollama_url"], "", "{saved}");
        let notice = ui.wait_endpoint(0, "/set/data/ollama_url");
        assert_eq!((notice["status"].clone(), error_code(&notice)), (json!(400), "CONNECTION_OLLAMA_URL_INVALID"), "{saved}");
        ui.ok("/run/shutdown", None);
        assert_eq!(ui.saved()["OLLAMA_URL"], "", "{saved}");
        ui.stop();
    }
}

#[test]
fn a_google_cloud_key_is_saved_only_when_google_accepts_it() {
    let fake = FakeProviders::start();
    let key = format!("AIza{}", "g".repeat(35));
    fake.key("/google-cloud", &key);
    let (ui, _) = start(&fake, json!({}));

    for bad in ["", "  ", "two words"] {
        assert_eq!(refused(&ui, "/set/data/google_cloud_auth_key", json!(bad)), ("AUTH_GOOGLE_CLOUD_INVALID".into(), Value::Null));
    }
    assert!(fake.seen_under("/google-cloud").is_empty(), "nothing is sent for a malformed key");
    let mark = ui.send("/set/data/google_cloud_auth_key", Some(json!(format!(" {key} "))));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/google_cloud_auth_key")["result"], json!(key));
    let engines = ui.wait_endpoint(mark, "/run/translation_engines");
    assert!(engines["result"].as_array().unwrap().contains(&json!("Google_Cloud_API")), "{engines}");
    let check = fake.seen_under("/google-cloud").pop().unwrap();
    assert_eq!(check.header("x-goog-api-key"), Some(key.as_str()));
    assert!(!check.path.contains(&key), "the key is not in the URL");

    let other = format!("AIza{}", "x".repeat(35));
    assert_eq!(refused(&ui, "/set/data/google_cloud_auth_key", json!(other)), ("AUTH_GOOGLE_CLOUD_FAILED".into(), json!(key)));
    assert_eq!(ui.ok("/get/data/google_cloud_auth_key", None), json!(key));

    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("AUTH_KEYS", "Google_Cloud_API"), json!(key));
    let log = process_log(&ui);
    assert!(!log.contains(&key) && !log.contains(&other), "a key reached the log");
    ui.stop();

    // At the next start the saved key keeps the engine selectable (no tab uses it, so it is not
    // contacted, #457); deleting it takes the engine away.
    let (ui, _) = start(&fake, json!({ "AUTH_KEYS": { "Google_Cloud_API": key } }));
    let snapshot = ui.ready();
    assert!(snapshot["/get/data/selectable_translation_engines"].as_array().unwrap().contains(&json!("Google_Cloud_API")));
    assert_eq!(ui.ok("/delete/data/google_cloud_auth_key", None), Value::Null);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("AUTH_KEYS", "Google_Cloud_API"), Value::Null);
    ui.stop();
}

#[test]
fn papago_needs_the_client_id_before_the_secret_and_checks_them_together() {
    let fake = FakeProviders::start();
    fake.key("/papago", "client-1:secret-1");
    let (ui, _) = start(&fake, json!({}));

    // No Client ID yet: the secret cannot be checked.
    assert_eq!(refused(&ui, "/set/data/papago_auth_key", json!("secret-1")), ("AUTH_PAPAGO_INVALID".into(), Value::Null));
    assert_eq!(refused(&ui, "/set/data/papago_client_id", json!(" ")), ("AUTH_PAPAGO_INVALID".into(), json!("")));
    assert_eq!(ui.ok("/set/data/papago_client_id", Some(json!(" client-1 "))), "client-1");
    assert_eq!(refused(&ui, "/set/data/papago_auth_key", json!("wrong")), ("AUTH_PAPAGO_FAILED".into(), Value::Null));

    let mark = ui.send("/set/data/papago_auth_key", Some(json!("secret-1")));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/papago_auth_key")["result"], "secret-1");
    let engines = ui.wait_endpoint(mark, "/run/translation_engines");
    assert!(engines["result"].as_array().unwrap().contains(&json!("Papago_API")), "{engines}");
    // The check translates nothing.
    assert_eq!(fake.seen_under("/papago").pop().unwrap().body["text"], "");

    // A new Client ID needs the secret again.
    assert_eq!(
        refused(&ui, "/set/data/papago_client_id", json!("client-2")),
        ("CREDENTIAL_REENTRY_REQUIRED".into(), json!("client-1"))
    );
    assert_eq!(ui.ok("/delete/data/papago_auth_key", None), Value::Null);
    assert_eq!(ui.ok("/set/data/papago_client_id", Some(json!("client-2"))), "client-2");

    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    // The Client ID is half of the Papago credentials: kept in the key store, not in config.json.
    assert!(file.get("PAPAGO_CLIENT_ID").is_none());
    let store = ui.backend.core().config().secret_store();
    assert_eq!(store.read("PAPAGO_CLIENT_ID").expect("the store answers").as_deref(), Some("client-2"));
    assert_eq!(ui.kept_key("AUTH_KEYS", "Papago_API"), Value::Null);
    let log = process_log(&ui);
    assert!(!log.contains("secret-1") && !log.contains("client-1"), "a credential reached the log");
    ui.stop();
}

#[test]
fn the_compatible_endpoint_checks_its_url_and_key_together() {
    let fake = FakeProviders::start();
    fake.key("/compatible/v1", "c-key").models("/compatible/v1", &["mistral", "bge-rerank"]);
    let (ui, _) = start(&fake, json!({}));
    let url = fake.url_of("/compatible/v1");

    let shape = refused(&ui, "/set/data/openai_compatible_auth_key_and_url", json!({ "url": url }));
    assert_eq!(shape.0, "AUTH_OPENAI_COMPATIBLE_FAILED");
    let bad_url = refused(
        &ui,
        "/set/data/openai_compatible_auth_key_and_url",
        json!({ "url": "http://example.com/v1", "auth_key": "c-key" }),
    );
    assert_eq!(bad_url, ("CONNECTION_OPENAI_COMPATIBLE_URL_INVALID".into(), json!("https://api.openai.com/v1")));
    let wrong =
        refused(&ui, "/set/data/openai_compatible_auth_key_and_url", json!({ "url": url, "auth_key": "wrong" }));
    assert_eq!(wrong, ("AUTH_OPENAI_COMPATIBLE_FAILED".into(), Value::Null));

    let mark = ui.send(
        "/set/data/openai_compatible_auth_key_and_url",
        Some(json!({ "url": format!(" {url} "), "auth_key": " c-key " })),
    );
    let answer = ui.wait_endpoint(mark, "/set/data/openai_compatible_auth_key_and_url");
    assert_eq!(answer["result"], json!({ "url": url, "auth_key": "c-key" }));
    assert_eq!(ui.wait_endpoint(mark, "/run/selectable_openai_compatible_model_list")["result"], json!(["mistral"]));
    assert_eq!(ui.ok("/set/data/selected_openai_compatible_model", Some(json!("mistral"))), "mistral");

    // A key alone goes to the saved URL; an empty one is refused before sending.
    assert_eq!(refused(&ui, "/set/data/openai_compatible_auth_key", json!("  ")).0, "AUTH_OPENAI_COMPATIBLE_INVALID");
    assert_eq!(ui.ok("/set/data/openai_compatible_auth_key", Some(json!("c-key"))), "c-key");

    // No key: the URL is saved and the key, its models and the engine go.
    let mark = ui.send("/set/data/openai_compatible_auth_key_and_url", Some(json!({ "url": url, "auth_key": null })));
    assert_eq!(
        ui.wait_endpoint(mark, "/set/data/openai_compatible_auth_key_and_url")["result"],
        json!({ "url": url, "auth_key": null })
    );
    assert_eq!(ui.wait_endpoint(mark, "/run/selectable_openai_compatible_model_list")["result"], json!([]));
    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(file["OPENAI_COMPATIBLE_URL"], json!(url));
    assert_eq!(ui.kept_key("AUTH_KEYS", "OpenAI_Compatible"), Value::Null);
    ui.stop();
}

#[test]
fn start_up_checks_each_saved_key_a_tab_uses_and_keeps_the_ones_it_cannot_confirm() {
    let fake = FakeProviders::start();
    let gemini = "g".repeat(39);
    fake.key("/gemini", &gemini).models("/gemini", &["gemini-2.5-flash", "gemini-2.5-pro"]);
    fake.models("/lmstudio/v1", &["local-model"]);
    let groq = format!("gsk{}", "q".repeat(40));
    let saved = json!({
        "AUTH_KEYS": { "Gemini_API": gemini, "Groq_API": groq },
        "SELECTED_TRANSLATION_ENGINES": { "1": "CTranslate2", "2": "Gemini_API", "3": "Groq_API" },
        "SELECTED_GEMINI_MODEL": "gemini-2.5-pro",
        "SELECTED_GROQ_MODEL": "llama-3.3-70b",
        "LMSTUDIO_URL": fake.url_of("/lmstudio/v1"),
    });
    let (ui, _) = start(&fake, saved);
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selectable_gemini_model_list"], json!(["gemini-2.5-flash", "gemini-2.5-pro"]));
    assert_eq!(snapshot["/get/data/selected_gemini_model"], "gemini-2.5-pro");
    assert_eq!(snapshot["/get/data/connected_lmstudio"], true);
    assert_eq!(snapshot["/get/data/selected_lmstudio_model"], "local-model");
    // Groq refused the key (the stand-in knows no key): it stays, and so does its model.
    assert_eq!(snapshot["/get/data/selected_groq_model"], "llama-3.3-70b");
    let offered = snapshot["/get/data/selectable_translation_engines"].as_array().unwrap().clone();
    assert!(offered.contains(&json!("Gemini_API")) && offered.contains(&json!("LMStudio")), "{offered:?}");
    assert!(!offered.contains(&json!("Groq_API")) && !offered.contains(&json!("Google")), "{offered:?}");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("AUTH_KEYS", "Groq_API"), json!(groq));
    assert!(!process_log(&ui).contains(&gemini));
    ui.stop();
}

// CT-14 (docs/spec/contracts.md): a saved key alone contacts no service; a chosen engine is contacted.
#[test]
fn start_up_contacts_no_engine_that_no_tab_uses_and_checks_one_when_it_is_selected() {
    // #457: a saved key alone does not send anything at start-up.
    let fake = FakeProviders::start();
    let gemini = "g".repeat(39);
    fake.key("/gemini", &gemini).models("/gemini", &["gemini-2.5-flash", "gemini-2.5-pro"]);
    let groq = format!("gsk{}", "q".repeat(40));
    let saved = json!({
        "AUTH_KEYS": { "Gemini_API": gemini, "Groq_API": groq },
        "SELECTED_GEMINI_MODEL": "gemini-2.5-pro",
    });
    let (ui, _) = start(&fake, saved);
    let snapshot = ui.ready();
    assert!(fake.seen_under("/gemini").is_empty() && fake.seen_under("/groq").is_empty(), "an unused engine was contacted");
    let offered = snapshot["/get/data/selectable_translation_engines"].as_array().unwrap().clone();
    assert!(offered.contains(&json!("Gemini_API")) && offered.contains(&json!("Groq_API")), "{offered:?}");
    assert_eq!(snapshot["/get/data/selectable_gemini_model_list"], json!([]));

    // Selected: checked now, with its models.
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Gemini_API");
    let mark = ui.send("/set/data/selected_translation_engines", Some(engines.clone()));
    assert_eq!(ui.wait_endpoint(mark, "/set/data/selected_translation_engines")["result"]["1"], "Gemini_API");
    assert_eq!(ui.wait_endpoint(mark, "/run/selectable_gemini_model_list")["result"], json!(["gemini-2.5-flash", "gemini-2.5-pro"]));
    assert_eq!(ui.ok("/get/data/selected_gemini_model", None), "gemini-2.5-pro");
    assert!(!fake.seen_under("/gemini").is_empty());

    // A key the service refuses: the engine is no longer offered, and the tab falls back.
    engines["1"] = json!("Groq_API");
    assert_eq!(ui.ok("/set/data/selected_translation_engines", Some(engines))["1"], "CTranslate2");
    let offered = ui.ok("/get/data/selectable_translation_engines", None);
    assert!(!offered.as_array().unwrap().contains(&json!("Groq_API")), "{offered}");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("AUTH_KEYS", "Groq_API"), json!(groq), "the key is kept");
    ui.stop();
}

#[test]
fn the_web_translators_no_build_can_run_are_not_engines() {    // Upstream VRCT's Google, Bing and Papago module is licensed for the official VRCT only.
    let fake = FakeProviders::start();
    let (ui, _) = start(&fake, json!({ "SELECTED_TRANSLATION_ENGINES": { "1": "Google", "2": "Papago", "3": "CTranslate2" } }));
    let snapshot = ui.ready();
    // A tab saved with one of them reads as the default engine.
    assert_eq!(snapshot["/get/data/selected_translation_engines"], json!({ "1": "CTranslate2", "2": "CTranslate2", "3": "CTranslate2" }));
    let offered = snapshot["/get/data/selectable_translation_engines"].as_array().unwrap().clone();
    for web in ["Google", "Bing", "Papago"] {
        assert!(!offered.contains(&json!(web)), "{offered:?}");
    }
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["SELECTED_TRANSLATION_ENGINES"]["1"], "CTranslate2");
    ui.stop();
}

#[test]
fn a_non_commercial_weight_needs_the_users_confirmation() {
    let fake = FakeProviders::start();
    let (ui, _) = start(&fake, json!({}));
    let nllb = "nllb-200-distilled-600M-ct2-int8";
    assert_eq!(
        refused(&ui, "/set/data/selected_ctranslate2_weight_type", json!(nllb)),
        (
            "WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED".into(),
            json!({ "weight_type": nllb, "selected": "m2m100_418M-ct2-int8" })
        )
    );
    let accepted = json!({ "weight_type": nllb, "accept_non_commercial_license": true });
    assert_eq!(ui.ok("/set/data/selected_ctranslate2_weight_type", Some(accepted)), nllb);
    // Keeping the selected one needs no confirmation.
    assert_eq!(ui.ok("/set/data/selected_ctranslate2_weight_type", Some(json!(nllb))), nllb);
    assert_eq!(
        ui.ok("/set/data/selected_ctranslate2_weight_type", Some(json!("m2m100_1.2B-ct2-int8"))),
        "m2m100_1.2B-ct2-int8"
    );
    assert_eq!(ui.request("/set/data/selected_ctranslate2_weight_type", Some(json!("unknown")))["status"], 500);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["CTRANSLATE2_LICENSE_NOTICE_SHOWN"], true);
    ui.stop();
}

#[test]
fn turning_translation_on_loads_the_local_model_or_says_why_it_cannot() {
    let fake = FakeProviders::start();
    let (ui, local) = start(&fake, json!({}));

    *local.fails_with.lock().unwrap() = Some(LocalError::Missing);
    assert_eq!(
        refused(&ui, "/set/enable/translation", Value::Null),
        ("TRANSLATION_MODEL_MISSING".into(), json!(false))
    );
    *local.fails_with.lock().unwrap() = Some(LocalError::LoadFailed);
    assert_eq!(
        refused(&ui, "/set/enable/translation", Value::Null),
        ("TRANSLATION_MODEL_LOAD_FAILED".into(), json!(false))
    );

    *local.fails_with.lock().unwrap() = Some(LocalError::OutOfMemory("CUDA out of memory".into()));
    let mark = ui.send("/set/enable/translation", None);
    assert_eq!(ui.wait_endpoint(mark, "/set/enable/translation")["result"], false);
    let vram = ui.wait_endpoint(mark, "/run/error_translation_enable_vram_overflow");
    assert_eq!((vram["status"].as_u64(), error_code(&vram)), (Some(400), "TRANSLATION_VRAM_ENABLE"));
    assert_eq!(error_code(&ui.wait_endpoint(mark, "/run/enable_translation")), "TRANSLATION_DISABLED_VRAM");

    *local.fails_with.lock().unwrap() = None;
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    let loads = *local.loads.lock().unwrap();
    assert_eq!(local.loaded().unwrap().weight, "m2m100_418M-ct2-int8");
    // Off and on again with the same settings: no new load.
    assert_eq!(ui.ok("/set/disable/translation", None), false);
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    assert_eq!(*local.loads.lock().unwrap(), loads);
    ui.stop();
}

#[test]
fn a_translation_thread_that_ends_abnormally_fails_that_message_and_keeps_translation_on() {
    // #394: with several targets, a thread that panicked was taken for the GPU running out of
    // memory, and translation was turned off.
    let fake = FakeProviders::start();
    let (ui, local) = start(&fake, json!({}));
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    let mut target = ui.ok("/get/data/selected_target_languages", None);
    target["1"]["2"] = json!({ "language": "Korean", "country": "South Korea", "enable": true });
    ui.ok("/set/data/selected_target_languages", Some(target));
    let first = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "hello" })));
    let codes: Vec<String> = first["translations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["message"].as_str().unwrap().split(':').nth(1).unwrap_or("").to_string())
        .collect();
    assert_eq!(codes.len(), 2, "{first}");

    // The second destination's engine panics.
    *local.panics_for.lock().unwrap() = Some(codes[1].clone());
    let mark = ui.lines().len();
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m2", "message": "hello" })));
    assert_eq!(answer["translations"][0]["message"], format!("local:{}:hello", codes[0]));
    assert_eq!(answer["translations"][1]["message"], "hello", "that destination gets the original text");
    // Reported as a failed translation of this message, not as the GPU's memory.
    assert_eq!(error_code(&ui.wait_endpoint(mark, "/run/error_translation_engine")), "TRANSLATION_ENGINE_LIMIT");
    assert!(ui.on(mark, "/run/error_translation_chat_vram_overflow").is_empty());
    assert!(ui.on(mark, "/run/enable_translation").is_empty());

    // Translation stayed on: the next message translates again.
    *local.panics_for.lock().unwrap() = None;
    let again = ui.ok("/run/send_message_box", Some(json!({ "id": "m3", "message": "hello" })));
    assert_eq!(again["translations"][1]["message"], format!("local:{}:hello", codes[1]));
    ui.stop();
}

#[test]
fn a_connected_provider_turns_translation_on_without_the_local_model() {
    let fake = FakeProviders::start();
    let key = format!("{}:fx", "d".repeat(36));
    fake.key("/deepl-free", &key);
    let (ui, local) = start(&fake, json!({ "AUTH_KEYS": { "DeepL_API": key } }));
    *local.fails_with.lock().unwrap() = Some(LocalError::Missing);
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    assert_eq!(ui.ok("/set/data/selected_translation_engines", Some(engines))["1"], "DeepL_API");
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    assert_eq!(*local.loads.lock().unwrap(), 0);
    ui.stop();
}

/// DeepL selected and translation on, with the local model loaded behind it.
fn deepl_with_local_behind(fake: &FakeProviders) -> (Ui, Arc<FakeLocal>) {
    let key = format!("{}:fx", "d".repeat(36));
    fake.key("/deepl-free", &key);
    let (ui, local) = start(fake, json!({ "AUTH_KEYS": { "DeepL_API": key } }));
    // The local model loads with translation on its own engine.
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    let setup = local.loaded().expect("the local model is loaded");
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    assert_eq!(ui.ok("/set/data/selected_translation_engines", Some(engines))["1"], "DeepL_API");
    *local.loaded.lock().unwrap() = Some(setup);
    (ui, local)
}

#[test]
fn the_fallback_waits_for_a_loaded_model_only() {
    // [`test_model_translate_fallback_no_wait.py`].
    //
    // [`test_model_translate_fallback_no_wait.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_model_translate_fallback_no_wait.py
    let fake = FakeProviders::start();
    let (ui, local) = deepl_with_local_behind(&fake);
    // A refusal DeepL does not try again, so that only the local model's waits are timed (a
    // retried failure would add the DeepL SDK's one-second backoff).
    fake.fail("/deepl-free", 400);
    *local.answer.lock().unwrap() = Some(Err(LocalError::Failed));

    // A loaded model that fails is tried 20 times, 100 ms apart.
    let started = std::time::Instant::now();
    let mark = ui.lines().len();
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "hello" })));
    assert!(started.elapsed() >= std::time::Duration::from_millis(1900), "{:?}", started.elapsed());
    assert_eq!(*local.translations.lock().unwrap(), 20);
    assert_eq!(answer["translations"][0]["message"], "hello", "the original goes out");
    assert_eq!(error_code(&ui.wait_endpoint(mark, "/run/error_translation_engine")), "TRANSLATION_ENGINE_LIMIT");

    // Without a loaded model there is nothing to wait for: one look, no sleep.
    *local.loaded.lock().unwrap() = None;
    *local.translations.lock().unwrap() = 0;
    let started = std::time::Instant::now();
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m2", "message": "hello again" })));
    assert!(started.elapsed() < std::time::Duration::from_millis(1500), "{:?}", started.elapsed());
    assert_eq!(*local.translations.lock().unwrap(), 0, "a model that is not there is not asked");
    assert_eq!(answer["translations"][0]["message"], "hello again");
    ui.stop();
}

#[test]
fn a_language_no_engine_has_is_sent_as_it_is_without_a_failure() {
    // [`test_model_get_translate_unsupported_language.py`], [`test_translation_unsupported_language.py`].
    //
    // [`test_model_get_translate_unsupported_language.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_model_get_translate_unsupported_language.py
    // [`test_translation_unsupported_language.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_translation_unsupported_language.py
    let fake = FakeProviders::start();
    let (ui, local) = deepl_with_local_behind(&fake);
    // DeepL has no Arabic.
    let mut your = ui.ok("/get/data/selected_your_languages", None);
    your["1"]["1"]["language"] = json!("Arabic");
    your["1"]["1"]["country"] = json!("Egypt");
    assert_eq!(ui.ok("/set/data/selected_your_languages", Some(your))["1"]["1"]["language"], "Arabic");
    let before = fake.seen_under("/deepl-free/v2/translate").len();

    // The local model translates what DeepL cannot: a translation, not a failure.
    let mark = ui.lines().len();
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "مرحبا" })));
    assert!(answer["translations"][0]["message"].as_str().unwrap().starts_with("local:"), "{answer}");
    assert_eq!(fake.seen_under("/deepl-free/v2/translate").len(), before, "DeepL is not asked");

    // Neither has the pair: the original goes out, and nothing failed.
    *local.answer.lock().unwrap() = Some(Err(LocalError::Unsupported));
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m2", "message": "مرحبا" })));
    assert_eq!(answer["translations"][0]["message"], "مرحبا");
    // An empty translation is a failure like any other.
    *local.answer.lock().unwrap() = Some(Ok("  ".into()));
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m3", "message": "مرحبا بكم" })));
    assert_eq!(answer["translations"][0]["message"], "مرحبا بكم");
    let engine_errors = ui.on(mark, "/run/error_translation_engine");
    assert_eq!(engine_errors.len(), 1, "only the empty translation failed: {engine_errors:?}");
    assert!(ui.on(mark, "/run/selected_translation_engines").len() <= 1);
    ui.stop();
}

#[test]
fn swapping_exchanges_the_first_languages_of_the_tab_only() {
    // `swapYourLanguageAndTargetLanguage`: the own language and the first target change places in
    // the selected tab; the other targets and the other tabs stay, and both lists come back.
    let fake = FakeProviders::start();
    let (ui, _local) = deepl_with_local_behind(&fake);
    let mut your = ui.ok("/get/data/selected_your_languages", None);
    your["1"]["1"] = json!({ "language": "Japanese", "country": "Japan", "enable": true });
    ui.ok("/set/data/selected_your_languages", Some(your));
    let mut target = ui.ok("/get/data/selected_target_languages", None);
    target["1"]["1"] = json!({ "language": "English", "country": "United States", "enable": true });
    target["1"]["2"] = json!({ "language": "Korean", "country": "South Korea", "enable": true });
    ui.ok("/set/data/selected_target_languages", Some(target));
    let (your_before, target_before) = (ui.ok("/get/data/selected_your_languages", None), ui.ok("/get/data/selected_target_languages", None));

    let swapped = ui.ok("/run/swap_your_language_and_target_language", None);
    assert_eq!(swapped["your"]["1"]["1"], target_before["1"]["1"]);
    assert_eq!(swapped["target"]["1"]["1"], your_before["1"]["1"]);
    assert_eq!(swapped["target"]["1"]["2"], target_before["1"]["2"], "the other targets stay");
    for tab in ["2", "3"] {
        assert_eq!((&swapped["your"][tab], &swapped["target"][tab]), (&your_before[tab], &target_before[tab]), "tab {tab} stays");
    }
    assert_eq!(ui.ok("/get/data/selected_your_languages", None), swapped["your"], "it is kept");
    assert_eq!(ui.ok("/get/data/selected_target_languages", None), swapped["target"]);
    // A message now goes the other way.
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "hello" })));
    assert_eq!(answer["translations"][0]["message"], "deepl-free:JA:hello");

    // Swapping again gives back what there was.
    let back = ui.ok("/run/swap_your_language_and_target_language", None);
    assert_eq!((back["your"].clone(), back["target"].clone()), (your_before, target_before));
    ui.stop();
}

#[test]
fn the_same_language_on_both_sides_is_not_translated() {
    let fake = FakeProviders::start();
    let (ui, local) = deepl_with_local_behind(&fake);
    let mut target = ui.ok("/get/data/selected_target_languages", None);
    let your = ui.ok("/get/data/selected_your_languages", None);
    target["1"]["1"]["language"] = your["1"]["1"]["language"].clone();
    target["1"]["1"]["country"] = your["1"]["1"]["country"].clone();
    ui.ok("/set/data/selected_target_languages", Some(target));
    // The tab's engine becomes the local one, and the service is not offered for the tab.
    assert_eq!(ui.ok("/get/data/selected_translation_engines", None)["1"], "CTranslate2");
    let offered = ui.ok("/get/data/selectable_translation_engines", None);
    assert!(!offered.as_array().unwrap().contains(&json!("DeepL_API")), "{offered}");
    let before = (fake.seen_under("/deepl-free/v2/translate").len(), *local.translations.lock().unwrap());
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "そのまま" })));
    assert_eq!(answer["translations"][0]["message"], "そのまま");
    assert_eq!((fake.seen_under("/deepl-free/v2/translate").len(), *local.translations.lock().unwrap()), before);
    ui.stop();
}

#[test]
fn several_destinations_translate_at_the_same_time_and_keep_their_slots() {
    // [`test_model_input_translate_parallel.py`].
    // An online provider: the local model is one model and translates one text at a time.
    //
    // [`test_model_input_translate_parallel.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_model_input_translate_parallel.py
    let fake = FakeProviders::start();
    let (ui, _local) = deepl_with_local_behind(&fake);
    let mut target = ui.ok("/get/data/selected_target_languages", None);
    target["1"]["1"] = json!({ "language": "English", "country": "United States", "enable": true });
    target["1"]["2"] = json!({ "language": "Korean", "country": "South Korea", "enable": true });
    target["1"]["3"] = json!({ "language": "French", "country": "France", "enable": true });
    ui.ok("/set/data/selected_target_languages", Some(target));

    // Three in a row would take three times as long.
    let delay = std::time::Duration::from_millis(1000);
    fake.reply(move |_, _, _| {
        std::thread::sleep(delay);
        None
    });
    let started = std::time::Instant::now();
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m1", "message": "hello" })));
    assert!(started.elapsed() < delay * 2, "the destinations waited for each other: {:?}", started.elapsed());
    let texts: Vec<&str> =
        answer["translations"].as_array().unwrap().iter().map(|t| t["message"].as_str().unwrap()).collect();
    assert_eq!(texts, ["deepl-free:EN-US:hello", "deepl-free:KO:hello", "deepl-free:FR:hello"], "each stays in its slot");

    // No destination on: nothing to translate.
    let mut target = ui.ok("/get/data/selected_target_languages", None);
    for slot in ["1", "2", "3"] {
        target["1"][slot]["enable"] = json!(false);
    }
    ui.ok("/set/data/selected_target_languages", Some(target));
    let answer = ui.ok("/run/send_message_box", Some(json!({ "id": "m2", "message": "hello" })));
    assert_eq!(answer["translations"], json!([]));
    ui.stop();
}

/// An answer as its status and the text of its result, so that the order of the fields counts too.
fn answered(ui: &Ui, endpoint: &str, data: Option<Value>) -> (u64, String) {
    let answer = ui.request(endpoint, data);
    (answer["status"].as_u64().unwrap_or_default(), answer["result"].to_string())
}

/// A refusal of a setting's value, which answers with the saved value.
fn refused_keeping(saved: &Value) -> (u64, String) {
    let reply = r#""message":"The provided value was rejected","data":"#;
    (400, format!(r#"{{"error_code":"VALIDATION_CONFIG_VALUE_INVALID",{reply}{saved},"details":{{}},"category":"validation","severity":"warning"}}"#))
}

/// The objects the tabs' engines and languages take (#1476): what each is answered and refused
/// with, compared as text. DeepL, the engine a tab chooses besides the local one, is a stand-in
/// on this PC.
#[test]
fn the_tab_engines_and_languages_are_answered_field_by_field() {
    let fake = FakeProviders::start();
    let key = format!("{}:fx", "d".repeat(36));
    fake.key("/deepl-free", &key);
    let (ui, _local) = start(&fake, json!({ "AUTH_KEYS": { "DeepL_API": key } }));
    let send = |endpoint: &str, data: Option<Value>| answered(&ui, endpoint, data);
    let accepted = |value: &Value| (200, value.to_string());

    // The engines take some of the three tabs, at least one, each a string, and answer in the tabs'
    // order. A tab the request leaves out, and an engine that cannot be selected now, keep the
    // tab's saved engine (AR-07).
    let engines = "/set/data/selected_translation_engines";
    let each = |one: &str, two: &str, three: &str| json!({ "1": one, "2": two, "3": three });
    let local = each("CTranslate2", "CTranslate2", "CTranslate2");
    assert_eq!(send(engines, Some(each("DeepL_API", "CTranslate2", "CTranslate2"))), accepted(&each("DeepL_API", "CTranslate2", "CTranslate2")));
    assert_eq!(
        send(engines, Some(json!({ "3": "DeepL_API", "1": "CTranslate2", "2": "DeepL_API" }))),
        accepted(&each("CTranslate2", "DeepL_API", "DeepL_API"))
    );
    assert_eq!(send(engines, Some(each("Gemini_API", "Nope", ""))), accepted(&each("CTranslate2", "DeepL_API", "DeepL_API")));
    assert_eq!(send(engines, Some(each("Google", "CTranslate2", "CTranslate2"))), accepted(&local));
    for bad in [
        None,
        Some(json!("CTranslate2")),
        Some(json!([])),
        Some(json!({})),
        Some(json!(null)),
        Some(json!(1)),
        Some(json!({ "4": "CTranslate2" })),
        Some(json!({ "1": "CTranslate2", "2": "CTranslate2", "3": "CTranslate2", "4": "CTranslate2" })),
        Some(json!({ "1": "CTranslate2", "2": "CTranslate2", "4": "CTranslate2" })),
        Some(json!({ "1": 1, "2": "CTranslate2", "3": "CTranslate2" })),
        Some(json!({ "1": null, "2": "CTranslate2", "3": "CTranslate2" })),
        Some(json!({ "1": true, "2": "CTranslate2", "3": "CTranslate2" })),
        Some(json!({ "1": ["DeepL_API"], "2": "CTranslate2", "3": "CTranslate2" })),
        Some(json!({ "1": { "engine": "DeepL_API" }, "2": "CTranslate2", "3": "CTranslate2" })),
    ] {
        assert_eq!(send(engines, bad.clone()), refused_keeping(&local), "{bad:?}");
    }
    assert_eq!(send(engines, Some(json!({ "2": "DeepL_API" }))), accepted(&each("CTranslate2", "DeepL_API", "CTranslate2")));

    // A tab's own language takes some of the three tabs, at least one, each with its one slot, and
    // each slot exactly `language`, `country` and `enable`, in the order they came. A tab the
    // request leaves out keeps the saved one (AR-07), and so does a slot whose language and
    // country are not a pair of the table, or whose `enable` is not a boolean.
    let slot = |language: &str, country: &str, enable: bool| json!({ "language": language, "country": country, "enable": enable });
    let (ja, ko) = (slot("Japanese", "Japan", true), slot("Korean", "South Korea", true));
    let french = json!({ "enable": true, "country": "France", "language": "French" });
    let own = |one: &Value, two: &Value, three: &Value| json!({ "1": { "1": one }, "2": { "1": two }, "3": { "1": three } });
    let your = "/set/data/selected_your_languages";
    assert_eq!(send(your, Some(own(&ko, &ja, &ja))), accepted(&own(&ko, &ja, &ja)));
    assert_eq!(
        send(your, Some(json!({ "2": { "1": french }, "3": { "1": ja }, "1": { "1": ja } }))),
        accepted(&own(&ja, &french, &ja))
    );
    let unknown = own(&slot("Klingon", "Japan", true), &slot("Japanese", "France", true), &json!({ "language": "Korean", "country": "South Korea", "enable": "yes" }));
    assert_eq!(send(your, Some(unknown)), accepted(&own(&ja, &french, &ja)));
    let mistyped = own(&json!({ "language": 5, "country": "Japan", "enable": true }), &json!({ "language": "Korean", "country": null, "enable": true }), &slot("Korean", "South Korea", false));
    assert_eq!(send(your, Some(mistyped)), accepted(&own(&ja, &french, &slot("Korean", "South Korea", false))));
    let saved = own(&ja, &ja, &ja);
    assert_eq!(send(your, Some(saved.clone())), accepted(&saved));
    let tabs = |three: Value| json!({ "1": { "1": ja }, "2": { "1": ja }, "3": three });
    for bad in [
        None,
        Some(json!("Japanese")),
        Some(json!([])),
        Some(json!({})),
        Some(json!(null)),
        Some(json!({ "4": { "1": ja } })),
        Some(json!({ "1": { "1": ja }, "2": { "1": ja }, "3": { "1": ja }, "4": { "1": ja } })),
        Some(tabs(json!("Japanese"))),
        Some(tabs(json!(null))),
        Some(tabs(json!({}))),
        Some(tabs(json!([ja]))),
        Some(tabs(json!({ "2": ja }))),
        Some(tabs(json!({ "1": ja, "2": ja }))),
        Some(tabs(json!({ "1": "Japanese" }))),
        Some(tabs(json!({ "1": null }))),
        Some(tabs(json!({ "1": [] }))),
        Some(tabs(json!({ "1": { "language": "Japanese", "country": "Japan" } }))),
        Some(tabs(json!({ "1": { "language": "Japanese", "country": "Japan", "on": true } }))),
        Some(tabs(json!({ "1": { "language": "Japanese", "country": "Japan", "enable": true, "x": 1 } }))),
    ] {
        assert_eq!(send(your, bad.clone()), refused_keeping(&saved), "{bad:?}");
    }
    assert_eq!(send(your, Some(json!({ "2": { "1": ko } }))), accepted(&own(&ja, &ko, &ja)));

    // A tab's targets are read the same way, with some of the tab's three slots, at least one,
    // which answer in their order. A slot the request leaves out keeps the saved one.
    let (en, off) = (slot("English", "United States", true), slot("English", "United States", false));
    let tab = json!({ "1": en, "2": off, "3": off });
    let german = json!({ "country": "Germany", "enable": true, "language": "German" });
    let target = "/set/data/selected_target_languages";
    let first = json!({ "1": en, "2": ko, "3": slot("French", "France", false) });
    assert_eq!(send(target, Some(json!({ "1": first, "2": tab, "3": tab }))), accepted(&json!({ "1": first, "2": tab, "3": tab })));
    assert_eq!(
        send(target, Some(json!({ "3": tab, "2": { "3": en, "1": german, "2": off }, "1": tab }))),
        accepted(&json!({ "1": tab, "2": { "1": german, "2": off, "3": en }, "3": tab }))
    );
    let unknown = json!({
        "1": slot("Klingon", "Japan", true),
        "2": { "language": "Korean", "country": "South Korea", "enable": 1 },
        "3": { "language": "French", "country": ["France"], "enable": true },
    });
    assert_eq!(
        send(target, Some(json!({ "1": unknown, "2": { "1": german, "2": off, "3": en }, "3": tab }))),
        accepted(&json!({ "1": tab, "2": { "1": german, "2": off, "3": en }, "3": tab }))
    );
    let saved = json!({ "1": tab, "2": tab, "3": tab });
    assert_eq!(send(target, Some(saved.clone())), accepted(&saved));
    let tabs = |three: Value| json!({ "1": tab, "2": tab, "3": three });
    for bad in [
        None,
        Some(json!("English")),
        Some(json!([])),
        Some(json!({})),
        Some(json!({ "4": tab })),
        Some(json!({ "1": tab, "2": tab, "3": tab, "4": tab })),
        Some(tabs(json!("English"))),
        Some(tabs(json!([en, off, off]))),
        Some(tabs(json!({}))),
        Some(tabs(json!({ "1": en, "2": off, "3": off, "4": off }))),
        Some(tabs(json!({ "1": en, "2": off, "4": off }))),
        Some(tabs(json!({ "1": en, "2": off, "3": false }))),
        Some(tabs(json!({ "1": en, "2": off, "3": { "language": "English", "country": "United States" } }))),
        Some(tabs(json!({ "1": en, "2": off, "3": { "language": "English", "country": "United States", "enable": false, "x": 1 } }))),
    ] {
        assert_eq!(send(target, bad.clone()), refused_keeping(&saved), "{bad:?}");
    }
    assert_eq!(send(target, Some(json!({ "2": { "3": german } }))), accepted(&json!({ "1": tab, "2": { "1": en, "2": off, "3": german }, "3": tab })));
    ui.stop();
}

/// Safe mode (#1971) counts the local model translation loaded from the moment the load ends:
/// a runtime that cannot be read while it translates (here: one that never can) leaves the
/// budget what the load recorded.
#[test]
fn safe_mode_counts_the_local_model_from_its_load() {
    use astarot_core::controller::resource_budget::Machine;
    const MIB: u64 = 1 << 20;
    let fake = FakeProviders::start();
    let local = Arc::new(FakeLocal::default());
    // No separate GPU; the main memory less the default 4 GiB leaves 900 MiB.
    let services = services(&fake, Arc::clone(&local)).with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: None, ram: Some((4 << 30) + 900 * MIB) });
    });
    // Text to speech reads Japanese with the in-app VOICEVOX, held in the main memory: 304 MiB.
    let saved = json!({ "VOICE_SETTINGS": { "mode": "original", "routing": "external", "output_device": "Speakers", "japanese_engine": "voicevox_core" } });
    let ui = Ui::with(Setup { saved: Some(saved), services, ..Setup::default() });
    ui.ready();
    let tts = |result: &Value| result["tts"].clone();
    assert_ne!(tts(&ui.ok("/get/data/feature_readiness", None))["reason"], "resource_budget", "304 MiB fits");
    // The local model (M2M100 418M, 674 MiB on the CPU) loads as translation turns on.
    let mark = ui.send("/set/enable/translation", None);
    let held = ui.wait_from(mark, "text to speech held by safe mode", |line| {
        line["endpoint"] == "/get/data/feature_readiness" && line["result"]["tts"]["reason"] == "resource_budget"
    });
    assert_eq!(
        held["result"]["tts"]["budget"],
        json!({ "resource": "ram", "predicted_bytes": (674 + 304) * MIB, "limit_bytes": 900 * MIB })
    );
    assert_eq!(local.loaded().unwrap().weight, "m2m100_418M-ct2-int8");
    let after_stop = || ui.backend.core().resource_outlook().unwrap().after_stop.ram;
    assert_eq!(after_stop(), 674 * MIB);
    assert_eq!(ui.ok("/set/disable/translation", None), false);
    assert_eq!(after_stop(), 674 * MIB, "disabling translation keeps the model loaded");
    ui.stop();
}
