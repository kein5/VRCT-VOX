//! The settings whose value is an object of the core's own, as Rust types (#1477): the
//! experimental features, the route switches, the avatar link's parameters and the message formats.
//!
//! Each setting's check in [`schema`](super::schema) keeps the rules: which fields a request may
//! change and what the value keeps of a saved file. A type here reads the value the check left,
//! field by field, as the readers of the JSON did: a field that is missing or of another type
//! gives the field's empty value or its default, which no checked value has. It writes the form
//! the check keeps, so the check passes it as it is.

use super::schema::{AVATAR_PARAMETER_NAMES, EXPERIMENTAL_FEATURE_IDS};
use super::typed::SettingValue;
use serde_json::{Map, Value, json};

/// `EXPERIMENTAL_FEATURES`: the experimental features the user turned on (#361), one switch per
/// id of [`EXPERIMENTAL_FEATURE_IDS`]. Only a `true` turns a feature on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExperimentalFeatures {
    /// The ids of the features that are on, in the order of the list.
    on: Vec<&'static str>,
}

impl ExperimentalFeatures {
    /// Whether the user turned the feature `id` on.
    pub fn is_on(&self, id: &str) -> bool {
        self.on.contains(&id)
    }

    pub fn talk_ai_enabled(&self) -> bool {
        self.is_on("talk_ai_conversation")
    }

    /// The saved proxy preference is dormant while Talk AI is off.
    pub fn talk_ai_proxy_enabled(&self) -> bool {
        self.talk_ai_enabled() && self.is_on("talk_ai_proxy")
    }
}

impl SettingValue for ExperimentalFeatures {
    fn from_stored(value: &Value) -> Self {
        let on = EXPERIMENTAL_FEATURE_IDS.iter().copied().filter(|id| value.get(*id).and_then(Value::as_bool) == Some(true));
        Self { on: on.collect() }
    }
    fn to_stored(&self) -> Value {
        Value::Object(EXPERIMENTAL_FEATURE_IDS.iter().map(|id| (id.to_string(), Value::Bool(self.is_on(id)))).collect())
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// The routes of [`RouteSwitches`] (#1077), in the order the setting keeps them: the user's own voice
/// and typed chat to VRChat's chatbox, and the other party's voice and chatbox to the VR subtitles.
pub const ROUTE_IDS: &[&str] = &["mic_chatbox", "chat_chatbox", "speaker_caption", "ocr_caption"];

/// One route of [`RouteSwitches`]: whether its output takes the input, and whether it takes the
/// translation as well as the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteSwitch {
    pub on: bool,
    pub translate: bool,
}

impl Default for RouteSwitch {
    /// On and translated: what every route did before it had a switch.
    fn default() -> Self {
        Self { on: true, translate: true }
    }
}

/// `ROUTE_SWITCHES` (#1077): the switches of the routes whose output had none of its own, as the
/// VR panel's route switches turn them. The main switches still turn the inputs (mic input,
/// listening, chat reading) and translation as a whole; a route here only chooses whether its output
/// takes what the input gives, and whether with the translation. A route that is missing, or a field
/// of another type, reads as on and translated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteSwitches {
    routes: [RouteSwitch; ROUTE_IDS.len()],
}

impl RouteSwitches {
    pub fn get_mut(&mut self, id: &str) -> Option<&mut RouteSwitch> {
        let index = ROUTE_IDS.iter().position(|known| *known == id)?;
        self.routes.get_mut(index)
    }

    /// Apply a plan without widening the device's live settings.
    pub(crate) fn limit_to(&mut self, plan: &Self) {
        for (gate, edge) in self.routes.iter_mut().zip(&plan.routes) {
            gate.on &= edge.on;
            gate.translate &= edge.translate;
        }
    }

    /// The switch of route `id`; a route this version does not know reads as on and translated.
    pub fn get(&self, id: &str) -> RouteSwitch {
        ROUTE_IDS.iter().position(|known| *known == id).map(|index| self.routes[index]).unwrap_or_default()
    }
}

