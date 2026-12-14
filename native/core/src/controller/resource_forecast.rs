//! `/get/data/resource_forecast` (#1925): what turning each main switch on is predicted to add to
//! the memories, beside what the switches on already use, the memories' sizes and the lines that
//! leave room for VRChat, and how hard each switch works the processor. The main window shows it
//! as two stacked bars before a switch is turned on.
//!
//! The predictions are safe mode's ([`super::resource_budget`]), read whether safe mode is on or
//! not: the measured steady maxima of each model, summed, a model that is not measured counted as
//! nothing and said so. The CPU is a level, not a figure, since two features together can use more
//! than the two apart; a switch that would run beside chat reading says so, as that is where the
//! CPU was seen to rise most.
//!
//! Answer: `state` (`ready`, or `measuring` while the sizes are not read yet); `vram` and `ram`,
//! each `{size, line}` in bytes or `null` where the size is not known (no separate GPU);
//! `in_use`, `{vram, ram, measured}` for the switches on and the processes a stop left running
//! (#2136); `features`, by switch id, `{on, adds: {vram, ram}, measured, cpu, with_chat_reading}`.

use super::readiness::Feature;
use super::resource_budget::Outlook;
use super::routes::{Builder, OPEN};
use super::{Core, ok};
use serde_json::{Map, Value, json};

/// The answer for `outlook`, or that the sizes are being read.
pub fn forecast(outlook: Option<&Outlook>) -> Value {
    let Some(outlook) = outlook else {
        return json!({ "state": "measuring", "vram": null, "ram": null, "in_use": null, "features": null });
    };
    let budget = outlook.budget();
    let in_use = budget.in_use();
    let on = |feature: Feature| outlook.on[index(feature)];
    let in_use_measured = Feature::ALL.iter().all(|feature| !on(*feature) || outlook.predictions[index(*feature)].measured);
    let memory = |size: Option<u64>, line: Option<u64>| size.map(|size| json!({ "size": size, "line": line.unwrap_or(size) }));
    let mut features = Map::new();
    for feature in Feature::ALL {
        let prediction = outlook.predictions[index(feature)];
        let adds = budget.added(feature);
        // A server another switch on already runs adds nothing, which is known.
        let shared = adds == Default::default() && prediction.load != Default::default();
        let with_chat_reading = if feature == Feature::Ocr {
            Feature::ALL.iter().any(|other| *other != Feature::Ocr && on(*other))
        } else {
            on(Feature::Ocr)
        };
        let name = serde_json::to_value(feature).ok().and_then(|name| name.as_str().map(str::to_owned)).unwrap_or_default();
        features.insert(name, json!({
            "on": on(feature),
            "adds": { "vram": adds.vram, "ram": adds.ram },
            "measured": shared || prediction.measured,
            "cpu": prediction.cpu,
            "with_chat_reading": with_chat_reading,
        }));
    }
    json!({
        "state": "ready",
        "vram": memory(outlook.machine.gpu, outlook.vram_limit),
        "ram": memory(outlook.machine.ram, outlook.ram_limit),
        "in_use": { "vram": in_use.vram, "ram": in_use.ram, "measured": in_use_measured },
        "features": features,
    })
}

fn index(feature: Feature) -> usize {
    Feature::ALL.iter().position(|each| *each == feature).expect("every feature is listed")
}

