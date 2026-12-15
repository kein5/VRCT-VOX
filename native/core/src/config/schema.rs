//! Every setting: its default, whether it is saved, and the check a new value must pass
//! (`ManagedProperty` and `ValidatedProperty` in [`src-python/config.py`]).
//!
//! The order of [`keys`] is the order of the Python class, which is the order of `config.json`.
//!
//! [`src-python/config.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/config.py

use super::{
    AuthKeys, Ctx, Environment, Platform, SettingValue, TABS, TARGET_SLOTS, TabEngines, TargetLanguages, TranscriptionKeys, YourLanguages,
};
use crate::languages;
use crate::net_policy::valid_saved_api_url;
use crate::voice_settings;
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// A check: the value to store, or `None` to refuse the value.
pub type Check = Arc<dyn Fn(&Value, &Ctx) -> Option<Value> + Send + Sync>;

pub struct Key {
    pub name: &'static str,
    /// Written to `config.json` and read from it.
    pub serialize: bool,
    /// Fixed for the run; never set.
    pub readonly: bool,
    /// Saved at once instead of 2 s after the last change.
    pub immediate: bool,
    pub check: Option<Check>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Bool,
    Int,
    Num,
    Str,
    Dict,
    List,
}

fn type_ok(ty: Ty, value: &Value) -> bool {
    match ty {
        Ty::Bool => value.is_boolean(),
        Ty::Int => value.is_i64() || value.is_u64(),
        Ty::Num => value.is_number(),
        Ty::Str => value.is_string(),
        Ty::Dict => value.is_object(),
        Ty::List => value.is_array(),
    }
}

/// `ManagedProperty`: a type, `None` only when allowed, then the `allowed` test.
fn managed(ty: Ty, allow_none: bool, allowed: impl Fn(&Value, &Ctx) -> bool + Send + Sync + 'static) -> Check {
    Arc::new(move |value, ctx| {
        if value.is_null() {
            return (allow_none && allowed(value, ctx)).then(Value::default);
        }
        (type_ok(ty, value) && allowed(value, ctx)).then(|| value.clone())
    })
}

fn plain(ty: Ty) -> Check {
    managed(ty, false, |_, _| true)
}

fn int_in(low: i64, high: i64) -> Check {
    managed(Ty::Int, false, move |v, _| v.as_i64().is_some_and(|v| (low..=high).contains(&v)))
}

fn num_in(low: f64, high: f64) -> Check {
    managed(Ty::Num, false, move |v, _| v.as_f64().is_some_and(|v| v.is_finite() && v >= low && v <= high))
}

fn one_of(list: &'static str) -> Check {
    managed(Ty::Str, false, move |v, ctx| ctx.list(list).iter().any(|item| item == v))
}

fn validated(f: impl Fn(&Value, &Ctx) -> Option<Value> + Send + Sync + 'static) -> Check {
    Arc::new(f)
}

fn key(name: &'static str, check: Check) -> Key {
    Key { name, serialize: true, readonly: false, immediate: false, check: Some(check) }
}

fn runtime(name: &'static str, check: Check) -> Key {
    Key { name, serialize: false, readonly: false, immediate: false, check: Some(check) }
}

fn immediate(name: &'static str, check: Check) -> Key {
    Key { name, serialize: true, readonly: false, immediate: true, check: Some(check) }
}

fn readonly(name: &'static str) -> Key {
    Key { name, serialize: false, readonly: true, immediate: false, check: None }
}

/// An RVC block a conversion may use: 0, the worker's choice (the default, #531), or 20 to
/// 200 ms in steps of 20 (`protocol::Block`).
pub fn is_valid_rvc_block_ms(value: &Value) -> bool {
    value.as_u64().filter(|_| value.is_u64()).and_then(|ms| u32::try_from(ms).ok()).is_some_and(is_valid_rvc_block)
}

/// `is_valid_rvc_block_ms` of a number.
pub fn is_valid_rvc_block(ms: u32) -> bool {
    ms == astarot_voice_conversion::worker::AUTO_BLOCK_MS || astarot_voice_conversion::protocol::Block::from_ms(ms).is_some()
}

/// The output volumes of the speech and of the converted voice, in percent (#1835, decision 2 (a)
/// of 2026-12-04): small, medium (the voice as it is made) and large, as the VR panel offers them.
pub const OUTPUT_VOLUMES: [u16; 3] = [50, astarot_audio_routing::volume::UNITY, 200];

/// `TTS_OUTPUT_VOLUME` and `RVC_OUTPUT_VOLUME`: one of [`OUTPUT_VOLUMES`].
pub fn is_valid_output_volume(value: &Value) -> bool {
    value.as_u64().filter(|_| value.is_u64()).and_then(|percent| u16::try_from(percent).ok()).is_some_and(|percent| OUTPUT_VOLUMES.contains(&percent))
}

/// `RESOURCE_BUDGET_DEDUCTION_GIB` (#1925, #1971): what the budget line leaves for VRChat and the
/// rest of the PC, in whole GiB, from each memory's size.
pub const DEFAULT_BUDGET_DEDUCTION_GIB: i64 = 4;
/// The largest deduction the setting takes.
pub const MAX_BUDGET_DEDUCTION_GIB: i64 = 64;

pub fn is_valid_port(value: &Value) -> bool {
    value.as_i64().is_some_and(|port| value.is_i64() && (1..=65535).contains(&port))
}

/// IPv4 only, not 0.0.0.0 (`isValidWebSocketHost`).
pub fn is_valid_websocket_host(value: &Value) -> bool {
    value.as_str().and_then(|host| host.parse::<std::net::Ipv4Addr>().ok()).is_some_and(|ip| !ip.is_unspecified())
}

fn float(value: &Value) -> Value {
    json!(value.as_f64().unwrap_or(0.0))
}

fn is_int(value: &Value) -> bool {
    value.is_i64() || value.is_u64()
}

fn same_keys(value: &Map<String, Value>, current: &Value) -> bool {
    current.as_object().is_some_and(|current| value.len() == current.len() && value.keys().all(|k| current.contains_key(k)))
}

/// The small and large VR log captions (`_overlay_small_validator`, `_overlay_large_validator`).
fn overlay_log(name: &'static str) -> Check {
    validated(move |value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get(name);
        if !same_keys(value, &current) {
            return None;
        }
        let mut new = current.as_object()?.clone();
        for (key, v) in value {
            match key.as_str() {
                "tracker" if matches!(v.as_str(), Some("HMD" | "LeftHand" | "RightHand")) => {
                    new.insert(key.clone(), v.clone());
                }
                "x_pos" | "y_pos" | "z_pos" | "x_rotation" | "y_rotation" | "z_rotation" | "opacity" | "ui_scaling"
                    if v.is_number() =>
                {
                    new.insert(key.clone(), float(v));
                }
                "display_duration" | "fadeout_duration" if is_int(v) => {
                    new.insert(key.clone(), v.clone());
                }
                _ => {}
            }
        }
        Some(Value::Object(new))
    })
}

/// The VR UI windows, moved by hand in VR (`_validate_overlay_vr_window`). Missing keys keep
/// their value; unknown keys refuse the whole value.
fn overlay_vr_window(name: &'static str) -> Check {
    validated(move |value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get(name);
        let mut new = current.as_object()?.clone();
        if value.keys().any(|k| !new.contains_key(k)) {
            return None;
        }
        for (key, v) in value {
            match key.as_str() {
                "tracker" if matches!(v.as_str(), Some("HMD" | "LeftHand" | "RightHand" | "Playspace")) => {
                    new.insert(key.clone(), v.clone());
                }
                "x_pos" | "y_pos" | "z_pos" | "x_rotation" | "y_rotation" | "z_rotation" | "opacity" | "ui_scaling"
                    if v.is_number() =>
                {
                    new.insert(key.clone(), float(v));
                }
                "display_duration" | "fadeout_duration" | "width" | "height" if is_int(v) => {
                    new.insert(key.clone(), v.clone());
                }
                _ => {}
            }
        }
        Some(Value::Object(new))
    })
}

fn overlay_desktop() -> Check {
    validated(|value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get("OVERLAY_DESKTOP_SETTINGS");
        if !same_keys(value, &current) {
            return None;
        }
        let mut new = current.as_object()?.clone();
        for (key, v) in value {
            if v.is_boolean() {
                return None;
            }
            let ok = match key.as_str() {
                "position" => matches!(v.as_str(), Some("bottom" | "top")),
                "font_size" => is_int(v) && v.as_i64().is_some_and(|n| (16..=72).contains(&n)),
                "display_duration" => is_int(v) && v.as_i64().is_some_and(|n| (1..=60).contains(&n)),
                "opacity" => v.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)),
                _ => false,
            };
            if ok {
                new.insert(key.clone(), if key == "opacity" { float(v) } else { v.clone() });
            }
        }
        Some(Value::Object(new))
    })
}

/// `_overlay_desktop_placement_validator`: where the caption window was dragged, as whole
/// physical pixels within ±100000, or both null for the band of the position setting.
fn overlay_desktop_placement() -> Check {
    validated(|value, _| {
        let value = value.as_object()?;
        if value.len() != 2 {
            return None;
        }
        let (x, y) = (value.get("x")?, value.get("y")?);
        if x.is_null() && y.is_null() {
            return Some(json!({ "x": null, "y": null }));
        }
        let place = |v: &Value| v.as_i64().filter(|n| is_int(v) && (-100_000..=100_000).contains(n));
        Some(json!({ "x": place(x)?, "y": place(y)? }))
    })
}

/// The app's theme (#965): the preset in use and the user's own two colours, kept while a preset
/// is in use. The preset is checked only as an id ("custom" or a preset's): the UI knows its
/// presets, and one it does not know (saved by a newer version) is the default there. The colours
/// are "#rrggbb", saved in lower case.
fn theme() -> Check {
    validated(|value, _| {
        let value = value.as_object()?;
        if value.len() != 2 {
            return None;
        }
        let preset = value.get("preset")?.as_str()?;
        let id = preset.len() <= 32
            && preset.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
            && preset.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let custom = value.get("custom")?.as_object()?;
        if !id || custom.len() != 2 {
            return None;
        }
        let color = |name: &str| {
            let hex = custom.get(name)?.as_str()?;
            let digits = hex.strip_prefix('#')?;
            (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
        };
        Some(json!({ "preset": preset, "custom": { "base": color("base")?, "accent": color("accent")? } }))
    })
}

fn io_flow_overlay() -> Check {
    validated(|value, ctx| {
        let value = value.as_object()?;
        if !same_keys(value, &ctx.get("IO_FLOW_OVERLAY_SETTINGS")) {
            return None;
        }
        let desktop = value.get("desktop")?.as_bool()?;
        let count = value.get("count").filter(|c| is_int(c))?.as_i64()?;
        (1..=3).contains(&count).then(|| json!({ "desktop": desktop, "count": count }))
    })
}

/// `validateDictStructure` against the message format parts.
fn message_format() -> Check {
    fn parts_ok(value: &Value) -> bool {
        let Some(object) = value.as_object() else { return false };
        let keys_ok = |o: &Map<String, Value>, keys: &[&str]| o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k));
        if !keys_ok(object, &["message", "separator", "translation", "translation_first"]) {
            return false;
        }
        let strings = |o: &Value, keys: &[&str]| {
            o.as_object().is_some_and(|o| keys_ok(o, keys) && keys.iter().all(|k| o[*k].is_string()))
        };
        strings(&object["message"], &["prefix", "suffix"])
            && object["separator"].is_string()
            && strings(&object["translation"], &["prefix", "separator", "suffix"])
            && object["translation_first"].is_boolean()
    }
    validated(|value, _| parts_ok(value).then(|| value.clone()))
}

