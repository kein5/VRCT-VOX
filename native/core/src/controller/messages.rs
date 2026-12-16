//! The message pipeline (`Controller._processMessage` and its callers in [`controller.py`]): a
//! typed message (`/run/send_message_box`) and the text the microphone, the speaker and OCR
//! recognise go through the same steps.
//!
//! word filter (recognised text only) → repeat check → speech of the original → translation →
//! readings → chatbox → speech of the translation → VR overlay → clipboard (microphone only) →
//! the UI → WebSocket → the conversation log → translation history.
//!
//! Only a typed message and the microphone's text are spoken. The translation is spoken before
//! the VR overlay because drawing the overlay's picture takes tens of milliseconds (#556).
//!
//! Every output runs on its own: one that fails is reported (`/run/message_output_error`,
//! `MESSAGE_OUTPUT_FAILED`) and the others still run. Nothing here writes the user's text to the
//! diagnostic log; the conversation log is written only while the user has it on.
//!
//! Other areas use [`Core::deliver_transcription`] (recognition and OCR), and get the
//! messages through the hooks of [`MessageHooks`] (the VR overlay and speech), which do
//! nothing until those areas set them.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

pub mod plan;

use super::routes::{Builder, WAIT};
use super::{ok, Core};
use crate::errors::{ErrorReply, UiErrorCode};
use crate::protocol::Reply;
use serde_json::{json, Map, Value};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Instant;
use astarot_transcription::diagnostics::{Event as Diagnosed, Stage};
use astarot_translation::transliteration::Tokenizer;
use crate::config::{MessageFormat, Setting, TabSlots, keys};

// ------------------------------------------------------------------------- readings

/// The analyzer of the readings for the settings' environment.
pub type ReadingsSource = Arc<dyn Fn(&crate::config::Environment) -> Arc<dyn Tokenizer> + Send + Sync>;

/// The SudachiDict system dictionary inside the shipped files (decision 3 in
/// `docs/internals/core-integration.md`).
pub const READINGS_DICTIONARY: &str = "build/sudachi/system.dic";

/// Sudachi with the dictionary shipped beside the app, opened on the first message that asks
/// for readings. Without it messages go out without readings.
pub fn shipped_readings(env: &crate::config::Environment) -> Arc<dyn Tokenizer> {
    Arc::new(astarot_translation::transliteration::sudachi::SudachiFile::new(crate::resources::locate(
        &env.app_dir,
        READINGS_DICTIONARY,
    )))
}

// ------------------------------------------------------------------------- directions

/// What differs between the directions of the pipeline (`MessageDirectionSpec`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// "mic", "speaker", "ocr" or "chat" (history, log lines, failures).
    pub kind: &'static str,
    pub word_filter: bool,
    /// `Some(true)` checks repeats of sent messages, `Some(false)` of received ones.
    pub repeat_of_sent: Option<bool>,
    /// The own languages translate to every enabled target (mic, chat); else the first own
    /// language is the target (speaker, OCR).
    pub multi_target: bool,
    /// Readings of the original when the own language is Japanese (mic, chat); else when the
    /// detected language is.
    pub readings_by_own_language: bool,
    pub vram_code: UiErrorCode,
    pub vram_notification: &'static str,
    /// The switch that must be on for the outputs; `None` for always.
    pub feature: Option<Setting<bool>>,
    /// The switch that sends to the chatbox; `None` never sends (OCR, the other party).
    pub chatbox: Option<Setting<bool>>,
    /// "SEND" or "RECEIVED" (the format parts).
    pub format: &'static str,
    pub overlay_direction: &'static str,
    /// The pipeline draws the message on the VR small log (the other party's speech only).
    pub small_log: bool,
    pub clipboard: bool,
    pub websocket_type: &'static str,
    pub log_prefix: &'static str,
    /// The `run_mapping` name the result is pushed on; `None` returns it instead.
    pub push: Option<&'static str>,
    pub payload_source: Option<&'static str>,
    /// The pipeline draws the message on the VR large log; realtime captions draw their own rows
    /// there.
    pub large_log: bool,
    /// Realtime recognition: delivery outcomes in the result.
    pub realtime: bool,
}

pub const MIC: Spec = Spec {
    kind: "mic",
    word_filter: true,
    repeat_of_sent: Some(true),
    multi_target: true,
    readings_by_own_language: true,
    vram_code: UiErrorCode::TranslationVramMic,
    vram_notification: "error_translation_mic_vram_overflow",
    feature: Some(keys::ENABLE_TRANSCRIPTION_SEND),
    chatbox: Some(keys::SEND_MESSAGE_TO_VRC),
    format: "SEND",
    overlay_direction: "send",
    small_log: false,
    clipboard: true,
    websocket_type: "SENT",
    log_prefix: "[SENT]",
    push: Some("transcription_mic"),
    payload_source: None,
    large_log: true,
    realtime: false,
};

pub const SPEAKER: Spec = Spec {
    kind: "speaker",
    word_filter: true,
    repeat_of_sent: Some(false),
    multi_target: false,
    readings_by_own_language: false,
    vram_code: UiErrorCode::TranslationVramSpeaker,
    vram_notification: "error_translation_speaker_vram_overflow",
    feature: Some(keys::ENABLE_TRANSCRIPTION_RECEIVE),
    chatbox: Some(keys::SEND_RECEIVED_MESSAGE_TO_VRC),
    format: "RECEIVED",
    overlay_direction: "receive",
    small_log: true,
    clipboard: false,
    websocket_type: "RECEIVED",
    log_prefix: "[RECEIVED]",
    push: Some("transcription_speaker"),
    payload_source: None,
    large_log: true,
    realtime: false,
};

/// Realtime recognition updates its own caption rows on the large log; it returns the result.
/// The small log shows a final of the game audio as it shows a message, once translated (#447).
pub const REALTIME_MIC: Spec = Spec {
    repeat_of_sent: None,
    readings_by_own_language: false,
    feature: None,
    push: None,
    websocket_type: "REALTIME_MIC",
    large_log: false,
    realtime: true,
    ..MIC
};

pub const REALTIME_SPEAKER: Spec = Spec {
    repeat_of_sent: None,
    feature: None,
    chatbox: None,
    push: None,
    websocket_type: "REALTIME_SPEAKER",
    large_log: false,
    realtime: true,
    ..SPEAKER
};

/// OCR reads the other party: never to the chatbox, only the large log.
pub const OCR: Spec = Spec {
    kind: "ocr",
    repeat_of_sent: None,
    feature: Some(keys::ENABLE_OCR_CAPTURE),
    chatbox: None,
    small_log: false,
    log_prefix: "[OCR]",
    push: Some("transcription_ocr"),
    payload_source: Some("ocr"),
    ..SPEAKER
};

pub const CHAT: Spec = Spec {
    kind: "chat",
    word_filter: false,
    repeat_of_sent: None,
    vram_code: UiErrorCode::TranslationVramChat,
    vram_notification: "error_translation_chat_vram_overflow",
    feature: None,
    clipboard: false,
    websocket_type: "CHAT",
    log_prefix: "[CHAT]",
    push: None,
    ..MIC
};

impl Spec {
    /// The route switch (#1077, `ROUTE_SWITCHES`) of this direction's own chatbox: the user's voice
    /// and typed chat. The other party's speech sent on has none (`SEND_RECEIVED_MESSAGE_TO_VRC`).
    pub(crate) fn chatbox_route(&self) -> Option<&'static str> {
        match (self.kind, self.format) {
            ("mic", "SEND") => Some("mic_chatbox"),
            ("chat", "SEND") => Some("chat_chatbox"),
            _ => None,
        }
    }

    /// The route switch (#1077) of the other party's subtitles on the VR logs: their voice and their
    /// chatbox. The user's own lines on the large log have none.
    pub(crate) fn caption_route(&self) -> Option<&'static str> {
        match self.kind {
            "speaker" => Some("speaker_caption"),
            "ocr" => Some("ocr_caption"),
            _ => None,
        }
    }
}

/// Where recognised text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Mic,
    Speaker,
    Ocr,
}

/// Text a recognition or OCR produced.
#[derive(Clone, Debug, Default)]
pub struct Recognized {
    pub text: String,
    /// The detected language by name (`Japanese`), if known.
    pub language: Option<String>,
    /// An id to carry to the UI (OCR: `transcription-ocr-<segment>`).
    pub id: Option<String>,
    /// How long the recognition took, for the latency line.
    pub asr_ms: Option<u64>,
}

/// Whether a message may still be published (a stop or a mute after it was admitted).
pub type Guard = Arc<dyn Fn() -> bool + Send + Sync>;

// ------------------------------------------------------------------------- hooks

/// The log of the VR overlay a message goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayLog {
    Small,
    Large,
}

