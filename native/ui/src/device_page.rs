//! The Device page of the settings: the microphone and the speaker the app listens to, how
//! speech is told from silence, and the route the app's own voice takes.
//!
//! The rules are the shipping app's (`Device.tsx`, `ThresholdComponent.tsx`, `useVolume.ts`,
//! `VoiceRouteSettings.tsx`, `routeState.ts`):
//!
//! - The microphone has an audio system (host) and a device, the speaker a device. While "Auto
//!   select" is on the core follows the system's default and the choices take no change.
//! - The sensitivity is one of three modes: VAD, automatic, or a threshold set by hand. VAD is
//!   offered only while the core says it can be used. The threshold is 0 to the core's own
//!   maximum, set with a slider or typed; it is not shown while the core sets it by itself.
//! - "Check volume" starts a level meter, and only a press starts it: showing the page opens no
//!   device. The core stops a check by itself when its device is gone. A check that runs is
//!   stopped when another page is shown.
//! - The route of the app's voice is chosen among the ones this system has, and not while the
//!   direct voice runs. Its mute is a press here too, with what the route reports of it.
//!
//! The lists and the route are read when the page is shown, and the route again every second
//! while its part is in view. Nothing is written by showing the page.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::common as common_text;
use astarot_i18n::keys::config_page::device as text;
use astarot_i18n::keys::config_page::others::vrc_mic_mute_sync;
use astarot_i18n::keys::cpui::settings::device as own_text;
use astarot_i18n::keys::{voice, voice_ui, vr_panel};
use astarot_i18n::{Key, tr};
use cpui::accesskit::Role;
use cpui::{Rect, Ui};
use segal_cpui::{ReadoutTone, RowDescription, SegalTheme, SwitchOptions, scaled_switch, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Value, json};

use crate::core_link::output::OutputMute;
use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::core_link::voice_settings::Routing;
use crate::setting_rows::{
    ChoiceRow, SliderSpec, Sliders, TextSpec, Texts, Writes, choice_row, land, page_pointer, refusal_words, said_under, slider_field, text_field,
};
use crate::settings_frame::{PageId, PageUi, sections};

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const MIC_DEVICE: &str = "device.mic_host_device";
    pub const SPEAKER_DEVICE: &str = "device.speaker_device";
    pub const MIC_MODE: &str = "device.mic_sensitivity_mode";
    pub const MIC_CHECK: &str = "device.mic_check_volume";
    pub const MIC_THRESHOLD: &str = "device.mic_threshold";
    pub const SPEAKER_MODE: &str = "device.speaker_sensitivity_mode";
    pub const SPEAKER_CHECK: &str = "device.speaker_check_volume";
    pub const SPEAKER_THRESHOLD: &str = "device.speaker_threshold";
    pub const ROUTE: &str = "device.voice_route";
    pub const MUTE: &str = "device.voice_mute";
}

/// How often the route is read while its part of the page is in view.
pub const ROUTE_EVERY: Duration = Duration::from_millis(1000);
/// What the core names a host or a device it did not find.
const NO_HOST: &str = "NoHost";
const NO_DEVICE: &str = "NoDevice";
/// The speech recognition engines that run elsewhere: they record the page's own choice.
const CLOUD_ENGINES: [&str; 4] = ["Groq_Whisper", "OpenAI_Whisper", "Deepgram", "Custom_Whisper"];
/// The width of a threshold's field.
const THRESHOLD_WIDTH: f32 = 72.0;

/// The microphone or the speaker: each has its device, its sensitivity and its volume check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Mic,
    Speaker,
}

impl Source {
    const BOTH: [Source; 2] = [Source::Mic, Source::Speaker];

    fn at(self) -> usize {
        self as usize
    }


    fn auto_id(self) -> &'static str {
        match self {
            Self::Mic => "device.mic_auto_select",
            Self::Speaker => "device.speaker_auto_select",
        }
    }

    fn device_id(self) -> &'static str {
        match self {
            Self::Mic => "device.mic_device",
            Self::Speaker => "device.speaker_device_choice",
        }
    }

    fn device_row(self) -> &'static str {
        match self {
            Self::Mic => rows::MIC_DEVICE,
            Self::Speaker => rows::SPEAKER_DEVICE,
        }
    }

    fn mode_row(self) -> &'static str {
        match self {
            Self::Mic => rows::MIC_MODE,
            Self::Speaker => rows::SPEAKER_MODE,
        }
    }

    /// The second request of a change of the mode: the automatic threshold.
    fn automatic_id(self) -> &'static str {
        match self {
            Self::Mic => "device.mic_automatic_threshold",
            Self::Speaker => "device.speaker_automatic_threshold",
        }
    }

    fn check_row(self) -> &'static str {
        match self {
            Self::Mic => rows::MIC_CHECK,
            Self::Speaker => rows::SPEAKER_CHECK,
        }
    }

    fn threshold_row(self) -> &'static str {
        match self {
            Self::Mic => rows::MIC_THRESHOLD,
            Self::Speaker => rows::SPEAKER_THRESHOLD,
        }
    }

    fn threshold_entry(self) -> &'static str {
        match self {
            Self::Mic => "device.mic_threshold_entry",
            Self::Speaker => "device.speaker_threshold_entry",
        }
    }

    fn level_line(self) -> &'static str {
        match self {
            Self::Mic => "/run/check_mic_volume",
            Self::Speaker => "/run/check_speaker_volume",
        }
    }

    fn stopped_line(self) -> &'static str {
        match self {
            Self::Mic => "/set/disable/check_mic_threshold",
            Self::Speaker => "/set/disable/check_speaker_threshold",
        }
    }

    /// The core's code for "no such device", which ends a check.
    fn missing_code(self) -> &'static str {
        match self {
            Self::Mic => "DEVICE_NO_MIC",
            Self::Speaker => "DEVICE_NO_SPEAKER",
        }
    }
}

/// How speech is told from silence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Silero VAD on the speech recognition server.
    Vad,
    /// By volume, with a threshold the core sets.
    Automatic,
    /// By volume, with the threshold set here.
    Manual,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Vad => "vad",
            Self::Automatic => "auto",
            Self::Manual => "manual",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::Vad, Self::Automatic, Self::Manual].into_iter().find(|mode| mode.name() == name)
    }
}

/// The mode the saved switches make. A saved VAD switch counts as off while VAD cannot be used.
pub fn mode_of(vad: bool, automatic: bool, vad_available: bool) -> Mode {
    if vad && vad_available {
        Mode::Vad
    } else if automatic {
        Mode::Automatic
    } else {
        Mode::Manual
    }
}

/// The switches a change to `to` sets, as (the VAD switch, the automatic threshold): none where
/// the saved value is already the one wanted.
pub fn mode_change(to: Mode, vad: bool, automatic: bool) -> (Option<bool>, Option<bool>) {
    match to {
        Mode::Vad => ((!vad).then_some(true), None),
        Mode::Automatic | Mode::Manual => {
            let wanted = to == Mode::Automatic;
            (vad.then_some(false), (automatic != wanted).then_some(wanted))
        }
    }
}

/// The threshold a typed text names, within 0 to `max`; none for a text that is no number.
pub fn threshold_of(typed: &str, max: i64) -> Option<i64> {
    typed.trim().parse::<i64>().ok().map(|value| value.clamp(0, max))
}

