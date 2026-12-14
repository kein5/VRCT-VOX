//! `/get/data/resource_usage`: what the app uses of the PC now, for the resource readout of the
//! main window, the VR panel and the hexagram (#1924), read in the background.
//!
//! Nothing is read until a window asks, and nothing is read on a timer: each request answers the
//! latest reading at once and starts a new one when that reading is older than
//! [`super::gpu_memory::REFRESH`] (the services' `resource_usage_refresh`) and none is running, as
//! the flow panel's GPU memory is read.
//! The GPU memory is that same reading (one reading serves both); the main memory and the
//! processor time are read from the app's processes ([`crate::process_usage`]). Nothing is
//! logged.
//!
//! The answer gives each memory with the app's use by part, the memory's size, how much of it
//! every program uses now and the budget line: the size less what is left for VRChat and the
//! rest of the PC (`RESOURCE_BUDGET_DEDUCTION_GIB`), as safe mode draws it (#1925, #1971), but
//! whether safe mode is on or off. The GPU memory is that of the separate GPU with the most
//! memory, the one safe mode watches ([`largest_separate`]): none on a PC with only an integrated
//! GPU, which works in the main memory. Its `level` says, for all of it, whether the app stays
//! within the lines ([`Level`]).

use super::resource_budget::{Budget, Machine};
use super::routes::{Builder, OPEN};
use super::{Core, ok};
use crate::config::keys;
use crate::gpu_memory::{AppUsage, Gpu, largest_separate};
use crate::process_usage::{CpuShare, Reader, Sample, Unread, cpu_percent};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A memory whose whole use has reached this share of its size (19 in 20: 95%) is nearly full,
/// whoever uses it.
const NEARLY_FULL: (u128, u128) = (19, 20);

#[derive(Default)]
struct State {
    /// The latest reading and when it ended.
    latest: Option<(Instant, Sample)>,
    /// The CPU share between the reading before and the latest one.
    cpu: Option<CpuShare>,
    /// When the latest reading ended, whether or not it could read the processes.
    measured: Option<Instant>,
    error: Option<Unread>,
}

#[derive(Default)]
pub(crate) struct ResourceUsage {
    state: Arc<Mutex<State>>,
    running: Arc<AtomicBool>,
}

/// One memory as the answer gives it, in bytes: the app's use by part, the memory's size, how
/// much every program uses and the budget line. A size, a use or a line that is not known is
/// `None`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Memory {
    pub app: AppUsage,
    pub size: Option<u64>,
    pub used: Option<u64>,
    pub line: Option<u64>,
}

impl Memory {
    fn over_line(&self) -> bool {
        self.line.is_some_and(|line| self.app.total() > line)
    }

    fn nearly_full(&self) -> bool {
        let (part, whole) = NEARLY_FULL;
        match (self.used, self.size) {
            (Some(used), Some(size)) if size > 0 => u128::from(used) * whole >= u128::from(size) * part,
            _ => false,
        }
    }
}

/// How the app stands, for the colour of the readout: within the lines; over a budget line, so
/// that it may take what VRChat needs; or a memory is nearly full, whoever fills it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Within,
    OverLine,
    NearlyFull,
}

/// The level of the memories that are known; `None` when none is.
pub fn level(memories: &[&Memory]) -> Option<Level> {
    if memories.is_empty() {
        return None;
    }
    if memories.iter().any(|memory| memory.nearly_full()) {
        Some(Level::NearlyFull)
    } else if memories.iter().any(|memory| memory.over_line()) {
        Some(Level::OverLine)
    } else {
        Some(Level::Within)
    }
}

/// The parts' shares to one decimal of a percent, as the readout shows them, and still 100% at most
/// together: rounded each on its own, three shares of 33.36, 33.36 and 33.28% would add up to
/// 100.1%. While they pass 100% together, the part rounded up the most gives a tenth back. Parts
/// under 100% together are rounded as they are.
fn tenths(share: CpuShare) -> CpuShare {
    let exact = [share.speech, share.conversion, share.other].map(|percent| percent * 10.0);
    let mut rounded = exact.map(f64::round);
    while rounded.iter().sum::<f64>() > 1000.0 {
        let up = |part: usize| rounded[part] - exact[part];
        let Some(most) = (0..rounded.len()).filter(|&part| rounded[part] > 0.0).max_by(|&a, &b| up(a).total_cmp(&up(b))) else { break };
        rounded[most] -= 1.0;
    }
    let [speech, conversion, other] = rounded.map(|tenths| tenths / 10.0);
    CpuShare { speech, conversion, other }
}