/// A message for the VR overlay (`createOverlayImageSmallLog`, `publishMessageOverlayLargeLog`).
/// The overlay area decides whether it can show it.
#[derive(Clone, Debug)]
pub struct OverlayMessage {
    pub log: OverlayLog,
    pub kind: &'static str,
    /// "send" or "receive".
    pub direction: &'static str,
    /// `None` when only translations are shown.
    pub message: Option<String>,
    pub source_language: Option<String>,
    pub translations: Vec<String>,
    /// The destination languages by slot (`language_payload`).
    pub languages: Value,
    pub transliteration_message: Value,
    pub transliteration_translations: Value,
    /// Only the translations are shown: the setting as the message was admitted with it, not as
    /// it is when the log is drawn.
    pub only_translated: bool,
    /// Who spoke a realtime final of the game audio, by the speech server's labels (#447).
    pub speakers: Vec<String>,
    /// The realtime session the labels belong to, whose names the user gave.
    pub session: Option<String>,
}

impl OverlayMessage {
    fn for_route(mut self, route: crate::config::RouteSwitch, translation_enabled: bool) -> Option<Self> {
        if !route.on {
            return None;
        }
        if translation_enabled && !route.translate {
            self.only_translated = false;
            self.translations.clear();
            self.transliteration_translations = Value::Array(Vec::new());
        } else if self.only_translated {
            if self.translations.is_empty() {
                return None;
            }
            self.message = None;
            self.source_language = None;
        }
        Some(self)
    }


    /// What the VR overlay area draws (`createOverlayImage*` reads the enabled destination
    /// languages as a list, in slot order).
    pub(crate) fn for_overlay(&self) -> super::overlay::OverlayMessage {
        let target_languages = self
            .languages
            .as_object()
            .map(|slots| {
                slots
                    .values()
                    .filter(|slot| slot["enable"] == true)
                    .filter_map(|slot| slot["language"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        super::overlay::OverlayMessage {
            redraw_until: None,
            received: self.direction == "receive",
            small_log: self.log == OverlayLog::Small,
            message: self.message.clone().unwrap_or_default(),
            source_language: self.source_language.clone(),
            translations: self.translations.clone(),
            target_languages,
            transliteration_message: self.transliteration_message.clone(),
            transliteration_translation: self.transliteration_translations.clone(),
            speakers: self.speakers.clone(),
            session: self.session.clone(),
            only_translated: self.only_translated,
        }
    }
}

/// Who spoke a realtime final (#447): the session its labels belong to and the labels, in the
/// order they spoke. Empty when the voices were not told apart.
#[derive(Clone, Debug, Default)]
pub(crate) struct Voices {
    pub session: String,
    pub speakers: Vec<String>,
    /// For a final of the listening device, how long its sound lasted as loud as the listening
    /// threshold (#1516), for proxy conversation, which does not take one with too little voice
    /// (#1561). `None` for the microphone and for a final the server did not place in the audio.
    pub voiced_ms: Option<u64>,
    /// For a final of the listening device, the vocabulary hint its session gave the model, which
    /// proxy conversation screens it against (#1508, #1561); empty when it gave none.
    pub hint: String,
}

/// What a realtime microphone final needs to become speech after its translation: the voice
/// settings when it arrived and the final itself.
pub(crate) struct MicVoice {
    pub snapshot: super::voice::MicVoiceSnapshot,
    pub update: astarot_tts::message_hook::TranscriptUpdate,
}

/// When a message reaches speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechStage {
    /// Before translation: the original only ("original" voice mode).
    Original,
    /// After translation, right after the chatbox and before the other outputs ("translated"
    /// voice mode).
    Translated,
}

/// A message for speech (TTS and voice conversion; `_publishChatVoice`, `_publishMicVoice`).
#[derive(Clone, Debug)]
pub struct SpokenMessage {
    pub stage: SpeechStage,
    /// "chat" or "mic".
    pub kind: &'static str,
    pub id: Option<String>,
    pub message: String,
    pub translations: Vec<String>,
    pub success: Vec<bool>,
    /// "translated", "unsupported" or "failed" for each translation.
    pub provenance: Vec<&'static str>,
    /// The enabled target slots, in the order of `translations`.
    pub target_slots: Vec<String>,
    /// The slots the translations went to, as the message was admitted with them.
    pub destinations: TabSlots,
    pub translation_enabled: bool,
    /// The speech generation at admission (stamped by the receiver for typed chat): a stop or a
    /// settings change since then refuses the speech.
    pub voice_generation: Option<u64>,
    /// When the pipeline took the message, on the speech clock.
    pub started_ns: i64,
    pub file_run: Option<u64>,
    pub source_language: Option<String>,
}

/// An output the other areas plug in. `Err` reports a failed output.
pub type Hook<T> = Arc<dyn Fn(&T) -> Result<(), ()> + Send + Sync>;

/// Runs an output of a realtime final through its delivery (`output_progress`): the action
/// gives true when what it sent went out ([`astarot_transcription::realtime::delivery::Output`]).
pub(crate) type RunOutput<'a> = &'a dyn Fn(&mut dyn FnMut() -> bool) -> bool;

/// Only delivery has a deadline. A queued log picture still belongs to the session.
pub(crate) struct RealtimeOutput<'a> {
    pub send: RunOutput<'a>,
    pub valid: Guard,
}

/// The outbound hooks; unset ones do nothing.
#[derive(Clone, Default)]
pub struct MessageHooks {
    pub overlay: Option<Hook<OverlayMessage>>,
    pub speech: Option<Hook<SpokenMessage>>,
}

// ------------------------------------------------------------------------- state

/// The conversation log (`ConversationLogger`): one file per start under `logs/`, written only
/// while `LOGGER_FEATURE` is on, emptied past 10 MB.
#[derive(Default)]
struct ConversationLog {
    file: Option<(PathBuf, Option<File>)>,
    destination_error: Option<UiErrorCode>,
}

const LOG_LIMIT: u64 = 10 * 1024 * 1024;

impl ConversationLog {
    fn start(&mut self, directory: &Path) {
        let name = crate::local_time::conversation_log_name(&crate::local_time::now());
        self.file = Some((directory.join(name), None));
    }

    fn stop(&mut self) {
        self.file = None;
    }

    fn write(&mut self, text: &str) -> std::io::Result<bool> {
        let Some((path, file)) = self.file.as_mut() else { return Ok(false) };
        if file.is_none() {
            *file = Some(OpenOptions::new().create(true).append(true).open(&*path)?);
        }
        let handle = file.as_mut().expect("opened above");
        let line = format!("{} - log - INFO - {text}\n", crate::local_time::conversation_log_stamp(&crate::local_time::now()));
        if handle.metadata().map(|m| m.len()).unwrap_or(0) + line.len() as u64 > LOG_LIMIT {
            *handle = OpenOptions::new().create(true).write(true).truncate(true).open(&*path)?;
        }
        handle.write_all(line.as_bytes())?;
        Ok(true)
    }
}

/// The order messages reach the chatbox in (`model.chatbox_order`): a message admitted earlier
/// is not sent after a later one.
#[derive(Default)]
struct ChatboxOrder {
    sent: u64,
}

/// What became of a message at the chatbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chatbox {
    /// It went out.
    Sent,
    /// It was not sent at the last moment: a stop, VRChat or its route turned off, no OSC link.
    Withheld,
    /// Message `newer`, admitted after it, had already gone out, so it was not sent (RR-10, #1999).
    Superseded { newer: u64 },
}

impl ChatboxOrder {
    /// Sends message `sequence` unless a later one already reached the chatbox. Only a message
    /// that went out moves the order on: one skipped at the last moment (a stop, VRChat turned
    /// off) leaves room for an earlier one still on its way, as Python did.
    fn send(&mut self, sequence: u64, send: impl FnOnce() -> std::io::Result<bool>) -> std::io::Result<Chatbox> {
        if sequence < self.sent {
            return Ok(Chatbox::Superseded { newer: self.sent });
        }
        let sent = send()?;
        if sent {
            self.sent = sequence;
            return Ok(Chatbox::Sent);
        }
        Ok(Chatbox::Withheld)
    }
}

/// What the pipeline keeps between messages.
#[derive(Default)]
pub(crate) struct Messages {
    hooks: RwLock<MessageHooks>,
    log: Mutex<ConversationLog>,
    admitted: AtomicU64,
    chatbox: Mutex<ChatboxOrder>,
    previous_sent: Mutex<Option<String>>,
    previous_received: Mutex<Option<String>>,
    readings: OnceLock<Arc<dyn Tokenizer>>,
    no_readings_noted: AtomicBool,
}

/// The settings a message keeps from its admission to its last output (`MessageSnapshot`):
/// its translation, its outputs and, for a realtime final, its caption rows all use them.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub(crate) delivery_epoch: u64,
    /// Only partials require the same enabled log and an open route at admission.
    pub(crate) partial_log_epoch: Option<u64>,
    pub tab: String,
    pub source_language: Option<String>,
    /// The tab's own language.
    pub your: TabSlots,
    /// The tab's target languages.
    pub target: TabSlots,
    pub translation_enabled: bool,
    pub engine: String,
    pub weight: String,
    pub hiragana: bool,
    pub romaji: bool,
    pub send_only_translated: bool,
    pub overlay_only_translated: bool,
    pub format_parts: MessageFormat,
    pub multi_target: bool,
    pub history_generation: u64,
}

