//! Which device a server is told to use, from what the bundled speech.cpp lists. The rules every
//! server of the app follows are in `astarot-server-runner` (#1478) and re-exported here.

use std::path::Path;
use std::time::Duration;

use astarot_ops::process::{run, Keep};
use astarot_server_runner::devices::kind;
use serde_json::Value;

use crate::command;

pub use astarot_server_runner::devices::{not_a_compute_gpu, preferred_gpu, selectable};
pub use astarot_server_runner::Environment;

/// A GPU in the text `speech devices` prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gpu {
    pub name: String,
    /// `gpu` for a separate GPU, `igpu` for an integrated one.
    pub kind: String,
    pub label: String,
}

/// The line `Vulkan0    gpu   <label>, 8.0 GB, 7.5 GB free`.
fn parse_line(line: &str) -> Option<Gpu> {
    let digits = line.strip_prefix("Vulkan")?.bytes().take(2).take_while(u8::is_ascii_digit).count();
    let (name, rest) = line.split_at(6 + digits);
    if digits == 0 || !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let kind = ["igpu", "gpu"].into_iter().find(|kind| rest.starts_with(kind))?;
    let rest = &rest[kind.len()..];
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    // The label ends at the first ", <number> GB,".
    let label_end = rest.char_indices().filter(|(at, c)| *c == ',' && *at > 0).map(|(at, _)| at).find(|at| {
        let after = &rest[at + 1..];
        let number = after.trim_start();
        let size = number.bytes().take_while(|byte| byte.is_ascii_digit() || *byte == b'.').count();
        number.len() < after.len() && size > 0 && number[size..].starts_with(" GB,")
    })?;
    Some(Gpu { name: name.to_owned(), kind: kind.to_owned(), label: rest[..label_end].to_owned() })
}

/// The GPUs in `speech devices` output; the CPU is a choice of its own.
pub fn parse_devices(text: &str) -> Vec<Gpu> {
    text.lines().filter_map(parse_line).collect()
}

/// What to pass to `--device`: a chosen Vulkan device for "auto" and "gpu", else unchanged.
///
/// "auto" stays "auto" when the PC shows no GPU, so speech.cpp uses the CPU as before. When
/// it shows only devices that cannot compute, "auto" means the CPU: speech.cpp would take
/// one of them and fail on the first request. "gpu" stays "gpu" without a usable GPU, so
/// that choice still fails with the device notice. `rows` is None when listing failed.
pub fn resolve_device(device: &str, rows: Option<&[Value]>) -> String {
    let (true, Some(rows)) = (matches!(device, "auto" | "gpu"), rows) else { return device.to_owned() };
    if let Some(chosen) = preferred_gpu(rows) {
        return chosen;
    }
    let shown = rows.iter().any(|row| kind(row).is_some());
    if device == "auto" && shown {
        "cpu".to_owned()
    } else {
        device.to_owned()
    }
}

/// The output of `speech devices [--json]`, both streams, or None on any failure.
fn run_devices(binary: &Path, environment: &Environment, json: bool) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut command = command(binary, environment);
    command.arg("devices");
    if json {
        command.arg("--json");
    }
    let output = run(command, Keep::First(1024 * 1024), Keep::First(1024 * 1024), Duration::from_secs(15)).ok()?;
    output.status.success().then_some((output.stdout.bytes, output.stderr.bytes))
}

/// The GPUs a server can be told to use, by the names the bundled speech.cpp prints.
pub fn list_gpus(binary: &Path, environment: &Environment) -> Vec<Gpu> {
    list_gpus_checked(binary, environment).unwrap_or_default()
}

/// The GPUs, or None when `speech devices` did not run to its end (a Vulkan build without its
/// loader, a crash, a time-out).
pub fn list_gpus_checked(binary: &Path, environment: &Environment) -> Option<Vec<Gpu>> {
    let (mut text, stderr) = run_devices(binary, environment, false)?;
    text.extend(stderr);
    Some(parse_devices(&String::from_utf8_lossy(&text)))
}

/// The rows of `speech devices --json`, or None when they cannot be read.
pub fn device_rows(binary: &Path, environment: &Environment) -> Option<Vec<Value>> {
    let (stdout, _) = run_devices(binary, environment, true)?;
    let value: Value = serde_json::from_slice(&stdout).ok()?;
    Some(value.get("devices").and_then(Value::as_array).cloned().unwrap_or_default())
}