/// What the speech recognition on this PC listens to instead of the page's choice, in words; none
/// while it listens to the page's choice, or runs elsewhere. A device chosen there is named as
/// the list of `endpoints` (endpoint, label) names it, and is not connected while it is not in
/// it, as the shipping app has it (`realtimeSourceInUse.ts`). Without the list, by its saved name.
pub fn realtime_input_words(config: &Config, source: Source, endpoints: Option<&[(Value, String)]>) -> Option<String> {
    let engine: Option<String> = config.read(keys::SELECTED_TRANSCRIPTION_ENGINE);
    if engine.is_some_and(|engine| CLOUD_ENGINES.contains(&engine.as_str())) {
        return None;
    }
    let settings = config.read(keys::REALTIME_ASR_SETTINGS);
    let (input, own) = match source {
        Source::Mic => (&settings.mic, (text::realtime_mic_pointer::DEFAULT, text::realtime_mic_pointer::UNSET)),
        Source::Speaker => (&settings.speaker, (text::realtime_speaker_pointer::DEFAULT, text::realtime_speaker_pointer::UNSET)),
    };
    if input.follow_devices {
        return None;
    }
    let missing = match source {
        Source::Mic => text::realtime_mic_pointer::MISSING,
        Source::Speaker => text::realtime_speaker_pointer::MISSING,
    };
    Some(match &input.endpoint {
        Some(endpoint) => match endpoints {
            Some(rows) => match rows.iter().find(|(row, _)| same_endpoint(row, (endpoint.cookie, endpoint.serial, &endpoint.name, &endpoint.media_class))) {
                Some((_, label)) if !label.is_empty() => label.clone(),
                Some(_) => endpoint.name.clone(),
                None => missing.to_string(),
            },
            None => endpoint.name.clone(),
        },
        None if input.follow_default => own.0.to_string(),
        None => own.1.to_string(),
    })
}

/// Whether an endpoint of the list is the one the settings saved: the same identity as the
/// speech recognition page's choice (cookie, serial, name, media class). The list gives its
/// numbers as text or as numbers.
fn same_endpoint(row: &Value, (cookie, serial, name, media_class): (u32, u64, &str, &str)) -> bool {
    let number = |field: &str| match &row[field] {
        Value::String(text) => text.parse::<u64>().ok(),
        value => value.as_u64(),
    };
    number("cookie") == Some(u64::from(cookie)) && number("serial") == Some(serial) && row["name"].as_str() == Some(name) && row["media_class"].as_str() == Some(media_class)
}

/// What the route reports of its mute, as the tone and the words of its readout.
pub fn gate_readout(route: &Value) -> (ReadoutTone, Key) {
    let phase = route.get("phase").and_then(Value::as_str).unwrap_or_default();
    let failed = matches!(phase, "faulted" | "unavailable");
    let observed = route.get("observed_muted").and_then(Value::as_bool);
    let known = matches!(phase, "muted" | "open") && observed.is_some();
    let preparing = route.get("preparing").and_then(Value::as_bool) == Some(true);
    let device = route.get("covers_direct").and_then(Value::as_bool) == Some(true);
    let muted = observed == Some(true);
    let words = if preparing {
        voice::PREPARING_MICROPHONE
    } else if failed {
        voice::GATE_ERROR
    } else if phase == "confirming" {
        voice::GATE_PENDING
    } else if !known {
        voice::GATE_UNKNOWN
    } else {
        // A device route has no gate of the system to read back: it cannot say "confirmed".
        match (muted, device) {
            (true, true) => voice::GATE_MUTED_DEVICE,
            (true, false) => voice::GATE_MUTED,
            (false, true) => voice::GATE_OPEN_DEVICE,
            (false, false) => voice::GATE_OPEN,
        }
    };
    let tone = if failed {
        ReadoutTone::Failed
    } else if preparing || !known {
        ReadoutTone::Info
    } else if muted {
        ReadoutTone::Warning
    } else {
        ReadoutTone::Active
    };
    (tone, words)
}

/// A code of the route in words: the route's own codes first, then the voice requests'.
fn route_problem_words(code: &str) -> String {
    [format!("voice_setup_errors.{code}"), format!("voice_ui.errors.{code}"), format!("voice.input_errors.{code}")]
        .iter()
        .find_map(|name| Key::find(name))
        .filter(|key| key.variables().is_empty())
        .map_or_else(|| format!("{}: {code}", voice::ROUTING), |key| key.to_string())
}