impl Core {
    /// The forecast now (see the module).
    pub(crate) fn resource_forecast(&self) -> Value {
        forecast(self.resource_outlook().as_ref())
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.with("/get/data/resource_forecast", OPEN, |core, _| ok(core.resource_forecast()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::resource_budget::{Budget, CpuLoad, Load, Machine, Prediction};

    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;

    fn outlook(on: [bool; 6], predictions: [Prediction; 6]) -> Outlook {
        let machine = Machine { gpu: Some(8 * GIB), ram: Some(32 * GIB) };
        let (vram_limit, ram_limit) = Budget::limits(machine, 4);
        Outlook { machine, vram_limit, ram_limit, predictions, on, recognition_apart: false, left_running: Load::default(), after_stop: Load::default() }
    }

    fn measured(vram: u64, ram: u64, cpu: CpuLoad) -> Prediction {
        Prediction { load: Load { vram: vram * MIB, ram: ram * MIB }, measured: true, cpu }
    }

    #[test]
    fn each_switch_says_what_it_adds_beside_what_is_on_and_the_lines() {
        let asr = measured(1007, 168, CpuLoad::Light);
        let tts = measured(3055, 190, CpuLoad::Light);
        let unmeasured_rvc = Prediction { load: Load::default(), measured: false, cpu: CpuLoad::Heavy };
        let predictions = [measured(0, 853, CpuLoad::Medium), asr, asr, measured(0, 56, CpuLoad::Medium), tts, unmeasured_rvc];
        // Mic input and text to speech on.
        let answer = forecast(Some(&outlook([false, true, false, false, true, false], predictions)));
        assert_eq!(answer["state"], "ready");
        assert_eq!(answer["vram"], json!({ "size": 8 * GIB, "line": 4 * GIB }));
        assert_eq!(answer["ram"], json!({ "size": 32 * GIB, "line": 28 * GIB }));
        assert_eq!(answer["in_use"], json!({ "vram": (1007 + 3055) * MIB, "ram": (168 + 190) * MIB, "measured": true }));
        assert_eq!(answer["features"]["translation"],
            json!({ "on": false, "adds": { "vram": 0, "ram": 853 * MIB }, "measured": true, "cpu": "medium", "with_chat_reading": false }));
        // Listening shares Mic input's server: it adds nothing, and that is known.
        assert_eq!(answer["features"]["transcription_receive"]["adds"], json!({ "vram": 0, "ram": 0 }));
        assert_eq!(answer["features"]["transcription_receive"]["measured"], true);
        // The voice changer on the CPU is not measured: it adds nothing that is known, and says so.
        assert_eq!(answer["features"]["rvc"],
            json!({ "on": false, "adds": { "vram": 0, "ram": 0 }, "measured": false, "cpu": "heavy", "with_chat_reading": false }));
        // A switch on says so; what it adds is what it would add, as the gate reads it.
        assert_eq!(answer["features"]["tts"]["on"], true);
        // Chat reading beside switches that are on, or a switch beside chat reading that is on.
        assert_eq!(answer["features"]["ocr"]["with_chat_reading"], true);
        let reading = forecast(Some(&outlook([false, false, false, true, false, false], predictions)));
        assert_eq!(reading["features"]["translation"]["with_chat_reading"], true);
        assert_eq!(reading["features"]["ocr"]["with_chat_reading"], false, "alone, chat reading is beside nothing");
    }

    #[test]
    fn what_is_on_and_not_measured_is_said_and_unknown_sizes_are_none() {
        let unmeasured = Prediction { load: Load { vram: 3055 * MIB, ram: 0 }, measured: false, cpu: CpuLoad::Light };
        let mut machine_less = outlook([false, false, false, false, true, false], [Prediction::default(), Prediction::default(), Prediction::default(), Prediction::default(), unmeasured, Prediction::default()]);
        machine_less.machine.gpu = None;
        machine_less.vram_limit = None;
        let answer = forecast(Some(&machine_less));
        assert_eq!(answer["vram"], Value::Null, "no separate GPU");
        assert_eq!(answer["in_use"]["measured"], false);
        assert_eq!(answer["in_use"]["vram"], 3055 * MIB, "what is measured still counts");
        assert_eq!(forecast(None), json!({ "state": "measuring", "vram": null, "ram": null, "in_use": null, "features": null }));
    }

    /// What the processes a stop left running hold (#2136) is in use beside the switches on, with
    /// every switch off too; what each switch adds stays its own.
    #[test]
    fn what_a_stop_left_running_is_in_use() {
        let voicevox = measured(162, 142, CpuLoad::Light);
        let predictions = [Prediction::default(), Prediction::default(), Prediction::default(), Prediction::default(), voicevox, Prediction::default()];
        let left = Load { vram: 162 * MIB, ram: 142 * MIB };
        let answer = forecast(Some(&Outlook { left_running: left, ..outlook([false; 6], predictions) }));
        assert_eq!(answer["in_use"], json!({ "vram": 162 * MIB, "ram": 142 * MIB, "measured": true }));
        assert_eq!(answer["features"]["tts"]["adds"], json!({ "vram": 162 * MIB, "ram": 142 * MIB }));
        let on = forecast(Some(&Outlook { left_running: left, ..outlook([false, false, false, false, true, false], predictions) }));
        assert_eq!(on["in_use"], json!({ "vram": 2 * 162 * MIB, "ram": 2 * 142 * MIB, "measured": true }));
    }
}