fn word_filter() -> Check {
    validated(|value, _| {
        let items = value.as_array()?;
        let mut seen = std::collections::HashSet::new();
        Some(Value::Array(
            items.iter().filter_map(Value::as_str).filter(|s| seen.insert(s.to_string())).map(|s| json!(s)).collect(),
        ))
    })
}

fn translation_engines_check() -> Check {
    validated(|value, ctx| {
        let value = value.as_object()?;
        let old = ctx.get("SELECTED_TRANSLATION_ENGINES");
        let tabs = ctx.list("SELECTABLE_TAB_NO_LIST");
        if !ctx.loading && (value.len() != tabs.len() || tabs.iter().any(|t| !value.contains_key(t.as_str().unwrap_or("")))
            || value.values().any(|v| !v.is_string()))
        {
            return None;
        }
        let engines = ctx.list("SELECTABLE_TRANSLATION_ENGINE_LIST");
        let mut new = Map::new();
        for tab in tabs.iter().filter_map(Value::as_str) {
            let given = value.get(tab).filter(|v| v.is_string() && engines.contains(v));
            new.insert(tab.to_string(), given.cloned().unwrap_or_else(|| old[tab].clone()));
        }
        Some(Value::Object(new))
    })
}

fn languages_check(name: &'static str, slots: &'static str) -> Check {
    validated(move |value, ctx| {
        let value = value.as_object()?;
        let tabs: Vec<String> = ctx.list("SELECTABLE_TAB_NO_LIST").iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        let slots: Vec<String> = if slots == "your" {
            vec!["1".into()]
        } else {
            ctx.list("SELECTED_TAB_TARGET_LANGUAGES_NO_LIST").iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
        };
        let fields_ok = |entry: &Value| {
            entry.as_object().is_some_and(|e| e.len() == 3 && ["language", "country", "enable"].iter().all(|f| e.contains_key(*f)))
        };
        if !ctx.loading {
            if value.len() != tabs.len() || tabs.iter().any(|t| !value.contains_key(t)) {
                return None;
            }
            for tab in &tabs {
                let entries = value[tab].as_object()?;
                if entries.len() != slots.len() || slots.iter().any(|s| !entries.contains_key(s)) {
                    return None;
                }
                if entries.values().any(|e| !fields_ok(e)) {
                    return None;
                }
            }
        }
        let mut new = ctx.get(name);
        for tab in &tabs {
            let Some(entries) = value.get(tab).and_then(Value::as_object) else { continue };
            for slot in &slots {
                let Some(entry) = entries.get(slot).filter(|e| fields_ok(e)) else { continue };
                let (language, country, enable) = (&entry["language"], &entry["country"], &entry["enable"]);
                let known = matches!((language.as_str(), country.as_str()), (Some(l), Some(c)) if languages::known_language(l, c));
                if known && enable.is_boolean() {
                    new[tab.as_str()][slot.as_str()] = entry.clone();
                }
            }
        }
        Some(new)
    })
}

/// A compute device of the list, matched by device, index and name (`_compute_device_validator`).
pub fn compute_device(value: &Value, ctx: &Ctx) -> Option<Value> {
    let value = value.as_object()?;
    ctx.list("SELECTABLE_COMPUTE_DEVICE_LIST").iter().find(|device| {
        ["device", "device_index", "device_name"].iter().all(|key| {
            let (a, b) = (value.get(*key), device.get(*key));
            matches!((a, b), (Some(a), Some(b)) if a == b && a.is_string() == b.is_string() && is_int(a) == is_int(b))
        })
    }).cloned()
}

fn compute_type() -> Check {
    validated(|value, ctx| {
        value.as_str()?;
        let mut device = ctx.get("SELECTED_TRANSLATION_COMPUTE_DEVICE");
        if ctx.loading {
            let saved = ctx.saved.get("SELECTED_TRANSLATION_COMPUTE_DEVICE").cloned().unwrap_or_else(|| device.clone());
            if let Some(found) = compute_device(&saved, ctx) {
                device = found;
            }
        }
        device.get("compute_types").and_then(Value::as_array).is_some_and(|types| types.contains(value)).then(|| value.clone())
    })
}

/// The longest instructions the AI translation providers are given (#392), in characters.
pub const LLM_INSTRUCTIONS_MAX_CHARS: usize = 500;

/// Empty, or a decimal from 0 to 2 with at most two places (`0`, `0.3`, `1.25`, `2`).
fn llm_temperature_valid(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    let (whole, places) = text.split_once('.').unwrap_or((text, ""));
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    whole.len() == 1
        && digits(whole)
        && (text.len() == 1 || (!places.is_empty() && places.len() <= 2 && digits(places)))
        && text.parse::<f64>().is_ok_and(|value| (0.0..=2.0).contains(&value))
}

/// One line of at most [`LLM_INSTRUCTIONS_MAX_CHARS`] characters, without control characters.
fn llm_instructions_valid(text: &str) -> bool {
    text.chars().count() <= LLM_INSTRUCTIONS_MAX_CHARS && !text.chars().any(char::is_control)
}

fn asr_timeout(source: &'static str, kind: &'static str) -> Check {
    managed(Ty::Int, false, move |value, ctx| {
        let Some(value) = value.as_i64() else { return false };
        if !(0..=30).contains(&value) {
            return false;
        }
        let other_key = format!("{source}_{}_TIMEOUT", if kind == "RECORD" { "PHRASE" } else { "RECORD" });
        let mut other = ctx.get(&other_key).as_i64().unwrap_or(0);
        if ctx.loading {
            if let Some(saved) = ctx.saved.get(&other_key).filter(|s| is_int(s)).and_then(Value::as_i64) {
                if (0..=30).contains(&saved) {
                    other = saved;
                }
            }
        }
        if kind == "RECORD" { value <= other } else { value >= other }
    })
}

fn device_choice(placeholder: &'static str, kind: DeviceKind) -> Check {
    validated(move |value, ctx| {
        let name = value.as_str()?;
        if name == placeholder || ctx.loading {
            // While reading config.json the devices are not listed yet; the saved choice is kept
            // and checked once they are (`_keepSavedDeviceUntilListed`).
            return Some(value.clone());
        }
        let devices = ctx.env.devices.as_ref()?;
        let listed = match kind {
            DeviceKind::MicHost => devices.mic_hosts().iter().any(|h| h == name),
            DeviceKind::Mic => {
                let host = ctx.get("SELECTED_MIC_HOST");
                devices.mic_devices(host.as_str().unwrap_or("")).iter().any(|d| d == name)
            }
            DeviceKind::Speaker => devices.speaker_devices().iter().any(|d| d == name),
        };
        listed.then(|| value.clone())
    })
}

#[derive(Clone, Copy)]
enum DeviceKind {
    MicHost,
    Mic,
    Speaker,
}

fn in_populated(list: &'static str) -> Check {
    managed(Ty::Str, true, move |value, ctx| {
        let list = ctx.list(list);
        list.is_empty() || value.is_null() || list.contains(value)
    })
}

fn credentials(name: &'static str) -> Check {
    validated(move |value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get(name);
        let mut new = Map::new();
        for (key, old) in current.as_object()? {
            let given = value.get(key).filter(|v| v.is_string() || v.is_null());
            new.insert(key.clone(), given.unwrap_or(old).clone());
        }
        Some(Value::Object(new))
    })
}

/// The saved phrases' slots (#445). Each id is also the slot's action in `HOTKEYS` and in the
/// tray companion's control panel; both speak and send the slot's phrase as typed text is.
pub const SAVED_PHRASE_IDS: [&str; 8] = [
    "saved_phrase_1",
    "saved_phrase_2",
    "saved_phrase_3",
    "saved_phrase_4",
    "saved_phrase_5",
    "saved_phrase_6",
    "saved_phrase_7",
    "saved_phrase_8",
];

/// The longest saved phrase, in characters. The chatbox shows 144; the cap only keeps
/// `config.json` small.
pub const SAVED_PHRASE_MAX_CHARS: usize = 500;

/// The longest audio a slot keeps, in milliseconds (`astarot_tts::clip::MAX_DURATION`, #1746).
pub const SAVED_PHRASE_AUDIO_MAX_MS: u64 = 30_000;
/// The longest name of a chosen file that a slot keeps to show it, in characters.
pub const SAVED_PHRASE_AUDIO_NAME_MAX_CHARS: usize = 255;
/// Where a slot's audio came from (#1746): a WAV file the user chose, or the phrase's own speech
/// recorded after the voice conversion.
pub const SAVED_PHRASE_AUDIO_SOURCES: [&str; 2] = ["file", "recording"];

/// The hotkeys' actions: the fixed ones, then one per saved phrase (#445).
const HOTKEY_ACTIONS: [&str; 9] = [
    "open_quick_chat",
    "toggle_vrct_visibility",
    "toggle_translation",
    "toggle_transcription_send",
    "toggle_transcription_receive",
    "stop_voice",
    "toggle_voice_mute",
    "toggle_tts",
    "toggle_rvc",
];

/// Talk AI's hotkeys (#1501, decided on 2026-11-29 in PR #1497 ★2): ending the conversation,
/// stopping the answer and ending the user's turn on a server that waits for it, and resuming a
/// proxy session that holds back or that its limit paused (#1565, decided in PR #1644 ★1 (b)).
/// None is bound by default, and none starts a conversation: a start always asks for consent
/// first (ADR-018).
pub const TALK_AI_HOTKEYS: [&str; 4] = ["talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn", "talk_ai_resume"];

fn hotkeys_default() -> Value {
    Value::Object(
        HOTKEY_ACTIONS
            .iter()
            .chain(TALK_AI_HOTKEYS.iter())
            .chain(SAVED_PHRASE_IDS.iter())
            .map(|id| (id.to_string(), Value::Null))
            .collect(),
    )
}

fn saved_phrases_default() -> Value {
    Value::Object(SAVED_PHRASE_IDS.iter().map(|id| (id.to_string(), json!({ "text": "" }))).collect())
}

/// The phrase of one slot: at most [`SAVED_PHRASE_MAX_CHARS`] characters on one line: without
/// control characters and without Unicode's line and paragraph separators. Empty is a slot with
/// no phrase.
fn saved_phrase_text(value: &Value) -> Option<&str> {
    let text = value.as_object()?.get("text")?.as_str()?;
    (text.chars().count() <= SAVED_PHRASE_MAX_CHARS && !text.chars().any(breaks_a_line)).then_some(text)
}

