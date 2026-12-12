//! The typed values the endpoints take from a request.
//!
//! Each type decodes the request's value (the JSON the UI sent) by the rule its endpoint has
//! always used: the Python backend's `str(data)`, `int(data)` or `float(data)`, or its own shape.
//! A decoding never fails: where Python raised, the type holds `None`, and the endpoint answers as
//! it did then. A handler registered with `Builder::command` receives one of these and never sees
//! the JSON or the coercions.
//!
//! An object an endpoint takes is decoded here too, field by field (#1476): a missing or an
//! unknown field refuses the object (the input is `Option<T>`, and `None` refuses it), and the
//! endpoint's rule says what a field of the wrong type does. The overlays' settings and the VR
//! page's window and layout messages are decoded this way.
//!
//! The speech servers', the speech's and the direct voice's settings have a normalization of
//! their own, which `config.json` is read with too, and their inputs make their settings with it:
//! there a missing field takes its default or keeps the saved value, as each endpoint did, and an
//! unknown field or one of the wrong type refuses the object.
//!
//! Realtime recognition's settings are read the same way, with their own normalization. Its other
//! requests and the main switches read only some fields of an object and leave the rest: the
//! source a request names, the generation the queue stamps on a start or a switch's ON, and the
//! reason Settings gives for a pause or a resume.
//!
//! The requests of the speech servers, TTS and the voice conversion are read field by field too: a
//! bundled server's start and stop, TTS's switch, a model's options, a speech engine's check, the
//! direct voice's start, a voice audition, and a runtime's setup and its cancel. A missing or an
//! unknown field, or one of the wrong type or out of its range, refuses the request, with two
//! exceptions that keep what the handlers did: the direct voice's start reads only its own fields
//! and the generation the queue stamps on it, and in-app VOICEVOX's check does not read its URL.
//! A runtime's setup keeps its consent and its runtime for the setup to refuse with their own
//! codes.
//!
//! The tabs' engines and languages are read tab by tab and slot by slot: a missing or an unknown
//! tab, slot or field refuses the object, and so does an engine that is not a string. A slot whose
//! language and country are not a pair of the recognition table, or whose `enable` is not a
//! boolean, keeps the saved slot, and the setting's check keeps the saved engine of a tab whose
//! engine cannot be selected now.

use super::coerce::{python_float, python_int, python_str, truthy};
use crate::config::{LanguageChoice, Own, SlotsOfTab, TABS, Targets};
use crate::languages::known_language;
use crate::voice_settings::{DirectMode, RETIRED_ENGINE, follows_devices, normalize_direct, normalize_realtime};
use astarot_audio_routing::graph::{Endpoint, parse_source};
use astarot_audio_routing::selection::Source;
use astarot_speech_server::Profile;
use astarot_speech_server::settings::{Settings as SpeechServerSettings, normalize_settings};
use astarot_tts::settings::{VOICEVOX_CORE, VoiceSettings};
use astarot_voice_conversion::runtime::SetupRequest;
use serde_json::{Map, Number, Value, json};
use std::marker::PhantomData;

/// How an endpoint reads the value its request carries.
pub trait FromRequest: Sized {
    fn from_request(data: &Value) -> Self;
}

/// A request that sets a setting whose value is an object: the value it makes of the saved one.
/// A field the request leaves to the saved value keeps it, and the saved order of the fields
/// stays. The key's check then stores the value as it always did.
pub trait ObjectSetting {
    fn setting(&self, saved: &Value) -> Value;
}

/// The value as the UI sent it, for a key's own check to read.
impl FromRequest for Value {
    fn from_request(data: &Value) -> Self {
        data.clone()
    }
}

/// A write of a setting whose value is never such an object, made against the value it read
/// (`/set/data/usage_presets`, AR-07 in `docs/spec/atomicity.md`): `{"value": …, "expected": …}`
/// stores `value` only while the saved value is still `expected`. A request of any other shape is
/// the value itself ([`ExpectedWrite::Any`]), stored whatever is saved, as before; the key's check
/// decides what it keeps of either.
#[derive(Clone, Debug, PartialEq)]
pub enum ExpectedWrite {
    Any(Value),
    Expecting { value: Value, expected: Value },
}

impl FromRequest for ExpectedWrite {
    fn from_request(data: &Value) -> Self {
        match exactly(data, &["value", "expected"]) {
            Some(object) => ExpectedWrite::Expecting { value: object["value"].clone(), expected: object["expected"].clone() },
            None => ExpectedWrite::Any(data.clone()),
        }
    }
}

/// `str(data)`: the text of any value, as the Python backend made it (`null` is `"None"`).
#[derive(Clone, Debug, PartialEq)]
pub struct Text(pub String);

impl FromRequest for Text {
    fn from_request(data: &Value) -> Self {
        Text(python_str(data))
    }
}

/// `str(data).strip()`: a key or a title, without the spaces around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Trimmed(pub String);

impl FromRequest for Trimmed {
    fn from_request(data: &Value) -> Self {
        Trimmed(python_str(data).trim().to_string())
    }
}

/// `str(data) if data else None`: text, or none for a value Python read as false.
#[derive(Clone, Debug, PartialEq)]
pub struct TextIfAny(pub Option<String>);

impl FromRequest for TextIfAny {
    fn from_request(data: &Value) -> Self {
        TextIfAny(truthy(data).then(|| python_str(data)))
    }
}

/// `int(data)`: a whole number, or `None` where Python raised.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Int(pub Option<i64>);

impl FromRequest for Int {
    fn from_request(data: &Value) -> Self {
        Int(python_int(data))
    }
}

/// `float(data)`: a number, or `None` where Python raised. A boolean counts (`True` is 1.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Float(pub Option<f64>);

impl FromRequest for Float {
    fn from_request(data: &Value) -> Self {
        Float(python_float(data))
    }
}

/// `float(data)` of a value that is not a boolean, as the recognition thresholds read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure(pub Option<f64>);

impl FromRequest for Measure {
    fn from_request(data: &Value) -> Self {
        Measure((!data.is_boolean()).then(|| python_float(data)).flatten())
    }
}

/// A chat reading region as the UI sends it: an object whose decimals are rounded to four places
/// (`round(value, 4)`), so the slider's jitter does not reach `config.json`. Anything else is kept
/// as it came, for the key's check to refuse.
#[derive(Clone, Debug, PartialEq)]
pub struct Region(pub Value);

impl FromRequest for Region {
    fn from_request(data: &Value) -> Self {
        let round4 = |value: &Value| match value {
            Value::Number(n) if n.is_f64() => {
                n.as_f64().and_then(|f| Number::from_f64(crate::config::round_decimal(f, 4))).map_or_else(|| value.clone(), Value::Number)
            }
            other => other.clone(),
        };
        Region(match data {
            Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), round4(v))).collect::<Map<_, _>>()),
            other => other.clone(),
        })
    }
}

/// The translation weight a request chooses (`setCtranslate2WeightType`): `str(data)`, or an
/// object with `weight_type` and `accept_non_commercial_license` (only `true` accepts).
#[derive(Clone, Debug, PartialEq)]
pub struct WeightChoice {
    pub weight: String,
    pub accepted: bool,
}

impl FromRequest for WeightChoice {
    fn from_request(data: &Value) -> Self {
        match data {
            Value::Object(object) => WeightChoice {
                weight: object.get("weight_type").map_or_else(|| "None".to_string(), python_str),
                accepted: object.get("accept_non_commercial_license") == Some(&json!(true)),
            },
            other => WeightChoice { weight: python_str(other), accepted: false },
        }
    }
}

/// The fields of an object that has exactly `names`, or `None`: a missing or an unknown field
/// refuses the object. The settings' checks compare a value with the saved object, whose fields
/// are always its default's, the same names (`config/schema.rs`).
fn exactly<'a>(data: &'a Value, names: &[&str]) -> Option<&'a Map<String, Value>> {
    let object = data.as_object()?;
    (object.len() == names.len() && names.iter().all(|name| object.contains_key(*name))).then_some(object)
}

/// The fields of an object that has some of `names`, at least one, or `None`: an unknown field,
/// or none, refuses the object. A change of a setting names what it changes (AR-07 in
/// `docs/spec/atomicity.md`), and the saved value keeps the rest.
fn some_of<'a>(data: &'a Value, names: &[&str]) -> Option<&'a Map<String, Value>> {
    let object = data.as_object()?;
    (!object.is_empty() && object.keys().all(|key| names.contains(&key.as_str()))).then_some(object)
}

/// A whole number as the JSON carries it, of either sign and up to `u64::MAX`.
fn whole(value: &Value) -> Option<Number> {
    match value {
        Value::Number(number) if !number.is_f64() => Some(number.clone()),
        _ => None,
    }
}

/// The saved object with the given fields in place; the order of its fields stays.
fn merged<const N: usize>(saved: &Value, given: [(&str, Option<Value>); N]) -> Value {
    let mut value = saved.clone();
    if let Some(fields) = value.as_object_mut() {
        for (name, given) in given {
            if let Some(given) = given {
                fields.insert(name.to_string(), given);
            }
        }
    }
    value
}

/// What a VR subtitle log follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogTracker {
    Hmd,
    LeftHand,
    RightHand,
}

impl LogTracker {
    fn parse(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "HMD" => Some(Self::Hmd),
            "LeftHand" => Some(Self::LeftHand),
            "RightHand" => Some(Self::RightHand),
            _ => None,
        }
    }

    /// The name the setting saves.
    pub fn name(self) -> &'static str {
        match self {
            Self::Hmd => "HMD",
            Self::LeftHand => "LeftHand",
            Self::RightHand => "RightHand",
        }
    }
}

/// A VR subtitle log's settings as the UI sends them (`/set/data/overlay_small_log_settings` and
/// `/set/data/overlay_large_log_settings`; `_overlay_small_validator` in Python). The value is
/// refused unless it is an object with exactly [`LogWindow::FIELDS`]. A field whose value is not
/// of its type is `None` here and keeps the saved value: the tracker is one of [`LogTracker`], the
/// place, the turn, the opacity and the scale are any number (saved as decimals), and the two
/// durations are any whole number.
#[derive(Clone, Debug, PartialEq)]
pub struct LogWindow {
    pub tracker: Option<LogTracker>,
    pub x_pos: Option<f64>,
    pub y_pos: Option<f64>,
    pub z_pos: Option<f64>,
    pub x_rotation: Option<f64>,
    pub y_rotation: Option<f64>,
    pub z_rotation: Option<f64>,
    pub opacity: Option<f64>,
    pub ui_scaling: Option<f64>,
    pub display_duration: Option<Number>,
    pub fadeout_duration: Option<Number>,
}

impl LogWindow {
    /// The setting's fields, in the order of its default.
    pub const FIELDS: [&str; 11] = [
        "x_pos", "y_pos", "z_pos", "x_rotation", "y_rotation", "z_rotation", "display_duration", "fadeout_duration", "opacity",
        "ui_scaling", "tracker",
    ];
}

impl FromRequest for Option<LogWindow> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &LogWindow::FIELDS)?;
        let number = |name: &str| object[name].as_f64();
        Some(LogWindow {
            tracker: LogTracker::parse(&object["tracker"]),
            x_pos: number("x_pos"),
            y_pos: number("y_pos"),
            z_pos: number("z_pos"),
            x_rotation: number("x_rotation"),
            y_rotation: number("y_rotation"),
            z_rotation: number("z_rotation"),
            opacity: number("opacity"),
            ui_scaling: number("ui_scaling"),
            display_duration: whole(&object["display_duration"]),
            fadeout_duration: whole(&object["fadeout_duration"]),
        })
    }
}