/// A volume check of one source.
#[derive(Default)]
struct Check {
    /// Whether the core said that the check runs.
    on: bool,
    /// The start or the stop on its way.
    write: RequestSlot,
    /// What the request on its way asks for.
    wanted: bool,
    /// The core stopped the check by itself while a start was on its way: the start's answer
    /// is older than that stop.
    stopped_while_asked: bool,
    /// How many starts and stops the page sent (tests).
    sent: u32,
    /// The page was left while a start was on its way: once the start is answered, the check
    /// is stopped.
    stop_after_start: bool,
    /// The newest level, while the check runs.
    level: u32,
    /// The number of the level line taken last, and of the core's own stop.
    level_seq: u64,
    stopped_seq: u64,
    /// Why the check does not run, in words.
    problem: Option<String>,
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct DevicePage {
    writes: Writes,
    texts: Texts,
    sliders: Sliders,
    mic_hosts: Vec<String>,
    /// The devices that can be chosen, as (id, label): the microphone's, then the speaker's.
    devices: [Vec<(String, String)>; 2],
    vad_available: bool,
    /// The reads of the lists and of whether VAD can be used.
    hosts_read: RequestSlot,
    devices_read: [RequestSlot; 2],
    vad_read: RequestSlot,
    /// Whether the page asked for them since it was shown.
    asked: bool,
    /// The number of the last line of the core's own that was taken.
    push_seq: u64,
    vad_seq: u64,
    /// Whether the core said whether VAD can be used after the page asked: its answer is then
    /// older than what was said, and is not taken.
    vad_said_since_read: bool,
    /// The same for the lists: the host list, then the microphone's and the speaker's devices.
    /// A list the core sent by itself while its read was on its way is newer than the read's
    /// answer, which is then not taken.
    lists_said_since_read: [bool; 3],
    checks: [Check; 2],
    /// The threshold the meter of each source marks while it is being set: the slider's value
    /// while it is held, or a typed value that holds. None: the saved one.
    meter_at: [Option<i64>; 2],
    /// The route's report and the direct voice's state, read while the route is in view.
    route: Option<Value>,
    direct: Option<Value>,
    route_read: RequestSlot,
    direct_read: RequestSlot,
    route_asked: Option<Instant>,
    /// Whether the route's part was drawn in the last frame.
    route_in_view: bool,
    /// The inputs the speech recognition on this PC can listen to, as (endpoint, label), read
    /// once each time the page is shown: none until they are read.
    endpoints: [Option<Vec<(Value, String)>>; 2],
    endpoints_read: [RequestSlot; 2],
    was_ready: bool,
}

impl DevicePage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The changes of the rows on their way, for a test that refuses one.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// Takes the lists, whether VAD can be used, and the route as given, for a screen drawn
    /// without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, hosts: &[&str], mic: &[(&str, &str)], speaker: &[(&str, &str)], vad_available: bool, route: Option<Value>) {
        let owned = |list: &[(&str, &str)]| list.iter().map(|(id, label)| ((*id).to_owned(), (*label).to_owned())).collect();
        self.mic_hosts = hosts.iter().map(|host| (*host).to_owned()).collect();
        self.devices = [owned(mic), owned(speaker)];
        self.vad_available = vad_available;
        self.route = route;
    }

    /// Takes a check's state as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_check_for_test(&mut self, source: Source, on: bool, level: u32) {
        let check = &mut self.checks[source.at()];
        check.on = on;
        check.level = level;
    }

    /// Whether a volume check runs.
    pub fn is_checking(&self, source: Source) -> bool {
        self.checks[source.at()].on
    }

    /// The level of a volume check that runs.
    pub fn level(&self, source: Source) -> u32 {
        self.checks[source.at()].level
    }

    /// The devices that can be chosen, as (id, label).
    pub fn devices(&self, source: Source) -> &[(String, String)] {
        &self.devices[source.at()]
    }

    /// Once a frame while the page is shown: reads the lists once, takes the answers and the
    /// core's own lines, and reads the route while its part is in view. Returns how long until
    /// the next look, while one is due.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, ..Self::default() };
        }
        if !ready {
            return None;
        }
        self.writes.poll(link);
        if !self.asked {
            self.asked = true;
            // What came before the page was shown is older than what is read now.
            self.push_seq = link.push_seq();
            for source in Source::BOTH {
                let check = &mut self.checks[source.at()];
                check.level_seq = link.latest_push(source.level_line()).map_or(0, |push| push.seq);
                check.stopped_seq = link.latest_push(source.stopped_line()).map_or(0, |push| push.seq);
            }
            self.vad_seq = link.latest_push("/get/data/vad_available").map_or(0, |push| push.seq);
            self.hosts_read.send(link, &endpoint::get_data("selectable_mic_host_list"), None);
            self.devices_read[Source::Mic.at()].send(link, &endpoint::get_data("selectable_mic_device_options"), None);
            self.devices_read[Source::Speaker.at()].send(link, &endpoint::get_data("selectable_speaker_device_options"), None);
            self.lists_said_since_read = [false; 3];
            self.vad_read.send(link, &endpoint::get_data("vad_available"), None);
            self.vad_said_since_read = false;
            for source in Source::BOTH {
                let name = match source {
                    Source::Mic => "mic",
                    Source::Speaker => "speaker",
                };
                self.endpoints[source.at()] = None;
                self.endpoints_read[source.at()].send(link, &endpoint::get_data("realtime_asr_endpoints"), Some(&json!({ "source": name })));
            }
        }
        self.take_reads(link);
        self.take_lines(link);
        self.take_checks(link);
        // A change of the host or of a device may change the lists: they are read again.
        if self.writes.take_ended("device.mic_host") {
            self.devices_read[Source::Mic.at()].send(link, &endpoint::get_data("selectable_mic_device_options"), None);
            self.lists_said_since_read[1 + Source::Mic.at()] = false;
        }
        for row in [rows::MUTE, "device.voice_resume", rows::ROUTE, "device.rename_notice"] {
            if self.writes.take_ended(row) {
                self.route_asked = None;
            }
        }
        if !std::mem::take(&mut self.route_in_view) {
            return None;
        }
        let due = self.route_asked.is_none_or(|asked| now.duration_since(asked) >= ROUTE_EVERY);
        if due {
            self.route_asked = Some(now);
            if !self.route_read.is_pending() {
                self.route_read.send(link, &endpoint::get_data("voice_route"), None);
            }
            if !self.direct_read.is_pending() {
                self.direct_read.send(link, &endpoint::get_data("direct_voice_state"), None);
            }
        }
        Some(self.route_asked.map_or(ROUTE_EVERY, |asked| ROUTE_EVERY.saturating_sub(now.duration_since(asked))))
    }

    fn take_reads(&mut self, link: &CoreLink) {
        if let Some(Ok(answer)) = self.hosts_read.poll(link).map(|reply| reply.outcome)
            && !self.lists_said_since_read[0]
        {
            self.mic_hosts = host_list(&answer);
        }
        for source in Source::BOTH {
            if let Some(Ok(answer)) = self.devices_read[source.at()].poll(link).map(|reply| reply.outcome)
                && !self.lists_said_since_read[1 + source.at()]
            {
                self.devices[source.at()] = device_options(&answer);
            }
            if let Some(Ok(answer)) = self.endpoints_read[source.at()].poll(link).map(|reply| reply.outcome) {
                self.endpoints[source.at()] = endpoint_rows(&answer);
            }
        }
        if let Some(Ok(answer)) = self.vad_read.poll(link).map(|reply| reply.outcome)
            && !self.vad_said_since_read
        {
            self.vad_available = answer.as_bool() == Some(true);
        }
        if let Some(Ok(answer)) = self.route_read.poll(link).map(|reply| reply.outcome) {
            self.take_route(answer);
        }
        if let Some(Ok(answer)) = self.direct_read.poll(link).map(|reply| reply.outcome) {
            self.direct = Some(answer);
        }
    }

    /// Takes a report of the route, unless a newer one was taken already.
    fn take_route(&mut self, route: Value) {
        let number = |route: &Value| route.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse::<u128>().ok());
        if let (Some(seen), Some(new)) = (self.route.as_ref().and_then(number), number(&route))
            && new < seen
        {
            return;
        }
        self.route = Some(route);
    }

    /// The lines the core sent by itself since the last look: the lists, and a device that is gone.
    fn take_lines(&mut self, link: &CoreLink) {
        for push in link.pushes_since(self.push_seq) {
            self.push_seq = push.seq;
            match push.endpoint.as_str() {
                "/run/selectable_mic_host_list" if push.status == 200 => {
                    self.mic_hosts = host_list(&push.result);
                    self.lists_said_since_read[0] = self.hosts_read.is_pending();
                }
                "/run/selectable_mic_device_options" if push.status == 200 => {
                    self.devices[Source::Mic.at()] = device_options(&push.result);
                    self.lists_said_since_read[1 + Source::Mic.at()] = self.devices_read[Source::Mic.at()].is_pending();
                }
                "/run/selectable_speaker_device_options" if push.status == 200 => {
                    self.devices[Source::Speaker.at()] = device_options(&push.result);
                    self.lists_said_since_read[1 + Source::Speaker.at()] = self.devices_read[Source::Speaker.at()].is_pending();
                }
                "/run/error_device" => {
                    let code = push.result.get("error_code").and_then(Value::as_str).unwrap_or_default();
                    for source in Source::BOTH {
                        if code == source.missing_code() {
                            let check = &mut self.checks[source.at()];
                            check.on = false;
                            check.level = 0;
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(said) = link.latest_push("/get/data/vad_available").filter(|said| said.seq > self.vad_seq) {
            self.vad_seq = said.seq;
            self.vad_available = said.result.as_bool() == Some(true);
            self.vad_said_since_read = self.vad_read.is_pending();
        }
    }

    /// The answers of the checks' starts and stops, their levels, and the core's own stops.
    fn take_checks(&mut self, link: &CoreLink) {
        for source in Source::BOTH {
            let check = &mut self.checks[source.at()];
            if let Some(reply) = check.write.poll(link) {
                match &reply.outcome {
                    // The core answers whether the check runs now: a start it could not make
                    // (the input is held, or there is no device) is "false", with no code.
                    Ok(answer) if check.wanted && std::mem::take(&mut check.stop_after_start) => {
                        // The page was left while this start was on its way: it is stopped.
                        if answer.as_bool() == Some(true) {
                            check.wanted = false;
                            check.write.send(link, &endpoint::set_enabled(check_name(source), false), None);
                        }
                        check.on = false;
                    }
                    Ok(answer) => {
                        check.on = answer.as_bool() == Some(true) && !check.stopped_while_asked;
                        check.problem = (check.wanted && !check.on).then(|| own_text::CHECK_NOT_STARTED.to_string());
                    }
                    Err(error) => {
                        check.on = false;
                        check.stop_after_start = false;
                        check.problem = Some(refusal_words(error, &reply.endpoint));
                    }
                }
                check.level = 0;
                check.stopped_while_asked = false;
            }
            if let Some(stopped) = link.latest_push(source.stopped_line()).filter(|stopped| stopped.seq > check.stopped_seq) {
                check.stopped_seq = stopped.seq;
                check.on = false;
                check.level = 0;
                check.stopped_while_asked = check.write.is_pending();
            }
            if let Some(level) = link.latest_push(source.level_line()).filter(|level| level.seq > check.level_seq) {
                check.level_seq = level.seq;
                if check.on {
                    check.level = level.result.as_u64().map_or(0, |level| u32::try_from(level).unwrap_or(u32::MAX));
                }
            }
        }
    }

    /// Whether a change of the page still waits for the core's answer: the app waits for it
    /// before the core stops.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }
    /// The page is no longer shown: a threshold that was typed and not saved yet is saved now,
    /// and a volume check that runs is stopped, so that no device stays open for a meter nobody
    /// sees. Its host calls this for every frame that draws another page; it sends at most once.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        for (id, typed) in self.texts.take_left() {
            for source in Source::BOTH {
                if id == source.threshold_entry() {
                    self.save_typed_threshold(source, &typed, config, link);
                }
            }
        }
        self.sliders.clear();
        self.meter_at = [None, None];
        self.asked = false;
        self.route_asked = None;
        // The direct voice may start or stop while the page is not shown: the route takes no
        // change until its state is read again. A read still on its way is of before: dropped.
        self.direct = None;
        self.direct_read.cancel();
        // So is the mute: it may be lifted by a hotkey meanwhile. Until a new report comes, the
        // mute is not said to hold, and resuming waits; muting can still be asked.
        self.route = None;
        self.route_read.cancel();
        let link = link.filter(|link| link.is_ready());
        for source in Source::BOTH {
            let check = &mut self.checks[source.at()];
            // A start on its way: the stop waits for its answer. Noted before the answer is
            // taken, so that an answer that came just now is stopped too.
            if check.write.is_pending() && check.wanted {
                check.stop_after_start = true;
            }
            if let Some(link) = link {
                settle_left_check(check, source, link);
            }
            if check.on
                && let Some(link) = link
                && !check.write.is_pending()
            {
                check.wanted = false;
                check.sent += 1;
                check.write.send(link, &endpoint::set_enabled(check_name(source), false), None);
            }
            check.on = false;
            check.level = 0;
            check.problem = None;
        }
    }

    /// Stops the volume checks while the page is shown but "More settings", where they are, is
    /// closed. Their answers are taken by [`Self::poll`] as usual.
    fn stop_hidden_checks(&mut self, link: Option<&CoreLink>) {
        let link = link.filter(|link| link.is_ready());
        for source in Source::BOTH {
            let check = &mut self.checks[source.at()];
            if check.write.is_pending() {
                if check.wanted {
                    check.stop_after_start = true;
                }
                continue;
            }
            if check.on
                && let Some(link) = link
            {
                check.wanted = false;
                check.write.send(link, &endpoint::set_enabled(check_name(source), false), None);
                check.on = false;
                check.level = 0;
            }
        }
    }

    fn save_typed_threshold(&mut self, source: Source, typed: &str, config: &Config, link: Option<&CoreLink>) {
        let entry = source.threshold_entry();
        // A threshold typed while the manual mode was on is given up once another mode is
        // saved: that mode does not use it. Also when the field was not drawn again since.
        let (vad, automatic) = switches(config, source);
        if mode_of(vad, automatic, self.vad_available) != Mode::Manual {
            self.texts.forget(entry);
            return;
        }
        match threshold_of(typed, max_threshold(config, source)) {
            // What is no number is given up: the field shows the saved value again.
            None => self.texts.sent(entry),
            Some(value) if value == threshold(config, source) => self.texts.sent(entry),
            Some(value) => self.save_threshold(source, value, link),
        }
    }

    fn save_threshold(&mut self, source: Source, value: i64, link: Option<&CoreLink>) {
        let Some(link) = link else { return };
        let name = match source {
            Source::Mic => "mic_threshold",
            Source::Speaker => "speaker_threshold",
        };
        if self.writes.send(link, source.threshold_row(), &endpoint::set_data(name), Some(&json!(value))) {
            self.texts.sent(source.threshold_entry());
        }
    }

    /// Draws the page. Returns the page to open, when a row that leads to one was pressed.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) -> Option<PageId> {
        let mut open = None;
        for source in Source::BOTH {
            let (section, heading) = match source {
                Source::Mic => (sections::DEVICE_MIC, text::SECTION_LABEL_MIC),
                Source::Speaker => (sections::DEVICE_SPEAKER, text::SECTION_LABEL_SPEAKER),
            };
            page.section(ui, section, |ui, page| {
                setting_group(ui, theme, &heading.to_string(), |ui| {
                    self.show_device(ui, theme, page, config, link, source);
                    if let Some(device) = realtime_input_words(config, source, self.endpoints[source.at()].as_deref()) {
                        let (label, status, desc, action) = match source {
                            Source::Mic => {
                                let own = (text::realtime_mic_pointer::LABEL, text::realtime_mic_pointer::DESC, text::realtime_mic_pointer::ACTION);
                                (own.0, tr!(text::realtime_mic_pointer::IN_USE, device = device).to_string(), own.1, own.2)
                            }
                            Source::Speaker => {
                                let own = (text::realtime_speaker_pointer::LABEL, text::realtime_speaker_pointer::DESC, text::realtime_speaker_pointer::ACTION);
                                (own.0, tr!(text::realtime_speaker_pointer::IN_USE, device = device).to_string(), own.1, own.2)
                            }
                        };
                        let said = [status, desc.to_string()].join(" ");
                        if page_pointer(ui, theme, page, &label.to_string(), Some(&said), &action.to_string()) {
                            open = Some(PageId::Transcription);
                        }
                    }
                });
            });
        }

        let shown = page.advanced(ui, |ui, page| {
            for source in Source::BOTH {
                let (section, heading) = match source {
                    Source::Mic => (sections::DEVICE_MIC_SENSITIVITY, text::SECTION_LABEL_MIC_SENSITIVITY),
                    Source::Speaker => (sections::DEVICE_SPEAKER_SENSITIVITY, text::SECTION_LABEL_SPEAKER_SENSITIVITY),
                };
                page.section(ui, section, |ui, page| {
                    setting_group(ui, theme, &heading.to_string(), |ui| {
                        self.show_mode(ui, theme, page, config, link, source);
                        self.show_check(ui, theme, page, config, link, source);
                        self.show_threshold(ui, theme, page, config, link, source);
                    });
                });
            }
            let mut in_view = false;
            page.section(ui, sections::DEVICE_ROUTE, |ui, page| {
                in_view = true;
                setting_group(ui, theme, &tr!(voice::ROUTING).to_string(), |ui| self.show_route(ui, theme, page, config, link));
            });
            self.route_in_view = in_view;
            setting_group(ui, theme, &tr!(vrc_mic_mute_sync::LABEL).to_string(), |ui| {
                let (label, desc, action) = (tr!(vrc_mic_mute_sync::LABEL).to_string(), tr!(text::MUTE_SYNC_POINTER).to_string(), tr!(text::MUTE_SYNC_ACTION).to_string());
                if page_pointer(ui, theme, page, &label, Some(&desc), &action) {
                    open = Some(PageId::Vrchat);
                }
            });
        });
        if shown.is_none() {
            self.route_in_view = false;
            // "More settings" is closed: the meters and their stops are out of sight, and so a
            // volume check that runs is stopped, as when the page is left.
            if let Some(link) = link {
                self.stop_checks(link);
            }
            // "More settings" is closed: as when the page is left, the direct voice's state is
            // given up, and the route takes no change until it is read again once reopened.
            self.direct = None;
            self.direct_read.cancel();
            // The route's state (whether it is muted) is given up too: a mute changed meanwhile
            // by a hotkey is not shown from the answer before.
            self.route = None;
            self.route_read.cancel();
            self.route_asked = None;
            // Its volume checks are no longer seen either: they are stopped, as when the page is
            // left, and a start still on its way is stopped once it is answered.
            self.stop_hidden_checks(link);
            // A threshold typed there is saved as when the keyboard leaves its field, and a
            // slider held there is let go of without saving.
            for (id, typed) in self.texts.take_left() {
                for source in Source::BOTH {
                    if id == source.threshold_entry() {
                        self.save_typed_threshold(source, &typed, config, link);
                    }
                }
            }
            self.sliders.clear();
            self.meter_at = [None, None];
        }
        open
    }

    /// Stops the volume checks that run or are being started.
    fn stop_checks(&mut self, link: &CoreLink) {
        for source in Source::BOTH {
            let check = &mut self.checks[source.at()];
            let running = check.on || (check.write.is_pending() && check.wanted);
            if running && link.is_ready() && !check.write.is_pending() {
                check.wanted = false;
                check.sent += 1;
                check.write.send(link, &endpoint::set_enabled(check_name(source), false), None);
                check.on = false;
                check.level = 0;
            }
        }
    }

    /// How many starts and stops of the volume check of `source` the page sent.
    #[doc(hidden)]
    pub fn checks_sent(&self, source: Source) -> u32 {
        self.checks[source.at()].sent
    }

    /// The device of a source: whether the core chooses it, and the choice.
    fn show_device(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, source: Source) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let (auto, host, device_id, device_name): (bool, String, String, String) = match source {
            Source::Mic => {
                (config.read(keys::AUTO_MIC_SELECT), config.read(keys::SELECTED_MIC_HOST), config.read(keys::SELECTED_MIC_DEVICE_ID), config.read(keys::SELECTED_MIC_DEVICE))
            }
            Source::Speaker => (config.read(keys::AUTO_SPEAKER_SELECT), String::new(), config.read(keys::SELECTED_SPEAKER_DEVICE_ID), config.read(keys::SELECTED_SPEAKER_DEVICE)),
        };
        let (label, description) = match source {
            Source::Mic if host == "PipeWire" => (text::mic_host_device::LABEL, Some(text::mic_host_device::DESC_PIPEWIRE)),
            Source::Mic => (text::mic_host_device::LABEL, Some(text::mic_host_device::DESC)),
            Source::Speaker => (text::speaker_device::LABEL, None),
        };
        let label = label.to_string();
        let description = description.map(|key| key.to_string());
        let none_found = text::NONE_FOUND.to_string();
        let auto_pending = self.writes.is_pending(source.auto_id());
        // While the core chooses, or is asked to, the choices take no change.
        let chosen_by_core = auto || auto_pending;

        // The hosts and the devices as choices. What is saved is always among them: a device
        // that is gone keeps its name, and nothing found says so.
        let mut hosts: Vec<(String, String)> = self
            .mic_hosts
            .iter()
            .map(|host| (host.clone(), if host == NO_HOST || host.is_empty() { none_found.clone() } else { host.clone() }))
            .collect();
        if !hosts.iter().any(|(id, _)| *id == host) {
            hosts.insert(0, (host.clone(), if host == NO_HOST || host.is_empty() { none_found.clone() } else { host.clone() }));
        }
        let mut devices: Vec<(String, String)> = self.devices[source.at()]
            .iter()
            .map(|(id, label)| {
                let shown = if id == NO_DEVICE || label == NO_DEVICE || label.is_empty() { none_found.clone() } else { label.clone() };
                (id.clone(), shown)
            })
            .collect();
        if !devices.iter().any(|(id, _)| *id == device_id) {
            let name = if device_id == NO_DEVICE || device_name == NO_DEVICE || device_name.is_empty() { none_found.clone() } else { device_name.clone() };
            devices.insert(0, (device_id.clone(), name));
        }
        let (mut auto_pressed, mut host_chosen, mut device_chosen) = (false, None, None);
        let named = |part: Key| [label.as_str(), part.to_string().as_str()].join(": ");

        setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let disabled = !ready || auto_pending;
                let mut shown = auto;
                let response = scaled_switch(ui, theme, &mut shown, tr!(text::LABEL_AUTO_SELECT), SwitchOptions { disabled, name: Some(&named(text::LABEL_AUTO_SELECT)), description: description.as_deref(), ..SwitchOptions::default() });
                land(ui, page, source.device_row(), &response, disabled);
                auto_pressed = response.changed() && !disabled;
                focused |= response.focused();

                if source == Source::Mic {
                    let disabled = !ready || chosen_by_core || self.writes.is_pending("device.mic_host") || self.mic_hosts.is_empty();
                    let mut chosen = host.clone();
                    let response = ui.select(&mut chosen, hosts.as_slice()).w_fill().disabled(disabled).aria_label(&named(text::LABEL_HOST)).row_description(description.as_deref()).response();
                    if !disabled {
                        page.tab_stop(&response);
                    }
                    focused |= response.focused();
                    if chosen != host && !disabled {
                        host_chosen = Some(chosen);
                    }
                }

                // While the microphone's host changes, and until its list is read again, the list
                // shown is the old host's: none of it is chosen.
                let host_changes = source == Source::Mic && (self.writes.is_pending("device.mic_host") || self.devices_read[Source::Mic.at()].is_pending());
                let disabled = !ready || chosen_by_core || host_changes || self.writes.is_pending(source.device_id()) || self.devices[source.at()].is_empty();
                let mut chosen = device_id.clone();
                let response = ui.select(&mut chosen, devices.as_slice()).w_fill().disabled(disabled).aria_label(&named(text::LABEL_DEVICE)).row_description(description.as_deref()).response();
                if !disabled {
                    page.tab_stop(&response);
                }
                focused |= response.focused();
                if chosen != device_id && !disabled {
                    device_chosen = Some(chosen);
                }

                let host_refusal = if source == Source::Mic { self.writes.refusal("device.mic_host") } else { None };
                let refusal = self.writes.refusal(source.auto_id()).or(host_refusal).or(self.writes.refusal(source.device_id()));
                said_under(ui, theme, None, refusal);
            });
            focused
        });

        let Some(link) = link else { return };
        let (auto_name, device_name) = match source {
            Source::Mic => ("auto_mic_select", "selected_mic_device_id"),
            Source::Speaker => ("auto_speaker_select", "selected_speaker_device_id"),
        };
        if auto_pressed {
            self.writes.send(link, source.auto_id(), &endpoint::set_enabled(auto_name, !auto), None);
            ui.request_repaint();
        }
        if let Some(host) = host_chosen {
            self.writes.send(link, "device.mic_host", &endpoint::set_data("selected_mic_host"), Some(&json!(host)));
            ui.request_repaint();
        }
        if let Some(device) = device_chosen {
            self.writes.send(link, source.device_id(), &endpoint::set_data(device_name), Some(&json!(device)));
            ui.request_repaint();
        }
    }

    /// How a source tells speech from silence.
    fn show_mode(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, source: Source) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let (vad, automatic) = switches(config, source);
        let mode = mode_of(vad, automatic, self.vad_available);
        let (label, names, descriptions) = match source {
            Source::Mic => {
                use text::mic_dynamic_energy_threshold as own;
                (own::LABEL, [own::OPTION_VAD, own::OPTION_AUTO, own::OPTION_MANUAL], [own::DESC_FOR_VAD, own::DESC_FOR_AUTOMATIC, own::DESC_FOR_MANUAL])
            }
            Source::Speaker => {
                use text::speaker_dynamic_energy_threshold as own;
                (own::LABEL, [own::OPTION_VAD, own::OPTION_AUTO, own::OPTION_MANUAL], [own::DESC_FOR_VAD, own::DESC_FOR_AUTOMATIC, own::DESC_FOR_MANUAL])
            }
        };
        // VAD is a choice only while it can be used.
        let options: Vec<(String, String)> = [Mode::Vad, Mode::Automatic, Mode::Manual]
            .into_iter()
            .zip(names)
            .filter(|(mode, _)| *mode != Mode::Vad || self.vad_available)
            .map(|(mode, name)| (mode.name().to_owned(), name.to_string()))
            .collect();
        let description = descriptions[mode as usize];
        let (row, automatic_id) = (source.mode_row(), source.automatic_id());
        let pending = self.writes.is_pending(row) || self.writes.is_pending(automatic_id);
        let refusal = self.writes.refusal(row).or(self.writes.refusal(automatic_id)).map(str::to_owned);
        let chosen = choice_row(
            ui,
            theme,
            page,
            ChoiceRow { id: row, label, description: Some(description), value: mode.name(), options: &options, disabled: !ready || pending, refusal: refusal.as_deref() },
        );
        if !self.vad_available {
            // Why VAD is not among the choices, and what makes it one.
            let why = [names[0].to_string(), text::DESC_VAD_UNAVAILABLE.to_string()].join(": ");
            ui.text(why).text_size(theme.typography.description).text_color(theme.palette.description_text);
        }
        let (Some(link), Some(to)) = (link, chosen.as_deref().and_then(Mode::parse)) else { return };
        let (vad_name, automatic_name) = match source {
            Source::Mic => ("mic_vad_filter", "mic_automatic_threshold"),
            Source::Speaker => ("speaker_vad_filter", "speaker_automatic_threshold"),
        };
        // Up to two switches, asked at once.
        let (set_vad, set_automatic) = mode_change(to, vad, automatic);
        if let Some(on) = set_vad {
            self.writes.send(link, row, &endpoint::set_enabled(vad_name, on), None);
        }
        if let Some(on) = set_automatic {
            self.writes.send(link, automatic_id, &endpoint::set_enabled(automatic_name, on), None);
        }
        ui.request_repaint();
    }

    /// The volume check of a source: its switch, and the level while it runs.
    fn show_check(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, source: Source) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let label = text::CHECK_VOLUME.to_string();
        let heading = match source {
            Source::Mic => text::SECTION_LABEL_MIC_SENSITIVITY,
            Source::Speaker => text::SECTION_LABEL_SPEAKER_SENSITIVITY,
        };
        let said = [heading.to_string(), label.clone()].join(": ");
        let meter = match source {
            Source::Mic => own_text::MIC_LEVEL,
            Source::Speaker => own_text::SPEAKER_LEVEL,
        }
        .to_string();
        // While the threshold is being set, the meter marks the value being set.
        let (max, level_at) = (max_threshold(config, source), self.meter_at[source.at()].unwrap_or_else(|| threshold(config, source)));
        let check = &self.checks[source.at()];
        let (on, pending, level) = (check.on, check.write.is_pending(), check.level);
        let disabled = !ready || pending;
        let mut pressed = false;
        setting_row_with_focus(ui, theme, &label, None, |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let mut shown = on;
                let response = scaled_switch(ui, theme, &mut shown, "", SwitchOptions { disabled, name: Some(&said), ..SwitchOptions::default() });
                land(ui, page, source.check_row(), &response, disabled);
                pressed = response.changed() && !disabled;
                focused = response.focused();
                level_meter(ui, theme, &meter, if on { level } else { 0 }, level_at, max);
                said_under(ui, theme, None, check.problem.as_deref());
            });
            focused
        });
        if pressed && let Some(link) = link {
            let check = &mut self.checks[source.at()];
            check.wanted = !on;
            check.problem = None;
            check.level = 0;
            // The levels of a check before this one are not this one's.
            check.level_seq = link.latest_push(source.level_line()).map_or(check.level_seq, |push| push.seq);
            check.stopped_while_asked = false;
            check.sent += 1;
            check.write.send(link, &endpoint::set_enabled(check_name(source), !on), None);
            ui.request_repaint();
        }
    }

    /// The threshold of a source: a slider and a field, or the word that the core sets it.
    fn show_threshold(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, source: Source) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let (vad, automatic) = switches(config, source);
        let mode = mode_of(vad, automatic, self.vad_available);
        let (label, automatic_word) = match source {
            Source::Mic => (vr_panel::MIC_THRESHOLD, text::mic_dynamic_energy_threshold::OPTION_AUTO),
            Source::Speaker => (vr_panel::SPEAKER_THRESHOLD, text::speaker_dynamic_energy_threshold::OPTION_AUTO),
        };
        let label = label.to_string();
        let (row, entry) = (source.threshold_row(), source.threshold_entry());
        let (saved, max) = (threshold(config, source), max_threshold(config, source));
        let pending = self.writes.is_pending(row);
        // While the slider is held, the field shows the value being set, as the meter does.
        let saved_text = self.sliders.held(row).unwrap_or(saved).to_string();
        let (mut slid, mut typed) = (None, None);
        setting_row_with_focus(ui, theme, &label, None, |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                if mode != Mode::Manual {
                    // The core sets it by itself: there is nothing to set here. A drag or a text
                    // that was under way when the mode changed is dropped: it set a threshold this
                    // mode does not use, and is not saved later when the field comes back.
                    self.sliders.forget(row);
                    self.texts.forget(entry);
                    self.meter_at[source.at()] = None;
                    ui.text(automatic_word.to_string()).text_color(theme.palette.secondary_text);
                    return;
                }
                let mut field_focused = false;

                let mut entered = false;
                ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                    let spec = SliderSpec { id: row, name: &label, description: None, value: saved, min: 0, max, step: 1, said: &|value| value.to_string(), disabled: !ready || pending };
                    let slider = slider_field(ui, page, &mut self.sliders, spec);
                    focused |= slider.focused;
                    slid = slider.save;
                    let spec = TextSpec { id: entry, name: &label, description: None, saved: &saved_text, width: Some(THRESHOLD_WIDTH), disabled: !ready, pending };
                    (field_focused, entered) = text_field(ui, page, &mut self.texts, spec);
                });
                focused |= field_focused;
                typed = self.texts.settle(entry, &saved_text, field_focused, entered);
                said_under(ui, theme, None, self.writes.refusal(row));
            });
            focused
        });
        // What the meter marks until the value is saved: the slider's while it is held, or a
        // typed value that holds while the field is changed; else the saved one.
        let held = (mode == Mode::Manual).then(|| self.sliders.held(row)).flatten();
        let typed_value = (mode == Mode::Manual && self.texts.is_changed(entry)).then(|| self.texts.text(entry).and_then(|text| threshold_of(text, max))).flatten();
        self.meter_at[source.at()] = held.or(typed_value);
        if let Some(value) = slid {
            self.save_threshold(source, value, link);
            ui.request_repaint();
        }
        if let Some(typed) = typed {
            self.save_typed_threshold(source, &typed, config, link);
            ui.request_repaint();
        }
    }

    /// The route of the app's voice: which one, and its mute.
    fn show_route(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let small = theme.typography.description;
        let quiet = theme.palette.description_text;
        let direct = self.direct.clone().unwrap_or(Value::Null);
        // Where the voice goes to the chosen output device, there is no virtual microphone the
        // app manages, and the other route is not offered.
        let to_device = direct.get("output_route").and_then(Value::as_str) == Some("device");
        // The route is not changed while the direct voice runs, starts or stops, nor before its
        // state is known.
        let busy = route_locked(&direct);
        let routing = config.get("VOICE_SETTINGS").get("routing").and_then(Value::as_str).unwrap_or("external").to_owned();

        let hint = if to_device { voice_ui::ROUTE_HINT_DEVICE } else { voice_ui::ROUTE_HINT };
        ui.text(hint.to_string()).text_size(small).text_color(quiet);
        let mut options = vec![("external".to_owned(), voice::ROUTING_EXTERNAL.to_string())];
        if !to_device || routing == "managed" {
            options.push(("managed".to_owned(), voice::ROUTING_MANAGED.to_string()));
        }
        let refusal = self.writes.refusal(rows::ROUTE).map(str::to_owned);
        let chosen = choice_row(
            ui,
            theme,
            page,
            ChoiceRow {
                id: rows::ROUTE,
                label: voice::ROUTING,
                description: None,
                value: &routing,
                options: &options,
                disabled: !ready || busy || self.writes.is_pending(rows::ROUTE),
                refusal: refusal.as_deref(),
            },
        );
        if routing == "managed" {
            // What to do in VRChat, and how the microphone is prepared.
            ui.text(tr!(voice::MANAGED_LEAD));
            ui.text(tr!(voice::MANAGED_DETAILS)).text_size(small).text_color(quiet);
        }

        let route = self.route.clone().unwrap_or(Value::Null);
        let managed = route.get("managed").and_then(Value::as_bool) == Some(true);
        let mut close_notice = false;
        if managed && route.get("notice").and_then(Value::as_str) == Some("managed_route_renamed") {
            status_readout(ui, theme, ReadoutTone::Warning, &tr!(voice_ui::MANAGED_ROUTE_RENAMED).to_string());
            let disabled = !ready || self.writes.is_pending("device.rename_notice");
            let response = ui.button(tr!(common_text::CLOSE_BUTTON_LABEL)).small().outline().disabled(disabled).response();
            if !disabled {
                page.tab_stop(&response);
            }
            close_notice = response.clicked() && !disabled;
        }

        let scope = if managed {
            voice::MUTE_SCOPE_MANAGED
        } else if route.get("covers_direct").and_then(Value::as_bool) == Some(true) {
            voice::MUTE_SCOPE_DEVICE
        } else {
            voice::MUTE_SCOPE_EXTERNAL
        };
        let label = voice_ui::MUTE_ROW.to_string();
        let description = tr!(voice_ui::MUTE_ROW_DESCRIPTION, scope = scope.to_string()).to_string();
        // A resume is asked for only once the mute is confirmed.
        let can_resume = route.get("phase").and_then(Value::as_str) == Some("muted");
        let (mut mute, mut resume) = (false, false);
        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                    let disabled = !ready || self.writes.is_pending(rows::MUTE);
                    let response = ui.button(tr!(voice::MUTE)).small().outline().disabled(disabled).aria_description(&description).response();
                    land(ui, page, rows::MUTE, &response, disabled);
                    mute = response.clicked() && !disabled;
                    focused |= response.focused();
                    let disabled = !ready || !can_resume || self.writes.is_pending("device.voice_resume");
                    let response = ui.button(tr!(voice::RESUME)).small().outline().disabled(disabled).aria_description(&description).response();
                    if !disabled {
                        page.tab_stop(&response);
                    }
                    resume = response.clicked() && !disabled;
                    focused |= response.focused();
                });
                if !route.is_null() {
                    let (tone, words) = gate_readout(&route);
                    status_readout(ui, theme, tone, &words.to_string());
                }
                let refusal = self.writes.refusal(rows::MUTE).or(self.writes.refusal("device.voice_resume")).map(str::to_owned);
                said_under(ui, theme, None, refusal.as_deref());
                if let Some(code) = route.get("error").and_then(Value::as_str).filter(|code| !code.is_empty()) {
                    status_readout(ui, theme, ReadoutTone::Failed, &route_problem_words(code));
                }
            });
            focused
        });

        let Some(link) = link else { return };
        if let Some(routing) = chosen.as_deref().and_then(Routing::parse) {
            routing.write(link, &mut self.writes, rows::ROUTE);
        }
        if close_notice {
            self.writes.send(link, "device.rename_notice", &endpoint::set_enabled("managed_route_rename_notice", false), None);
        }
        if mute {
            OutputMute::Mute.write(link, &mut self.writes, rows::MUTE);
        }
        if resume {
            OutputMute::Resume.write(link, &mut self.writes, "device.voice_resume");
        }
        if chosen_or_pressed(mute, resume, close_notice) {
            ui.request_repaint();
        }
    }
}