impl Snapshot {
    pub(crate) fn capture(core: &Core, spec: &Spec, language: Option<&str>) -> Snapshot {
        // Read the epoch before any switches. A disable during admission must
        // invalidate this partial even if the log reopens before publication.
        let partial_log_epoch = spec.realtime.then(|| core.partial_log_epoch());
        let _guard = core.language_lock.lock().unwrap();
        let config = core.config();
        let generation = config.history_generation();
        let plan::DeliveryInputs { epoch: delivery_epoch, routes, tab, your, target, engine, available } = core.delivery_inputs();
        let source = if spec.multi_target { &your } else { &target };
        let pushed_recognition = matches!(spec.kind, "mic" | "speaker") && spec.push.is_some();
        let source_language = if pushed_recognition {
            // Batch recognition may give text without a detected language.
            language.map(str::to_string)
        } else {
            language.map(str::to_string).or_else(|| source.first().map(|first| first.language.clone()))
        };
        let format_key =
            if spec.format == "SEND" { keys::SEND_MESSAGE_FORMAT_PARTS } else { keys::RECEIVED_MESSAGE_FORMAT_PARTS };
        Snapshot {
            source_language,
            delivery_epoch,
            partial_log_epoch: partial_log_epoch.filter(|_| {
                spec.caption_route().is_none_or(|route| routes.get(route).on) && config.read(keys::OVERLAY_LARGE_LOG)
            }),
            engine,
            tab,
            your,
            target,
            translation_enabled: available && config.read(keys::ENABLE_TRANSLATION),
            weight: config.read(keys::CTRANSLATE2_WEIGHT_TYPE),
            hiragana: config.read(keys::CONVERT_MESSAGE_TO_HIRAGANA),
            romaji: config.read(keys::CONVERT_MESSAGE_TO_ROMAJI),
            send_only_translated: config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES),
            overlay_only_translated: config.read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES),
            format_parts: config.read(format_key),
            multi_target: spec.multi_target,
            history_generation: generation,
        }
    }

    fn destinations(&self) -> &TabSlots {
        if self.multi_target {
            &self.target
        } else {
            &self.your
        }
    }

    /// The enabled destination slots, in order.
    fn target_slots(&self) -> Vec<String> {
        self.destinations().enabled().map(|(slot, _)| slot.to_owned()).collect()
    }

    /// The languages of the enabled destination slots, in order: the names the VR logs give the
    /// translations.
    pub(crate) fn target_languages(&self) -> Vec<String> {
        self.destinations().enabled().map(|(_, choice)| choice.language.clone()).collect()
    }
}

/// What a message is admitted with: its settings and its place in the chatbox order
/// (`MessageSnapshot.capture` and `chatbox_order.admit()`). A realtime final takes it when it
/// arrives, before it waits for translation (decision 80 in
/// `docs/internals/core-integration.md`); other messages when the pipeline takes them.
#[derive(Clone, Debug)]
pub(crate) struct Admitted {
    pub interval: Option<(Instant, Instant)>,
    admitted_at: Instant,
    pub snapshot: Arc<Snapshot>,
    plan: Option<plan::Plan>,
    /// `None` for a direction that never sends to the chatbox.
    pub sequence: Option<u64>,
}

/// `messageFormatter`: the original and the translations joined as the format parts say.
pub fn format_message(parts: &MessageFormat, translations: &[String], message: &str) -> String {
    let message_part = format!("{}{message}{}", parts.message.prefix, parts.message.suffix);
    let translation = &parts.translation;
    let translation_part = format!("{}{}{}", translation.prefix, translations.join(&translation.separator), translation.suffix);
    if !translations.is_empty() && !message.is_empty() {
        if parts.translation_first {
            format!("{translation_part}{}{message_part}", parts.separator)
        } else {
            format!("{message_part}{}{translation_part}", parts.separator)
        }
    } else if !translations.is_empty() {
        translation_part
    } else {
        message_part
    }
}

/// A word of the filter appears in the text (`KeywordProcessor.extract_keywords`): case is
/// ignored, and a word made of letters, digits or `_` must not be part of a longer such word.
pub fn word_filtered(words: &Value, text: &str) -> bool {
    let word_char = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let haystack: Vec<char> = text.to_lowercase().chars().collect();
    for word in words.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let needle: Vec<char> = word.to_lowercase().chars().collect();
        if needle.is_empty() || needle.len() > haystack.len() {
            continue;
        }
        for start in 0..=haystack.len() - needle.len() {
            if haystack[start..start + needle.len()] != needle[..] {
                continue;
            }
            let before = start.checked_sub(1).map(|i| haystack[i]);
            let after = haystack.get(start + needle.len()).copied();
            let starts_word = needle.first().is_some_and(|c| word_char(*c));
            let ends_word = needle.last().is_some_and(|c| word_char(*c));
            let left = !(starts_word && before.is_some_and(word_char));
            let right = !(ends_word && after.is_some_and(word_char));
            if left && right {
                return true;
            }
        }
    }
    false
}

/// What happens to a recognized microphone line while the user checks each line before it is
/// sent (#1622).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MicLineCheck {
    /// It waits in the message box, to be sent from there as typed text.
    Held,
    /// The word filter takes it, as it takes a line while lines are not checked.
    Filtered,
}

/// The row of a microphone line that waits in the message box for the user to send it (#1622):
/// its text, no translations, and why it was not sent.
pub(super) fn held_line(message: &str, id: Option<&str>) -> Value {
    let mut held = json!({
        "original": { "message": message, "transliteration": [] },
        "translations": [],
        "delivery_reason": "held",
    });
    if let Some(id) = id {
        held["id"] = json!(id);
    }
    held
}

/// The slots as the setting stores them: what the overlay and the WebSocket clients get.
fn language_payload(languages: &TabSlots) -> Value {
    languages.to_value()
}

// ------------------------------------------------------------------------- the pipeline

impl Core {
    fn messages(&self) -> &Messages {
        &self.messages
    }

    /// Sets the hooks of the VR overlay and of speech (each area sets its own; `None` keeps
    /// what is set).
    pub fn set_message_hooks(&self, overlay: Option<Hook<OverlayMessage>>, speech: Option<Hook<SpokenMessage>>) {
        let mut hooks = self.messages().hooks.write().unwrap();
        if overlay.is_some() {
            hooks.overlay = overlay;
        }
        if speech.is_some() {
            hooks.speech = speech;
        }
    }

    /// Recognised text from the microphone, the speaker or OCR (`micMessage`,
    /// `speakerMessage`, `ocrMessage` once the text is known): the outputs are pushed to the
    /// UI. `guard` may stop the publication after admission (a stop, a newer generation).
    /// Returns whether the message was still current at the end (OCR's answer).
    pub fn deliver_transcription(
        self: &Arc<Self>,
        source: Source,
        recognized: Recognized,
        guard: Option<Guard>,
    ) -> bool {
        self.deliver_timed_transcription(source, recognized, guard, None)
    }

    pub(super) fn deliver_timed_transcription(
        self: &Arc<Self>,
        source: Source,
        recognized: Recognized,
        guard: Option<Guard>,
        interval: Option<(Instant, Instant)>,
    ) -> bool {
        let spec = if self.services().transcription.caption_plan {
            plan::Input::recognized(source).spec()
        } else {
            match source {
                Source::Mic => MIC,
                Source::Speaker => SPEAKER,
                Source::Ocr => OCR,
            }
        };
        if recognized.text.is_empty() {
            return false;
        }
        if source == Source::Ocr && !self.config().read(keys::ENABLE_OCR_CAPTURE) {
            return false;
        }
        let language = recognized.language.as_deref().filter(|l| !l.is_empty());
        // Speech gets the term dictionary's written forms (#446); OCR reads what others typed.
        let text = if source == Source::Ocr { recognized.text.clone() } else { self.corrected_recognition(&recognized.text) };
        self.process_message_stamped(
            &spec,
            &text,
            language,
            recognized.id.clone(),
            recognized.asr_ms,
            guard.clone(),
            None,
            None,
            None,
            None,
            None,
            None,
            interval,
        );
        guard.is_none_or(|g| g()) && !self.shutdown_requested()
    }

    /// While the user checks each recognized microphone line before it is sent
    /// (`MIC_CONFIRM_BEFORE_SEND`, #1622), whether a line waits in the message box, to be sent from
    /// there as typed text, or the word filter takes it, as before. `None` while lines are not
    /// checked.
    pub(crate) fn mic_line_check(&self, text: &str) -> Option<MicLineCheck> {
        let config = self.config();
        if !config.read(keys::MIC_CONFIRM_BEFORE_SEND) {
            return None;
        }
        Some(if word_filtered(&config.read_json(keys::MIC_WORD_FILTER), text) {
            MicLineCheck::Filtered
        } else {
            MicLineCheck::Held
        })
    }