impl ObjectSetting for LogWindow {
    fn setting(&self, saved: &Value) -> Value {
        let number = |n: Option<f64>| n.map(|n| json!(n));
        merged(saved, [
            ("tracker", self.tracker.map(|tracker| json!(tracker.name()))),
            ("x_pos", number(self.x_pos)),
            ("y_pos", number(self.y_pos)),
            ("z_pos", number(self.z_pos)),
            ("x_rotation", number(self.x_rotation)),
            ("y_rotation", number(self.y_rotation)),
            ("z_rotation", number(self.z_rotation)),
            ("opacity", number(self.opacity)),
            ("ui_scaling", number(self.ui_scaling)),
            ("display_duration", self.display_duration.clone().map(Value::Number)),
            ("fadeout_duration", self.fadeout_duration.clone().map(Value::Number)),
        ])
    }
}

/// Where the desktop captions sit on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionPosition {
    Bottom,
    Top,
}

impl CaptionPosition {
    /// The name the setting saves.
    pub fn name(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
        }
    }
}

/// The desktop captions' settings as the UI sends them (`/set/data/overlay_desktop_settings`).
/// The value is refused unless it is an object with exactly [`DesktopCaptions::FIELDS`], and when
/// any field is a boolean. A field out of its range or not of its type is `None` here and keeps the
/// saved value: the position is "bottom" or "top", the font size a whole number of px from 16 to 72,
/// the display duration a whole number of seconds from 1 to 60, and the opacity a number from 0 to
/// 1 (saved as a decimal).
#[derive(Clone, Debug, PartialEq)]
pub struct DesktopCaptions {
    pub position: Option<CaptionPosition>,
    pub font_size: Option<i64>,
    pub display_duration: Option<i64>,
    pub opacity: Option<f64>,
}

impl DesktopCaptions {
    /// The setting's fields, in the order of its default.
    pub const FIELDS: [&str; 4] = ["position", "font_size", "display_duration", "opacity"];
}

impl FromRequest for Option<DesktopCaptions> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &DesktopCaptions::FIELDS)?;
        if object.values().any(Value::is_boolean) {
            return None;
        }
        let whole_in = |name: &str, low: i64, high: i64| object[name].as_i64().filter(|n| (low..=high).contains(n));
        Some(DesktopCaptions {
            position: match object["position"].as_str() {
                Some("bottom") => Some(CaptionPosition::Bottom),
                Some("top") => Some(CaptionPosition::Top),
                _ => None,
            },
            font_size: whole_in("font_size", 16, 72),
            display_duration: whole_in("display_duration", 1, 60),
            opacity: object["opacity"].as_f64().filter(|n| (0.0..=1.0).contains(n)),
        })
    }
}

impl ObjectSetting for DesktopCaptions {
    fn setting(&self, saved: &Value) -> Value {
        merged(saved, [
            ("position", self.position.map(|position| json!(position.name()))),
            ("font_size", self.font_size.map(|n| json!(n))),
            ("display_duration", self.display_duration.map(|n| json!(n))),
            ("opacity", self.opacity.map(|n| json!(n))),
        ])
    }
}

/// Where the desktop captions' window was dragged (`/set/data/overlay_desktop_placement`): `{x, y}`
/// in whole physical pixels within ±100000, or both null for the band of the position setting.
/// Anything else is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopPlacement {
    Band,
    At { x: i64, y: i64 },
}

impl DesktopPlacement {
    /// The setting's fields, in the order of its default.
    pub const FIELDS: [&str; 2] = ["x", "y"];
    /// How far from the main monitor's corner the window may be, in physical pixels.
    pub const LIMIT: i64 = 100_000;
}

impl FromRequest for Option<DesktopPlacement> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &DesktopPlacement::FIELDS)?;
        let (x, y) = (&object["x"], &object["y"]);
        if x.is_null() && y.is_null() {
            return Some(DesktopPlacement::Band);
        }
        let place = |v: &Value| v.as_i64().filter(|n| (-DesktopPlacement::LIMIT..=DesktopPlacement::LIMIT).contains(n));
        Some(DesktopPlacement::At { x: place(x)?, y: place(y)? })
    }
}

impl ObjectSetting for DesktopPlacement {
    fn setting(&self, _saved: &Value) -> Value {
        match *self {
            DesktopPlacement::Band => json!({ "x": null, "y": null }),
            DesktopPlacement::At { x, y } => json!({ "x": x, "y": y }),
        }
    }
}

/// The captions of the input and output flow (`/set/data/io_flow_overlay_settings`): `desktop`,
/// whether they show over the desktop, and `count`, how many of the last flows they show, a whole
/// number from 1 to 3. Anything else is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoFlowOverlay {
    pub desktop: bool,
    pub count: u8,
}

impl IoFlowOverlay {
    /// The setting's fields, in the order of its default.
    pub const FIELDS: [&str; 2] = ["desktop", "count"];
}

impl FromRequest for Option<IoFlowOverlay> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &IoFlowOverlay::FIELDS)?;
        let desktop = object["desktop"].as_bool()?;
        let count = object["count"].as_i64().and_then(|count| u8::try_from(count).ok()).filter(|count| (1..=3).contains(count))?;
        Some(IoFlowOverlay { desktop, count })
    }
}

impl ObjectSetting for IoFlowOverlay {
    fn setting(&self, _saved: &Value) -> Value {
        json!({ "desktop": self.desktop, "count": self.count })
    }
}

/// Which of the VR page's windows are open (`/run/vr_panel_windows`, which the page alone sends):
/// the log and the pop-up, each open only when its field is `true`. Any other value, type or field
/// closes it; nothing is refused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VrPanelWindows {
    pub log: bool,
    pub popup: bool,
}

impl FromRequest for VrPanelWindows {
    fn from_request(data: &Value) -> Self {
        let open = |name: &str| data.get(name).and_then(Value::as_bool) == Some(true);
        VrPanelWindows { log: open("log"), popup: open("popup") }
    }
}

/// The log size the VR page drew (`/run/vr_panel_layout_rendered`): a list of two whole numbers,
/// its width and height in px. Anything else is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderedLayout {
    pub width: i64,
    pub height: i64,
}

impl FromRequest for Option<RenderedLayout> {
    fn from_request(data: &Value) -> Self {
        let [width, height] = data.as_array()?.as_slice() else { return None };
        Some(RenderedLayout { width: width.as_i64()?, height: height.as_i64()? })
    }
}

/// A change of the bundled speech servers' settings (`/set/data/speech_server_settings`): some rows
/// of [`normalize_settings`]'s, and some fields of each row (AR-07 in `docs/spec/atomicity.md`).
/// The `profile_order` the settings are answered with is left out whatever its value, and
/// `version`, when given, is 1. A row or a field the change leaves out keeps the saved value, so a
/// model put in by a download or by another window meanwhile stays. An unknown or misplaced field,
/// one of the wrong type or a device that is not one refuses the change (`None`). Each of those
/// rules is on one field of one row, so the change is checked over the defaults here; the handler
/// checks the settings it makes again.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeechServerSettingsChange {
    rows: Map<String, Value>,
    /// Only for clearing Listening's override. Compare the exact path shown by the picker.
    pub(crate) expected_listening_model: Option<String>,
}

impl FromRequest for Option<SpeechServerSettingsChange> {
    fn from_request(data: &Value) -> Self {
        let mut fields = data.clone();
        if let Some(object) = fields.as_object_mut() {
            object.remove("profile_order");
        }
        let expected_listening_model = match fields.as_object_mut()?.remove("expected_listening_model") {
            Some(Value::String(path)) if fields["profiles"] == json!({"asr":{"listening_model":""}}) => Some(path),
            Some(_) => return None,
            None => None,
        };
        normalize_settings(&fields).ok()?;
        let rows = fields.get("profiles").and_then(Value::as_object).cloned().unwrap_or_default();
        Some(SpeechServerSettingsChange { rows, expected_listening_model })
    }
}

impl ObjectSetting for SpeechServerSettingsChange {
    /// The saved settings with each field of the change in its row; the order of the rows and of
    /// their fields stays.
    fn setting(&self, saved: &Value) -> Value {
        let mut value = saved.clone();
        if let Some(rows) = value.get_mut("profiles").and_then(Value::as_object_mut) {
            for (profile, given) in &self.rows {
                let (Some(row), Some(given)) = (rows.get_mut(profile).and_then(Value::as_object_mut), given.as_object()) else {
                    continue;
                };
                for (name, field) in given {
                    row.insert(name.clone(), field.clone());
                }
            }
        }
        value
    }
}

impl SpeechServerSettingsChange {
    /// The settings the change makes of the saved ones, checked as a request's are: `None` when
    /// they are refused, which the boundary's check leaves only to a saved value of another shape.
    pub fn settings(&self, saved: &SpeechServerSettings) -> Option<SpeechServerSettings> {
        normalize_settings(&self.setting(&saved.to_json())).ok()
    }
}

/// A change of the speech settings (`/set/data/voice_settings`): some of [`VoiceSettings`]'s
/// fields, each a string. An unknown field, or a value that is not a string, refuses the change
/// (`None`); a field the change leaves out keeps the saved value. What each string may be, on the
/// core's platform, is the settings' check, which the handler applies to the settings the change
/// makes.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceSettingsChange(Map<String, Value>);

impl FromRequest for Option<VoiceSettingsChange> {
    fn from_request(data: &Value) -> Self {
        // The settings' fields: each one of theirs, and a string.
        VoiceSettings::read_fields(data).ok()?;
        Some(VoiceSettingsChange(data.as_object()?.clone()))
    }
}

impl ObjectSetting for VoiceSettingsChange {
    fn setting(&self, saved: &Value) -> Value {
        let mut value = saved.clone();
        if let Some(fields) = value.as_object_mut() {
            for (name, given) in &self.0 {
                fields.insert(name.clone(), given.clone());
            }
        }
        value
    }
}

/// A change of the direct voice's settings as the RVC page sends it
/// (`/set/data/direct_voice_settings`). Unless the engine is Seed-VC, an unknown field, or one of
/// the wrong type or out of its range, refuses the change (`None`).
#[derive(Clone, Debug, PartialEq)]
pub enum DirectVoiceSettings {
    /// The engine Seed-VC, which ran on Python and ended with it (decision 10): refused before
    /// any other field is read, and nothing is saved.
    Retired,
    /// Some of the settings' fields.
    Change(DirectVoiceChange),
}

/// Some fields of the direct voice's settings (AR-07 in `docs/spec/atomicity.md`). A field the
/// change leaves out keeps the saved value, so a model and an index put in by a download meanwhile
/// stay. Each of [`normalize_direct`]'s rules is on one field, so the change is checked over the
/// defaults here; the handler checks the settings it makes again.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectVoiceChange(Map<String, Value>);

impl FromRequest for Option<DirectVoiceSettings> {
    fn from_request(data: &Value) -> Self {
        if data.get("engine").and_then(Value::as_str) == Some(RETIRED_ENGINE) {
            return Some(DirectVoiceSettings::Retired);
        }
        normalize_direct(data)?;
        Some(DirectVoiceSettings::Change(DirectVoiceChange(data.as_object()?.clone())))
    }
}

impl ObjectSetting for DirectVoiceChange {
    fn setting(&self, saved: &Value) -> Value {
        let mut value = saved.clone();
        if let Some(fields) = value.as_object_mut() {
            for (name, given) in &self.0 {
                fields.insert(name.clone(), given.clone());
            }
        }
        value
    }
}

impl DirectVoiceChange {
    /// The settings the change makes of the saved ones, as [`normalize_direct`] keeps them: `None`
    /// when they are refused, which the boundary's check leaves only to a saved value of another
    /// shape.
    pub fn settings(&self, saved: &Value) -> Option<Value> {
        normalize_direct(&self.setting(saved))
    }
}