fn route_locked(direct: &Value) -> bool {
    let flag = |name: &str| direct.get(name).is_some_and(|field| field.as_bool() == Some(true) || field.as_str().is_some_and(|text| !text.is_empty()));
    flag("requested") || flag("pending") || flag("stopping") || direct.get("observation_id").is_none_or(Value::is_null)
}

fn chosen_or_pressed(mute: bool, resume: bool, close: bool) -> bool {
    mute || resume || close
}

/// The name of a source's volume check in its endpoints.
fn check_name(source: Source) -> &'static str {
    match source {
        Source::Mic => "check_mic_threshold",
        Source::Speaker => "check_speaker_threshold",
    }
}

/// While the page is not shown, once a frame: takes the answer of a start or a stop that was on
/// its way when the page was left. A start that succeeded is stopped, and a stop the core could
/// not take yet (423, another change holds it) is sent again.
fn settle_left_check(check: &mut Check, source: Source, link: &CoreLink) {
    let Some(reply) = check.write.poll(link) else { return };
    let stop_again = match &reply.outcome {
        Ok(answer) if check.wanted => std::mem::take(&mut check.stop_after_start) && answer.as_bool() == Some(true),
        Err(error) if !check.wanted => error.status() == Some(423),
        _ => false,
    };
    if !check.wanted {
        check.stop_after_start = false;
    }
    if stop_again {
        check.wanted = false;
        check.write.send(link, &endpoint::set_enabled(check_name(source), false), None);
    }
}