    /// The word filter took a recognized line: the log says so (`/run/word_filter`).
    pub(crate) fn word_filter_took(&self, message: &str) {
        self.notify("word_filter", json!({ "message": format!("Detected by word filter: {message}") }));
    }

    /// The pipeline for any [`Spec`] (`_processMessage`). Returns the result of a returning
    /// direction (chat, realtime); a pushing one answers `None`.
    pub fn process_message(
        self: &Arc<Self>,
        spec: &Spec,
        message: &str,
        language: Option<&str>,
        id: Option<String>,
        asr_ms: Option<u64>,
        guard: Option<Guard>,
    ) -> Option<Value> {
        self.process_message_stamped(spec, message, language, id, asr_ms, guard, None, None, None, None, None, None, None)
    }

    /// A reviewed line has no translation, history, speech or other outputs.
    pub(super) fn reviewed_chatbox(&self, text: &str, sound: bool, current: impl Fn() -> bool) -> std::io::Result<bool> {
        let sequence = self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1;
        let result = self.messages().chatbox.lock().unwrap().send(sequence, || {
            let Some(adapters) = self.adapters() else { return Ok(false) };
            let _destination = adapters.osc_control.lock().unwrap();
            adapters.send_chatbox(Some(sound), &|| {
                (current() && self.config().read(keys::SEND_MESSAGE_TO_VRC)
                    && self.output_route(Some("chat_chatbox")).on).then(|| text.to_owned())
            })
        })?;
        Ok(result == Chatbox::Sent)
    }

    /// Takes the settings of a message and its place in the chatbox order. `chatbox` false
    /// leaves the order alone (a realtime partial, which is only shown).
    pub(crate) fn admit_message(&self, spec: &Spec, language: Option<&str>, chatbox: bool) -> Admitted {
        let snapshot = Snapshot::capture(self, spec, language);
        let plan = if chatbox && self.services().transcription.caption_plan {
            plan::Plan::resolve(spec, &snapshot)
        } else {
            None
        };
        let gate = plan.map_or(spec.chatbox, |p| p.chatbox);
        let sequence = gate.filter(|_| chatbox).map(|_| {
            // Admission never waits for an OSC write. Only sends serialize with each other.
            self.messages().admitted.fetch_add(1, Ordering::Relaxed) + 1
        });
        Admitted { snapshot: Arc::new(snapshot), sequence, plan, admitted_at: Instant::now(), interval: None }
    }