/// A change of realtime recognition's settings as the Settings page sends it
/// (`/set/data/realtime_asr_settings`): some of their fields, and of an object field (a source's
/// row, the vocabulary) some of its fields. A field the change leaves out keeps the saved value,
/// so a language or a model chosen meanwhile elsewhere stays (AR-07 in `docs/spec/atomicity.md`);
/// a field it sets to null takes its default, as the settings read null. The change is checked at
/// the boundary as [`normalize_realtime`] reads the settings, which `config.json` is read with
/// too: each of its rules reads one field, so a field it refuses over the defaults is refused over
/// any saved settings. An unknown or misplaced field, or one of the wrong type or out of its range,
/// refuses the object (`None`). `start_server`, which the versions before #1396 saved, is read for
/// its shape and left out.
#[derive(Clone, Debug, PartialEq)]
pub struct RealtimeSettingsChange(Map<String, Value>);

impl FromRequest for Option<RealtimeSettingsChange> {
    fn from_request(data: &Value) -> Self {
        normalize_realtime(data).ok()?;
        Some(RealtimeSettingsChange(data.as_object()?.clone()))
    }
}

impl ObjectSetting for RealtimeSettingsChange {
    /// The saved settings with the change's fields: an object field the saved settings have too
    /// takes the change's fields over its own, and any other field takes the change's value whole.
    /// A source's row keeps whether it follows the Device page: the saved settings write
    /// `follow_devices` only where it differs from what the device implies, so it is made explicit
    /// before the change's fields go over the row, and a change of the device alone keeps it.
    fn setting(&self, saved: &Value) -> Value {
        let mut value = saved.clone();
        if let Some(fields) = value.as_object_mut() {
            for (key, field) in &self.0 {
                match (fields.get_mut(key), field) {
                    (Some(Value::Object(row)), Value::Object(change)) => {
                        if matches!(key.as_str(), "mic" | "speaker") && !row.contains_key("follow_devices") {
                            let follows = follows_devices(&Value::Object(row.clone()));
                            row.insert("follow_devices".into(), follows.into());
                        }
                        for (name, part) in change {
                            row.insert(name.clone(), part.clone());
                        }
                    }
                    _ => {
                        fields.insert(key.clone(), field.clone());
                    }
                }
            }
        }
        value
    }
}

impl RealtimeSettingsChange {
    /// The settings the change makes of the saved ones, as [`normalize_realtime`] keeps them:
    /// `None` when they are refused, which the boundary's check leaves only to a saved value of
    /// another shape.
    pub fn settings(&self, saved: &Value) -> Option<Value> {
        normalize_realtime(&self.setting(saved)).ok()
    }
}

/// The source a request of realtime recognition names (`/get/data/realtime_asr_endpoints`,
/// `/run/stop_realtime_asr`): an object whose `source` is `"mic"` or `"speaker"`. Its other fields
/// are not read. Anything else is `None`, which the endpoint refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RealtimeSource(pub Source);

impl FromRequest for Option<RealtimeSource> {
    fn from_request(data: &Value) -> Self {
        match data.as_object()?.get("source")?.as_str()? {
            "mic" => Some(RealtimeSource(Source::Mic)),
            "speaker" => Some(RealtimeSource(Source::Speaker)),
            _ => None,
        }
    }
}

/// The source whose server's models a request asks for (`/get/data/realtime_asr_models`): the one
/// it names, as [`RealtimeSource`], or Mic input's when it names none (no object, no `source`, or
/// a null one). A `source` that names neither is `None`, which the endpoint refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelsSource(pub Source);

impl FromRequest for Option<ModelsSource> {
    fn from_request(data: &Value) -> Self {
        match data.get("source") {
            None | Some(Value::Null) => Some(ModelsSource(Source::Mic)),
            Some(_) => Option::<RealtimeSource>::from_request(data).map(|RealtimeSource(source)| ModelsSource(source)),
        }
    }
}

/// The realtime generation the queue stamped on a start or a main switch's ON as it arrived
/// (`_realtime_generation`, `Core::stamp_realtime`), over any the request held: a stop that comes
/// later makes the start stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RealtimeGeneration {
    /// None was stamped: the request did not come through the queue.
    Unstamped,
    /// A whole number of zero or more.
    At(u64),
    /// Anything else.
    Unreadable,
}

impl RealtimeGeneration {
    fn of(data: &Value) -> Self {
        match data.get("_realtime_generation") {
            None => Self::Unstamped,
            Some(generation) => generation.as_u64().map_or(Self::Unreadable, Self::At),
        }
    }
}

/// A start of realtime recognition from the Settings page (`/run/start_realtime_asr`): the source
/// it names, as [`RealtimeSource`], and its generation. Without a source it is `None`, which the
/// endpoint refuses at once; it refuses a generation that is not [`RealtimeGeneration::At`] only
/// once Talk AI has not taken the microphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RealtimeStart {
    pub source: Source,
    pub generation: RealtimeGeneration,
}

impl FromRequest for Option<RealtimeStart> {
    fn from_request(data: &Value) -> Self {
        let RealtimeSource(source) = Option::<RealtimeSource>::from_request(data)?;
        Some(RealtimeStart { source, generation: RealtimeGeneration::of(data) })
    }
}

/// The reason a main switch's request gives: Settings turns the switches off while it is open
/// and on again as it closes. Only these two strings in an object's `reason` count.
fn reason_is(data: &Value, reason: &str) -> bool {
    data.get("reason").and_then(Value::as_str) == Some(reason)
}

/// A main switch's ON (`/set/enable/transcription_send` and `_receive`): whether Settings resumes
/// it as it closes (`{"reason": "settings_resume"}`), its generation, which the switch reads
/// while realtime recognition runs it, and how many times mute sync had been lost when the queue
/// received it (`_mute_sync_losses`, `Core::stamp_mute_sync`; `None` when it was not stamped or
/// is not a whole number), which Mic input reads: its start on the recorder, and Settings' resume
/// on either path. Any other request is a plain ON; its other fields are not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranscriptionOn {
    pub settings_resume: bool,
    pub generation: RealtimeGeneration,
    pub mute_sync_losses: Option<u64>,
}

impl FromRequest for TranscriptionOn {
    fn from_request(data: &Value) -> Self {
        TranscriptionOn {
            settings_resume: reason_is(data, "settings_resume"),
            generation: RealtimeGeneration::of(data),
            mute_sync_losses: data.get("_mute_sync_losses").and_then(Value::as_u64),
        }
    }
}

/// A main switch's OFF (`/set/disable/transcription_send` and `_receive`): whether Settings pauses
/// it while it is open (`{"reason": "settings_pause"}`), which keeps what was already heard. Any
/// other request is a plain OFF; its other fields are not read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TranscriptionOff {
    pub settings_pause: bool,
}

impl FromRequest for TranscriptionOff {
    fn from_request(data: &Value) -> Self {
        TranscriptionOff { settings_pause: reason_is(data, "settings_pause") }
    }
}

/// A bundled speech server a request names: a string that is one of [`Profile::from_name`]'s.
fn profile_named(value: &Value) -> Option<Profile> {
    Profile::from_name(value.as_str()?).ok()
}

/// A start of a bundled speech server (`/run/start_speech_server`, which the UI does not send now):
/// an object with exactly `profile`, the server's name, and `generation`, the server's generation
/// the sender last saw, a whole number of zero or more. Anything else is `None`, which the endpoint
/// refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpeechServerStart {
    pub profile: Profile,
    pub generation: u64,
}

impl FromRequest for Option<SpeechServerStart> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["profile", "generation"])?;
        Some(SpeechServerStart { profile: profile_named(&object["profile"])?, generation: object["generation"].as_u64()? })
    }
}

/// A stop of a bundled speech server (`/run/stop_speech_server`, which the UI does not send now):
/// an object with exactly `profile`, the server's name. Anything else is `None`, which the endpoint
/// refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpeechServerStop(pub Profile);

impl FromRequest for Option<SpeechServerStop> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["profile"])?;
        profile_named(&object["profile"]).map(SpeechServerStop)
    }
}

/// A TTS server a request names by its role: the one that reads Japanese, or the multilingual one.
/// The role's name is its bundled server's profile's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TtsRole {
    Japanese,
    Multilingual,
}

impl TtsRole {
    fn parse(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "japanese" => Some(Self::Japanese),
            "multilingual" => Some(Self::Multilingual),
            _ => None,
        }
    }

    /// The role's name, which is its profile's.
    pub fn name(self) -> &'static str {
        match self {
            Self::Japanese => "japanese",
            Self::Multilingual => "multilingual",
        }
    }

    /// The id of the sentence a voice audition of the role reads: the one in the language its
    /// server speaks, `ja` for the Japanese one and `en` for the multilingual one.
    pub fn audition_sentence(self) -> &'static str {
        match self {
            Self::Japanese => "ja",
            Self::Multilingual => "en",
        }
    }
}

/// TTS's switch turned on (`/run/enable_tts`): an object with exactly `generation`, the speech's
/// generation the page saw (`tts_generation`), a whole number of zero or more. Anything else is
/// `None`, which the endpoint refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TtsOn {
    pub generation: u64,
}

impl FromRequest for Option<TtsOn> {
    fn from_request(data: &Value) -> Self {
        Some(TtsOn { generation: exactly(data, &["generation"])?["generation"].as_u64()? })
    }
}

/// The id a page gives its request for the answer to repeat: 1 to 64 ASCII letters, digits,
/// hyphens and underscores.
fn request_id(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    ((1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then(|| id.to_owned())
}

/// A request for the options of a TTS server's model (`/get/data/tts_model_options`): an object
/// with `role` and, when the page names its request, `request_id` ([`request_id`]), which the
/// answer repeats. Another field, or a field of the wrong type, is `None`, which the endpoint
/// refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TtsModelQuery {
    pub role: TtsRole,
    pub request_id: Option<String>,
}

impl FromRequest for Option<TtsModelQuery> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let request_id = match object.len() {
            1 => None,
            2 => Some(request_id(object.get("request_id")?)?),
            _ => return None,
        };
        Some(TtsModelQuery { role: TtsRole::parse(object.get("role")?)?, request_id })
    }
}

/// The speech engines the user installs (ADR-008) that the app reaches at a URL on this PC.
pub const INSTALLED_ENGINES: [&str; 4] = ["voicevox", "coeiroink", "aivis", "sharevox"];

/// A check of a speech engine and its voices (`/get/data/tts_engine_voices`), whose answer repeats
/// the request's id ([`request_id`]). Anything else is `None`, which the endpoint refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineVoicesQuery {
    /// In-app VOICEVOX (`engine` `voicevox_core`, ADR-019): an object with `engine` and
    /// `request_id`, and perhaps `url`, which is not read. Its voices are the downloaded voice
    /// models'.
    InApp { request_id: String },
    /// An engine the user installed, one of [`INSTALLED_ENGINES`]: an object with exactly
    /// `engine`, `url`, a string whose place the handler checks, and `request_id`.
    Installed { engine: &'static str, url: String, request_id: String },
}

impl FromRequest for Option<EngineVoicesQuery> {
    fn from_request(data: &Value) -> Self {
        if data.get("engine").and_then(Value::as_str) == Some(VOICEVOX_CORE) {
            let object = data.as_object().filter(|o| o.len() <= 3 && o.keys().all(|k| ["engine", "url", "request_id"].contains(&k.as_str())))?;
            return Some(EngineVoicesQuery::InApp { request_id: request_id(object.get("request_id")?)? });
        }
        let object = exactly(data, &["engine", "url", "request_id"])?;
        let engine = INSTALLED_ENGINES.into_iter().find(|engine| object["engine"].as_str() == Some(engine))?;
        let request_id = request_id(&object["request_id"])?;
        // The URL, which may be long, is copied last, once the other fields have passed.
        let url = object["url"].as_str()?.to_owned();
        Some(EngineVoicesQuery::Installed { engine, url, request_id })
    }
}