/// The saved switches of a source's sensitivity: (VAD, automatic threshold).
fn switches(config: &Config, source: Source) -> (bool, bool) {
    match source {
        Source::Mic => (config.read(keys::MIC_ENABLE_VAD), config.read(keys::MIC_AUTOMATIC_THRESHOLD)),
        Source::Speaker => (config.read(keys::SPEAKER_ENABLE_VAD), config.read(keys::SPEAKER_AUTOMATIC_THRESHOLD)),
    }
}

fn threshold(config: &Config, source: Source) -> i64 {
    match source {
        Source::Mic => config.read(keys::MIC_THRESHOLD),
        Source::Speaker => config.read(keys::SPEAKER_THRESHOLD),
    }
}

fn max_threshold(config: &Config, source: Source) -> i64 {
    let max: i64 = match source {
        Source::Mic => config.read(keys::MAX_MIC_THRESHOLD),
        Source::Speaker => config.read(keys::MAX_SPEAKER_THRESHOLD),
    };
    max.max(1)
}

/// The hosts of an answer: a list of names.
/// The rows of `/get/data/realtime_asr_endpoints`, as (endpoint, label). None where the list
/// could not be read (another platform, no audio graph): a device is then named as saved, not
/// said to be missing.
fn endpoint_rows(answer: &Value) -> Option<Vec<(Value, String)>> {
    if answer["error_code"].as_str().is_some_and(|code| !code.is_empty()) {
        return None;
    }
    let rows = answer["endpoints"].as_array()?;
    Some(rows.iter().map(|row| (row["endpoint"].clone(), row["label"].as_str().unwrap_or_default().to_owned())).collect())
}

