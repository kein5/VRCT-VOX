//! Owns the bundled speech.cpp server processes: start, stop, restart and liveness. llama.cpp's
//! server for a translation LLM is hosted apart, by `astarot-llama-server` (#1349). The loopback
//! client, the start environment, the server states and the device rules both use are in
//! `astarot-server-runner` (#1478). Its own API and the core name some of them, so this crate
//! re-exports those at their old paths: [`State`], [`devices::Environment`], the device rules in
//! [`devices`] and [`settings::is_named_gpu`]. It uses the client and `command` without
//! re-exporting them.
//!
//! Codename: Sargatanas (#689; the table is in `docs/internals/project-rename.md`).
//!
//! The behaviour follows `src-python/models/speech_server/`, which this crate is to
//! replace (issue #276): the same settings file, the same states and the same fixed
//! error codes. The speech.cpp executable stays a separate process; only the layer
//! that owns it lives here.
//!
//! Nothing in this crate logs or returns what the server prints, a model path, text
//! or audio. A failure is one of the fixed codes of [`Code`] (`code.rs`), and why it happened goes
//! to the diagnostic log as fixed names and numbers only (`cause.rs`, #1796). The one exception is
//! [`check`]: a run of the command line hands its stdout (the recognized text) to the caller,
//! which compares it and drops it. [`SpeechServers::unreadable_file`] hands its owner back a
//! path of the owner's own start options (the file a failed run could not read, #517), never
//! anything the server printed.

pub mod builds;
pub mod bundle;
pub mod cause;
pub mod check;
pub mod code;
pub mod devices;
pub mod profiles;
pub mod server;
pub mod servers;
pub mod settings;
pub mod standby;
pub mod warmup;

pub use code::Code;
pub use server::{Health, Hooks, Placed, SpeechServer, Stage, State};
pub use servers::SpeechServers;
pub use profiles::{Capability, SpeechProfileSpec, WarmUp, PROFILES};
pub use settings::{Profile, StartOptions};

/// GGML can load an external backend from the environment, bypassing the bundle's pins.
fn command(binary: &std::path::Path, environment: &devices::Environment) -> std::process::Command {
    let mut command = astarot_server_runner::command(binary, environment);
    command.env_remove("GGML_BACKEND_PATH");
    command
}

#[test]
fn an_external_ggml_backend_is_not_passed_to_speech() {
    let environment = Some(vec![("GGML_BACKEND_PATH".into(), "external.dll".into())]);
    let child = command(std::path::Path::new("speech"), &environment);
    assert!(!child.get_envs().any(|(key, value)| key == "GGML_BACKEND_PATH" && value.is_some()));
}