impl SettingValue for RouteSwitches {
    fn from_stored(value: &Value) -> Self {
        let routes = std::array::from_fn(|index| {
            let route = &value[ROUTE_IDS[index]];
            let field = |name: &str| route.get(name).and_then(Value::as_bool).unwrap_or(true);
            RouteSwitch { on: field("on"), translate: field("translate") }
        });
        Self { routes }
    }
    fn to_stored(&self) -> Value {
        let routes: Map<String, Value> = ROUTE_IDS
            .iter()
            .zip(&self.routes)
            .map(|(id, route)| (id.to_string(), json!({ "on": route.on, "translate": route.translate })))
            .collect();
        Value::Object(routes)
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// `AVATAR_PARAMETERS` (#382): the avatar link's parts and the parameter name of each part. A
/// part's switch is on unless the value says `false`, and a part's name is its default unless the
/// value gives one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvatarParameters {
    /// The app's state goes to the avatar.
    pub state: bool,
    /// The avatar's toggles work the app.
    pub controls: bool,
    /// The badge of the talk AI's proxy conversation (#1566).
    pub proxy: bool,
    /// Each part's parameter name, in the order of [`AVATAR_PARAMETER_NAMES`].
    names: [String; AVATAR_PARAMETER_NAMES.len()],
}

impl AvatarParameters {
    /// The parameter name of `part`, below `/avatar/parameters/`. `None` for an empty name, which
    /// sends and hears nothing, and for a part the link does not have.
    pub fn name(&self, part: &str) -> Option<&str> {
        let index = AVATAR_PARAMETER_NAMES.iter().position(|(known, _)| *known == part)?;
        Some(self.names[index].as_str()).filter(|name| !name.is_empty())
    }
}

impl Default for AvatarParameters {
    /// Every part on, under its default name.
    fn default() -> Self {
        Self::from_stored(&Value::Null)
    }
}

impl SettingValue for AvatarParameters {
    fn from_stored(value: &Value) -> Self {
        let switch = |part: &str| value.get(part).and_then(Value::as_bool).unwrap_or(true);
        let names = std::array::from_fn(|index| {
            let (part, default) = AVATAR_PARAMETER_NAMES[index];
            value.get("names").and_then(|names| names.get(part)).and_then(Value::as_str).unwrap_or(default).to_string()
        });
        Self { state: switch("state"), controls: switch("controls"), proxy: switch("proxy"), names }
    }
    fn to_stored(&self) -> Value {
        let names: Map<String, Value> =
            AVATAR_PARAMETER_NAMES.iter().zip(&self.names).map(|((part, _), name)| (part.to_string(), json!(name))).collect();
        json!({ "state": self.state, "controls": self.controls, "proxy": self.proxy, "names": names })
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

/// `SEND_MESSAGE_FORMAT_PARTS` and `RECEIVED_MESSAGE_FORMAT_PARTS`: how a message and its
/// translations are joined (`messageFormatter`). A text that is missing reads as empty.
///
/// The check keeps a format in the order of its fields as it was given, and this type writes
/// them in the order of the default. Both have the same fields, and `config.json` keeps the order
/// of the value that was set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageFormat {
    /// Around the original.
    pub message: MessageAffixes,
    /// Between the original and the translations.
    pub separator: String,
    /// Around the translations, and between them.
    pub translation: TranslationAffixes,
    /// The translations come before the original.
    pub translation_first: bool,
}

/// The texts around the original of a [`MessageFormat`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAffixes {
    pub prefix: String,
    pub suffix: String,
}

/// The texts around and between the translations of a [`MessageFormat`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslationAffixes {
    pub prefix: String,
    pub separator: String,
    pub suffix: String,
}

impl SettingValue for MessageFormat {
    fn from_stored(value: &Value) -> Self {
        let text = |part: &Value| part.as_str().unwrap_or_default().to_string();
        let message = &value["message"];
        let translation = &value["translation"];
        Self {
            message: MessageAffixes { prefix: text(&message["prefix"]), suffix: text(&message["suffix"]) },
            separator: text(&value["separator"]),
            translation: TranslationAffixes {
                prefix: text(&translation["prefix"]),
                separator: text(&translation["separator"]),
                suffix: text(&translation["suffix"]),
            },
            translation_first: value["translation_first"] == true,
        }
    }
    fn to_stored(&self) -> Value {
        let MessageFormat { message, separator, translation, translation_first } = self;
        json!({
            "message": { "prefix": message.prefix, "suffix": message.suffix },
            "separator": separator,
            "translation": { "prefix": translation.prefix, "separator": translation.separator, "suffix": translation.suffix },
            "translation_first": translation_first,
        })
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}