/// Whether `c` ends a line, or is a control character, which a one-line field does not keep.
pub fn breaks_a_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Whether `file` names a slot's audio in the core's folder (`saved_phrases/` beside
/// `config.json`, #1746): the slot's id, a dash, 16 lower-case hexadecimal digits and `.wav`.
/// Nothing else is read as a slot's file, so the settings cannot point outside the folder.
pub fn is_saved_phrase_audio_file(slot: &str, file: &str) -> bool {
    file.strip_prefix(slot)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix(".wav"))
        .is_some_and(|digits| digits.len() == 16 && digits.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// A slot's audio (#1746): the file in the core's folder ([`is_saved_phrase_audio_file`]), where it
/// came from ([`SAVED_PHRASE_AUDIO_SOURCES`]) and how long it plays, with
///
/// - for a chosen file, `{"file", "source": "file", "name", "ms"}`: the name of the file the user
///   chose (one line, for the settings to show);
/// - for a recording, `{"file", "source": "recording", "text", "converted", "ms"}`: the words it
///   was recorded from (so that the settings can say when the phrase changed since), and whether
///   the voice changer converted it.
///
/// Only the core writes it; anything else is not a slot's audio.
fn saved_phrase_audio(slot: &str, value: &Value) -> Option<Value> {
    let audio = value.as_object()?;
    let file = audio.get("file")?.as_str()?;
    let ms = audio.get("ms")?.as_u64()?;
    if !is_saved_phrase_audio_file(slot, file) || !(1..=SAVED_PHRASE_AUDIO_MAX_MS).contains(&ms) {
        return None;
    }
    match audio.get("source")?.as_str()? {
        "file" => {
            let name = audio.get("name")?.as_str()?;
            let name_ok = !name.trim().is_empty() && name.chars().count() <= SAVED_PHRASE_AUDIO_NAME_MAX_CHARS && !name.chars().any(char::is_control);
            (audio.len() == 4 && name_ok).then(|| json!({ "file": file, "source": "file", "name": name, "ms": ms }))
        }
        "recording" => {
            let text = saved_phrase_text(value)?;
            let converted = audio.get("converted")?.as_bool()?;
            (audio.len() == 5 && !text.trim().is_empty()).then(|| json!({ "file": file, "source": "recording", "text": text, "converted": converted, "ms": ms }))
        }
        _ => None,
    }
}

/// One slot as the core keeps it: `{"text": phrase}`, with `"audio"` when the slot has audio it
/// can read ([`saved_phrase_audio`]).
pub fn saved_phrase(slot: &str, value: &Value) -> Option<Value> {
    let mut phrase = json!({ "text": saved_phrase_text(value)? });
    if let Some(audio) = value.get("audio").and_then(|audio| saved_phrase_audio(slot, audio)) {
        phrase["audio"] = audio;
    }
    Some(phrase)
}

/// `SAVED_PHRASES`: `{slot id: {"text": phrase}}` (#445), and a slot's `"audio"` (#1746). A request
/// changes the phrases of the slots it names and keeps the others, as `HOTKEYS` does; a slot the
/// core does not know, a phrase [`saved_phrase_text`] refuses or an `"audio"` refuses the whole
/// request: a slot's audio changes only through its own endpoints
/// (`controller/saved_phrases.rs`), and a request keeps it. A saved file keeps the slots it can
/// read: a slot the core does not know is left out, one it cannot read is empty, and audio it
/// cannot read is dropped.
fn saved_phrases() -> Check {
    validated(|value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get("SAVED_PHRASES");
        let mut new = Map::new();
        for id in SAVED_PHRASE_IDS {
            let kept = current.get(id).and_then(|slot| saved_phrase(id, slot)).unwrap_or_else(|| json!({ "text": "" }));
            new.insert(id.to_string(), kept);
        }
        for (id, given) in value {
            if !SAVED_PHRASE_IDS.contains(&id.as_str()) {
                if ctx.loading {
                    continue;
                }
                return None;
            }
            if ctx.loading {
                if let Some(phrase) = saved_phrase(id, given) {
                    new.insert(id.clone(), phrase);
                }
                continue;
            }
            if given.get("audio").is_some() {
                return None;
            }
            let text = saved_phrase_text(given)?;
            new.get_mut(id).expect("every slot is kept above")["text"] = json!(text);
        }
        Some(Value::Object(new))
    })
}

/// The avatar link's parameters (#382, `AVATAR_PARAMETERS.names`): what each part is called in the
/// avatar, below `/avatar/parameters/`, by default. The two languages are prefixes: a language's
/// toggle is the prefix, `/` and its BCP-47 tag (`ASTAROT/Lang/Mine/ja-JP`). `proxy` is the badge
/// of the talk AI's proxy conversation (#1566), true while it answers for the user.
pub const AVATAR_PARAMETER_NAMES: [(&str, &str); 9] = [
    ("speaking", "ASTAROT/Speaking"),
    ("translating", "ASTAROT/Translating"),
    ("rvc", "ASTAROT/RVC"),
    ("toggle_translation", "ASTAROT/Toggle/Translation"),
    ("toggle_tts", "ASTAROT/Toggle/TTS"),
    ("toggle_captions", "ASTAROT/Toggle/Captions"),
    ("your_language", "ASTAROT/Lang/Mine"),
    ("target_language", "ASTAROT/Lang/Theirs"),
    ("proxy", "ASTAROT/Proxy"),
];

/// The avatar link's parts: what it sends of the app's state, whether the avatar's toggles work
/// the app, and whether it shows the proxy conversation's badge (#1566, on by default as decided in
/// PR #1649, ★2 (a)). The link itself is the experimental feature `avatar_parameters`
/// (`EXPERIMENTAL_FEATURES`).
const AVATAR_PARAMETER_SWITCHES: [(&str, bool); 3] = [("state", true), ("controls", true), ("proxy", true)];

/// The longest avatar parameter name, in characters.
pub const AVATAR_PARAMETER_MAX_CHARS: usize = 64;

/// A parameter name the avatar link can use: empty (that part sends or hears nothing), or up to
/// [`AVATAR_PARAMETER_MAX_CHARS`] of ASCII letters, digits, `_`, `-`, `.` and `/`, with no `/` at
/// either end and no empty step. OSC's pattern characters and spaces are left out.
pub fn is_valid_avatar_parameter_name(name: &str) -> bool {
    name.is_empty()
        || (name.len() <= AVATAR_PARAMETER_MAX_CHARS
            && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-./".contains(c))
            && !name.starts_with('/')
            && !name.ends_with('/')
            && !name.contains("//"))
}

fn avatar_parameters_default() -> Value {
    let mut value: Map<String, Value> = AVATAR_PARAMETER_SWITCHES.iter().map(|(part, on)| (part.to_string(), json!(on))).collect();
    let names: Map<String, Value> = AVATAR_PARAMETER_NAMES.iter().map(|(part, name)| (part.to_string(), json!(name))).collect();
    value.insert("names".into(), Value::Object(names));
    Value::Object(value)
}

/// `AVATAR_PARAMETERS` (#382): `{state, controls, proxy, names: {part: name}}`. A request
/// changes what it names and keeps the rest, in `names` too. An unknown field or part, a switch that
/// is not a bool or a name [`is_valid_avatar_parameter_name`] refuses, refuses the whole request.
/// So does a name that two parts would have after it: the link would send that parameter both
/// values in turn. A saved file keeps what it can read, and a name that an earlier part has (in the
/// order of [`AVATAR_PARAMETER_NAMES`]) is emptied there, which turns that part off. Empty names
/// may repeat.
fn avatar_parameters() -> Check {
    validated(|value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get("AVATAR_PARAMETERS");
        let default = avatar_parameters_default();
        let kept = |field: &str| current.get(field).filter(|v| v.is_boolean()).cloned().unwrap_or_else(|| default[field].clone());
        let mut new = Map::new();
        for (part, _) in AVATAR_PARAMETER_SWITCHES {
            new.insert(part.to_string(), kept(part));
        }
        let mut names = Map::new();
        for (part, name) in AVATAR_PARAMETER_NAMES {
            let current = current.get("names").and_then(|names| names.get(part)).and_then(Value::as_str);
            let name = current.filter(|name| is_valid_avatar_parameter_name(name)).unwrap_or(name);
            names.insert(part.to_string(), json!(name));
        }
        for (field, given) in value {
            if field == "names" {
                let Some(given) = given.as_object() else {
                    if ctx.loading {
                        continue;
                    }
                    return None;
                };
                for (part, name) in given {
                    let valid = AVATAR_PARAMETER_NAMES.iter().any(|(known, _)| known == part)
                        && name.as_str().is_some_and(is_valid_avatar_parameter_name);
                    if valid {
                        names.insert(part.clone(), name.clone());
                    } else if !ctx.loading {
                        return None;
                    }
                }
            } else if AVATAR_PARAMETER_SWITCHES.iter().any(|(known, _)| known == field) && given.is_boolean() {
                new.insert(field.clone(), given.clone());
            } else if !ctx.loading {
                return None;
            }
        }
        let mut taken: Vec<String> = Vec::new();
        for (part, _) in AVATAR_PARAMETER_NAMES {
            let name = names.get(part).and_then(Value::as_str).unwrap_or_default().to_string();
            if name.is_empty() {
                continue;
            }
            if taken.contains(&name) {
                if !ctx.loading {
                    return None;
                }
                names.insert(part.to_string(), json!(""));
            } else {
                taken.push(name);
            }
        }
        new.insert("names".into(), Value::Object(names));
        Some(Value::Object(new))
    })
}

fn hotkey_chord(value: &Value) -> Option<astarot_platform::Chord> {
    let names = value.as_array()?.iter().map(Value::as_str).collect::<Option<Vec<_>>>()?;
    astarot_platform::Chord::from_keys(&names).ok()
}

fn hotkeys() -> Check {
    validated(|value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get("HOTKEYS");
        let mut new = current.as_object()?.clone();
        if value.keys().any(|k| !new.contains_key(k)) {
            return None;
        }
        for (key, v) in value {
            if v.is_array() || v.is_null() {
                new.insert(key.clone(), v.clone());
            }
        }
        // Under the settings lock the first writer keeps the chord. Check new
        // assignments against the final table so a move can also clear the old
        // owner. Existing collisions can be repaired one action at a time.
        if !ctx.loading {
            for action in value.keys() {
                let Some(chord) = hotkey_chord(&new[action]) else { continue };
                if hotkey_chord(&current[action]) != Some(chord)
                    && new.iter().any(|(other, keys)| other != action && hotkey_chord(keys) == Some(chord))
                {
                    return None;
                }
            }
        }
        Some(Value::Object(new))
    })
}

/// Experimental features the user turns on one by one (Issue #361). Until
/// 0.5 the Python backend listed them too ([`src-python/models/experimental_features.py`]).
/// `saved_phrases` is #445, `talk_ai_proxy` the talk AI's proxy conversation (#1563), and
/// `avatar_parameters` the avatar link (#382). A feature that graduates leaves both lists, and a
/// switch it keeps gets a key of its own, which [`super::Config`] fills from a saved value here: the
/// tray companion (`tray_companion`) lives in the tray in every run, and its hexagram is
/// `TRAY_COMPANION_HEXAGRAM`. Talk AI uses a new id (`talk_ai_conversation`, #2197) so a legacy
/// `talk_ai` value cannot opt anyone in. Consent is still required for each start. A saved id that is no longer listed is dropped when the file is loaded.
///
/// [`src-python/models/experimental_features.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/experimental_features.py
pub const EXPERIMENTAL_FEATURE_IDS: &[&str] = &["saved_phrases", "talk_ai_conversation", "talk_ai_proxy", "avatar_parameters"];

fn experimental_features_default() -> Value {
    Value::Object(EXPERIMENTAL_FEATURE_IDS.iter().map(|id| (id.to_string(), Value::Bool(false))).collect())
}