fn host_list(answer: &Value) -> Vec<String> {
    answer.as_array().map_or_else(Vec::new, |hosts| hosts.iter().filter_map(Value::as_str).map(str::to_owned).collect())
}

/// The devices of an answer, as (id, label): a list of `{id, label}`.
fn device_options(answer: &Value) -> Vec<(String, String)> {
    let option = |device: &Value| {
        let id = device.get("id").and_then(Value::as_str)?;
        let label = device.get("label").and_then(Value::as_str).unwrap_or(id);
        Some((id.to_owned(), label.to_owned()))
    };
    answer.as_array().map_or_else(Vec::new, |devices| devices.iter().filter_map(option).collect())
}

/// The level of a volume check against the threshold, as a meter assistive technology reads.
/// The lit part takes the active colour once the level is at the threshold: speech from there on.
fn level_meter(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, level: u32, threshold: i64, max: i64) {
    const HEIGHT: f32 = 6.0;
    let palette = theme.palette;
    let max = max.max(1);
    let level = i64::from(level).clamp(0, max);
    let over = level >= threshold;
    let fill = if over { palette.state_active } else { palette.description_text };
    let (track, mark) = (palette.track, palette.text);
    ui.canvas(cpui::Sizing::FILL, HEIGHT)
        .rounded(HEIGHT / 2.0)
        .aria_role(Role::Meter)
        .aria_label(label)
        .aria_range(level as f64, 0.0, max as f64)
        .paint(|painter| {
            let (width, _) = painter.size();
            painter.rounded(Rect::new(0.0, 0.0, width, HEIGHT), HEIGHT / 2.0, track);
            let lit = (width * level as f32 / max as f32).round();
            if lit > 0.0 {
                painter.rounded(Rect::new(0.0, 0.0, lit, HEIGHT), HEIGHT / 2.0, fill);
            }
            // Where the threshold is.
            let at = (width * threshold.clamp(0, max) as f32 / max as f32).round().min(width - 2.0).max(0.0);
            painter.rounded(Rect::new(at, 0.0, 2.0, HEIGHT), 0.0, mark);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_waits_for_a_known_idle_direct_input() {
        assert!(route_locked(&Value::Null));
        assert!(route_locked(&json!({ "observation_id": null })));
        assert!(!route_locked(&json!({ "observation_id": "1", "pending": "" })));
        for field in ["requested", "pending", "stopping"] {
            for active in [json!(true), json!("active")] {
                assert!(route_locked(&json!({ "observation_id": "2", (field): active })), "{field}");
            }
        }
    }

    #[test]
    fn the_mode_is_what_the_saved_switches_make_and_vad_counts_only_while_it_can_be_used() {
        assert_eq!(mode_of(true, false, true), Mode::Vad);
        assert_eq!(mode_of(true, true, true), Mode::Vad);
        // A saved VAD switch counts as off while VAD cannot be used.
        assert_eq!(mode_of(true, true, false), Mode::Automatic);
        assert_eq!(mode_of(true, false, false), Mode::Manual);
        assert_eq!(mode_of(false, true, true), Mode::Automatic);
        assert_eq!(mode_of(false, false, true), Mode::Manual);
        for mode in [Mode::Vad, Mode::Automatic, Mode::Manual] {
            assert_eq!(Mode::parse(mode.name()), Some(mode));
        }
        assert_eq!(Mode::parse("other"), None);
    }

    #[test]
    fn a_change_of_the_mode_sets_only_the_switches_that_differ() {
        // To VAD: its switch, when it is off.
        assert_eq!(mode_change(Mode::Vad, false, true), (Some(true), None));
        assert_eq!(mode_change(Mode::Vad, true, false), (None, None));
        // To a mode by volume: VAD off when it is on, and the automatic threshold as wanted.
        assert_eq!(mode_change(Mode::Automatic, true, false), (Some(false), Some(true)));
        assert_eq!(mode_change(Mode::Automatic, false, true), (None, None));
        assert_eq!(mode_change(Mode::Manual, true, true), (Some(false), Some(false)));
        assert_eq!(mode_change(Mode::Manual, false, false), (None, None));
    }

    #[test]
    fn a_typed_threshold_is_kept_within_its_range() {
        assert_eq!(threshold_of("300", 2000), Some(300));
        assert_eq!(threshold_of(" 12 ", 2000), Some(12));
        assert_eq!(threshold_of("5000", 2000), Some(2000));
        assert_eq!(threshold_of("", 2000), None);
        assert_eq!(threshold_of("loud", 2000), None);
    }

    #[test]
    fn the_readout_says_what_the_route_reports_of_its_mute() {
        let _language = astarot_i18n::testing::use_language("en");
        let words = |route: Value| {
            let (tone, key) = gate_readout(&route);
            (tone, key.to_string())
        };
        assert_eq!(words(json!({ "phase": "muted", "observed_muted": true })), (ReadoutTone::Warning, "Muted (confirmed)".to_owned()));
        assert_eq!(words(json!({ "phase": "open", "observed_muted": false })), (ReadoutTone::Active, "Voice enabled (confirmed)".to_owned()));
        // A device route has no gate to read back.
        assert_eq!(words(json!({ "phase": "open", "observed_muted": false, "covers_direct": true })), (ReadoutTone::Active, "Voice enabled".to_owned()));
        assert_eq!(words(json!({ "phase": "muted", "observed_muted": true, "covers_direct": true })), (ReadoutTone::Warning, "Muted".to_owned()));
        assert_eq!(words(json!({ "phase": "confirming" })), (ReadoutTone::Info, "Waiting for mute state confirmation…".to_owned()));
        assert_eq!(words(json!({ "phase": "open" })), (ReadoutTone::Info, "Mute state not confirmed".to_owned()));
        assert_eq!(words(json!({ "phase": "faulted", "observed_muted": true })).0, ReadoutTone::Failed);
        assert_eq!(words(json!({ "phase": "unavailable" })).1, "Mute control failed — silence is not confirmed");
        // Preparing the microphone is said before anything else.
        assert_eq!(words(json!({ "phase": "muted", "observed_muted": true, "preparing": true })), (ReadoutTone::Info, "Preparing the virtual microphone…".to_owned()));
    }

    #[test]
    fn an_input_chosen_for_the_captions_is_found_in_the_list_by_its_identity() {
        let rows = endpoint_rows(&json!({ "error_code": null, "endpoints": [
            { "endpoint": { "cookie": "42", "serial": "7", "name": "alsa_input.usb", "media_class": "Audio/Source" }, "label": "USB mic" },
            { "endpoint": { "cookie": 42, "serial": 8, "name": "alsa_input.pci", "media_class": "Audio/Source" } },
        ] }))
        .expect("a list");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].1, "USB mic");
        assert!(same_endpoint(&rows[0].0, (42, 7, "alsa_input.usb", "Audio/Source")));
        assert!(same_endpoint(&rows[1].0, (42, 8, "alsa_input.pci", "Audio/Source")), "numbers as numbers");
        // Another serial: the device was plugged in again, and is another one.
        assert!(!same_endpoint(&rows[0].0, (42, 9, "alsa_input.usb", "Audio/Source")));
        assert!(!same_endpoint(&rows[0].0, (42, 7, "alsa_input.usb", "Audio/Sink")));
        // A list that could not be read is no list: nothing is said to be missing.
        assert_eq!(endpoint_rows(&json!({ "endpoints": [], "error_code": "REALTIME_PLATFORM_UNSUPPORTED" })), None);
    }

    #[test]
    fn the_lists_are_read_from_the_cores_answers() {
        assert_eq!(host_list(&json!(["Windows WASAPI", 3, "ASIO"])), ["Windows WASAPI", "ASIO"]);
        assert!(host_list(&json!({})).is_empty());
        assert_eq!(
            device_options(&json!([{ "id": "a", "label": "Mic A" }, { "id": "b" }, { "label": "no id" }])),
            [("a".to_owned(), "Mic A".to_owned()), ("b".to_owned(), "b".to_owned())]
        );
    }
}