/// A start of the direct voice (`/run/start_direct_voice`): the microphone
/// `source` ([`parse_source`]), the `mode` (`passthrough` when it is missing, or `converted`) and the
/// conversion's `options`, with the generation the receiver stamped on the request as it arrived
/// (`_direct_generation`, `Core::stamp_voice`) over any it held: a stop that comes later makes the
/// start stale. A passthrough takes no options (none, null or an empty object). A conversion takes
/// RVC's ([`rvc_options`](astarot_voice_conversion::process::rvc_options)), or Seed-VC's `runtime`
/// and `reference`, which are accepted and fail to start. The other fields are not read. Anything
/// else, and a request without a whole generation of zero or more, is `None`, which the endpoint
/// refuses.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectStart {
    pub source: Endpoint,
    pub generation: u64,
    pub mode: DirectMode,
    /// The conversion's options as the request gave them: an empty object for a passthrough.
    pub options: Value,
}

impl DirectStart {
    /// The options of a start in `mode`, or `None` when they do not fit it.
    fn options(mode: DirectMode, options: &Value) -> Option<Value> {
        if mode == DirectMode::Passthrough {
            return (options.is_null() || options.as_object().is_some_and(Map::is_empty)).then(|| json!({}));
        }
        if options.get("engine").and_then(Value::as_str) == Some("rvc") {
            astarot_voice_conversion::process::rvc_options(options).ok()?;
            return Some(options.clone());
        }
        let object = exactly(options, &["runtime", "reference"])?;
        let text = |key: &str| object[key].as_str().filter(|s| s.chars().count() <= 4096 && !s.chars().any(|c| (c as u32) < 32) && !s.trim().is_empty());
        Some(json!({ "runtime": text("runtime")?, "reference": text("reference")? }))
    }
}

impl FromRequest for Option<DirectStart> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        let generation = object.get("_direct_generation")?.as_u64()?;
        let source = parse_source(object.get("source").unwrap_or(&Value::Null)).ok()?;
        let mode = match object.get("mode") {
            None => DirectMode::Passthrough,
            Some(Value::String(mode)) if mode == "passthrough" => DirectMode::Passthrough,
            Some(Value::String(mode)) if mode == "converted" => DirectMode::Converted,
            Some(_) => return None,
        };
        let options = DirectStart::options(mode, object.get("options").unwrap_or(&Value::Null))?;
        Some(DirectStart { source, generation, mode, options })
    }
}

/// What an RVC audition converts: the user's voice, recorded on the press.
const RVC_AUDITION_SOURCES: [&str; 1] = ["recording"];
/// How long an RVC audition's recording may be, in whole seconds.
const RVC_AUDITION_SECONDS: std::ops::RangeInclusive<u64> = 1..=10;

/// A voice audition (`/run/start_voice_audition`, #415): an object whose `kind` is `tts` or `rvc`,
/// with exactly the fields of its kind. Anything else is `None`, which the endpoint refuses.
#[derive(Clone, Debug, PartialEq)]
pub enum VoiceAudition {
    /// `{"kind": "tts", "profile", "sentence"}`: the fixed sentence of a TTS server's profile, by
    /// its id ([`TtsRole::audition_sentence`]). The request never carries the text.
    Tts(TtsRole),
    Rvc(RvcAudition),
}

/// `{"kind": "rvc", "entry", "source", "input", "seconds", "pitch", "index_rate"}`: a voice model by
/// its id, never a path, and the user's voice recorded on the press to convert with it.
#[derive(Clone, Debug, PartialEq)]
pub struct RvcAudition {
    /// The model's catalog id, or the id of a model the user registered: 1 to 128 ASCII letters,
    /// digits, `.`, `_`, `:` and `-`.
    pub entry: String,
    /// The microphone to record from: the input chosen on the RVC page ([`parse_source`]), under
    /// `input`. The `source` field says what is converted, and is `recording`.
    pub input: Endpoint,
    /// How long to record, in whole seconds from 1 to 10.
    pub seconds: u64,
    /// A whole number of semitones from -24 to 24.
    pub pitch: i64,
    /// A number from 0 to 1, as sent: an integer stays one for the worker.
    pub index_rate: Value,
}

impl FromRequest for Option<VoiceAudition> {
    fn from_request(data: &Value) -> Self {
        let object = data.as_object()?;
        match object.get("kind")?.as_str()? {
            "tts" => {
                let object = exactly(data, &["kind", "profile", "sentence"])?;
                let role = TtsRole::parse(&object["profile"])?;
                (object["sentence"].as_str()? == role.audition_sentence()).then_some(VoiceAudition::Tts(role))
            }
            "rvc" => {
                let object = exactly(data, &["kind", "entry", "source", "input", "seconds", "pitch", "index_rate"])?;
                let entry = object["entry"].as_str().filter(|id| (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b)))?;
                if !RVC_AUDITION_SOURCES.contains(&object["source"].as_str()?) {
                    return None;
                }
                let input = parse_source(&object["input"]).ok()?;
                let seconds = object["seconds"].as_u64().filter(|seconds| RVC_AUDITION_SECONDS.contains(seconds))?;
                let pitch = object["pitch"].as_i64().filter(|pitch| (-24..=24).contains(pitch))?;
                let index_rate = Some(&object["index_rate"]).filter(|rate| rate.as_f64().is_some_and(|rate| rate.is_finite() && (0.0..=1.0).contains(&rate)))?;
                Some(VoiceAudition::Rvc(RvcAudition { entry: entry.to_owned(), input, seconds, pitch, index_rate: index_rate.clone() }))
            }
            _ => None,
        }
    }
}

/// A setup of a runtime of the catalog (`/run/start_vc_runtime_setup`): an object with exactly
/// `id`, `consent` and `version`. Only `true` is the user's consent, and an `id` or a `version`
/// that is not text is `None` in the request, which no runtime of the catalog has. Any other value
/// is `None`, which the endpoint refuses.
impl FromRequest for Option<SetupRequest> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["id", "consent", "version"])?;
        let text = |name: &str| object[name].as_str().map(str::to_owned);
        Some(SetupRequest { id: text("id"), consent: object["consent"] == Value::Bool(true), version: text("version") })
    }
}

/// A cancel of a runtime's setup (`/run/cancel_vc_runtime_setup`): an object with exactly `id`, the
/// runtime's, and `job_id`, the setup's, both text that is not empty. Anything else is `None`,
/// which the endpoint refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VcRuntimeCancel {
    pub id: String,
    pub job_id: String,
}

impl FromRequest for Option<VcRuntimeCancel> {
    fn from_request(data: &Value) -> Self {
        let object = exactly(data, &["id", "job_id"])?;
        let text = |name: &str| object[name].as_str().filter(|s| !s.is_empty());
        // Both are read before either is copied.
        let (id, job_id) = (text("id")?, text("job_id")?);
        Some(VcRuntimeCancel { id: id.to_owned(), job_id: job_id.to_owned() })
    }
}

/// The engine some tabs ask for (`/set/data/selected_translation_engines`): an object with some of
/// the tabs of [`TABS`], at least one, each a string. Anything else is `None`, which the endpoint
/// refuses. A tab the request leaves out keeps its saved engine, so an engine the core chose for
/// another tab meanwhile stays (AR-07 in `docs/spec/atomicity.md`). Which engines a tab can select
/// depends on the keys and the engines' checks at the time, so the setting's check keeps the saved
/// engine of a tab whose engine it cannot select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnginesChoice {
    /// In the order of [`TABS`]; `None` for a tab the request leaves out.
    engines: [Option<String>; TABS.len()],
}

impl FromRequest for Option<EnginesChoice> {
    fn from_request(data: &Value) -> Self {
        let object = some_of(data, &TABS)?;
        // Every tab's engine is read before any is copied.
        let names: Vec<Option<&str>> =
            TABS.iter().map(|tab| object.get(*tab).map_or(Some(None), |engine| engine.as_str().map(Some))).collect::<Option<_>>()?;
        Some(EnginesChoice { engines: names.into_iter().map(|name| name.map(str::to_owned)).collect::<Vec<_>>().try_into().ok()? })
    }
}

impl ObjectSetting for EnginesChoice {
    /// The saved engines with the request's in their tabs; the order of the tabs stays.
    fn setting(&self, saved: &Value) -> Value {
        let mut value = saved.clone();
        if let Some(tabs) = value.as_object_mut() {
            for (tab, engine) in TABS.iter().zip(&self.engines) {
                if let Some(engine) = engine {
                    tabs.insert((*tab).to_owned(), Value::String(engine.clone()));
                }
            }
        }
        value
    }
}

/// The fields of a language slot, in the order of a new slot.
const LANGUAGE_SLOT_FIELDS: [&str; 3] = ["language", "country", "enable"];

/// Some tabs' languages as the UI sends them: each tab's own language
/// (`/set/data/selected_your_languages`, [`Own`]) or its targets
/// (`/set/data/selected_target_languages`, [`Targets`]). The value is refused (`None`) unless it is
/// an object with some of the tabs of [`TABS`], at least one, each an object with some of the slots
/// of `S`, at least one, each an object with exactly `language`, `country` and `enable`. A tab or a
/// slot the request leaves out keeps the saved one, so a language the core or another window chose
/// meanwhile stays (AR-07 in `docs/spec/atomicity.md`). A slot whose language and country are not a
/// pair of the recognition table ([`known_language`]), or whose `enable` is not a boolean, is `None`
/// here and keeps the saved slot too. A slot keeps the order its fields came in, as the setting's
/// check does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguagesChoice<S> {
    /// In the order of [`TABS`], each with the slots of `S` in their order; `None` for a slot that
    /// keeps the saved one.
    tabs: [Vec<Option<LanguageChoice>>; TABS.len()],
    side: PhantomData<fn() -> S>,
}

/// `/set/data/selected_your_languages`.
pub type YourLanguagesChoice = LanguagesChoice<Own>;
/// `/set/data/selected_target_languages`.
pub type TargetLanguagesChoice = LanguagesChoice<Targets>;

/// A language slot as a request gives it: `None` when it is not an object with exactly
/// [`LANGUAGE_SLOT_FIELDS`], which refuses the request, and `Some(None)` when it keeps the saved
/// slot.
fn language_slot(value: &Value) -> Option<Option<LanguageChoice>> {
    let fields = exactly(value, &LANGUAGE_SLOT_FIELDS)?;
    Some(match (fields["language"].as_str(), fields["country"].as_str(), fields["enable"].as_bool()) {
        (Some(language), Some(country), Some(enable)) if known_language(language, country) => {
            LanguageChoice::new(language, country, enable).ordered_as(fields.keys().map(String::as_str))
        }
        _ => None,
    })
}

impl<S: SlotsOfTab> FromRequest for Option<LanguagesChoice<S>> {
    fn from_request(data: &Value) -> Self {
        let object = some_of(data, &TABS)?;
        let mut tabs = Vec::with_capacity(TABS.len());
        for tab in TABS {
            let Some(slots) = object.get(tab) else {
                tabs.push(S::SLOTS.iter().map(|_| None).collect());
                continue;
            };
            let slots = some_of(slots, S::SLOTS)?;
            tabs.push(S::SLOTS.iter().map(|slot| slots.get(*slot).map_or(Some(None), language_slot)).collect::<Option<Vec<_>>>()?);
        }
        Some(LanguagesChoice { tabs: tabs.try_into().ok()?, side: PhantomData })
    }
}