    /// A realtime final with what it was admitted with when it arrived (`settings_snapshot` and
    /// `chatbox_sequence` of `_processMessage`), then, from the microphone, its
    /// speech when the voice settings let microphone finals speak (`mic_snapshot` and
    /// `speech_update`). `received_ns` is when the final arrived, on speech's clock: the flow
    /// panel times the message from it (`speech_update.received_ns`). `voices` spoke it; the
    /// small log writes them above it (#447).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn process_realtime(
        self: &Arc<Self>,
        spec: &Spec,
        message: &str,
        id: String,
        guard: Guard,
        admitted: Admitted,
        mic_voice: Option<MicVoice>,
        received_ns: i64,
        voices: Voices,
        output: RealtimeOutput<'_>,
    ) -> Option<Value> {
        self.process_message_stamped(
            spec,
            message,
            None,
            Some(id),
            None,
            Some(guard),
            None,
            Some(admitted),
            mic_voice.as_ref(),
            Some(received_ns),
            Some(&voices),
            Some(output),
            None,
        )
    }

    /// [`Core::process_message`] with the speech generation the receiver stamped, or with what
    /// a realtime final was admitted with when it arrived (`language` is then in the snapshot).
    #[allow(clippy::too_many_arguments)]
    fn process_message_stamped(
        self: &Arc<Self>,
        spec: &Spec,
        message: &str,
        language: Option<&str>,
        id: Option<String>,
        asr_ms: Option<u64>,
        guard: Option<Guard>,
        voice_generation: Option<u64>,
        admitted: Option<Admitted>,
        mic_voice: Option<&MicVoice>,
        received_ns: Option<i64>,
        voices: Option<&Voices>,
        output: Option<RealtimeOutput<'_>>,
        recorded: Option<(Instant, Instant)>,
    ) -> Option<Value> {
        let mic = spec.kind == "mic";
        if output.as_ref().is_some_and(|delivery| !(delivery.valid)()) {
            return None;
        }
        // Proxy conversation hears the people around on the listening device, and yields when the
        // user speaks (#1563). Nothing of either goes anywhere from there but to the proxy.
        if spec.kind == "speaker" && guard.as_ref().is_none_or(|g| g()) {
            self.proxy_heard(message, voices);
        } else if mic {
            self.proxy_user_spoke();
        }
        // A message refused at admission stays refused after unmute.
        if mic && self.mic_held_back() {
            return None;
        }
        let current = {
            let core = Arc::clone(self);
            move || !core.shutdown_requested() && guard.as_ref().is_none_or(|g| g()) && !(mic && core.mic_held_back())
        };
        if !current() {
            return None;
        }
        let config = self.config();
        let feature_enabled = spec.feature.is_none_or(|key| config.read(key));
        let Admitted { snapshot, sequence, plan, admitted_at, interval } =
            admitted.unwrap_or_else(|| self.admit_message(spec, language, true));
        let interval = interval.or(recorded);
        let voice_generation = voice_generation.or_else(|| self.voice_generation());
        let owner = Arc::clone(self);
        let epoch = snapshot.delivery_epoch;
        let session_current = move || current() && owner.delivery.current(epoch);
        let (output, valid) = match output {
            Some(output) => (Some(output.send), Some(output.valid)),
            None => (None, None),
        };
        let current = {
            let session_current = session_current.clone();
            move || session_current() && valid.as_ref().is_none_or(|check| check())
        };
        if !current() {
            return None;
        }
        let mut failures: Vec<Value> = Vec::new();

        if spec.word_filter && word_filtered(&config.read_json(keys::MIC_WORD_FILTER), message) {
            if current() {
                self.word_filter_took(message);
            }
            return None;
        }
        // The recorder's microphone line waits in the message box while the user checks each line
        // before it is sent (#1622): its row says so, and nothing else is done with it here. A
        // realtime final was held or filtered when it arrived (`Core::mic_line_check`).
        let check_line = plan.map_or(mic && spec.push.is_some(), |p| p.confirm);
        if check_line && config.read(keys::MIC_CONFIRM_BEFORE_SEND) {
            if let Some(name) = spec.push.filter(|_| current()) {
                self.notify(name, held_line(message, id.as_deref()));
            }
            return None;
        }
        if let Some(sent) = spec.repeat_of_sent {
            let previous = if sent { &self.messages().previous_sent } else { &self.messages().previous_received };
            let mut previous = previous.lock().unwrap();
            let repeated = previous.as_deref() == Some(message);
            *previous = Some(message.to_string());
            if repeated {
                return None;
            }
        }

        let file_run = if feature_enabled && current() {
            self.file_text(spec.kind, admitted_at, interval, Some(message), false)
        } else {
            None
        };
        let started = Instant::now();
        let started_ns = astarot_tts::clock::monotonic_ns();
        let trace = self.io_trace_begin(spec.kind, message, id.as_deref(), started_ns, asr_ms, received_ns);
        let voice = (voice_generation, started_ns, file_run);
        let slots = snapshot.target_slots();
        let speaks = plan.map_or_else(|| matches!(spec.kind, "chat" | "mic"), |p| p.speech);
        let translate = plan.map_or(snapshot.translation_enabled, |p| p.translate);
        let mic_original = mic_voice.filter(|mic| mic.snapshot.speaks_original());
        // The speech server gets ready while the text is translated, so that the translation's
        // speech starts sooner (#556).
        if mic_original.is_none() && translate && (speaks || mic_voice.is_some()) {
            self.warm_speech(mic_voice.is_some(), snapshot.destinations());
        }
        if let Some(mic) = mic_original {
            self.publish_mic_voice(
                &mic.snapshot,
                &mic.update,
                &snapshot.tab,
                snapshot.source_language.as_deref(),
                &snapshot.target,
                &[],
                &[],
                &[],
                &current,
            );
        }
        if speaks {
            self.speak(SpeechStage::Original, spec, &snapshot, id.as_ref(), message, &[], voice, &current, &mut failures);
        }

        // Translation
        let mut translations: Vec<String> = Vec::new();
        let mut outcomes: Vec<super::translation::Translated> = Vec::new();
        let mut translate_ms = 0;
        if translate {
            let translate_started = Instant::now();
            let result = self.translate_message(spec, &snapshot, message, voices);
            translate_ms = translate_started.elapsed().as_millis();
            if !current() || result.is_err() {
                // Slow translation is kept even when the message goes no further.
                self.record_latency(spec, asr_ms, translate_ms, started.elapsed().as_millis(), true);
            }
            if !current() {
                return None;
            }
            match result {
                Ok(done) => {
                    outcomes = done;
                    translations = outcomes.iter().map(|o| o.text.clone()).collect();
                    if outcomes.iter().any(|o| !o.success) {
                        self.fall_back_to_local(&snapshot);
                        self.notify_error(
                            super::run_endpoint("error_translation_engine"),
                            ErrorReply::new(UiErrorCode::TranslationEngineLimit, Value::Null),
                        );
                    }
                }
                Err(vram) => {
                    if feature_enabled {
                        self.file_text(spec.kind, admitted_at, interval, None, true);
                    }
                    self.step("Translation: the GPU ran out of memory; translation was turned off");
                    self.notify_error(
                        super::run_endpoint(spec.vram_notification),
                        ErrorReply::new(spec.vram_code, json!(vram)),
                    );
                    let _ = config.write(keys::ENABLE_TRANSLATION, false);
                    self.notify_error(
                        super::run_endpoint("enable_translation"),
                        ErrorReply::new(UiErrorCode::TranslationDisabledVram, json!(false)),
                    );
                    if spec.push.is_some() {
                        return None;
                    }
                    let mut result = Map::new();
                    if spec.realtime {
                        result.insert("delivery_outcome".into(), json!("failed"));
                        result.insert("delivery_reason".into(), json!("processing_failed"));
                    }
                    result.insert("id".into(), id.map_or(Value::Null, Value::String));
                    result.insert("original".into(), json!({ "message": message, "transliteration": [] }));
                    let empty: Vec<Value> =
                        slots.iter().map(|_| json!({ "message": "", "transliteration": [] })).collect();
                    result.insert("translations".into(), Value::Array(empty));
                    return Some(Value::Object(result));
                }
            }
        }
        if !current() {
            return None;
        }

        if feature_enabled {
            let first = outcomes.first().filter(|o| o.success && o.provenance == "translated").map(|o| o.text.as_str());
            self.file_text(spec.kind, admitted_at, interval, first, true);
        }

        // Readings
        let mut readings_message = Value::Array(Vec::new());
        let mut readings_translations: Vec<Value> = Vec::new();
        let readings = snapshot.hiragana || snapshot.romaji;
        if readings {
            let own = if spec.readings_by_own_language {
                snapshot.your.first().map(|own| own.language.clone())
            } else {
                snapshot.source_language.clone()
            };
            if own.as_deref() == Some("Japanese") {
                readings_message = self.readings(message, &snapshot);
            }
        }
        for (slot, text) in slots.iter().zip(&translations) {
            if readings && snapshot.destinations().get(slot).is_some_and(|target| target.language == "Japanese") {
                readings_translations.push(self.readings(text, &snapshot));
            } else {
                readings_translations.push(Value::Array(Vec::new()));
            }
        }
        if !current() {
            return None;
        }

        let mut payload = Map::new();
        if let Some(id) = &id {
            payload.insert("id".into(), json!(id));
        }
        payload.insert("original".into(), json!({ "message": message, "transliteration": readings_message }));
        let translated: Vec<Value> = translations
            .iter()
            .zip(&readings_translations)
            .map(|(text, readings)| json!({ "message": text, "transliteration": readings }))
            .collect();
        payload.insert("translations".into(), Value::Array(translated));
        if let Some(source) = spec.payload_source {
            payload.insert("source".into(), json!(source));
        }

        if feature_enabled {
            // The chatbox
            let destination = plan.map_or(spec.chatbox, |p| p.chatbox);
            if let (Some(gate), Some(sequence)) = (destination, sequence) {
                let route = self.output_route(spec.chatbox_route());
                // The route's own switch (#1077) turns its chatbox off as the setting does, and
                // its translation switch sends the original alone.
                if !config.read(gate) || !route.on {
                    Self::io_trace_chatbox(trace.as_ref(), None);
                    if spec.format == "SEND" {
                        payload.insert("delivery_reason".into(), json!("vrchat_off"));
                    }
                } else if current() {
                    let switched_off = std::cell::Cell::new(false);
                    let live_route = || {
                        if !current() {
                            return None;
                        }
                        let live = self.output_route(spec.chatbox_route());
                        let enabled = self.config().read(gate) && live.on;
                        if !enabled {
                            switched_off.set(true);
                        }
                        enabled.then_some(live)
                    };
                    let send = || self.messages().chatbox.lock().unwrap().send(sequence, || {
                        if live_route().is_none() {
                            return Ok(false);
                        }
                        // Translation may have been switched off while waiting for the OSC lock.
                        self.chatbox_send(&|| {
                            let live = live_route()?;
                            let translated = snapshot.translation_enabled && live.translate;
                            let original = if snapshot.send_only_translated && translated { "" } else { message };
                            let sent: &[String] = if translated { &translations } else { &[] };
                            Some(format_message(&snapshot.format_parts, sent, original))
                        })
                    });
                    // A realtime final that reached the chatbox is delivered even if it expires
                    // after (`output_progress`, decision 15).
                    let sent = match output {
                        Some(output) => {
                            let mut sent = Ok(Chatbox::Withheld);
                            output(&mut || {
                                sent = send();
                                matches!(sent, Ok(Chatbox::Sent))
                            });
                            sent
                        }
                        None => send(),
                    };
                    if let Ok(sent) = &sent {
                        Self::io_trace_chatbox(trace.as_ref(), Some(*sent == Chatbox::Sent));
                    }
                    match sent {
                        Ok(Chatbox::Sent) => {}
                        Ok(Chatbox::Withheld) if switched_off.get() => {
                            // Same outcome as a route disabled before the first check.
                            if spec.format == "SEND" {
                                payload.insert("delivery_reason".into(), json!("vrchat_off"));
                            }
                        }
                        Ok(skipped) => {
                            // A message the order skips is one the user would not otherwise know
                            // was not sent (RR-10, #1999): the log says so, without the text, and a
                            // row of the user's own says why.
                            if let Chatbox::Superseded { newer } = skipped {
                                self.step_with(
                                    "Chatbox: not sent because a later message went out first",
                                    &json!({ "source": spec.kind, "sequence": sequence, "sent": newer }),
                                );
                                if spec.format == "SEND" {
                                    payload.insert("delivery_reason".into(), json!("superseded"));
                                }
                            }

                            if spec.realtime && spec.kind == "mic" {
                                payload.insert("delivery_outcome".into(), json!("not_delivered"));
                            }
                        }
                        Err(_) => self.output_failed("osc", spec, id.as_ref(), &current, &mut failures),
                    }
                }
            }
        }

        // The translated speech, before the outputs that take time: drawing a VR overlay's
        // picture takes tens of milliseconds, and the voice would wait for it (#556). Each request
        // checks that the message is still current, and a stop drops speech already queued by its
        // generation, as before.
        if speaks {
            let outcome: Vec<_> = outcomes.clone();
            self.speak_translated(spec, &snapshot, id.as_ref(), message, &outcome, voice, &current, &mut failures);
        }
        if let Some(mic_voice) = mic_voice.filter(|mic| !mic.snapshot.speaks_original()) {
            let translations: Vec<String> = outcomes.iter().map(|o| o.text.clone()).collect();
            let success: Vec<bool> = outcomes.iter().map(|o| o.success).collect();
            let provenance: Vec<&str> = outcomes.iter().map(|o| o.provenance).collect();
            self.publish_mic_voice(
                &mic_voice.snapshot,
                &mic_voice.update,
                &snapshot.tab,
                snapshot.source_language.as_deref(),
                &snapshot.target,
                &translations,
                &success,
                &provenance,
                &current,
            );
        }

        if feature_enabled {
            // The VR overlay
            // The VR overlay area shows it unless a hook replaces it.
            let custom = self.messages().hooks.read().unwrap().overlay.clone();
            let route = spec.caption_route();
            for (log, applies, switch) in [
                (OverlayLog::Small, spec.small_log, keys::OVERLAY_SMALL_LOG),
                (OverlayLog::Large, spec.large_log, keys::OVERLAY_LARGE_LOG),
            ] {
                if !applies || !config.read(switch) || !current() {
                    continue;
                }
                // A queued final needs both texts until the worker knows the route.
                let translation_enabled = snapshot.translation_enabled;
                let event = OverlayMessage {
                    log,
                    kind: spec.kind,
                    direction: spec.overlay_direction,
                    message: Some(message.to_owned()),
                    source_language: snapshot.source_language.clone(),
                    translations: translations.clone(),
                    languages: language_payload(snapshot.destinations()),
                    transliteration_message: readings_message.clone(),
                    transliteration_translations: Value::Array(readings_translations.clone()),
                    only_translated: snapshot.overlay_only_translated,
                    speakers: voices.map(|v| v.speakers.clone()).unwrap_or_default(),
                    session: voices.map(|v| v.session.clone()),
                };
                let current = session_current.clone();
                let (custom, spec, id) = (custom.clone(), *spec, id.clone());
                let draw = move |core: &Core, failures: &mut Vec<Value>| {
                    let Some(event) = event.for_route(core.output_route(route), translation_enabled) else { return };
                    // RO-17 selects text once per picture. Only cancellation or
                    // disabling the log or route can revoke it during drawing.
                    let still = || current() && core.config().read(switch) && core.output_route(route).on;
                    if !still() {
                        return;
                    }
                    let result = match custom {
                        Some(hook) => hook(&event),
                        None => core.show_overlay_log(log == OverlayLog::Small, &event.for_overlay(), &still),
                    };
                    if result.is_err() {
                        let output = if log == OverlayLog::Small { "overlay_small" } else { "overlay_large" };
                        core.output_failed(output, &spec, id.as_ref(), &still, failures);
                    }
                };
                if spec.realtime {
                    let core = Arc::downgrade(self);
                    self.draw_after_captions(Box::new(move || {
                        if let Some(core) = core.upgrade() {
                            draw(&core, &mut Vec::new());
                        }
                    }));
                } else {
                    draw(self, &mut failures);
                }
            }

            // The clipboard (the microphone only)
            if spec.clipboard && config.read(keys::ENABLE_CLIPBOARD) && current() {
                let text = format_message(&snapshot.format_parts, &translations, message);
                if current() && self.config().read(keys::ENABLE_CLIPBOARD) {
                    (self.services().messages.clipboard)(&text);
                }
            }

            // The UI
            if let Some(name) = spec.push.filter(|_| current()) {
                self.notify(name, Value::Object(payload.clone()));
            }

            // WebSocket (and the OBS page, which reads it)
            if current() {
                let sources = if spec.multi_target { &snapshot.your } else { &snapshot.target };
                let mut event = json!({
                    "type": spec.websocket_type,
                    "src_languages": language_payload(sources),
                    "dst_languages": language_payload(snapshot.destinations()),
                    "message": message,
                    "translation": translations,
                    "transliteration": readings_translations,
                });
                // Who spoke (#1035), added to the fields above so that a receiver keeps working.
                let speakers = voices.map(|v| v.speakers.as_slice()).unwrap_or(&[]);
                event["speakers"] = json!(speakers);
                if self.config().read(keys::WEBSOCKET_SPEAKER_NAMES) {
                    let session = voices.map(|v| v.session.as_str()).unwrap_or("");
                    event["speaker_names"] = Value::Object(self.speaker_names.of(session, speakers));
                }
                if let Some(Err(_)) = self.websocket_send(&event.to_string()) {
                    self.output_failed("websocket", spec, id.as_ref(), &current, &mut failures);
                }
            }

            // The conversation log
            if config.read(keys::LOGGER_FEATURE) && current() {
                let joined =
                    if translations.is_empty() { String::new() } else { format!(" ({})", translations.join("/")) };
                let line = format!("{} {message}{joined}", spec.log_prefix);
                if self.write_conversation_log(&line).is_err() {
                    self.output_failed("logger", spec, id.as_ref(), &current, &mut failures);
                }
            }
        }

        if !current() {
            return None;
        }
        let history_source = plan.map_or(spec.kind, |p| p.history_source);
        self.add_history(history_source, message, voices, &snapshot);

        if !failures.is_empty() {
            payload.insert("output_failures".into(), Value::Array(failures));
        }
        let total = started.elapsed().as_millis();
        let translated = snapshot.translation_enabled.then_some(translations.as_slice());
        let failed: Vec<Value> = payload.get("output_failures").and_then(Value::as_array).cloned().unwrap_or_default();
        self.io_trace_publish(trace, translated, translate_ms, total.saturating_sub(translate_ms), &failed);
        self.record_latency(spec, asr_ms, translate_ms, total, false);
        if spec.push.is_none() {
            return Some(Value::Object(payload));
        }
        None
    }

    /// `_recordMessageLatency`: the times of a message, without its text. Typed chat and the
    /// chat's reading write their line every time; recognised speech is counted in the speech
    /// diagnostics, and its line written only when a stage is slow (or recognition took 5 s or
    /// more). `pipeline_ms` runs from after the word filter to the last output; the total adds
    /// recognition. `aborted`: the message went no further than its translation.
    fn record_latency(&self, spec: &Spec, asr_ms: Option<u64>, translate_ms: u128, pipeline_ms: u128, aborted: bool) {
        let output_ms = pipeline_ms.saturating_sub(translate_ms);
        let total_ms = pipeline_ms + u128::from(asr_ms.unwrap_or(0));
        let asr = asr_ms.map(|ms| format!("asr={ms}ms ")).unwrap_or_default();
        let mut detail = format!("[latency][{}] {asr}translate={translate_ms}ms output={output_ms}ms total={total_ms}ms", spec.kind);
        if !matches!(spec.kind, "mic" | "speaker") {
            self.step(&detail);
            return;
        }
        let translate = if spec.realtime { Stage::RealtimeTranslate } else { Stage::Translate };
        let mut stages = vec![(translate, translate_ms as f64), (Stage::Output, output_ms as f64)];
        // Realtime recognition's time is not known: the server does not give it.
        if !spec.realtime {
            stages.push((Stage::Total, total_ms as f64));
        }
        if aborted {
            detail.push_str(" publication=aborted");
        }
        let event = if aborted { Diagnosed::MessageAborted } else { Diagnosed::Message };
        let slow_asr = asr_ms.is_some_and(|ms| ms as f64 >= astarot_transcription::diagnostics::SLOW_ASR_MS);
        self.transcription.diagnostics.record(spec.kind, event, &stages, Some(detail), slow_asr);
    }

    /// The translations of a message to every destination (`getInputTranslate`,
    /// `getOutputTranslate`), in slot order; several targets at the same time.
    /// `voices`: who spoke the message (#1034), for the AI providers.
    fn translate_message(
        &self,
        spec: &Spec,
        snapshot: &Snapshot,
        message: &str,
        voices: Option<&Voices>,
    ) -> Result<Vec<super::translation::Translated>, String> {
        let targets: Vec<(String, String)> = if spec.multi_target {
            snapshot.target.enabled().map(|(_, target)| (target.language.clone(), target.country.clone())).collect()
        } else {
            let own = snapshot.your.first();
            vec![own.map(|own| (own.language.clone(), own.country.clone())).unwrap_or_default()]
        };
        let one = |(language, country): &(String, String)| {
            self.translate(
                &snapshot.engine,
                &snapshot.weight,
                snapshot.source_language.as_deref(),
                language,
                country,
                message,
                voices,
                snapshot.history_generation,
            )
        };
        if targets.len() <= 1 {
            return targets.iter().map(one).collect();
        }
        std::thread::scope(|scope| {
            let handles: Vec<_> = targets.iter().map(|target| scope.spawn(move || one(target))).collect();
            handles
                .into_iter()
                .map(|h| {
                    // A thread that ended abnormally is not the GPU running out of memory (#394):
                    // only `Err` from the engine takes that path and turns translation off. This
                    // destination failed like an engine that could not translate it.
                    h.join().unwrap_or_else(|_| {
                        self.step("Translation: a translation thread ended abnormally");
                        Ok(super::translation::Translated { text: message.to_string(), success: false, provenance: "failed" })
                    })
                })
                .collect()
        })
    }

    /// The readings of a text (`convertMessageToTransliteration`). Without the dictionary there
    /// are none: the message goes out without them (Python failed the whole message).
    fn readings(&self, text: &str, snapshot: &Snapshot) -> Value {
        if !snapshot.hiragana && !snapshot.romaji {
            return Value::Array(Vec::new());
        }
        let tokenizer = self
            .messages()
            .readings
            .get_or_init(|| (self.services().messages.transliteration)(self.config().environment()))
            .clone();
        match astarot_translation::transliteration::convert(tokenizer.as_ref(), text, snapshot.hiragana, snapshot.romaji) {
            Ok(readings) => Value::Array(readings),
            Err(_) => {
                if !self.messages().no_readings_noted.swap(true, Ordering::SeqCst) {
                    let reason = tokenizer.unavailable_reason().map(|r| format!(" ({r})")).unwrap_or_default();
                    self.step(&format!("Transliteration: no dictionary{reason}; messages go out without readings"));
                }
                Value::Array(Vec::new())
            }
        }
    }

    /// One output of a message failed: kept in `failures` and told to the UI while the message
    /// is still wanted (`_runMessageSink`).
    pub(super) fn output_failed(
        &self,
        output: &str,
        spec: &Spec,
        id: Option<&String>,
        current: &dyn Fn() -> bool,
        failures: &mut Vec<Value>,
    ) {
        let failure = json!({ "output": output, "error_code": UiErrorCode::MessageOutputFailed.as_str() });
        failures.push(failure);
        self.step(&format!("Message output failed: {output}"));
        if current() {
            let data =
                json!({ "id": id, "source": spec.kind, "output": output, "error_code": UiErrorCode::MessageOutputFailed.as_str() });
            self.notify_error(
                super::run_endpoint("message_output_error"),
                ErrorReply::new(UiErrorCode::MessageOutputFailed, data),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn speak(
        &self,
        stage: SpeechStage,
        spec: &Spec,
        snapshot: &Snapshot,
        id: Option<&String>,
        message: &str,
        outcomes: &[super::translation::Translated],
        (voice_generation, started_ns, file_run): (Option<u64>, i64, Option<u64>),
        current: &dyn Fn() -> bool,
        failures: &mut Vec<Value>,
    ) {
        let Some(hook) = self.messages().hooks.read().unwrap().speech.clone() else { return };
        if !current() {
            return;
        }
        let event = SpokenMessage {
            stage,
            kind: spec.kind,
            id: id.cloned(),
            message: message.to_string(),
            translations: outcomes.iter().map(|o| o.text.clone()).collect(),
            success: outcomes.iter().map(|o| o.success).collect(),
            provenance: outcomes.iter().map(|o| o.provenance).collect(),
            target_slots: snapshot.target_slots(),
            destinations: snapshot.destinations().clone(),
            translation_enabled: snapshot.translation_enabled,
            voice_generation,
            started_ns,
            file_run,
            source_language: snapshot.source_language.clone(),
        };
        if hook(&event).is_err() {
            self.output_failed("tts", spec, id, current, failures);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn speak_translated(
        &self,
        spec: &Spec,
        snapshot: &Snapshot,
        id: Option<&String>,
        message: &str,
        outcomes: &[super::translation::Translated],
        voice: (Option<u64>, i64, Option<u64>),
        current: &dyn Fn() -> bool,
        failures: &mut Vec<Value>,
    ) {
        self.speak(SpeechStage::Translated, spec, snapshot, id, message, outcomes, voice, current, failures);
    }

    /// `chatMessage`.
    fn send_message_box(self: &Arc<Self>, data: &Value) -> Reply {
        // Python read both keys at once and let a missing one raise: 500.
        let (Some(id), Some(message)) = (data.get("id"), data.get("message")) else {
            return Reply::status(500, "Internal error");
        };
        let Some(text) = message.as_str() else { return Reply::status(500, "Internal error") };
        if self.shutdown_requested() {
            return ok(Value::Null);
        }
        let id_text = id.as_str().map(str::to_string).unwrap_or_else(|| id.to_string());
        // The user sends text themselves: proxy conversation yields at once (#1563).
        if !text.trim().is_empty() {
            self.proxy_user_typed();
        }
        if text.is_empty() {
            return ok(json!({ "id": id, "original": { "message": "", "transliteration": [] }, "translations": [] }));
        }
        // The receiver's stamp: a stop while this waited in the queue refuses its speech.
        let stamped = data.get("_voice_generation").and_then(Value::as_u64);
        // A saved phrase with audio (#1746): the audio plays in place of reading its words aloud.
        // The words go everywhere else as typed text does.
        let saved_phrase = data
            .get("saved_phrase")
            .and_then(Value::as_str)
            .and_then(|slot| crate::config::schema::SAVED_PHRASE_IDS.iter().copied().find(|id| *id == slot))
            .filter(|slot| self.saved_phrase_has_audio(slot))
            .and_then(|slot| self.voice().map(|voice| (voice, slot)));
        if let Some((voice, slot)) = saved_phrase {
            voice.expect_saved_phrase(&id_text, slot);
        }
        let processed = self.process_message_stamped(
            &CHAT,
            text,
            None,
            Some(id_text.clone()),
            None,
            None,
            stamped,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        if let Some((voice, _)) = saved_phrase {
            voice.forget_saved_phrase(&id_text);
        }
        match processed {
            Some(mut result) => {
                // The id goes back as the UI sent it.
                result["id"] = id.clone();
                ok(result)
            }
            None => ok(Value::Null),
        }
    }

    // ------------------------------------------------------------ the conversation log

    /// Resolves the destination while holding the writer lock, including when starting up.
    fn resolve_log_directory(&self, log: &mut ConversationLog) -> PathBuf {
        let config = self.config();
        if let Some(path) = config.read_json(keys::CONVERSATION_LOG_DIRECTORY).as_str() {
            let path = PathBuf::from(path);
            match check_log_directory(&path) {
                Ok(()) => return path,
                Err(code) => self.reset_log_directory(log, code),
            }
        }
        PathBuf::from(config.read(keys::PATH_LOGS))
    }

    fn reset_log_directory(&self, log: &mut ConversationLog, code: UiErrorCode) {
        let _ = self.config().write_json(keys::CONVERSATION_LOG_DIRECTORY, Value::Null);
        log.destination_error = Some(code);
        let default = self.config().read(keys::PATH_LOGS);
        if log.file.as_ref().is_some_and(|(file, _)| file.parent() != Some(Path::new(&default))) {
            log.start(Path::new(&default));
        }
        self.step(code.as_str());
    }

    pub(super) fn conversation_log_directory(&self) -> PathBuf {
        self.resolve_log_directory(&mut self.messages().log.lock().unwrap())
    }

    fn log_directory_reply(&self, data: Option<&Value>) -> Reply {
        let mut log = self.messages().log.lock().unwrap();
        let path = match data {
            None => self.resolve_log_directory(&mut log),
            Some(value) => {
                let selected = match value {
                    Value::Null => Ok(None),
                    Value::String(path) => check_log_directory(Path::new(path)).map(|()| Some(path)),
                    _ => Err(UiErrorCode::LogDirectoryInvalid),
                };
                let path = match selected {
                    Ok(path) => {
                        let _ = self.config().write_json(keys::CONVERSATION_LOG_DIRECTORY, json!(path));
                        log.destination_error = None;
                        path.map_or_else(|| PathBuf::from(self.config().read(keys::PATH_LOGS)), PathBuf::from)
                    }
                    Err(code) => {
                        self.reset_log_directory(&mut log, code);
                        return Reply::status(400, json!({ "path": self.config().read_json(keys::PATH_LOGS), "error_code": code.as_str() }));
                    }
                };
                if log.file.as_ref().is_some_and(|(file, _)| file.parent() != Some(&path)) {
                    log.start(&path);
                }
                path
            }
        };
        ok(json!({ "path": path, "error_code": log.destination_error.map(UiErrorCode::as_str) }))
    }

    fn write_conversation_log(&self, line: &str) -> std::io::Result<bool> {
        let mut log = self.messages().log.lock().unwrap();
        let custom = !self.config().read_json(keys::CONVERSATION_LOG_DIRECTORY).is_null();
        if custom && log.file.as_ref().and_then(|(file, _)| file.parent()).is_some_and(|parent| !parent.is_dir()) {
            self.reset_log_directory(&mut log, UiErrorCode::LogDirectoryMissing);
        }
        if self.config().read_json(keys::CONVERSATION_LOG_DIRECTORY).is_null() && log.file.as_ref().is_some_and(|(_, file)| file.is_none()) {
            std::fs::create_dir_all(self.config().read(keys::PATH_LOGS))?;
        }
        let result = log.write(line);
        if result.is_err() && !self.config().read_json(keys::CONVERSATION_LOG_DIRECTORY).is_null() {
            // A failed write might have appended part of the line. Resume at the default on
            // the next message so the line cannot be duplicated.
            self.reset_log_directory(&mut log, UiErrorCode::LogDirectoryUnwritable);
        }
        result
    }

    /// Opens a new conversation log when the feature is on.
    pub(crate) fn start_conversation_log(&self) {
        let mut log = self.messages().log.lock().unwrap();
        if self.config().read(keys::LOGGER_FEATURE) {
            let directory = self.resolve_log_directory(&mut log);
            log.start(&directory);
        }
    }

    pub(crate) fn stop_conversation_log(&self) {
        self.messages().log.lock().unwrap().stop();
    }

    fn set_logger(&self, on: bool) -> Reply {
        let config = self.config();
        let mut log = self.messages().log.lock().unwrap();
        if config.read(keys::LOGGER_FEATURE) != on {
            if on {
                let path = self.resolve_log_directory(&mut log);
                log.start(&path);
            } else {
                log.stop();
            }
            let _ = config.write(keys::LOGGER_FEATURE, on);
        }
        ok(config.read_json(keys::LOGGER_FEATURE))
    }

}

fn check_log_directory(path: &Path) -> Result<(), UiErrorCode> {
    const UNWRITABLE: UiErrorCode = UiErrorCode::LogDirectoryUnwritable;
    if !path.is_absolute() {
        return Err(UiErrorCode::LogDirectoryNotAbsolute);
    }
    match path.metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(UiErrorCode::LogDirectoryNotDirectory),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(UiErrorCode::LogDirectoryMissing),
        Err(_) => return Err(UNWRITABLE),
    }

    static PROBE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..16 {
        let id = PROBE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let probe = path.join(format!(".astarot-log-check-{}-{id}", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(file) => {
                drop(file);
                return std::fs::remove_file(probe).map_err(|_| UNWRITABLE);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(UNWRITABLE),
        }
    }
    Err(UNWRITABLE)
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.with("/run/send_message_box", WAIT, |core, data| core.send_message_box(data));
    b.with("/get/data/path_logs", super::routes::OPEN, |core, _| core.log_directory_reply(None));
    b.with("/set/data/path_logs", super::routes::OPEN, |core, data| core.log_directory_reply(Some(data)));
    b.get("/get/data/logger_feature", super::routes::OPEN, keys::LOGGER_FEATURE);
    b.with("/set/enable/logger_feature", super::routes::OPEN, |core, _| core.set_logger(true));
    b.with("/set/disable/logger_feature", super::routes::OPEN, |core, _| core.set_logger(false));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(first: bool) -> MessageFormat {
        <MessageFormat as crate::config::SettingValue>::from_stored(&json!({
            "message": { "prefix": "", "suffix": "" },
            "separator": "\n",
            "translation": { "prefix": "(", "separator": " / ", "suffix": ")" },
            "translation_first": first,
        }))
    }

    #[test]
    fn messages_are_formatted_as_python_formats_them() {
        let translations = vec!["Hello".to_string(), "Hallo".to_string()];
        assert_eq!(format_message(&parts(false), &translations, "こんにちは"), "こんにちは\n(Hello / Hallo)");
        assert_eq!(format_message(&parts(true), &translations, "こんにちは"), "(Hello / Hallo)\nこんにちは");
        assert_eq!(format_message(&parts(false), &translations, ""), "(Hello / Hallo)");
        assert_eq!(format_message(&parts(false), &[], "こんにちは"), "こんにちは");
    }

    #[test]
    fn the_word_filter_matches_whole_words_and_any_japanese() {
        let words = json!(["bad", "ばか"]);
        assert!(word_filtered(&words, "That is BAD."));
        assert!(!word_filtered(&words, "a badge"));
        assert!(word_filtered(&words, "おまえはばかだ"));
        assert!(!word_filtered(&json!([]), "anything"));
        assert!(word_filtered(&json!(["a b"]), "x a b y"));
    }

    #[test]
    fn the_specs_differ_where_python_said() {
        assert_eq!((CHAT.word_filter, CHAT.clipboard, CHAT.websocket_type), (false, false, "CHAT"));
        assert_eq!((OCR.chatbox, OCR.small_log, OCR.payload_source), (None, false, Some("ocr")));
        // Realtime captions have their own rows on the large log; the game audio's finals go to
        // the small log as its messages do (#447).
        let logs = [SPEAKER, REALTIME_SPEAKER, MIC, REALTIME_MIC, CHAT, OCR].map(|spec| (spec.small_log, spec.large_log));
        assert_eq!(logs, [(true, true), (true, false), (false, true), (false, false), (false, true), (false, true)]);
        assert_eq!((REALTIME_SPEAKER.chatbox, REALTIME_MIC.chatbox), (None, Some(keys::SEND_MESSAGE_TO_VRC)));
        let readings = [SPEAKER, MIC, REALTIME_MIC].map(|spec| spec.readings_by_own_language);
        assert_eq!(readings, [false, true, false]);
    }

    #[test]
    fn a_queued_small_log_rechecks_listening_and_the_caption_route() {
        use std::sync::{atomic::{AtomicBool, Ordering}, mpsc};
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::OVERLAY_SMALL_LOG, true).unwrap();
        let (shown, pictures) = mpsc::channel();
        core.set_message_hooks(Some(Arc::new(move |_| {
            shown.send(()).unwrap();
            Ok(())
        })), None);
        for (listening, route, flip) in [(false, true, false), (true, false, false), (true, true, false), (true, true, true)] {
            core.config().set("ROUTE_SWITCHES", json!({"speaker_caption":{"on":true}})).unwrap();
            let (release, wait) = mpsc::channel();
            core.draw_after_captions(Box::new(move || wait.recv_timeout(Duration::from_secs(10)).unwrap()));
            let active = Arc::new(AtomicBool::new(true));
            let allowed = active.clone();
            // Change translation after the worker has selected the text, during
            // its check immediately before showing the picture.
            let toggle = Arc::new(AtomicBool::new(false));
            let pending = toggle.clone();
            let config = core.config().clone();
            let guard: Guard = Arc::new(move || {
                if pending.swap(false, Ordering::SeqCst) {
                    config.set("ROUTE_SWITCHES", json!({"speaker_caption":{"translate":false}})).unwrap();
                }
                allowed.load(Ordering::SeqCst)
            });
            let before = core.overlay_captions_queued();
            core.process_message(&REALTIME_SPEAKER, "hello", None, None, None, Some(guard)).unwrap();
            assert!(core.overlay_captions_queued() > before);
            active.store(listening, Ordering::SeqCst);
            core.config().set("ROUTE_SWITCHES", json!({"speaker_caption":{"on":route,"translate":true}})).unwrap();
            let (done, finished) = mpsc::channel();
            core.draw_after_captions(Box::new(move || done.send(()).unwrap()));
            toggle.store(flip, Ordering::SeqCst);
            release.send(()).unwrap();
            finished.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(pictures.try_recv().is_ok(), listening && route);
        }
    }

    #[test]
    fn turning_off_vrchat_after_admission_keeps_the_same_reason_as_turning_it_off_before() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::SEND_MESSAGE_TO_VRC, true).unwrap();
        let admitted = core.admit_message(&REALTIME_MIC, None, true);
        let switched = std::cell::Cell::new(false);
        let result = core.process_realtime(
            &REALTIME_MIC, "hello", "id".into(), Arc::new(|| true), admitted, None, 0,
            Voices { session: "session".into(), speakers: vec![], voiced_ms: None, hint: String::new() },
            RealtimeOutput {
                valid: Arc::new(|| true),
                send: &|send| {
                    switched.set(true);
                    core.config().write(keys::SEND_MESSAGE_TO_VRC, false).unwrap();
                    send()
                },
            },
        ).unwrap();
        assert!(switched.get());
        assert_eq!(result["delivery_reason"], "vrchat_off");
        assert!(result["delivery_outcome"].is_null());
    }

    #[test]
    fn only_a_message_that_went_out_moves_the_chatbox_order_on() {
        // [`test_message_delivery_revocation.py`] (`osc_lifecycle_wait_rechecks_publication`).
        //
        // [`test_message_delivery_revocation.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_message_delivery_revocation.py
        let mut order = ChatboxOrder::default();
        let sent: std::cell::RefCell<Vec<u64>> = Default::default();
        let mut send = |sequence: u64, goes_out: bool| {
            order.send(sequence, || {
                if goes_out {
                    sent.borrow_mut().push(sequence);
                }
                Ok(goes_out)
            })
        };
        // Message 3 is skipped at the last moment: message 2, admitted earlier, still goes out.
        assert_eq!(send(3, false).unwrap(), Chatbox::Withheld);
        assert_eq!(send(2, true).unwrap(), Chatbox::Sent);
        // Message 4 went out: message 3 is late and is not sent after it, and the order says
        // which message went out first (RR-10, #1999).
        assert_eq!(send(4, true).unwrap(), Chatbox::Sent);
        assert_eq!(send(3, true).unwrap(), Chatbox::Superseded { newer: 4 });
        // A failed send does not move the order on either.
        assert!(order.send(6, || Err(std::io::Error::other("closed"))).is_err());
        let mut send = |sequence: u64| order.send(sequence, || Ok(true));
        assert_eq!(send(5).unwrap(), Chatbox::Sent);
        assert_eq!(*sent.borrow(), [2, 4]);
    }

    #[test]
    fn each_start_of_the_conversation_log_writes_its_own_file_and_a_stop_writes_nowhere() {
        // [`test_conversation_logger.py`].
        //
        // [`test_conversation_logger.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_conversation_logger.py
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let mut log = ConversationLog::default();
        assert!(!log.write("[CHAT] before").unwrap(), "off: nothing is written");
        log.start(first.path());
        assert!(log.write("[CHAT] one").unwrap());
        // A new start replaces the open file without a stop.
        log.start(second.path());
        assert!(log.write("[CHAT] two").unwrap());
        log.stop();
        assert!(!log.write("[CHAT] after").unwrap());

        let read = |dir: &tempfile::TempDir| -> String {
            std::fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
                .collect()
        };
        let (first, second) = (read(&first), read(&second));
        assert!(first.ends_with(" - log - INFO - [CHAT] one\n") && first.lines().count() == 1, "{first}");
        assert!(second.ends_with(" - log - INFO - [CHAT] two\n") && second.lines().count() == 1, "{second}");
    }
}