/// `experimental_features.normalize`: a feature left out keeps its value, an unlisted id is
/// dropped (a saved file may still name a feature that graduated), and a value that is not a
/// bool refuses the whole request.
fn normalize_experimental_features(ids: &[&str], value: &Value, current: &Value) -> Option<Value> {
    let value = value.as_object()?;
    let mut new = Map::new();
    for id in ids {
        let enabled = match value.get(*id) {
            Some(given) => given.as_bool()?,
            None => current.get(*id).and_then(Value::as_bool) == Some(true),
        };
        new.insert(id.to_string(), Value::Bool(enabled));
    }
    Some(Value::Object(new))
}

fn experimental_features() -> Check {
    validated(|value, ctx| {
        normalize_experimental_features(EXPERIMENTAL_FEATURE_IDS, value, &ctx.get("EXPERIMENTAL_FEATURES"))
    })
}

/// `ROUTE_SWITCHES` (#1077): `{route: {on, translate}}` for the routes of
/// [`ROUTE_IDS`](super::ROUTE_IDS). A request may give some routes and some fields of each; what it
/// leaves out keeps its value. A field that is not `true` or `false`, or a route that is not an
/// object, refuses the value. A route this version does not know is left out (a later version may
/// have one more), so a file saved by it still loads.
pub(crate) fn normalize_route_switches(value: &Value, current: &Value) -> Option<Value> {
    let given = value.as_object()?;
    let mut new = Map::new();
    for id in super::ROUTE_IDS {
        let mut route = Map::new();
        for field in ["on", "translate"] {
            let saved = current.get(*id).and_then(|route| route.get(field)).and_then(Value::as_bool).unwrap_or(true);
            let enabled = match given.get(*id) {
                Some(route) => match route.as_object()?.get(field) {
                    Some(flag) => flag.as_bool()?,
                    None => saved,
                },
                None => saved,
            };
            route.insert(field.to_string(), Value::Bool(enabled));
        }
        new.insert(id.to_string(), Value::Object(route));
    }
    Some(Value::Object(new))
}

fn route_switches() -> Check {
    validated(|value, ctx| normalize_route_switches(value, &ctx.get("ROUTE_SWITCHES")))
}

fn route_switches_default() -> Value {
    normalize_route_switches(&json!({}), &Value::Null).expect("an empty change is taken")
}

/// The usage presets the user can pick at the top of the settings menu (#554): what the app is used
/// for, the second of the two axes the presets have had since #1569 (the design
/// `docs/design/information-architecture/usage-presets-review-2026-11-30.md`, decisions ★2 and ★3).
/// Each shows the features one purpose needs, in the settings menu and among the main switches;
/// "all" shows every feature. The UI keeps what each one shows (`native/ui/src/settings_frame/usage.rs`),
/// from the switches and pages its catalog declares (`native/ui/src/settings_frame/pages.rs`). The ids of the
/// first presets (`basic`, `multilingual`) are retired: a saved file that names them is mapped when
/// it is loaded (`Config::migrate_usage_presets`).
pub const USAGE_PRESET_IDS: &[&str] = &["translation", "nonverbal", "voice_changer", "accessibility", "all"];

/// Where the app is used, the first axis of the usage presets (#1569): with a VR headset, on a
/// monitor, or both. One of them, saved in `USAGE_ENVIRONMENT`. Like the presets, it only chooses
/// what is shown.
pub const USAGE_ENVIRONMENT_IDS: &[&str] = &["vr", "desktop", "both"];

/// Several specific presets can be picked; the menu and the switches show what any of them shows.
/// `"all"` and specific presets are mutually exclusive (#1107): a list that mixes them collapses
/// to `["all"]` so nothing currently visible disappears unexpectedly. The value is kept in the
/// order above, each id once. An id this version does not know is left out (a later version may
/// have one more), and a list with none it knows is refused.
fn usage_presets() -> Check {
    validated(|value, _| {
        let given = value.as_array()?;
        let mut ids = Vec::with_capacity(given.len());
        for item in given {
            ids.push(item.as_str()?);
        }
        if ids.contains(&"all") {
            return Some(json!(["all"]));
        }
        let picked: Vec<Value> = USAGE_PRESET_IDS.iter().filter(|id| ids.contains(id)).map(|id| json!(id)).collect();
        (!picked.is_empty()).then_some(Value::Array(picked))
    })
}

/// A window's place and size (`MAIN_WINDOW_GEOMETRY`, and the settings window's own since #1236):
/// the same four whole numbers; one that is not keeps its current value.
fn window_geometry(name: &'static str) -> Check {
    validated(move |value, ctx| {
        let value = value.as_object()?;
        let current = ctx.get(name);
        if !same_keys(value, &current) {
            return None;
        }
        let mut new = Map::new();
        for (key, v) in value {
            new.insert(key.clone(), if is_int(v) { v.clone() } else { current[key.as_str()].clone() });
        }
        Some(Value::Object(new))
    })
}

const OCR_REGION_MIN_SIDE: f64 = 0.02;

fn ocr_region(value: &Value, _: &Ctx) -> bool {
    let Some(region) = value.as_object() else { return false };
    if region.len() != 4 || !["x", "y", "width", "height"].iter().all(|k| region.contains_key(*k)) {
        return false;
    }
    let get = |k: &str| region[k].as_f64().filter(|v| v.is_finite());
    let (Some(x), Some(y), Some(w), Some(h)) = (get("x"), get("y"), get("width"), get("height")) else { return false };
    let eps = 1e-6;
    x >= 0.0 && y >= 0.0 && w >= OCR_REGION_MIN_SIDE - eps && h >= OCR_REGION_MIN_SIDE - eps && x + w <= 1.0 + eps && y + h <= 1.0 + eps
}

fn tts_settings(value: &Value, ctx: &Ctx) -> Option<Value> {
    let platform = match ctx.env.platform {
        Platform::Windows => astarot_tts::settings::Platform::Windows,
        Platform::Linux => astarot_tts::settings::Platform::Other,
    };
    let settings = astarot_tts::settings::VoiceSettings::from_value_on(value, platform).ok()?;
    Some(settings.to_value())
}