impl ResourceUsage {
    /// Starts the next reading of the processes when the latest is `every` old.
    fn refresh(&self, reader: &Reader, every: Duration) {
        let due = self.state.lock().unwrap().measured.is_none_or(|at| at.elapsed() >= every);
        if !due || self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let (state, running, reader) = (self.state.clone(), self.running.clone(), reader.clone());
        let spawned = std::thread::Builder::new().name("resource-usage".into()).spawn(move || {
            let reading = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader())).unwrap_or(Err(crate::process_usage::FAILED));
            let at = Instant::now();
            {
                let mut state = state.lock().unwrap();
                match reading {
                    Ok(sample) => {
                        state.cpu = state.latest.as_ref().and_then(|(before_at, before)| cpu_percent(before, &sample, at.duration_since(*before_at)));
                        state.latest = Some((at, sample));
                        state.error = None;
                    }
                    Err(code) => {
                        *state = State { error: Some(code), ..State::default() };
                    }
                }
                state.measured = Some(at);
            }
            running.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            self.running.store(false, Ordering::SeqCst);
        }
    }

    /// The latest reading with the GPUs' (`gpus`, when their reading ended, `None` while they are
    /// not read), the budget lines drawn `deduction_gib` below each size, starting the next
    /// reading when the latest is `every` old. `state` is `measuring` until the first reading ends, then `ready`,
    /// `unsupported` or `failed`. `age_ms` is the age of the older of the two readings it shows:
    /// GPU memory read before the windows stopped asking is not passed off as new by a newer
    /// reading of the processes.
    fn answer(&self, reader: &Reader, every: Duration, gpus: Option<(Instant, &[Gpu])>, deduction_gib: i64) -> Value {
        self.refresh(reader, every);
        let state = self.state.lock().unwrap();
        let phase = match (state.measured, state.error) {
            (None, _) => "measuring",
            (Some(_), None) => "ready",
            (Some(_), Some(crate::process_usage::UNSUPPORTED)) => "unsupported",
            (Some(_), Some(_)) => "failed",
        };
        let sample = state.latest.as_ref().map(|(_, sample)| sample);
        let gpu = gpus.and_then(|(_, gpus)| largest_separate(gpus));
        let oldest = match (state.measured, gpu.and(gpus)) {
            (Some(processes), Some((gpus, _))) => Some(processes.min(gpus)),
            (processes, _) => processes,
        };
        let machine = Machine { gpu: gpu.and_then(|gpu| gpu.total), ram: sample.and_then(|sample| sample.ram_size) };
        let (vram_line, ram_line) = Budget::limits(machine, deduction_gib);
        let ram = sample.map(|sample| Memory { app: sample.ram.clone(), size: sample.ram_size, used: sample.ram_used, line: ram_line });
        let vram = gpu.map(|gpu| Memory { app: gpu.app.clone(), size: gpu.total, used: gpu.used, line: vram_line });
        let level = level(&ram.iter().chain(vram.iter()).collect::<Vec<_>>());
        let cpu = state.cpu.map(tenths);
        json!({
            "state": phase,
            "age_ms": oldest.map(|at| at.elapsed().as_millis() as u64),
            "ram": ram,
            "vram": vram.map(|memory| json!({ "gpu": gpu.map(|gpu| gpu.name.clone()), "memory": memory })),
            "cpu": cpu,
            "level": level,
        })
    }
}

impl Core {
    pub fn resource_usage(&self) -> Value {
        let services = self.services();
        let gpus = self.gpu_memory.latest_gpus(&services.gpu_memory);
        let deduction = self.config().read(keys::RESOURCE_BUDGET_DEDUCTION_GIB);
        let every = services.resource_usage_refresh;
        self.resource_usage.answer(&services.process_usage, every, gpus.as_ref().map(|(at, gpus)| (*at, gpus.as_slice())), deduction)
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.with("/get/data/resource_usage", OPEN, |core, _| ok(core.resource_usage()));
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn memory(app: u64, size: u64, used: u64, line: u64) -> Memory {
        Memory { app: AppUsage { speech: app, conversion: 0, other: 0 }, size: Some(size), used: Some(used), line: Some(line) }
    }

    #[test]
    fn the_level_is_the_worst_of_the_memories() {
        let fine = memory(2 * GIB, 8 * GIB, 5 * GIB, 4 * GIB);
        let over = memory(5 * GIB, 8 * GIB, 6 * GIB, 4 * GIB);
        let full = memory(GIB, 8 * GIB, 8 * GIB - 100, 4 * GIB);
        assert_eq!(level(&[&fine]), Some(Level::Within));
        assert_eq!(level(&[&fine, &over]), Some(Level::OverLine));
        assert_eq!(level(&[&over, &full]), Some(Level::NearlyFull), "a nearly full memory goes before the line");
        assert_eq!(level(&[]), None);
    }

    #[test]
    fn the_line_and_the_fullness_are_each_crossed_past_their_mark() {
        // At the line is within it; a byte past it is over.
        assert!(!memory(4 * GIB, 8 * GIB, 0, 4 * GIB).over_line());
        assert!(memory(4 * GIB + 1, 8 * GIB, 0, 4 * GIB).over_line());
        // 95% of 8 GiB used is nearly full; a little less is not.
        let mark = (8 * GIB * 19).div_ceil(20);
        assert!(memory(0, 8 * GIB, mark, 4 * GIB).nearly_full());
        assert!(!memory(0, 8 * GIB, mark - 1, 4 * GIB).nearly_full());
        // What is not known never colours the readout.
        let unknown = Memory { app: AppUsage { speech: 9 * GIB, conversion: 0, other: 0 }, size: None, used: None, line: None };
        assert_eq!(level(&[&unknown]), Some(Level::Within));
    }

    #[test]
    fn the_shares_to_a_tenth_stay_within_100_percent_together() {
        let share = |speech, conversion, other| CpuShare { speech, conversion, other };
        let parts = |share: CpuShare| [share.speech, share.conversion, share.other];
        // One processor over 2 s, 667.2, 667.2 and 665.6 ms: 100.1% if each were rounded alone.
        let held = tenths(share(33.36, 33.36, 33.28));
        assert!(held.total() <= 100.0 + 1e-9, "{held:?}");
        assert_eq!(parts(held).iter().filter(|&&part| part == 33.3).count(), 2, "one of the parts rounded up the most gives a tenth back: {held:?}");
        assert_eq!(parts(held).iter().filter(|&&part| part == 33.4).count(), 1, "{held:?}");
        // Under 100% together, each part is rounded as it is.
        assert_eq!(parts(tenths(share(30.0, 30.04, 29.96))), [30.0, 30.0, 30.0]);
        assert_eq!(parts(tenths(share(12.34, 0.06, 87.61))), [12.3, 0.1, 87.6]);
        // A whole 100% stays whole.
        assert_eq!(parts(tenths(share(0.0, 0.0, 100.0))), [0.0, 0.0, 100.0]);
    }
}