impl<S: SlotsOfTab> ObjectSetting for LanguagesChoice<S> {
    /// The saved slots with the request's in their place; the order of the tabs and the slots
    /// stays.
    fn setting(&self, saved: &Value) -> Value {
        let mut value = saved.clone();
        for (tab, slots) in TABS.iter().zip(&self.tabs) {
            for (slot, given) in S::SLOTS.iter().zip(slots) {
                if let (Some(given), Some(place)) = (given, value.get_mut(tab).and_then(|slots| slots.get_mut(slot))) {
                    *place = given.to_value();
                }
            }
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_input_reads_a_value_as_its_python_handler_did() {
        assert_eq!(Text::from_request(&json!(null)).0, "None");
        assert_eq!(Text::from_request(&json!(true)).0, "True");
        assert_eq!(Text::from_request(&json!(12)).0, "12");
        assert_eq!(Text::from_request(&json!({"a": 1})).0, r#"{"a":1}"#);
        assert_eq!(Trimmed::from_request(&json!("  sk-key \n")).0, "sk-key");
        // The version an update asks for (`/run/update_software`).
        for none in [json!(null), json!(""), json!(0), json!([]), json!({})] {
            assert_eq!(TextIfAny::from_request(&none).0, None, "{none}");
        }
        assert_eq!(TextIfAny::from_request(&json!("0.5.0")).0.as_deref(), Some("0.5.0"));
        assert_eq!(TextIfAny::from_request(&json!(true)).0.as_deref(), Some("True"));
        assert_eq!(Int::from_request(&json!("1_000")).0, Some(1000));
        assert_eq!(Int::from_request(&json!(2.9)).0, Some(2));
        assert_eq!(Int::from_request(&json!(true)).0, Some(1));
        assert_eq!(Int::from_request(&json!("x")).0, None);
        assert_eq!(Float::from_request(&json!(false)).0, Some(0.0));
        assert_eq!(Float::from_request(&json!(" 0.5 ")).0, Some(0.5));
        assert_eq!(Measure::from_request(&json!(true)).0, None);
        assert_eq!(Measure::from_request(&json!("300")).0, Some(300.0));
        assert_eq!(Region::from_request(&json!({"x": 0.123456789, "y": 1, "w": "a", "h": 0.5})).0, json!({"x": 0.1235, "y": 1, "w": "a", "h": 0.5}));
        assert_eq!(Region::from_request(&json!([1.23456])).0, json!([1.23456]));
        assert_eq!(
            WeightChoice::from_request(&json!({"weight_type": "m2m100_1.2b", "accept_non_commercial_license": true})),
            WeightChoice { weight: "m2m100_1.2b".into(), accepted: true }
        );
        assert_eq!(WeightChoice::from_request(&json!({})), WeightChoice { weight: "None".into(), accepted: false });
        assert_eq!(WeightChoice::from_request(&json!("small")), WeightChoice { weight: "small".into(), accepted: false });
    }

    fn environment() -> crate::config::Environment {
        crate::config::Environment {
            version: "0.0.0".into(),
            state_dir: std::env::temp_dir(),
            app_dir: std::env::temp_dir(),
            data_dir: std::env::temp_dir(),
            platform: crate::config::Platform::current(),
            compute_devices: vec![crate::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        }
    }

    /// The settings' checks compare a value with the saved object, which starts as the default
    /// and keeps its fields; the inputs name the same fields.
    #[test]
    fn each_object_input_has_the_fields_of_its_settings_default() {
        let defaults = crate::config::schema::defaults(&environment());
        let fields = |key: &str| defaults[key].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(fields("OVERLAY_SMALL_LOG_SETTINGS"), LogWindow::FIELDS);
        assert_eq!(fields("OVERLAY_LARGE_LOG_SETTINGS"), LogWindow::FIELDS);
        assert_eq!(fields("OVERLAY_DESKTOP_SETTINGS"), DesktopCaptions::FIELDS);
        assert_eq!(fields("OVERLAY_DESKTOP_PLACEMENT"), DesktopPlacement::FIELDS);
        assert_eq!(fields("IO_FLOW_OVERLAY_SETTINGS"), IoFlowOverlay::FIELDS);
        // The tabs' engines and languages, each slot of a tab and the fields of a slot.
        let slots = |key: &str| defaults[key]["1"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        for key in ["SELECTED_TRANSLATION_ENGINES", "SELECTED_YOUR_LANGUAGES", "SELECTED_TARGET_LANGUAGES"] {
            assert_eq!(fields(key), TABS, "{key}");
        }
        assert_eq!(slots("SELECTED_YOUR_LANGUAGES"), Own::SLOTS);
        assert_eq!(slots("SELECTED_TARGET_LANGUAGES"), Targets::SLOTS);
        assert_eq!(defaults["SELECTED_TARGET_LANGUAGES"]["1"]["1"].as_object().unwrap().keys().collect::<Vec<_>>(), LANGUAGE_SLOT_FIELDS);
    }

    fn log_window() -> Value {
        json!({
            "x_pos": 0.0, "y_pos": 0.0, "z_pos": 0.0, "x_rotation": 0.0, "y_rotation": 0.0, "z_rotation": 0.0,
            "display_duration": 5, "fadeout_duration": 2, "opacity": 1.0, "ui_scaling": 1.0, "tracker": "HMD",
        })
    }

    #[test]
    fn a_log_window_needs_every_field_and_keeps_the_saved_value_of_a_wrong_one() {
        let decode = |data: &Value| Option::<LogWindow>::from_request(data);
        for refused in [json!("HMD"), json!(null), json!([]), json!({})] {
            assert_eq!(decode(&refused), None, "{refused}");
        }
        let mut missing = log_window();
        missing.as_object_mut().unwrap().remove("opacity");
        assert_eq!(decode(&missing), None, "a missing field");
        let mut unknown = log_window();
        unknown["width"] = json!(900);
        assert_eq!(decode(&unknown), None, "an unknown field");

        let request = json!({
            "tracker": "Playspace", "x_pos": 1, "y_pos": "0.5", "z_pos": true, "x_rotation": null, "y_rotation": 2.5, "z_rotation": [1],
            "display_duration": -3, "fadeout_duration": 2.0, "opacity": u64::MAX, "ui_scaling": {},
        });
        let window = decode(&request).expect("every field is there");
        assert_eq!(
            window,
            LogWindow {
                tracker: None,
                x_pos: Some(1.0),
                y_pos: None,
                z_pos: None,
                x_rotation: None,
                y_rotation: Some(2.5),
                z_rotation: None,
                opacity: Some(u64::MAX as f64),
                ui_scaling: None,
                display_duration: Some(Number::from(-3)),
                fadeout_duration: None,
            }
        );
        // The saved fields stay where they were; the numbers are saved as decimals.
        let saved = json!({
            "x_pos": 0.5, "y_pos": 0.25, "z_pos": 0.0, "x_rotation": 0.0, "y_rotation": 0.0, "z_rotation": 0.0,
            "display_duration": 5, "fadeout_duration": 2, "opacity": 1.0, "ui_scaling": 1.0, "tracker": "LeftHand",
        });
        assert_eq!(
            window.setting(&saved).to_string(),
            r#"{"x_pos":1.0,"y_pos":0.25,"z_pos":0.0,"x_rotation":0.0,"y_rotation":2.5,"z_rotation":0.0,"display_duration":-3,"fadeout_duration":2,"opacity":1.8446744073709552e+19,"ui_scaling":1.0,"tracker":"LeftHand"}"#
        );
        for (name, tracker) in [("HMD", LogTracker::Hmd), ("LeftHand", LogTracker::LeftHand), ("RightHand", LogTracker::RightHand)] {
            let mut request = log_window();
            request["tracker"] = json!(name);
            assert_eq!(decode(&request).unwrap().tracker, Some(tracker));
            assert_eq!(tracker.name(), name);
        }
        let mut big = log_window();
        big["fadeout_duration"] = json!(u64::MAX);
        assert_eq!(decode(&big).unwrap().fadeout_duration, Some(Number::from(u64::MAX)), "a whole number has no range");
        // A saved value that is not an object is left for the key's check to refuse.
        assert_eq!(decode(&log_window()).unwrap().setting(&json!(null)), json!(null));
    }

    #[test]
    fn the_desktop_captions_refuse_a_boolean_and_keep_a_value_out_of_range() {
        let decode = |data: Value| Option::<DesktopCaptions>::from_request(&data);
        for refused in [
            json!("top"),
            json!({ "position": "top" }),
            json!({ "position": "top", "font_size": 28, "display_duration": 6, "opacity": 0.6, "size": 1 }),
            json!({ "position": "top", "font_size": 28, "display_duration": 6, "opacity": false }),
            json!({ "position": true, "font_size": 28, "display_duration": 6, "opacity": 0.5 }),
        ] {
            assert_eq!(decode(refused.clone()), None, "{refused}");
        }
        let given = |position, font_size, display_duration, opacity| Some(DesktopCaptions { position, font_size, display_duration, opacity });
        assert_eq!(
            decode(json!({ "position": "top", "font_size": 16, "display_duration": 60, "opacity": 1 })),
            given(Some(CaptionPosition::Top), Some(16), Some(60), Some(1.0))
        );
        assert_eq!(
            decode(json!({ "position": "bottom", "font_size": 72, "display_duration": 1, "opacity": 0 })),
            given(Some(CaptionPosition::Bottom), Some(72), Some(1), Some(0.0))
        );
        for kept in [
            json!({ "position": "middle", "font_size": 15, "display_duration": 0, "opacity": -0.1 }),
            json!({ "position": null, "font_size": 73, "display_duration": 61, "opacity": 1.5 }),
            json!({ "position": 1, "font_size": 40.0, "display_duration": "10", "opacity": "0.5" }),
        ] {
            assert_eq!(decode(kept.clone()), given(None, None, None, None), "{kept}");
        }
        let saved = json!({ "position": "bottom", "font_size": 28, "display_duration": 6, "opacity": 0.6 });
        let change = DesktopCaptions { position: Some(CaptionPosition::Top), font_size: None, display_duration: Some(10), opacity: Some(1.0) };
        assert_eq!(change.setting(&saved).to_string(), r#"{"position":"top","font_size":28,"display_duration":10,"opacity":1.0}"#);
        assert_eq!(CaptionPosition::Bottom.name(), "bottom");
    }

    #[test]
    fn a_placement_is_two_whole_pixels_or_two_nulls() {
        let decode = |data: Value| Option::<DesktopPlacement>::from_request(&data);
        assert_eq!(decode(json!({ "y": null, "x": null })), Some(DesktopPlacement::Band));
        assert_eq!(decode(json!({ "x": -100_000, "y": 100_000 })), Some(DesktopPlacement::At { x: -100_000, y: 100_000 }));
        for refused in [
            json!({ "x": null, "y": 5 }),
            json!({ "x": 5, "y": null }),
            json!({ "x": 100_001, "y": 0 }),
            json!({ "x": 0, "y": -100_001 }),
            json!({ "x": 1.0, "y": 0 }),
            json!({ "x": "1", "y": 0 }),
            json!({ "x": 1, "y": 2, "z": 3 }),
            json!({ "x": 1 }),
            json!([1, 2]),
        ] {
            assert_eq!(decode(refused.clone()), None, "{refused}");
        }
        assert_eq!(DesktopPlacement::Band.setting(&json!(null)).to_string(), r#"{"x":null,"y":null}"#);
        assert_eq!(DesktopPlacement::At { x: 3, y: -4 }.setting(&json!(null)).to_string(), r#"{"x":3,"y":-4}"#);
    }

    #[test]
    fn the_io_flow_captions_are_a_boolean_and_a_count_from_one_to_three() {
        let decode = |data: Value| Option::<IoFlowOverlay>::from_request(&data);
        assert_eq!(decode(json!({ "count": 1, "desktop": false })), Some(IoFlowOverlay { desktop: false, count: 1 }));
        assert_eq!(decode(json!({ "desktop": true, "count": 3 })), Some(IoFlowOverlay { desktop: true, count: 3 }));
        for refused in [
            json!({ "desktop": "yes", "count": 1 }),
            json!({ "desktop": true, "count": 0 }),
            json!({ "desktop": true, "count": 4 }),
            json!({ "desktop": true, "count": 259 }),
            json!({ "desktop": true, "count": -1 }),
            json!({ "desktop": true, "count": 2.0 }),
            json!({ "desktop": true }),
            json!({ "desktop": true, "count": 2, "opacity": 1 }),
            json!(true),
        ] {
            assert_eq!(decode(refused.clone()), None, "{refused}");
        }
        assert_eq!(IoFlowOverlay { desktop: true, count: 2 }.setting(&json!(null)).to_string(), r#"{"desktop":true,"count":2}"#);
    }

    #[test]
    fn the_vr_pages_messages_read_their_fields() {
        let windows = |data: Value| VrPanelWindows::from_request(&data);
        assert_eq!(windows(json!({ "log": true, "popup": "yes" })), VrPanelWindows { log: true, popup: false });
        assert_eq!(windows(json!({ "popup": true, "log": 1, "menu": true })), VrPanelWindows { log: false, popup: true });
        assert_eq!(windows(json!([true, true])), VrPanelWindows::default());
        assert_eq!(windows(json!(null)), VrPanelWindows::default());

        let layout = |data: Value| Option::<RenderedLayout>::from_request(&data);
        assert_eq!(layout(json!([900, 700])), Some(RenderedLayout { width: 900, height: 700 }));
        assert_eq!(layout(json!([-1, 5_000_000_000_i64])), Some(RenderedLayout { width: -1, height: 5_000_000_000 }));
        for refused in [json!([900]), json!([900, 700, 1]), json!([900.0, 700]), json!([900, true]), json!([u64::MAX, 1]), json!({ "width": 900 })] {
            assert_eq!(layout(refused.clone()), None, "{refused}");
        }
    }

    #[test]
    fn a_speech_servers_settings_change_leaves_out_the_profile_order_and_keeps_a_missing_field() {
        let decode = |data: Value| Option::<SpeechServerSettingsChange>::from_request(&data);
        let saved = normalize_settings(&json!({ "profiles": {
            "asr": { "model": "/m/asr.gguf", "vad_model": "/m/vad.gguf", "device": "Vulkan0" },
            "japanese": { "low_latency": true },
        } }))
        .unwrap();
        let made = |data: Value| decode(data).and_then(|change| change.settings(&saved)).map(|settings| settings.to_json());
        for empty in [json!({}), json!({ "version": 1 }), json!({ "profile_order": 5 }), json!({ "profile_order": ["asr"], "profiles": {} })] {
            assert_eq!(made(empty.clone()), Some(saved.to_json()), "{empty}");
        }
        // A missing row or field keeps the saved value; the order is the settings'.
        let given = made(json!({ "profiles": { "asr": { "device": "cpu", "listening_model": "/m/listen.gguf" } }, "profile_order": null })).unwrap();
        assert_eq!(
            given["profiles"]["asr"].to_string(),
            r#"{"model":"/m/asr.gguf","vad_model":"/m/vad.gguf","diarization_model":"","listening_model":"/m/listen.gguf","voice_file":"","device":"cpu","low_latency":false}"#
        );
        assert_eq!(given["profiles"]["japanese"], saved.to_json()["profiles"]["japanese"]);
        assert_eq!(made(json!({ "profiles": { "japanese": { "low_latency": false } } })).unwrap()["profiles"]["japanese"]["low_latency"], false);
        assert_eq!(made(json!({ "profiles": { "asr": { "model": "" } } })).unwrap()["profiles"]["asr"]["model"], "");
        let profile = |name: &str, fields: Value| json!({ "profiles": { name: fields } });
        for refused in [
            json!(null),
            json!("profiles"),
            json!([]),
            json!({"expected_listening_model": null, "profiles":{"asr":{"listening_model":""}}}),
            json!({"expected_listening_model": "old", "profiles":{"asr":{"listening_model":"other"}}}),
            json!({"expected_listening_model": "old", "profiles":{"asr":{"listening_model":"", "model":""}}}),
            json!({ "running": true }),
            json!({ "version": 2 }),
            json!({ "version": 1.0 }),
            json!({ "version": true }),
            json!({ "profiles": [] }),
            profile("asr_listening", json!({})),
            profile("asr", json!(null)),
            profile("asr", json!({ "profile_order": [] })),
            profile("asr", json!({ "model": 5 })),
            profile("asr", json!({ "device": "Vulkan100" })),
            profile("asr", json!({ "model": "a\nb" })),
            profile("asr", json!({ "voice_file": "/v.wav" })),
            profile("japanese", json!({ "low_latency": "true" })),
            profile("japanese", json!({ "vad_model": "/m/vad.gguf" })),
            profile("multilingual", json!({ "low_latency": true })),
        ] {
            assert_eq!(decode(refused.clone()), None, "{refused}");
        }
    }

    #[test]
    fn a_speech_settings_change_names_some_fields_and_keeps_the_others() {
        let decode = |data: Value| Option::<VoiceSettingsChange>::from_request(&data);
        for refused in [
            json!(null),
            json!("original"),
            json!([]),
            json!({ "unknown": "x" }),
            json!({ "mode": "original", "unknown": "x" }),
            json!({ "mode": 1 }),
            json!({ "monitor": null }),
            json!({ "monitor": true }),
            json!({ "monitor_volume": 50 }),
        ] {
            assert_eq!(decode(refused.clone()), None, "{refused}");
        }
        let saved = VoiceSettings::default().to_value();
        assert_eq!(decode(json!({})).unwrap().setting(&saved).to_string(), saved.to_string());
        // The fields in place, in the saved order. A string the check refuses is carried: the
        // check refuses the settings it makes.
        let change = decode(json!({ "monitor_volume": "101", "mode": "original" })).unwrap();
        let made = change.setting(&saved);
        let mut expected = saved.clone();
        expected["mode"] = json!("original");
        expected["monitor_volume"] = json!("101");
        assert_eq!(made.to_string(), expected.to_string());
        assert_eq!(VoiceSettings::read_fields(&made).ok().map(|settings| (settings.mode, settings.monitor_volume)), Some(("original".into(), "101".into())));
        assert!(VoiceSettings::from_value(&made).is_err(), "the volume is out of range");
    }

    #[test]
    fn a_direct_voice_change_keeps_a_missing_field_and_refuses_seed_vc_first() {
        let decode = |data: Value| Option::<DirectVoiceSettings>::from_request(&data);
        for retired in [json!({ "engine": "seed-vc" }), json!({ "engine": "seed-vc", "unknown": 1 }), json!({ "engine": "seed-vc", "rvc_pitch": 99 })] {
            assert_eq!(decode(retired.clone()), Some(DirectVoiceSettings::Retired), "{retired}");
        }
        let saved = normalize_direct(&json!({ "mode": "converted", "rvc_model": "/m/voice.pth", "rvc_index": "/m/voice.index", "rvc_threads": 4 })).unwrap();
        let settings = |data: Value| match decode(data) {
            Some(DirectVoiceSettings::Change(change)) => change.settings(&saved).map(|settings| settings.to_string()),
            other => panic!("not a change: {other:?}"),
        };
        // A missing field keeps the saved value; a whole number stays whole.
        assert_eq!(
            settings(json!({ "rvc_index_rate": 1, "rvc_pitch": -24 })).unwrap(),
            r#"{"mode":"converted","runtime":"","reference":"","engine":"rvc","rvc_runtime":"","rvc_model":"/m/voice.pth","rvc_index":"/m/voice.index","rvc_pitch":-24,"rvc_index_rate":1,"rvc_device":"auto","rvc_threads":4,"rvc_highpass":true}"#
        );
        assert_eq!(settings(json!({})), Some(saved.to_string()));
        assert_eq!(settings(json!({ "mode": "passthrough", "rvc_model": "" })).map(|made| made.contains(r#""mode":"passthrough","#) && made.contains(r#""rvc_model":"","#)), Some(true));
        for refused in [
            json!(null),
            json!("seed-vc"),
            json!([]),
            json!({ "unknown": 1 }),
            json!({ "engine": "other" }),
            json!({ "engine": null }),
            json!({ "mode": "live" }),
            json!({ "rvc_pitch": 25 }),
            json!({ "rvc_pitch": 1.0 }),
            json!({ "rvc_index_rate": true }),
            json!({ "rvc_index_rate": 1.5 }),
            json!({ "rvc_threads": 65 }),
            json!({ "rvc_threads": -1 }),
            json!({ "rvc_device": "tpu" }),
            json!({ "rvc_highpass": 1 }),
            json!({ "rvc_model": "a\nb" }),
        ] {
            assert_eq!(decode(refused.clone()), None, "{refused}");
        }
    }

    #[test]
    fn a_realtime_settings_change_keeps_what_it_leaves_out_and_leaves_out_start_server() {
        let change = |data: Value| Option::<RealtimeSettingsChange>::from_request(&data);
        let decode = |data: Value, saved: &Value| change(data).and_then(|change| change.settings(saved)).map(|settings| settings.to_string());
        let defaults = normalize_realtime(&json!({})).unwrap();
        for empty in [json!({}), json!({ "version": 1 }), json!({ "start_server": true }), json!({ "vad_threshold": null, "vocabulary": null })] {
            assert_eq!(decode(empty.clone(), &defaults), Some(defaults.to_string()), "{empty}");
        }
        let saved = normalize_realtime(&json!({
            "server": "bundled", "model": "haas-ja", "silence_duration_ms": 600, "vad_threshold": 0.4,
            "vocabulary": { "builtin": false, "terms": ["猫=ねこ"] }, "speaker": { "language": "en" },
        }))
        .unwrap();
        // A field the change leaves out keeps the saved value, a row's and the vocabulary's too;
        // the order is the settings'.
        assert_eq!(
            decode(json!({ "mic": { "language": "en" }, "vocabulary": { "terms": [] } }), &saved).unwrap(),
            r#"{"version":1,"server":"bundled","base_url":"http://127.0.0.1:8080","model":"haas-ja","vocabulary":{"builtin":false,"terms":[]},"silence_duration_ms":600,"vad_threshold":0.4,"mic":{"language":"en","endpoint":null,"follow_default":true},"speaker":{"language":"en","endpoint":null,"follow_default":true}}"#
        );
        // Null takes the default: the silence and the threshold are left out, as saved by default.
        assert_eq!(
            decode(json!({ "silence_duration_ms": null, "vad_threshold": null, "speaker": { "language": "auto" } }), &saved).unwrap(),
            r#"{"version":1,"server":"bundled","base_url":"http://127.0.0.1:8080","model":"haas-ja","vocabulary":{"builtin":false,"terms":["猫=ねこ"]},"mic":{"language":"ja","endpoint":null,"follow_default":true},"speaker":{"language":"auto","endpoint":null,"follow_default":true}}"#
        );
        // A pinned device goes whole, and the row's own fields stay.
        let endpoint = json!({ "cookie": "42", "serial": "7", "name": "alsa_input.usb", "media_class": "Audio/Source" });
        let pinned = change(json!({ "mic": { "endpoint": endpoint, "follow_default": false, "follow_devices": false } })).unwrap().settings(&saved).unwrap();
        assert_eq!(pinned["mic"], json!({ "language": "ja", "endpoint": endpoint, "follow_default": false }));
        // Whether the row follows the Device page stays as saved when the change leaves it out,
        // though the saved settings write it only where the device does not imply it.
        let device_only = change(json!({ "mic": { "endpoint": endpoint } })).unwrap().settings(&saved).unwrap();
        assert_eq!(device_only["mic"], json!({ "language": "ja", "endpoint": endpoint, "follow_default": true, "follow_devices": true }));
        let kept = change(json!({ "mic": { "language": "en" } })).unwrap().settings(&pinned).unwrap();
        assert_eq!(kept["mic"], json!({ "language": "en", "endpoint": endpoint, "follow_default": false }), "a pinned device stays the override");
        // Null resets it: the device decides.
        let reset = change(json!({ "mic": { "endpoint": endpoint, "follow_devices": null } })).unwrap().settings(&device_only).unwrap();
        assert_eq!(reset["mic"], json!({ "language": "ja", "endpoint": endpoint, "follow_default": true }));
        // A saved value that is not of the settings' shape is left for the check to refuse.
        assert_eq!(change(json!({ "model": "x" })).unwrap().setting(&json!(null)), json!(null));
        let source = |name: &str, row: Value| json!({ name: row });
        for refused in [
            json!(null),
            json!("external"),
            json!([]),
            json!({ "running": true }),
            json!({ "version": 2 }),
            json!({ "version": "1" }),
            json!({ "server": "cloud" }),
            json!({ "start_server": "yes" }),
            json!({ "base_url": "http://192.168.0.2:8080" }),
            json!({ "model": 5 }),
            json!({ "silence_duration_ms": 2001 }),
            json!({ "vad_threshold": 0.01 }),
            json!({ "vocabulary": { "terms": "猫=ねこ" } }),
            source("listening", json!({})),
            source("mic", json!([])),
            source("mic", json!({ "device": "USB Mic" })),
            source("speaker", json!({ "follow_default": 1 })),
            source("speaker", json!({ "language": "EN" })),
        ] {
            assert_eq!(change(refused.clone()), None, "{refused}");
        }
    }

    #[test]
    fn a_realtime_request_names_its_source_and_the_models_take_mic_inputs_without_one() {
        let named = |data: Value| Option::<RealtimeSource>::from_request(&data).map(|RealtimeSource(source)| source);
        let models = |data: Value| Option::<ModelsSource>::from_request(&data).map(|ModelsSource(source)| source);
        assert_eq!(named(json!({ "source": "mic" })), Some(Source::Mic));
        assert_eq!(named(json!({ "source": "speaker", "other": 1 })), Some(Source::Speaker));
        assert_eq!(models(json!({ "source": "speaker" })), Some(Source::Speaker));
        for none in [json!(null), json!("speaker"), json!([]), json!({}), json!({ "source": null }), json!({ "other": "speaker" })] {
            assert_eq!(named(none.clone()), None, "{none}");
            assert_eq!(models(none.clone()), Some(Source::Mic), "{none}");
        }
        for misnamed in [json!({ "source": "Mic" }), json!({ "source": "both" }), json!({ "source": "" }), json!({ "source": 1 }), json!({ "source": ["mic"] })] {
            assert_eq!(named(misnamed.clone()), None, "{misnamed}");
            assert_eq!(models(misnamed.clone()), None, "{misnamed}");
        }
    }

    #[test]
    fn a_start_and_a_switch_read_the_stamped_generation_and_settings_reason() {
        let start = |data: Value| Option::<RealtimeStart>::from_request(&data);
        assert_eq!(start(json!({ "source": "mic", "_realtime_generation": 3 })), Some(RealtimeStart { source: Source::Mic, generation: RealtimeGeneration::At(3) }));
        assert_eq!(start(json!({ "source": "speaker" })), Some(RealtimeStart { source: Source::Speaker, generation: RealtimeGeneration::Unstamped }));
        for unreadable in [json!(null), json!(-1), json!(3.0), json!("3"), json!(true)] {
            let data = json!({ "source": "mic", "_realtime_generation": unreadable });
            assert_eq!(start(data.clone()).map(|start| start.generation), Some(RealtimeGeneration::Unreadable), "{data}");
        }
        assert_eq!(start(json!({ "source": "both", "_realtime_generation": 3 })), None, "no source, whatever the generation");
        assert_eq!(start(json!(null)), None);

        let on = |data: Value| TranscriptionOn::from_request(&data);
        let off = |data: Value| TranscriptionOff::from_request(&data);
        assert_eq!(
            on(json!({ "reason": "settings_resume", "_realtime_generation": 0, "_mute_sync_losses": 2 })),
            TranscriptionOn { settings_resume: true, generation: RealtimeGeneration::At(0), mute_sync_losses: Some(2) }
        );
        for unreadable in [json!(null), json!(-1), json!(2.0), json!("2"), json!(true)] {
            assert_eq!(on(json!({ "_mute_sync_losses": unreadable })).mute_sync_losses, None, "{unreadable}");
        }
        assert!(on(json!({ "reason": "settings_resume", "other": 1 })).settings_resume);
        assert_eq!(off(json!({ "reason": "settings_pause", "other": 1 })), TranscriptionOff { settings_pause: true });
        assert_eq!(on(json!({ "_realtime_generation": "x" })).generation, RealtimeGeneration::Unreadable);
        for plain in [json!(null), json!("settings_resume"), json!([]), json!({}), json!({ "reason": "Settings_resume" }), json!({ "reason": 1 })] {
            assert_eq!(
                on(plain.clone()),
                TranscriptionOn { settings_resume: false, generation: RealtimeGeneration::Unstamped, mute_sync_losses: None },
                "{plain}"
            );
        }
        for plain in [json!(null), json!("settings_pause"), json!({ "reason": "settings_resume" }), json!({ "reason": "settings_pause " })] {
            assert_eq!(off(plain.clone()), TranscriptionOff::default(), "{plain}");
        }
    }

    #[test]
    fn a_speech_server_is_started_by_name_and_generation_and_stopped_by_name() {
        let start = |data: Value| Option::<SpeechServerStart>::from_request(&data);
        let stop = |data: Value| Option::<SpeechServerStop>::from_request(&data);
        assert_eq!(start(json!({ "profile": "asr_listening", "generation": u64::MAX })), Some(SpeechServerStart { profile: Profile::AsrListening, generation: u64::MAX }));
        assert_eq!(stop(json!({ "profile": "japanese" })), Some(SpeechServerStop(Profile::Japanese)));
        for bad in [json!(null), json!({}), json!({ "profile": "Japanese", "generation": 0 }), json!({ "profile": "asr", "generation": -1 }), json!({ "profile": "asr", "generation": 1.0 }), json!({ "profile": "asr", "generation": 0, "pid": 1 })] {
            assert_eq!(start(bad.clone()), None, "{bad}");
        }
        for bad in [json!(null), json!("asr"), json!({ "profile": 0 }), json!({ "profile": "asr", "generation": 0 })] {
            assert_eq!(stop(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn tts_reads_its_generation_and_its_queries_name_a_role_or_an_engine() {
        let on = |data: Value| Option::<TtsOn>::from_request(&data);
        assert_eq!(on(json!({ "generation": 3 })), Some(TtsOn { generation: 3 }));
        for bad in [json!(3), json!({}), json!({ "generation": "3" }), json!({ "generation": true }), json!({ "generation": 3, "reason": "x" })] {
            assert_eq!(on(bad.clone()), None, "{bad}");
        }

        let options = |data: Value| Option::<TtsModelQuery>::from_request(&data);
        assert_eq!(options(json!({ "role": "japanese" })), Some(TtsModelQuery { role: TtsRole::Japanese, request_id: None }));
        let longest = "a-_Z9".repeat(12) + "abcd";
        assert_eq!(options(json!({ "request_id": longest, "role": "multilingual" })), Some(TtsModelQuery { role: TtsRole::Multilingual, request_id: Some(longest.clone()) }));
        let too_long = longest.clone() + "e";
        for bad in [json!({ "role": "asr" }), json!({ "request_id": "r" }), json!({ "role": "japanese", "request_id": too_long }), json!({ "role": "japanese", "request_id": "r.1" }), json!({ "role": "japanese", "other": 1 })] {
            assert_eq!(options(bad.clone()), None, "{bad}");
        }

        let voices = |data: Value| Option::<EngineVoicesQuery>::from_request(&data);
        assert_eq!(voices(json!({ "engine": "voicevox_core", "url": [], "request_id": "v" })), Some(EngineVoicesQuery::InApp { request_id: "v".into() }), "in-app VOICEVOX does not read a URL");
        assert_eq!(
            voices(json!({ "engine": "aivis", "url": "http://127.0.0.1:10101", "request_id": "e" })),
            Some(EngineVoicesQuery::Installed { engine: "aivis", url: "http://127.0.0.1:10101".into(), request_id: "e".into() })
        );
        for bad in [
            json!({ "engine": "voicevox_core" }),
            json!({ "engine": "voicevox_core", "request_id": "v", "other": 1 }),
            json!({ "engine": "speechcpp", "url": "http://127.0.0.1:8080", "request_id": "e" }),
            json!({ "engine": "voicevox", "url": null, "request_id": "e" }),
            json!({ "engine": "voicevox", "request_id": "e" }),
        ] {
            assert_eq!(voices(bad.clone()), None, "{bad}");
        }
    }

    fn microphone() -> Value {
        json!({ "cookie": "1", "serial": "42", "name": "alsa_input.usb-mic", "media_class": "Audio/Source" })
    }

    #[test]
    fn a_direct_voice_start_reads_its_fields_and_the_stamped_generation() {
        let start = |data: Value| Option::<DirectStart>::from_request(&data);
        let input = parse_source(&microphone()).unwrap();
        let passthrough = DirectStart { source: input.clone(), generation: 2, mode: DirectMode::Passthrough, options: json!({}) };
        assert_eq!(start(json!({ "source": microphone(), "_direct_generation": 2, "other": 1 })), Some(passthrough.clone()), "other fields are not read");
        assert_eq!(start(json!({ "source": microphone(), "_direct_generation": 2, "mode": "passthrough", "options": null })), Some(passthrough));
        let seed = json!({ "runtime": "/seed", "reference": "/voice.wav" });
        assert_eq!(
            start(json!({ "source": microphone(), "_direct_generation": 0, "mode": "converted", "options": seed })),
            Some(DirectStart { source: input, generation: 0, mode: DirectMode::Converted, options: seed.clone() }),
            "Seed-VC's options are accepted, and fail to start"
        );
        let spaced = json!({ "runtime": "/my seed", "reference": "/my voice.wav" });
        assert_eq!(start(json!({ "source": microphone(), "_direct_generation": 0, "mode": "converted", "options": spaced })).map(|start| start.options), Some(spaced), "a space is no control character");
        for bad in [
            json!({ "source": microphone(), "_direct_generation": 2, "mode": "Converted", "options": seed }),
            json!({ "source": microphone(), "_direct_generation": 2, "mode": "other", "options": seed }),
            json!({ "source": microphone() }),
            json!({ "source": microphone(), "_direct_generation": "2" }),
            json!({ "source": microphone(), "_direct_generation": -1 }),
            json!({ "source": { "name": "x" }, "_direct_generation": 2 }),
            json!({ "source": microphone(), "_direct_generation": 2, "mode": null }),
            json!({ "source": microphone(), "_direct_generation": 2, "options": { "a": 1 } }),
            json!({ "source": microphone(), "_direct_generation": 2, "mode": "converted" }),
            json!({ "source": microphone(), "_direct_generation": 2, "mode": "converted", "options": { "engine": "rvc" } }),
            json!({ "source": microphone(), "_direct_generation": 2, "mode": "converted", "options": { "runtime": " ", "reference": "/voice.wav" } }),
            json!({ "source": microphone(), "_direct_generation": 2, "mode": "converted", "options": { "runtime": "/seed", "reference": "a\nb" } }),
        ] {
            assert_eq!(start(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn an_audition_names_a_sentence_or_a_models_id_and_never_text_or_a_path() {
        let audition = |data: Value| Option::<VoiceAudition>::from_request(&data);
        assert_eq!(audition(json!({ "kind": "tts", "profile": "japanese", "sentence": "ja" })), Some(VoiceAudition::Tts(TtsRole::Japanese)));
        assert_eq!(audition(json!({ "kind": "tts", "profile": "multilingual", "sentence": "en" })), Some(VoiceAudition::Tts(TtsRole::Multilingual)));
        for bad in [
            json!(null),
            json!({ "kind": "tts", "profile": "multilingual", "sentence": "ja" }),
            json!({ "kind": "tts", "profile": "japanese", "sentence": "en" }),
            json!({ "kind": "tts", "profile": "asr", "sentence": "ja" }),
            json!({ "kind": "rvc", "profile": "japanese", "sentence": "ja" }),
            json!({ "kind": "tts", "profile": "japanese", "sentence": "こんにちは" }),
            json!({ "kind": "tts", "profile": "japanese", "sentence": "ja", "text": "x" }),
            json!({ "kind": "tts", "profile": "japanese" }),
        ] {
            assert_eq!(audition(bad.clone()), None, "{bad}");
        }

        let rvc = json!({ "kind": "rvc", "entry": "rvc-saisho", "source": "recording", "input": microphone(), "seconds": 5, "pitch": -3, "index_rate": 0.5 });
        let Some(VoiceAudition::Rvc(request)) = audition(rvc.clone()) else { panic!("refused") };
        assert_eq!((request.entry.as_str(), request.seconds, request.pitch, request.index_rate.clone()), ("rvc-saisho", 5, -3, json!(0.5)));
        assert_eq!(request.input.name, "alsa_input.usb-mic");
        let with = |key: &str, value: Value| {
            let mut changed = rvc.clone();
            changed[key] = value;
            changed
        };
        let Some(VoiceAudition::Rvc(own)) = audition(with("index_rate", json!(1))) else { panic!("refused") };
        assert_eq!(own.index_rate, json!(1), "an integer rate stays one");
        let without = |key: &str| {
            let mut changed = rvc.clone();
            changed.as_object_mut().unwrap().remove(key);
            changed
        };
        for bad in [
            with("entry", json!("C:\\voices\\model.pth")),
            with("entry", json!("/voices/model.pth")),
            with("entry", json!("")),
            with("entry", json!("x".repeat(129))),
            with("source", json!("tts")),
            with("source", json!("file")),
            with("input", json!("Mic (Realtek)")),
            with("input", json!({ "name": "alsa_input.usb-mic" })),
            with("seconds", json!(0)),
            with("seconds", json!(11)),
            with("seconds", json!(2.5)),
            with("pitch", json!(25)),
            with("pitch", json!(1.5)),
            with("pitch", json!("3")),
            with("index_rate", json!(1.5)),
            with("index_rate", json!(-0.1)),
            with("index_rate", json!("0.5")),
            with("model", json!("/voices/model.pth")),
            without("input"),
            without("seconds"),
        ] {
            assert_eq!(audition(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn a_runtime_setup_keeps_its_consent_and_runtime_and_a_cancel_names_its_job() {
        let setup = |data: Value| Option::<SetupRequest>::from_request(&data);
        let asked = |id: Option<&str>, consent: bool, version: Option<&str>| Some(SetupRequest { id: id.map(str::to_owned), consent, version: version.map(str::to_owned) });
        assert_eq!(setup(json!({ "id": "rvc", "consent": true, "version": "1" })), asked(Some("rvc"), true, Some("1")));
        assert_eq!(setup(json!({ "id": 5, "consent": "yes", "version": null })), asked(None, false, None), "the setup refuses these with its own codes");
        for bad in [json!(null), json!(["rvc", true, "1"]), json!({ "id": "rvc", "consent": true }), json!({ "id": "rvc", "consent": true, "version": "1", "more": 1 })] {
            assert_eq!(setup(bad.clone()), None, "{bad}");
        }

        let cancel = |data: Value| Option::<VcRuntimeCancel>::from_request(&data);
        assert_eq!(cancel(json!({ "job_id": "job", "id": "rvc" })), Some(VcRuntimeCancel { id: "rvc".into(), job_id: "job".into() }));
        for bad in [json!(null), json!({ "id": "rvc" }), json!({ "id": "", "job_id": "job" }), json!({ "id": "rvc", "job_id": 5 }), json!({ "id": "rvc", "job_id": "job", "more": 1 })] {
            assert_eq!(cancel(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn some_tabs_engines_are_a_string_each_and_the_other_tabs_keep_theirs() {
        let engines = |data: Value| Option::<EnginesChoice>::from_request(&data);
        let saved = json!({ "1": "CTranslate2", "2": "CTranslate2", "3": "CTranslate2" });
        let chosen = engines(json!({ "3": "Nope", "1": "DeepL_API", "2": "" })).expect("each tab names a string");
        // Whether an engine can be selected is the setting's check's, which keeps the saved one.
        assert_eq!(chosen.setting(&saved).to_string(), r#"{"1":"DeepL_API","2":"","3":"Nope"}"#);
        // A tab the request leaves out keeps its saved engine; the tabs keep their order.
        let one = engines(json!({ "2": "DeepL_API" })).expect("one tab");
        assert_eq!(one.setting(&saved).to_string(), r#"{"1":"CTranslate2","2":"DeepL_API","3":"CTranslate2"}"#);
        // A saved value that is not of the setting's shape is left for the key's check to refuse.
        assert_eq!(one.setting(&json!(null)), json!(null));
        for bad in [
            json!(null),
            json!("DeepL_API"),
            json!(["DeepL_API", "DeepL_API", "DeepL_API"]),
            json!({}),
            json!({ "1": "DeepL_API", "2": "DeepL_API", "3": "DeepL_API", "4": "DeepL_API" }),
            json!({ "4": "DeepL_API" }),
            json!({ "0": "DeepL_API", "1": "DeepL_API", "2": "DeepL_API" }),
            json!({ "1": "DeepL_API", "2": "DeepL_API", "3": 1 }),
            json!({ "1": null, "2": "DeepL_API", "3": "DeepL_API" }),
            json!({ "1": "DeepL_API", "2": { "engine": "DeepL_API" }, "3": "DeepL_API" }),
        ] {
            assert_eq!(engines(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn some_tabs_languages_keep_the_saved_tabs_and_slots_they_leave_and_the_saved_slot_of_a_wrong_one() {
        let own = |data: &Value| Option::<YourLanguagesChoice>::from_request(data);
        let targets = |data: &Value| Option::<TargetLanguagesChoice>::from_request(data);
        let slot = |language: &str, country: &str, enable: bool| json!({ "language": language, "country": country, "enable": enable });
        let (ja, en, off) = (slot("Japanese", "Japan", true), slot("English", "United States", true), slot("English", "United States", false));
        let each = |one: &Value, two: &Value, three: &Value| json!({ "1": { "1": one }, "2": { "1": two }, "3": { "1": three } });
        let saved = each(&ja, &ja, &ja);

        // A slot of the table takes its place in the order its fields came; the tabs and the slots
        // keep theirs.
        let korean = json!({ "enable": false, "language": "Korean", "country": "South Korea" });
        let chosen = own(&json!({ "3": { "1": korean }, "1": { "1": en }, "2": { "1": ja } })).expect("every tab, slot and field");
        assert_eq!(chosen.setting(&saved).to_string(), each(&en, &ja, &korean).to_string());
        // A tab the request leaves out keeps the saved one.
        let one = own(&json!({ "2": { "1": en } })).expect("one tab");
        assert_eq!(one.setting(&saved).to_string(), each(&ja, &en, &ja).to_string());
        // A language and a country that are not a pair of the table, or a field of another type,
        // keep the saved slot.
        for kept in [
            slot("Klingon", "Japan", true),
            slot("Japanese", "France", true),
            json!({ "language": 5, "country": "Japan", "enable": true }),
            json!({ "language": "Japanese", "country": null, "enable": true }),
            json!({ "language": "Korean", "country": "South Korea", "enable": "yes" }),
            json!({ "language": "Korean", "country": "South Korea", "enable": 1 }),
        ] {
            let chosen = own(&each(&en, &kept, &en)).expect("the slot's three fields");
            assert_eq!(chosen.setting(&saved), each(&en, &ja, &en), "{kept}");
        }

        let tab = json!({ "1": en, "2": off, "3": off });
        let three = json!({ "1": tab, "2": tab, "3": tab });
        let german = json!({ "country": "Germany", "language": "German", "enable": true });
        let chosen = targets(&json!({ "1": tab, "2": { "3": german, "1": en, "2": slot("Klingon", "Japan", true) }, "3": tab })).expect("three slots in each tab");
        assert_eq!(chosen.setting(&three).to_string(), json!({ "1": tab, "2": { "1": en, "2": off, "3": german }, "3": tab }).to_string());
        // A slot the request leaves out keeps the saved one.
        let one = targets(&json!({ "3": { "2": german } })).expect("one slot of one tab");
        assert_eq!(one.setting(&three).to_string(), json!({ "1": tab, "2": tab, "3": { "1": en, "2": german, "3": off } }).to_string());
        // A saved value that is not of the setting's shape is left for the key's check to refuse.
        assert_eq!(chosen.setting(&json!(null)), json!(null));

        let with_tab = |third: Value| json!({ "1": { "1": ja }, "2": { "1": ja }, "3": third });
        for bad in [
            json!(null),
            json!("Japanese"),
            json!([]),
            json!({}),
            json!({ "1": { "1": ja }, "2": { "1": ja }, "3": { "1": ja }, "4": { "1": ja } }),
            json!({ "4": { "1": ja } }),
            with_tab(json!("Japanese")),
            with_tab(json!([ja])),
            with_tab(json!({})),
            with_tab(json!({ "2": ja })),
            with_tab(json!({ "1": ja, "2": ja })),
            with_tab(json!({ "1": null })),
            with_tab(json!({ "1": ["Japanese", "Japan", true] })),
            with_tab(json!({ "1": { "language": "Japanese", "country": "Japan" } })),
            with_tab(json!({ "1": { "language": "Japanese", "country": "Japan", "on": true } })),
            with_tab(json!({ "1": { "language": "Japanese", "country": "Japan", "enable": true, "x": 1 } })),
        ] {
            assert_eq!(own(&bad), None, "{bad}");
        }
        // Each side has its own slots: one's own language is slot 1 alone.
        assert!(targets(&saved).is_some(), "slot 1 is a target slot too");
        assert_eq!(own(&three), None);
    }

    #[test]
    fn a_language_slot_keeps_the_order_of_its_three_fields_only() {
        let slot = || LanguageChoice::new("Japanese", "Japan", true);
        let ordered = slot().ordered_as(["enable", "language", "country"]).expect("the three fields");
        assert_eq!(ordered.to_value().to_string(), r#"{"enable":true,"language":"Japanese","country":"Japan"}"#);
        assert_eq!(ordered, slot(), "the order is not what the slot holds");
        for names in [
            vec![],
            vec!["language", "country"],
            vec!["language", "language", "enable"],
            vec!["language", "country", "enabled"],
            vec!["language", "country", "enable", "enable"],
        ] {
            assert_eq!(slot().ordered_as(names.iter().copied()), None, "{names:?}");
        }
    }
}