/// The settings, in the order of `config.json`.
pub fn keys() -> Vec<Key> {
    let b = || plain(Ty::Bool);
    vec![
        readonly("VERSION"),
        readonly("PATH_LOCAL"),
        readonly("PATH_DATA"),
        readonly("PATH_CONFIG"),
        readonly("PATH_LOGS"),
        key("CONVERSATION_LOG_DIRECTORY", managed(Ty::Str, true, |_, _| true)),
        readonly("GITHUB_URL"),
        readonly("GITHUB_RELEASES_LIST_URL"),
        readonly("MIN_SUPPORTED_VERSION"),
        readonly("SELECTABLE_RELEASE_CHANNEL_LIST"),
        readonly("MAX_MIC_THRESHOLD"),
        readonly("MAX_SPEAKER_THRESHOLD"),
        readonly("WATCHDOG_TIMEOUT"),
        readonly("WATCHDOG_INTERVAL"),
        readonly("SELECTABLE_TAB_NO_LIST"),
        readonly("SELECTED_TAB_TARGET_LANGUAGES_NO_LIST"),
        readonly("SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST"),
        readonly("SELECTABLE_TRANSLATION_ENGINE_LIST"),
        readonly("SELECTABLE_TRANSCRIPTION_ENGINE_LIST"),
        readonly("SELECTABLE_UI_LANGUAGE_LIST"),
        readonly("SELECTABLE_OCR_SOURCE_LANGUAGE_LIST"),
        readonly("COMPUTE_MODE"),
        readonly("SELECTABLE_COMPUTE_DEVICE_LIST"),
        readonly("SEND_MESSAGE_BUTTON_TYPE_LIST"),
        readonly("TRAY_COMPANION_EDGE_LIST"),
        readonly("TRAY_COMPANION_POSITION_LIST"),
        runtime("ENABLE_TRANSLATION", b()),
        runtime("ENABLE_TRANSCRIPTION_SEND", b()),
        runtime("ENABLE_TRANSCRIPTION_RECEIVE", b()),
        runtime("ENABLE_OCR_CAPTURE", b()),
        key("ENABLE_FOREGROUND", b()),
        runtime("ENABLE_CHECK_ENERGY_SEND", b()),
        runtime("ENABLE_CHECK_ENERGY_RECEIVE", b()),
        runtime("SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT", plain(Ty::Dict)),
        runtime("SELECTABLE_TRANSLATION_ENGINE_STATUS", plain(Ty::Dict)),
        runtime("SELECTABLE_TRANSCRIPTION_ENGINE_STATUS", plain(Ty::Dict)),
        runtime("SELECTABLE_PLAMO_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_GEMINI_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_OPENAI_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_GROQ_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_OPENROUTER_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_LMSTUDIO_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_OLLAMA_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_GROQ_WHISPER_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_OPENAI_WHISPER_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_CUSTOM_WHISPER_MODEL_LIST", plain(Ty::List)),
        runtime("SELECTABLE_DEEPGRAM_MODEL_LIST", plain(Ty::List)),
        runtime("DEEPGRAM_MODEL_LANGUAGES", plain(Ty::Dict)),
        key("CONVERT_MESSAGE_TO_ROMAJI", b()),
        key("CONVERT_MESSAGE_TO_HIRAGANA", b()),
        key("MAIN_WINDOW_SIDEBAR_COMPACT_MODE", b()),
        key("TRANSPARENCY", plain(Ty::Int)),
        key("UI_SCALING", plain(Ty::Int)),
        key("TEXTBOX_UI_SCALING", plain(Ty::Int)),
        immediate("MESSAGE_BOX_RATIO", plain(Ty::Num)),
        key("SEND_MESSAGE_BUTTON_TYPE", one_of("SEND_MESSAGE_BUTTON_TYPE_LIST")),
        key("SHOW_RESEND_BUTTON", b()),
        key("FONT_FAMILY", plain(Ty::Str)),
        key("UI_LANGUAGE", one_of("SELECTABLE_UI_LANGUAGE_LIST")),
        immediate("MAIN_WINDOW_GEOMETRY", window_geometry("MAIN_WINDOW_GEOMETRY")),
        immediate("SETTINGS_WINDOW_GEOMETRY", window_geometry("SETTINGS_WINDOW_GEOMETRY")),
        key("MIC_THRESHOLD", managed(Ty::Int, false, |v, ctx| {
            v.as_i64().is_some_and(|v| v >= 0 && v <= ctx.get("MAX_MIC_THRESHOLD").as_i64().unwrap_or(0))
        })),
        key("MIC_AUTOMATIC_THRESHOLD", b()),
        key("MIC_RECORD_TIMEOUT", asr_timeout("MIC", "RECORD")),
        key("MIC_PHRASE_TIMEOUT", asr_timeout("MIC", "PHRASE")),
        key("MIC_MAX_PHRASES", int_in(0, 30)),
        key("MIC_AVG_LOGPROB", num_in(-2.0, 0.0)),
        key("MIC_NO_SPEECH_PROB", num_in(0.0, 1.0)),
        immediate("HOTKEYS", hotkeys()),
        immediate("QUICK_CHAT_HOTKEY_MIGRATED", b()),
        immediate("SAVED_PHRASES", saved_phrases()),
        immediate("EXPERIMENTAL_FEATURES", experimental_features()),
        // Core only (#382): the avatar parameters the app sends to VRChat and hears from it.
        immediate("AVATAR_PARAMETERS", avatar_parameters()),
        key("TALK_AI_SCREEN_INTERVAL_MS", int_in(250, 10_000)),
        key("TALK_AI_SCREEN_LONG_EDGE", int_in(256, 2048)),
        key("TALK_AI_SCREEN_DETAIL", managed(Ty::Str, false, |v, _| matches!(v.as_str(), Some("auto" | "low" | "high")))),
        key("TALK_AI_PROVIDER", managed(Ty::Str, false, |v, _| matches!(v.as_str(), Some("openai" | "vllm_omni" | "gemini")))),
        // Talk AI's model for Gemini Live, its voice and its instructions (#1504): empty is the
        // service's own (none for the model, which a start then asks for).
        key("TALK_AI_GEMINI_MODEL", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_model))),
        key("TALK_AI_VOICE", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_voice))),
        key("TALK_AI_INSTRUCTIONS", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_instructions))),
        key("TALK_AI_LOCAL_URL", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_local_url))),
        // Whether the user's own server takes pictures of the screen (#388): off until the user says
        // its model takes images, as Qwen3-Omni does.
        key("TALK_AI_LOCAL_VISION", b()),
        // Proxy conversation (#1563, the experimental feature `talk_ai_proxy`): the user's call
        // names, their note about their situation, the engine and its model, and the limits.
        key("TALK_AI_PROXY_NAMES", managed(Ty::List, false, |v, _| crate::controller::talk_ai::valid_proxy_names(v))),
        key("TALK_AI_PROXY_INSTRUCTIONS", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_proxy_note))),
        key("TALK_AI_PROXY_BACKEND", managed(Ty::Str, false, |v, _| matches!(v.as_str(), Some("openai" | "local")))),
        key("TALK_AI_PROXY_MODEL", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_proxy_model))),
        key("TALK_AI_PROXY_LOCAL_URL", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_proxy_local_url))),
        key("TALK_AI_PROXY_OPTIONS", validated(|v, ctx| {
            crate::controller::talk_ai::proxy_options(v, &ctx.get("TALK_AI_PROXY_OPTIONS"), ctx.loading)
        })),
        // The version of the first-run notice the user acknowledged; 0 for none yet.
        key("TALK_AI_PROXY_NOTICE_ACK", int_in(0, 1_000)),
        // The AI's avatar on the screen (#977): whether it shows during a conversation, the user's
        // VRM file, the corner it stands in and its height as a share of the screen's.
        key("TALK_AI_AVATAR_OVERLAY", b()),
        key("TALK_AI_AVATAR_MODEL", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(crate::controller::talk_ai::valid_avatar_model))),
        key("TALK_AI_AVATAR_CORNER", managed(Ty::Str, false, |v, _| matches!(v.as_str(), Some("bottom_right" | "bottom_left")))),
        key("TALK_AI_AVATAR_SIZE", int_in(20, 80)),
        // What the settings menu and the main switches show (#554). It changes no feature.
        immediate("USAGE_PRESETS", usage_presets()),
        // Where the app is used (#1569): what the settings show for VR and for the desktop. It
        // changes no feature either.
        immediate("USAGE_ENVIRONMENT", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(|v| USAGE_ENVIRONMENT_IDS.contains(&v)))),
        // How the model catalogs lay out their cards: "grid" or "list" (the settings' catalogs). It
        // changes no model and no feature.
        key("CATALOG_LAYOUT", managed(Ty::Str, false, |v, _| matches!(v.as_str(), Some("grid" | "list")))),
        // The app's theme (#965): its colours only. It changes no feature.
        key("THEME", theme()),
        // The tray companion's hexagram (#355; src-tauri/src/companion.rs): a handle hidden at a
        // screen edge that brings the main switches out. The tray icon and the control panel are
        // there in every run; only the hexagram has a switch. Off by default. Saved at once, since
        // the app reads it from config.json at launch before the core answers. It was the
        // experimental feature `tray_companion`; a saved one is carried over
        // (`Config::migrate_tray_companion`).
        immediate("TRAY_COMPANION_HEXAGRAM", b()),
        // The screen edge the tray companion's hexagram hides at.
        key("TRAY_COMPANION_EDGE", one_of("TRAY_COMPANION_EDGE_LIST")),
        // The monitor it shows on, by the system's name for it; empty for the primary monitor.
        key("TRAY_COMPANION_MONITOR", managed(Ty::Str, false, |v, _| {
            v.as_str().is_some_and(|s| s.chars().count() <= 256 && !s.chars().any(char::is_control))
        })),
        // The hexagram has told, the first time it came out, that the wheel turns it (#536).
        key("TRAY_COMPANION_WHEEL_HINT_SHOWN", b()),
        // Where along its edge the hexagram is: a quarter of the way, halfway or three quarters
        // (#1502, decision 9).
        key("TRAY_COMPANION_POSITION", one_of("TRAY_COMPANION_POSITION_LIST")),
        // How far the hexagram was turned, in points (0 to 5, 60° each), so that it comes out as
        // the user left it (#1502, decision 7).
        key("TRAY_COMPANION_ROTATION", managed(Ty::Int, false, |v, _| v.as_i64().is_some_and(|v| (0..6).contains(&v)))),
        key("SPEAKER_THRESHOLD", managed(Ty::Int, false, |v, ctx| {
            v.as_i64().is_some_and(|v| v >= 0 && v <= ctx.get("MAX_SPEAKER_THRESHOLD").as_i64().unwrap_or(0))
        })),
        key("SPEAKER_AUTOMATIC_THRESHOLD", b()),
        key("SPEAKER_RECORD_TIMEOUT", asr_timeout("SPEAKER", "RECORD")),
        key("SPEAKER_PHRASE_TIMEOUT", asr_timeout("SPEAKER", "PHRASE")),
        key("SPEAKER_MAX_PHRASES", int_in(0, 60)),
        key("SPEAKER_AVG_LOGPROB", num_in(-2.0, 0.0)),
        key("SPEAKER_NO_SPEECH_PROB", num_in(0.0, 1.0)),
        key("MIC_ENABLE_VAD", b()),
        key("SPEAKER_ENABLE_VAD", b()),
        key("AUTH_KEYS", credentials("AUTH_KEYS")),
        key("LMSTUDIO_URL", managed(Ty::Str, false, |v, _| valid_saved_api_url(v))),
        // Core only (#277): where Ollama runs (Python always used localhost:11434), and the
        // Client ID of Papago (its secret is in AUTH_KEYS).
        key("OLLAMA_URL", managed(Ty::Str, false, |v, _| valid_saved_api_url(v))),
        key("PAPAGO_CLIENT_ID", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(|s| s.chars().count() <= 256 && !s.chars().any(char::is_control)))),
        key("OPENAI_COMPATIBLE_URL", managed(Ty::Str, false, |v, _| valid_saved_api_url(v))),
        key("TRANSCRIPTION_AUTH_KEYS", credentials("TRANSCRIPTION_AUTH_KEYS")),
        key("TRANSCRIPTION_CUSTOM_URL", managed(Ty::Str, false, |v, _| valid_saved_api_url(v))),
        key("OVERLAY_SMALL_LOG_SETTINGS", overlay_log("OVERLAY_SMALL_LOG_SETTINGS")),
        key("OVERLAY_LARGE_LOG_SETTINGS", overlay_log("OVERLAY_LARGE_LOG_SETTINGS")),
        key("OVERLAY_DESKTOP_SETTINGS", overlay_desktop()),
        key("OVERLAY_DESKTOP_PLACEMENT", overlay_desktop_placement()),
        key("IO_FLOW_OVERLAY_SETTINGS", io_flow_overlay()),
        key("OVERLAY_VR_PANEL_SETTINGS", overlay_vr_window("OVERLAY_VR_PANEL_SETTINGS")),
        key("OVERLAY_VR_LAUNCHER_SETTINGS", overlay_vr_window("OVERLAY_VR_LAUNCHER_SETTINGS")),
        key("SEND_MESSAGE_FORMAT_PARTS", message_format()),
        key("RECEIVED_MESSAGE_FORMAT_PARTS", message_format()),
        key("VOICE_SETTINGS", validated(tts_settings)),
        key("DIRECT_VOICE_SETTINGS", validated(|v, _| voice_settings::load_direct(v))),
        // Core only (#531): the block, in ms, that an RVC conversion cuts the microphone into
        // and converts. A key of its own: an older version that reads DIRECT_VOICE_SETTINGS
        // refuses a field it does not know, and would reset the model and index with it.
        key("RVC_BLOCK_MS", managed(Ty::Int, false, |v, _| is_valid_rvc_block_ms(v))),
        // Core only (#1835, decision 2 (a) of 2026-12-04): the volume, in percent, of the speech
        // the TTS output plays and of the voice the conversion plays (`OUTPUT_VOLUMES`). Keys of
        // their own, as RVC_BLOCK_MS: an older version refuses VOICE_SETTINGS or
        // DIRECT_VOICE_SETTINGS with a field it does not know, a change of VOICE_SETTINGS cuts the
        // speech, and DIRECT_VOICE_SETTINGS waits for the conversion to stop.
        key("TTS_OUTPUT_VOLUME", managed(Ty::Int, false, |v, _| is_valid_output_volume(v))),
        key("RVC_OUTPUT_VOLUME", managed(Ty::Int, false, |v, _| is_valid_output_volume(v))),
        key("REALTIME_ASR_SETTINGS", validated(|v, _| voice_settings::normalize_realtime(v).ok())),
        key("SPEECH_SERVER_SETTINGS", validated(|v, _| astarot_speech_server::settings::normalize_settings(v).ok().map(|s| s.to_json()))),
        key("WEBSOCKET_SERVER", b()),
        key("WEBSOCKET_SPEAKER_NAMES", b()),
        key("OSC_IP_ADDRESS", plain(Ty::Str)),
        key("OSC_PORT", managed(Ty::Int, false, |v, _| is_valid_port(v))),
        // Core only (#559): OSCQuery (receiving VRChat's parameters, the mDNS advertisement and
        // the discovery of VRChat) runs; off, messages are still sent.
        key("OSC_QUERY", b()),
        // Core only (#1662): the app looks for VRChat on this PC when the UI asks. Off, for uses
        // outside VRChat, the answer is unknown without asking, and the UI warns of nothing.
        key("VRCHAT_PRESENCE_CHECK", b()),
        key("AUTO_CLEAR_MESSAGE_BOX", b()),
        // Whether the app looks for a new version at start (#343; the UI reads it).
        key("CHECK_SOFTWARE_UPDATES", b()),
        // Whether the launch starts the bundled speech servers before any switch (#1154).
        key("START_SPEECH_SERVERS_AT_LAUNCH", b()),
        key("SEND_ONLY_TRANSLATED_MESSAGES", b()),
        key("OVERLAY_SMALL_LOG", b()),
        key("OVERLAY_LARGE_LOG", b()),
        key("OVERLAY_DESKTOP", b()),
        key("OVERLAY_VR_PANEL", b()),
        key("OVERLAY_VR_PANEL_LOCKED", b()),
        key("OVERLAY_VR_PANEL_FONT_SIZE", plain(Ty::Int)),
        key("OVERLAY_VR_LAUNCHER_AUTO_HIDE", b()),
        key("OVERLAY_VR_TOOLTIP", b()),
        // Core only: the subtitles' font family on this system; "" is automatic (no font is bundled).
        key("OVERLAY_FONT_FAMILY", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(|s| s.is_empty() || astarot_vr_overlay::fonts::valid_family_name(s)))),
        key("OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES", b()),
        key("SEND_MESSAGE_TO_VRC", b()),
        // The VR panel's route switches (#1077): which outputs take their input, and whether with
        // the translation. Every route starts on and translated, as before it had a switch.
        key("ROUTE_SWITCHES", route_switches()),
        key("SEND_RECEIVED_MESSAGE_TO_VRC", b()),
        key("LOGGER_FEATURE", b()),
        key("VRC_MIC_MUTE_SYNC", b()),
        key("NOTIFICATION_VRC_SFX", b()),
        key("WEBSOCKET_HOST", managed(Ty::Str, false, |v, _| is_valid_websocket_host(v))),
        key("WEBSOCKET_PORT", managed(Ty::Int, false, |v, _| is_valid_port(v))),
        key("WEBSOCKET_AUTH_TOKEN", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(|s| !s.trim().is_empty()))),
        key("WEBSOCKET_TLS_CERT_FILE", plain(Ty::Str)),
        key("WEBSOCKET_TLS_KEY_FILE", plain(Ty::Str)),
        key("OBS_BROWSER_SOURCE", b()),
        key("OBS_BROWSER_SOURCE_PORT", managed(Ty::Int, false, |v, _| is_valid_port(v))),
        key("OBS_BROWSER_SOURCE_MAX_MESSAGES", obs_numeric("MAX_MESSAGES")),
        key("OBS_BROWSER_SOURCE_DISPLAY_DURATION", obs_numeric("DISPLAY_DURATION")),
        key("OBS_BROWSER_SOURCE_FADEOUT_DURATION", obs_numeric("FADEOUT_DURATION")),
        key("OBS_BROWSER_SOURCE_FONT_SIZE", obs_numeric("FONT_SIZE")),
        key("OBS_BROWSER_SOURCE_FONT_COLOR", plain(Ty::Str)),
        key("OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS", obs_numeric("FONT_OUTLINE_THICKNESS")),
        key("OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR", plain(Ty::Str)),
        key("ENABLE_TELEMETRY", b()),
        immediate("TELEMETRY_NOTICE", int_in(0, 1000)),
        key("AUTO_DOWNLOAD_MODELS", b()),
        // Safe mode (#1971): a main switch whose predicted memory would pass the budget line
        // cannot be turned on. The line is each memory's size less the deduction, in GiB
        // (#1925: a fixed deduction, 4 GiB by default as the model warnings keep, for VRChat and the rest of the PC).
        key("SAFE_MODE", b()),
        key("RESOURCE_BUDGET_DEDUCTION_GIB", int_in(0, MAX_BUDGET_DEDUCTION_GIB)),
        immediate("LEGACY_MODEL_DOWNLOAD_CONSENTS", managed(Ty::Dict, false, |v, _| {
            v.as_object().is_some_and(|o| o.values().all(Value::is_string))
        })),
        key("SELECTED_TAB_NO", one_of("SELECTABLE_TAB_NO_LIST")),
        key("SELECTED_TRANSCRIPTION_ENGINE", managed(Ty::Str, true, |v, ctx| {
            v.is_null() || ctx.list("SELECTABLE_TRANSCRIPTION_ENGINE_LIST").contains(v)
        })),
        key("SELECTED_RELEASE_CHANNEL", one_of("SELECTABLE_RELEASE_CHANNEL_LIST")),
        // Whether the user chose the update channel (#466): until then it follows the running
        // version at every start.
        key("RELEASE_CHANNEL_CHOSEN", b()),
        key("CTRANSLATE2_WEIGHT_TYPE", one_of("SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST")),
        key("CTRANSLATE2_LICENSE_NOTICE_SHOWN", b()),
        key("LOCAL_ASR_MIGRATION", int_in(0, super::LOCAL_ASR_MIGRATION_LATEST)),
        key("VIRTUAL_MIC_NOTICE_PENDING", b()),
        // The Linux virtual microphone took its ASTAROT name and VRChat has to be pointed at it
        // again (ADR-014, 2.8): set when the core retires the units of the old names.
        key("MANAGED_ROUTE_RENAME_NOTICE_PENDING", b()),
        key("FIRST_RUN_SETUP_PENDING", b()),
        // The first-run setup opens by itself once, on a new install, after the usage data notice
        // (#1572, decision ★6 (a)): true until then. An update keeps it off
        // (Config::migrate_first_run_setup_auto_open).
        key("FIRST_RUN_SETUP_AUTO_OPEN", b()),
        key("SELECTED_PLAMO_MODEL", in_populated("SELECTABLE_PLAMO_MODEL_LIST")),
        key("SELECTED_GEMINI_MODEL", in_populated("SELECTABLE_GEMINI_MODEL_LIST")),
        key("SELECTED_OPENAI_MODEL", in_populated("SELECTABLE_OPENAI_MODEL_LIST")),
        key("SELECTED_GROQ_MODEL", in_populated("SELECTABLE_GROQ_MODEL_LIST")),
        key("SELECTED_OPENROUTER_MODEL", in_populated("SELECTABLE_OPENROUTER_MODEL_LIST")),
        key("SELECTED_LMSTUDIO_MODEL", in_populated("SELECTABLE_LMSTUDIO_MODEL_LIST")),
        key("SELECTED_OPENAI_COMPATIBLE_MODEL", in_populated("SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST")),
        key("SELECTED_OLLAMA_MODEL", in_populated("SELECTABLE_OLLAMA_MODEL_LIST")),
        // What the AI translation providers (the chat APIs, Gemini, Ollama) are asked besides the
        // text (#392). The temperature: a decimal from 0 to 2 as text, or empty to send none (each
        // provider's own default). The instructions: added to the system prompt; empty adds none.
        key("LLM_TRANSLATION_TEMPERATURE", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(llm_temperature_valid))),
        key("LLM_TRANSLATION_INSTRUCTIONS", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(llm_instructions_valid))),
        key("SELECTED_GROQ_WHISPER_MODEL", in_populated("SELECTABLE_GROQ_WHISPER_MODEL_LIST")),
        key("SELECTED_OPENAI_WHISPER_MODEL", in_populated("SELECTABLE_OPENAI_WHISPER_MODEL_LIST")),
        key("SELECTED_CUSTOM_WHISPER_MODEL", in_populated("SELECTABLE_CUSTOM_WHISPER_MODEL_LIST")),
        key("SELECTED_DEEPGRAM_MODEL", in_populated("SELECTABLE_DEEPGRAM_MODEL_LIST")),
        key("MIC_WORD_FILTER", word_filter()),
        // Core only (#1622): a microphone line waits in the message box, to be sent from there as
        // typed text, instead of being sent as it is recognized.
        key("MIC_CONFIRM_BEFORE_SEND", b()),
        key("SELECTED_TRANSLATION_ENGINES", translation_engines_check()),
        key("SELECTED_YOUR_LANGUAGES", languages_check("SELECTED_YOUR_LANGUAGES", "your")),
        key("SELECTED_TARGET_LANGUAGES", languages_check("SELECTED_TARGET_LANGUAGES", "target")),
        key("SELECTED_TRANSLATION_COMPUTE_TYPE", compute_type()),
        key("AUTO_MIC_SELECT", b()),
        key("AUTO_SPEAKER_SELECT", b()),
        key("SELECTED_MIC_HOST", device_choice("NoHost", DeviceKind::MicHost)),
        key("SELECTED_MIC_DEVICE", device_choice("NoDevice", DeviceKind::Mic)),
        key("SELECTED_MIC_DEVICE_ID", validated(|v, _| v.is_string().then(|| v.clone()))),
        key("SELECTED_SPEAKER_DEVICE_ID", validated(|v, _| v.is_string().then(|| v.clone()))),
        key("SELECTED_SPEAKER_DEVICE", device_choice("NoDevice", DeviceKind::Speaker)),
        key("SELECTED_TRANSLATION_COMPUTE_DEVICE", validated(compute_device)),
        key("ENABLE_CLIPBOARD", b()),
        key("OCR_SOURCE_LANGUAGE", one_of("SELECTABLE_OCR_SOURCE_LANGUAGE_LIST")),
        key("OCR_WINDOW_TITLE", managed(Ty::Str, false, |v, _| v.as_str().is_some_and(|s| !s.is_empty()))),
        key("OCR_POLL_INTERVAL_MS", int_in(100, 5000)),
        key("OCR_MIN_CONFIDENCE", num_in(0.1, 0.99)),
        key("OCR_BUBBLE_MIN_TEXT_LENGTH", int_in(1, 50)),
        key("OCR_CAPTURE_REGION", managed(Ty::Dict, false, ocr_region)),
        key("OCR_VR_CAPTURE_REGION", managed(Ty::Dict, false, ocr_region)),
        key("OCR_CHATBOX_FILTER", b()),
        key("OCR_USE_CHATBOX_DETECTOR", b()),
        immediate("OCR_PORTAL_RESTORE_TOKEN", managed(Ty::Str, false, |v, _| {
            v.as_str().is_some_and(|s| s.chars().count() <= 512 && !s.chars().any(|c| (c as u32) < 32 || c as u32 == 127))
        })),
    ]
}

fn obs_numeric(name: &'static str) -> Check {
    use astarot_adapters::obs::settings::{NumericSetting, is_valid_numeric_setting};
    let setting = NumericSetting::from_name(name).expect("a known OBS setting");
    managed(Ty::Int, false, move |v, _| v.as_i64().is_some_and(|v| is_valid_numeric_setting(setting, v)))
}

/// The values of a fresh start (`init_config`), before `config.json` is read.
/// `FONT_FAMILY` until the user chooses a font. A saved value equal to it therefore does not say
/// that the user chose this font: the CPUI app reads it as "not chosen" and draws with its
/// packaged font first (decision of 2026-12-07).
pub const FONT_FAMILY_DEFAULT: &str = "Yu Gothic UI";

pub fn defaults(env: &Environment) -> Map<String, Value> {
    let engines = languages::translation_engines();
    let transcription_engines = languages::transcription_engines();
    let compute = Value::Array(env.compute_devices.clone());
    // A device that needs the app started again is not in use yet.
    let compute_mode = if env.compute_devices.iter().any(|d| d["device"] == "cuda" && d["restart_required"] != true) { "cuda" } else { "cpu" };
    // The built-in weights, then the engine entries the user added (`user:<id>`).
    let weights = crate::controller::translation::weight_ids(env);
    let weight_dict: Map<String, Value> = weights.iter().map(|w| (w.clone(), json!(false))).collect();
    let engine_status: Map<String, Value> = engines.iter().map(|e| (e.clone(), json!(false))).collect();
    let transcription_status: Map<String, Value> = transcription_engines.iter().map(|e| (e.clone(), json!(false))).collect();
    let overlay = |tracker: &str| json!({
        "x_pos": 0.0, "y_pos": 0.0, "z_pos": 0.0, "x_rotation": 0.0, "y_rotation": 0.0, "z_rotation": 0.0,
        "display_duration": 5, "fadeout_duration": 2, "opacity": 1.0, "ui_scaling": 1.0, "tracker": tracker,
    });
    let format_parts = json!({
        "message": { "prefix": "", "suffix": "" }, "separator": "\n",
        "translation": { "prefix": "", "separator": "\n", "suffix": "" }, "translation_first": false,
    });
    let voice = tts_settings(&json!({}), &Ctx::empty(env)).unwrap_or_else(|| json!({}));
    let speech = astarot_speech_server::settings::normalize_settings(&json!({})).map(|s| s.to_json()).unwrap_or_default();
    // New settings recognize through the bundled server, as they speak through it (#566, #1266).
    // A saved file keeps what it chose (`Config::migrate_realtime_server`).
    let realtime = voice_settings::normalize_realtime(&json!({ "server": "bundled" })).unwrap_or_default();
    let entries: Vec<(&str, Value)> = vec![
        ("VERSION", json!(env.version)),
        ("PATH_LOCAL", json!(env.app_dir.to_string_lossy())),
        ("PATH_DATA", json!(env.data_dir.to_string_lossy())),
        ("PATH_CONFIG", json!(env.state_dir.join("config.json").to_string_lossy())),
        ("PATH_LOGS", json!(env.state_dir.join("logs").to_string_lossy())),
        ("CONVERSATION_LOG_DIRECTORY", Value::Null),
        ("GITHUB_URL", json!("https://api.github.com/repos/kein5/astarot/releases/latest")),
        ("GITHUB_RELEASES_LIST_URL", json!("https://api.github.com/repos/kein5/astarot/releases")),
        ("MIN_SUPPORTED_VERSION", json!("0.1.0")),
        ("SELECTABLE_RELEASE_CHANNEL_LIST", json!(["stable", "beta"])),
        ("MAX_MIC_THRESHOLD", json!(2000)),
        ("MAX_SPEAKER_THRESHOLD", json!(2000)),
        ("WATCHDOG_TIMEOUT", json!(60)),
        ("WATCHDOG_INTERVAL", json!(20)),
        ("SELECTABLE_TAB_NO_LIST", json!(TABS)),
        ("SELECTED_TAB_TARGET_LANGUAGES_NO_LIST", json!(TARGET_SLOTS)),
        ("SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST", json!(weights)),
        ("SELECTABLE_TRANSLATION_ENGINE_LIST", json!(engines)),
        ("SELECTABLE_TRANSCRIPTION_ENGINE_LIST", json!(transcription_engines)),
        ("SELECTABLE_UI_LANGUAGE_LIST", json!(["en", "ja"])),
        ("SELECTABLE_OCR_SOURCE_LANGUAGE_LIST", json!(languages::OCR_SOURCE_LANGUAGES)),
        ("COMPUTE_MODE", json!(compute_mode)),
        ("SELECTABLE_COMPUTE_DEVICE_LIST", compute.clone()),
        ("SEND_MESSAGE_BUTTON_TYPE_LIST", json!(["show", "hide", "show_and_disable_enter_key"])),
        ("TRAY_COMPANION_EDGE_LIST", json!(["right", "left", "top", "bottom"])),
        ("TRAY_COMPANION_POSITION_LIST", json!(["start", "center", "end"])),
        ("ENABLE_TRANSLATION", json!(false)),
        ("ENABLE_TRANSCRIPTION_SEND", json!(false)),
        ("ENABLE_TRANSCRIPTION_RECEIVE", json!(false)),
        ("ENABLE_OCR_CAPTURE", json!(false)),
        ("ENABLE_FOREGROUND", json!(false)),
        ("ENABLE_CHECK_ENERGY_SEND", json!(false)),
        ("ENABLE_CHECK_ENERGY_RECEIVE", json!(false)),
        ("SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT", Value::Object(weight_dict)),
        ("SELECTABLE_TRANSLATION_ENGINE_STATUS", Value::Object(engine_status)),
        ("SELECTABLE_TRANSCRIPTION_ENGINE_STATUS", Value::Object(transcription_status)),
        ("SELECTABLE_PLAMO_MODEL_LIST", json!([])),
        ("SELECTABLE_GEMINI_MODEL_LIST", json!([])),
        ("SELECTABLE_OPENAI_MODEL_LIST", json!([])),
        ("SELECTABLE_GROQ_MODEL_LIST", json!([])),
        ("SELECTABLE_OPENROUTER_MODEL_LIST", json!([])),
        ("SELECTABLE_LMSTUDIO_MODEL_LIST", json!([])),
        ("SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST", json!([])),
        ("SELECTABLE_OLLAMA_MODEL_LIST", json!([])),
        ("SELECTABLE_GROQ_WHISPER_MODEL_LIST", json!([])),
        ("SELECTABLE_OPENAI_WHISPER_MODEL_LIST", json!([])),
        ("SELECTABLE_CUSTOM_WHISPER_MODEL_LIST", json!([])),
        ("SELECTABLE_DEEPGRAM_MODEL_LIST", json!([])),
        ("DEEPGRAM_MODEL_LANGUAGES", json!({})),
        ("CONVERT_MESSAGE_TO_ROMAJI", json!(false)),
        ("CONVERT_MESSAGE_TO_HIRAGANA", json!(false)),
        ("MAIN_WINDOW_SIDEBAR_COMPACT_MODE", json!(false)),
        ("TRANSPARENCY", json!(100)),
        ("UI_SCALING", json!(100)),
        ("TEXTBOX_UI_SCALING", json!(100)),
        ("MESSAGE_BOX_RATIO", json!(10)),
        ("SEND_MESSAGE_BUTTON_TYPE", json!("show")),
        ("SHOW_RESEND_BUTTON", json!(false)),
        ("FONT_FAMILY", json!(FONT_FAMILY_DEFAULT)),
        ("UI_LANGUAGE", json!("en")),
        ("MAIN_WINDOW_GEOMETRY", json!({ "x_pos": 0, "y_pos": 0, "width": 870, "height": 654 })),
        ("SETTINGS_WINDOW_GEOMETRY", json!({ "x_pos": 0, "y_pos": 0, "width": 870, "height": 654 })),
        ("MIC_THRESHOLD", json!(300)),
        ("MIC_AUTOMATIC_THRESHOLD", json!(false)),
        ("MIC_RECORD_TIMEOUT", json!(3)),
        ("MIC_PHRASE_TIMEOUT", json!(3)),
        ("MIC_MAX_PHRASES", json!(10)),
        ("MIC_AVG_LOGPROB", json!(-0.8)),
        ("MIC_NO_SPEECH_PROB", json!(0.6)),
        ("HOTKEYS", hotkeys_default()),
        ("QUICK_CHAT_HOTKEY_MIGRATED", json!(false)),
        ("SAVED_PHRASES", saved_phrases_default()),
        ("EXPERIMENTAL_FEATURES", experimental_features_default()),
        ("AVATAR_PARAMETERS", avatar_parameters_default()),
        ("TALK_AI_PROVIDER", json!("openai")),
        ("TALK_AI_SCREEN_INTERVAL_MS", json!(1000)),
        ("TALK_AI_SCREEN_LONG_EDGE", json!(1024)),
        ("TALK_AI_SCREEN_DETAIL", json!("auto")),
        ("TALK_AI_LOCAL_URL", json!("ws://127.0.0.1:8000/v1/realtime")),
        ("TALK_AI_LOCAL_VISION", json!(false)),
        ("TALK_AI_GEMINI_MODEL", json!("")),
        ("TALK_AI_VOICE", json!("")),
        ("TALK_AI_INSTRUCTIONS", json!("")),
        ("TALK_AI_PROXY_NAMES", json!([])),
        ("TALK_AI_PROXY_INSTRUCTIONS", json!("")),
        ("TALK_AI_PROXY_BACKEND", json!("openai")),
        ("TALK_AI_PROXY_MODEL", json!("")),
        // Ollama's OpenAI-compatible API on this PC; LM Studio listens on port 1234.
        ("TALK_AI_PROXY_LOCAL_URL", json!("http://127.0.0.1:11434/v1")),
        ("TALK_AI_PROXY_OPTIONS", crate::controller::talk_ai::proxy_options_default()),
        ("TALK_AI_PROXY_NOTICE_ACK", json!(0)),
        ("TALK_AI_AVATAR_OVERLAY", json!(false)),
        ("TALK_AI_AVATAR_MODEL", json!("")),
        ("TALK_AI_AVATAR_CORNER", json!("bottom_right")),
        ("TALK_AI_AVATAR_SIZE", json!(40)),
        // A new install starts with translation in both environments, as the first-run setup leaves
        // it when it is skipped; an update keeps what it showed (Config::migrate_usage_presets).
        ("USAGE_PRESETS", json!(["translation"])),
        ("USAGE_ENVIRONMENT", json!("both")),
        ("CATALOG_LAYOUT", json!("grid")),
        // The default theme is the brand's Dark Plum and Lilac, also as the user's own colours.
        ("THEME", json!({ "preset": "dark_plum", "custom": { "base": "#261633", "accent": "#a47af5" } })),
        ("TRAY_COMPANION_HEXAGRAM", json!(false)),
        ("TRAY_COMPANION_EDGE", json!("right")),
        ("TRAY_COMPANION_MONITOR", json!("")),
        ("TRAY_COMPANION_WHEEL_HINT_SHOWN", json!(false)),
        ("TRAY_COMPANION_POSITION", json!("center")),
        ("TRAY_COMPANION_ROTATION", json!(0)),
        ("SPEAKER_THRESHOLD", json!(300)),
        ("SPEAKER_AUTOMATIC_THRESHOLD", json!(false)),
        ("SPEAKER_RECORD_TIMEOUT", json!(3)),
        ("SPEAKER_PHRASE_TIMEOUT", json!(3)),
        ("SPEAKER_MAX_PHRASES", json!(10)),
        ("SPEAKER_AVG_LOGPROB", json!(-0.8)),
        ("SPEAKER_NO_SPEECH_PROB", json!(0.6)),
        ("MIC_ENABLE_VAD", json!(false)),
        ("SPEAKER_ENABLE_VAD", json!(false)),
        // Every translation service of `KEY_SERVICES`, without a key.
        ("AUTH_KEYS", AuthKeys::default().to_stored()),
        ("LMSTUDIO_URL", json!("http://127.0.0.1:1234/v1")),
        ("OLLAMA_URL", json!("http://localhost:11434")),
        ("PAPAGO_CLIENT_ID", json!("")),
        ("OPENAI_COMPATIBLE_URL", json!("https://api.openai.com/v1")),
        // Every recognition service of `TRANSCRIPTION_KEY_SERVICES`, without a key.
        ("TRANSCRIPTION_AUTH_KEYS", TranscriptionKeys::default().to_stored()),
        ("TRANSCRIPTION_CUSTOM_URL", json!("")),
        ("OVERLAY_SMALL_LOG_SETTINGS", overlay("HMD")),
        ("OVERLAY_LARGE_LOG_SETTINGS", overlay("LeftHand")),
        ("OVERLAY_DESKTOP_SETTINGS", json!({ "position": "bottom", "font_size": 28, "display_duration": 6, "opacity": 0.6 })),
        ("OVERLAY_DESKTOP_PLACEMENT", json!({ "x": null, "y": null })),
        ("IO_FLOW_OVERLAY_SETTINGS", json!({ "desktop": false, "count": 1 })),
        ("OVERLAY_VR_PANEL_SETTINGS", json!({
            "width": 900, "height": 700, "x_pos": 0.5209, "y_pos": 0.6442, "z_pos": -0.9509,
            "x_rotation": 95.0133, "y_rotation": 44.0232, "z_rotation": 42.6138,
            "display_duration": 5, "fadeout_duration": 0, "opacity": 1.0, "ui_scaling": 0.4, "tracker": "Playspace",
        })),
        ("OVERLAY_VR_LAUNCHER_SETTINGS", default_launcher()),
        ("SEND_MESSAGE_FORMAT_PARTS", format_parts.clone()),
        ("RECEIVED_MESSAGE_FORMAT_PARTS", format_parts),
        ("VOICE_SETTINGS", voice),
        ("DIRECT_VOICE_SETTINGS", voice_settings::default_direct()),
        ("RVC_BLOCK_MS", json!(astarot_voice_conversion::worker::DEFAULT_BLOCK_MS)),
        ("TTS_OUTPUT_VOLUME", json!(astarot_audio_routing::volume::UNITY)),
        ("RVC_OUTPUT_VOLUME", json!(astarot_audio_routing::volume::UNITY)),
        ("REALTIME_ASR_SETTINGS", realtime),
        ("SPEECH_SERVER_SETTINGS", speech),
        ("WEBSOCKET_SERVER", json!(false)),
        ("WEBSOCKET_SPEAKER_NAMES", json!(false)),
        ("OSC_IP_ADDRESS", json!("127.0.0.1")),
        ("OSC_PORT", json!(9000)),
        ("OSC_QUERY", json!(true)),
        ("VRCHAT_PRESENCE_CHECK", json!(true)),
        ("AUTO_CLEAR_MESSAGE_BOX", json!(true)),
        ("CHECK_SOFTWARE_UPDATES", json!(true)),
        ("START_SPEECH_SERVERS_AT_LAUNCH", json!(false)),
        ("SEND_ONLY_TRANSLATED_MESSAGES", json!(false)),
        ("OVERLAY_SMALL_LOG", json!(false)),
        ("OVERLAY_LARGE_LOG", json!(false)),
        ("OVERLAY_DESKTOP", json!(false)),
        ("OVERLAY_VR_PANEL", json!(false)),
        ("OVERLAY_VR_PANEL_LOCKED", json!(false)),
        ("OVERLAY_VR_PANEL_FONT_SIZE", json!(17)),
        ("OVERLAY_VR_LAUNCHER_AUTO_HIDE", json!(true)),
        ("OVERLAY_VR_TOOLTIP", json!(true)),
        ("OVERLAY_FONT_FAMILY", json!("")),
        ("OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES", json!(false)),
        ("SEND_MESSAGE_TO_VRC", json!(true)),
        ("ROUTE_SWITCHES", route_switches_default()),
        ("SEND_RECEIVED_MESSAGE_TO_VRC", json!(false)),
        ("LOGGER_FEATURE", json!(false)),
        ("VRC_MIC_MUTE_SYNC", json!(false)),
        ("NOTIFICATION_VRC_SFX", json!(true)),
        ("WEBSOCKET_HOST", json!("127.0.0.1")),
        ("WEBSOCKET_PORT", json!(2231)),
        ("WEBSOCKET_AUTH_TOKEN", json!(env.websocket_token.clone().unwrap_or_else(super::new_token))),
        ("WEBSOCKET_TLS_CERT_FILE", json!("")),
        ("WEBSOCKET_TLS_KEY_FILE", json!("")),
        ("OBS_BROWSER_SOURCE", json!(false)),
        ("OBS_BROWSER_SOURCE_PORT", json!(2232)),
        ("OBS_BROWSER_SOURCE_MAX_MESSAGES", json!(14)),
        ("OBS_BROWSER_SOURCE_DISPLAY_DURATION", json!(60)),
        ("OBS_BROWSER_SOURCE_FADEOUT_DURATION", json!(12)),
        ("OBS_BROWSER_SOURCE_FONT_SIZE", json!(40)),
        ("OBS_BROWSER_SOURCE_FONT_COLOR", json!("#FFFFFF")),
        ("OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS", json!(3)),
        ("OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR", json!("#000000")),
        ("ENABLE_TELEMETRY", json!(true)),
        ("TELEMETRY_NOTICE", json!(0)),
        ("AUTO_DOWNLOAD_MODELS", json!(false)),
        ("SAFE_MODE", json!(true)),
        ("RESOURCE_BUDGET_DEDUCTION_GIB", json!(DEFAULT_BUDGET_DEDUCTION_GIB)),
        ("LEGACY_MODEL_DOWNLOAD_CONSENTS", json!({})),
        ("SELECTED_TAB_NO", json!("1")),
        ("SELECTED_TRANSCRIPTION_ENGINE", Value::Null),
        ("SELECTED_RELEASE_CHANNEL", json!("stable")),
        ("RELEASE_CHANNEL_CHOSEN", json!(false)),
        ("CTRANSLATE2_WEIGHT_TYPE", json!(languages::DEFAULT_TRANSLATION_WEIGHT)),
        ("CTRANSLATE2_LICENSE_NOTICE_SHOWN", json!(false)),
        ("LOCAL_ASR_MIGRATION", json!(super::LOCAL_ASR_MIGRATION_LATEST)),
        ("VIRTUAL_MIC_NOTICE_PENDING", json!(true)),
        ("MANAGED_ROUTE_RENAME_NOTICE_PENDING", json!(false)),
        ("FIRST_RUN_SETUP_PENDING", json!(true)),
        ("FIRST_RUN_SETUP_AUTO_OPEN", json!(true)),
        ("SELECTED_PLAMO_MODEL", Value::Null),
        ("SELECTED_GEMINI_MODEL", Value::Null),
        ("SELECTED_OPENAI_MODEL", Value::Null),
        ("SELECTED_GROQ_MODEL", Value::Null),
        ("SELECTED_OPENROUTER_MODEL", Value::Null),
        ("SELECTED_LMSTUDIO_MODEL", Value::Null),
        ("SELECTED_OPENAI_COMPATIBLE_MODEL", Value::Null),
        ("SELECTED_OLLAMA_MODEL", Value::Null),
        ("LLM_TRANSLATION_TEMPERATURE", json!("")),
        ("LLM_TRANSLATION_INSTRUCTIONS", json!("")),
        ("SELECTED_GROQ_WHISPER_MODEL", Value::Null),
        ("SELECTED_OPENAI_WHISPER_MODEL", Value::Null),
        ("SELECTED_CUSTOM_WHISPER_MODEL", Value::Null),
        ("SELECTED_DEEPGRAM_MODEL", Value::Null),
        ("MIC_WORD_FILTER", json!([])),
        ("MIC_CONFIRM_BEFORE_SEND", json!(false)),
        // The local translation in every tab, from Japanese to English.
        ("SELECTED_TRANSLATION_ENGINES", TabEngines::default().to_stored()),
        ("SELECTED_YOUR_LANGUAGES", YourLanguages::default().to_stored()),
        ("SELECTED_TARGET_LANGUAGES", TargetLanguages::default().to_stored()),
        ("SELECTED_TRANSLATION_COMPUTE_TYPE", json!("auto")),
        ("AUTO_MIC_SELECT", json!(true)),
        ("AUTO_SPEAKER_SELECT", json!(true)),
        ("SELECTED_MIC_HOST", json!("NoHost")),
        ("SELECTED_MIC_DEVICE", json!("NoDevice")),
        ("SELECTED_MIC_DEVICE_ID", json!("")),
        ("SELECTED_SPEAKER_DEVICE_ID", json!("")),
        ("SELECTED_SPEAKER_DEVICE", json!("NoDevice")),
        ("SELECTED_TRANSLATION_COMPUTE_DEVICE", compute.get(0).cloned().unwrap_or(Value::Null)),
        ("ENABLE_CLIPBOARD", json!(false)),
        ("OCR_SOURCE_LANGUAGE", json!("auto")),
        ("OCR_WINDOW_TITLE", json!("VRChat")),
        ("OCR_POLL_INTERVAL_MS", json!(750)),
        ("OCR_MIN_CONFIDENCE", json!(0.85)),
        ("OCR_BUBBLE_MIN_TEXT_LENGTH", json!(2)),
        ("OCR_CAPTURE_REGION", json!({ "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 })),
        ("OCR_VR_CAPTURE_REGION", json!({ "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 })),
        ("OCR_CHATBOX_FILTER", json!(true)),
        ("OCR_USE_CHATBOX_DETECTOR", json!(true)),
        ("OCR_PORTAL_RESTORE_TOKEN", json!("")),
    ];
    entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// Where "reset the launcher" puts the wrist band (`DEFAULT_OVERLAY_VR_LAUNCHER_SETTINGS`).
pub fn default_launcher() -> Value {
    json!({
        "x_pos": 0.0641, "y_pos": -0.0416, "z_pos": -0.0063,
        "x_rotation": 9.3648, "y_rotation": -22.0338, "z_rotation": -17.1646,
        "display_duration": 5, "fadeout_duration": 0, "opacity": 1.0, "ui_scaling": 0.1984, "tracker": "LeftHand",
    })
}

#[cfg(test)]
mod tests {
    use super::normalize_experimental_features;
    use serde_json::json;

    // None is on trial now (the real list is empty), so these list made-up ones.
    const IDS: &[&str] = &["first_trial", "second_trial"];

    #[test]
    fn a_feature_left_out_keeps_its_value_and_an_unlisted_one_is_dropped() {
        let current = json!({ "first_trial": true, "second_trial": false });
        let new = normalize_experimental_features(IDS, &json!({ "second_trial": true, "graduated": true }), &current);
        assert_eq!(new, Some(json!({ "first_trial": true, "second_trial": true })));
        let fresh = normalize_experimental_features(IDS, &json!({}), &serde_json::Value::Null);
        assert_eq!(fresh, Some(json!({ "first_trial": false, "second_trial": false })));
    }

    #[test]
    fn a_value_that_is_not_a_bool_refuses_the_request() {
        for bad in [json!({ "first_trial": 1 }), json!({ "first_trial": "true" }), json!({ "first_trial": null }), json!("x"), json!([])] {
            assert_eq!(normalize_experimental_features(IDS, &bad, &json!({})), None, "{bad}");
        }
    }

    /// #1077: a route or a field left out keeps its value; a new one is on and translated, and a
    /// route this version does not know is left out.
    #[test]
    fn a_route_switch_left_out_keeps_its_value() {
        use super::normalize_route_switches;
        let both = json!({ "on": true, "translate": true });
        let fresh = normalize_route_switches(&json!({}), &serde_json::Value::Null).unwrap();
        assert_eq!(fresh, json!({ "mic_chatbox": both, "chat_chatbox": both, "speaker_caption": both, "ocr_caption": both }));
        let changed = normalize_route_switches(&json!({ "ocr_caption": { "on": false }, "later": { "on": false } }), &fresh).unwrap();
        assert_eq!(changed["ocr_caption"], json!({ "on": false, "translate": true }));
        assert_eq!(changed["mic_chatbox"], both);
        assert!(changed.get("later").is_none());
        let again = normalize_route_switches(&json!({ "ocr_caption": { "translate": false } }), &changed).unwrap();
        assert_eq!(again["ocr_caption"], json!({ "on": false, "translate": false }));
        for bad in [json!({ "ocr_caption": { "on": 0 } }), json!({ "ocr_caption": null }), json!({ "ocr_caption": [] }), json!([]), json!("x")] {
            assert_eq!(normalize_route_switches(&bad, &fresh), None, "{bad}");
        }
    }
}
