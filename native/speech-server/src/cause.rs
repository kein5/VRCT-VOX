//! Why a server failed, for the diagnostic log (#1796).
//!
//! A run fails with one of the fixed codes of [`Code`], which its owner and the UI get. Why it
//! failed is an [`astarot_error_codes::DiagnosticCause`]: where, as one of the origins below, and
//! a fixed reason, with the OS's error number, the server's exit status or the HTTP status it
//! answered with. The run keeps the two together (`Failure`) and writes them through the
//! process-wide sink of `astarot-error-codes`, which the core points at its `error.log`, as the
//! last step of the run's thread once the failure was told, so that a slow write neither holds a
//! `close` up past its time limit nor changes its answer (`docs/spec/error-convention.md`,
//! "Causes").
//!
//! A cause never holds what the server printed. When speech.cpp printed a failure line before it
//! ended, the line's category is read against [`EngineCode`], and only the row's name leaves.

use crate::Code;

/// The bundle: a folder of another name than the app's ([`BUNDLE_FOLDERS`]) that failed its check,
/// or no folder to check.
pub(crate) const BUNDLE: &str = "speech_server.bundle";
/// The app's bundle folders, by name, and the origin of each when it fails its check: the Vulkan
/// build's `build/speechcpp` and, on Linux, the CPU build's `build/speechcpp-cpu` (`BUNDLES` in
/// `native/core/src/controller/speech.rs`). The reason is the check's ([`crate::bundle::checked_bundle`]).
pub(crate) const BUNDLE_FOLDERS: [(&str, &str); 2] =
    [("speechcpp", "speech_server.bundle.speechcpp"), ("speechcpp-cpu", "speech_server.bundle.speechcpp-cpu")];
/// The server's process and the threads that watch it: their start, the wait for the process,
/// and how it ended (its exit status, and speech.cpp's own code when it printed one).
pub(crate) const LAUNCH: &str = "speech_server.launch";
/// What the server printed: a line over the limit, or a ready line whose port is not one.
pub(crate) const OUTPUT: &str = "speech_server.output";
/// The start's deadline, and the checks once the server listens.
pub(crate) const READY: &str = "speech_server.ready";
/// The end of a run that was not seen through: the child or the standby did not end in time.
pub(crate) const CLEANUP: &str = "speech_server.cleanup";
/// The owner's hook for the end.
pub(crate) const HOOKS: &str = "speech_server.hooks";
/// The low-latency standby's requests.
pub(crate) const STANDBY: &str = "speech_server.standby";

astarot_error_codes::code_table! {
    /// speech.cpp's own code for a failure: the category of the line it prints before it ends
    /// (`speech: <category>: ...` or `speech: <category> (<option>): ...`), which is the name of
    /// its C API's status (`speech_status_name`, speech.cpp 0.11).
    pub enum EngineCode {
        Internal = "internal";
        Io = "io";
        OutOfMemory = "out_of_memory";
        Device = "device";
        ModelFile = "model_file";
        OutOfRange = "out_of_range";
        Unsupported = "unsupported";
        InvalidArgument = "invalid_argument";
    }
}

impl EngineCode {
    /// The server's code for a failure of this kind, for the three that have a next step of their
    /// own for the user; a server that fails with another ends as [`Code::SpeechServerExited`].
    /// `model_file` is a model file it cannot read, which a download again fixes (#517); what the
    /// line says of the file may make it another code ([`model_file_code`], #2006).
    pub fn code(self) -> Option<Code> {
        match self {
            EngineCode::OutOfMemory => Some(Code::SpeechServerOutOfMemory),
            EngineCode::Device => Some(Code::SpeechServerDeviceFailed),
            EngineCode::ModelFile => Some(Code::SpeechServerModelUnreadable),
            _ => None,
        }
    }

    /// speech.cpp's code in one line it printed, with colour codes removed; None for any other
    /// line. Nothing of the line but the row's name leaves.
    pub fn of_line(line: &[u8]) -> Option<EngineCode> {
        let rest = line.strip_prefix(b"speech: ")?;
        let length = rest.iter().take_while(|byte| byte.is_ascii_lowercase() || **byte == b'_').count();
        let (category, after) = rest.split_at(length);
        if !(after.starts_with(b":") || after.starts_with(b" (")) {
            return None;
        }
        EngineCode::from_wire(std::str::from_utf8(category).ok()?)
    }
}

/// The code of a `model_file` failure, from what its line says of the file (#2006). speech.cpp
/// prints the same category for a file that a later release reads, for one of a kind it does not
/// run and for a damaged one, and a download again fixes only the last:
///
/// - [`Code::SpeechServerModelTooNew`]: a later release reads the file. "<path> has layout 4 of
///   irodori-tts, which speech.cpp 0.15.0 and later read; this is 0.11.4" for a newer layout, and
///   "...; speech.cpp 0.16.0 and later read it, and this is 0.15.0" for a tensor of a type a later
///   release stores.
/// - [`Code::SpeechServerModelUnsupported`]: no model of the file's kind runs here. "<path> is a
///   model of cohere-transcribe, which this build of speech.cpp does not run; it runs ..." for a
///   family the build lacks, and "<path> is a file of llama and has no speech.layout: it was
///   written for another program, and speech.cpp reads only its own files; ..." for another
///   program's GGUF file.
/// - [`Code::SpeechServerModelUnreadable`]: any other line, as a file that is not GGUF or is cut
///   short.
///
/// These are the words of speech.cpp 0.11.4, 0.15.0, 0.16.0, 0.18.0 and 0.18.1 (`src/common/model-file.cpp` and
/// `src/api/speech.cpp`), and each ends its line. Only the end of the line is read: the path comes
/// before speech.cpp's words in every `model_file` line, so a path that holds the same words does
/// not change the code. A release that words them otherwise falls back to the last code, as every
/// `model_file` failure was told before #2006. Nothing of the line leaves but the code.
pub(crate) fn model_file_code(line: &[u8]) -> Code {
    let line = line.trim_ascii_end();
    if a_later_release_reads(line) {
        Code::SpeechServerModelTooNew
    } else if no_model_of_its_kind_runs(line) {
        Code::SpeechServerModelUnsupported
    } else {
        Code::SpeechServerModelUnreadable
    }
}

/// The line ends "speech.cpp <release> and later read; this is <release>", or "... and later read
/// it, and this is <release>", where the first release starts with a digit and neither has a space.
fn a_later_release_reads(line: &[u8]) -> bool {
    const ENDS: [&[u8]; 2] = [b" and later read; this is ", b" and later read it, and this is "];
    ENDS.into_iter().any(|end| {
        let Some(at) = last(line, end) else { return false };
        let (before, this) = (&line[..at], &line[at + end.len()..]);
        let release = before.iter().rposition(u8::is_ascii_whitespace).map_or(0, |space| space + 1);
        before[..release].ends_with(b"speech.cpp ")
            && before[release..].first().is_some_and(u8::is_ascii_digit)
            && !this.is_empty()
            && !this.iter().any(u8::is_ascii_whitespace)
    })
}

/// The line ends with the words for another program's GGUF file, or with "which this build of
/// speech.cpp does not run; it runs <family>, <family>, ...", a list of the build's families.
fn no_model_of_its_kind_runs(line: &[u8]) -> bool {
    const ANOTHER_PROGRAM: &[u8] = b"speech.cpp reads only its own files; use a model file for speech.cpp from its Hugging Face repository, or a voice file made with speech voice";
    const RUNS: &[u8] = b", which this build of speech.cpp does not run; it runs ";
    let families = |list: &[u8]| {
        list.split(|byte| *byte == b',').enumerate().all(|(index, item)| {
            let name = if index == 0 { Some(item) } else { item.strip_prefix(b" ") };
            name.is_some_and(|name| {
                !name.is_empty() && name.iter().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(byte))
            })
        })
    };
    line.ends_with(ANOTHER_PROGRAM) || last(line, RUNS).is_some_and(|at| families(&line[at + RUNS.len()..]))
}

/// Where `mark` last starts in `line`.
fn last(line: &[u8], mark: &[u8]) -> Option<usize> {
    line.windows(mark.len()).rposition(|window| window == mark)
}

/// A failed run: the code its owner is told, and why.
pub(crate) type Failure = astarot_error_codes::Failure<Code>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_code_comes_back_from_its_wire_string() {
        for &code in EngineCode::ALL {
            assert_eq!(EngineCode::from_wire(code.as_str()), Some(code), "{code}");
        }
        // speech.cpp names these two as statuses too, but never prints them as a failure.
        assert_eq!((EngineCode::from_wire("ok"), EngineCode::from_wire("cancelled")), (None, None));
    }

    #[test]
    fn a_failure_line_gives_speech_cpp_s_code_and_nothing_else_does() {
        assert_eq!(EngineCode::of_line(b"speech: io: cannot open /m/asr.gguf; check the path"), Some(EngineCode::Io));
        assert_eq!(EngineCode::of_line(b"speech: device (--device): no device"), Some(EngineCode::Device));
        assert_eq!(EngineCode::of_line(b"speech: invalid_argument (--speed): 9 is out of range"), Some(EngineCode::InvalidArgument));
        // Not a failure line: another word, the update notice, a line that only holds one.
        assert_eq!(EngineCode::of_line(b"speech: devices: x"), None);
        assert_eq!(EngineCode::of_line(b"speech: io"), None);
        assert_eq!(EngineCode::of_line(b"speech: 0.11.3 is out; run speech update to install it"), None);
        assert_eq!(EngineCode::of_line(b"speech: error while loading shared libraries: libvulkan.so.1"), None);
        assert_eq!(EngineCode::of_line(b"note speech: io: x"), None);
        assert_eq!(EngineCode::of_line(b""), None);
    }

    #[test]
    fn a_model_file_line_says_whether_a_later_release_reads_the_file_or_none_runs_its_kind() {
        let code = |line: &str| model_file_code(line.as_bytes());
        // A later release reads it (#2006): a newer layout, as 0.11.4 refuses Irodori-TTS v5, and a
        // tensor of a type a later release stores.
        assert_eq!(
            code("speech: model_file: /m/v5.gguf has layout 4 of irodori-tts, which speech.cpp 0.15.0 and later read; this is 0.11.4"),
            Code::SpeechServerModelTooNew
        );
        // As 0.15.0 refuses Irodori-TTS v5-Small-MF, whose file is in layout 5, read from 0.16.0 on.
        assert_eq!(
            code("speech: model_file: /m/v5-mf.gguf has layout 5 of irodori-tts, which speech.cpp 0.16.0 and later read; this is 0.15.0"),
            Code::SpeechServerModelTooNew
        );
        assert_eq!(
            code("speech: model_file: the tensor x of /m/a.gguf has the type q9_9, where layout 3 of qwen3-asr stores it in q8_0, f16; speech.cpp 0.16.0-rc.1 and later read it, and this is 0.15.0"),
            Code::SpeechServerModelTooNew
        );
        // 0.16.0 refuses Kanaria before reading the rest of the header. 0.18.0 recognizes
        // the family and reports a damaged file if a required key is missing.
        assert_eq!(
            code("speech: model_file: /m/k.gguf is a model of kanaria, which this build of speech.cpp does not run; it runs qwen3-tts, irodori-tts, drama3, fastconformer, qwen3-asr, cohere-transcribe, nemotron-transcribe, silero-vad, sortformer, semamba, haru"),
            Code::SpeechServerModelUnsupported
        );
        assert_eq!(
            code("speech: model_file: /m/k.gguf has no key speech.sample_rate, which layout 1 of kanaria requires; convert it again with reference/kanaria/convert.py, or download it again from its Hugging Face repository"),
            Code::SpeechServerModelUnreadable
        );
        // No model of its kind runs here: a family the build lacks, as 0.11.4 refuses Cohere
        // Transcribe 2.0, and a GGUF file of another program.
        assert_eq!(
            code("speech: model_file: /m/c.gguf is a model of cohere-transcribe, which this build of speech.cpp does not run; it runs qwen3-tts, irodori-tts"),
            Code::SpeechServerModelUnsupported
        );
        assert_eq!(
            code("speech: model_file: /m/l.gguf is a file of llama and has no speech.layout: it was written for another program, and speech.cpp reads only its own files; use a model file for speech.cpp from its Hugging Face repository, or a voice file made with speech voice"),
            Code::SpeechServerModelUnsupported
        );
        // The rest is a file it cannot read: not GGUF, cut short, a layout no release writes, a file
        // of a release before layouts, or a file of another family than the slot's.
        for line in [
            "speech: model_file: cannot read /m/a.gguf as a GGUF file; check that it is a model file and that the download is complete",
            "speech: model_file: cannot read the tensor encoder.2.weight of /m/vad.gguf; the file is shorter than its header says",
            "speech: model_file: /m/a.gguf has layout 0 of qwen3-asr, which no release of speech.cpp writes; download it again from its Hugging Face repository",
            "speech: model_file: /m/a.gguf has no speech.layout: it was written for a release of speech.cpp before 0.7.0, which this release does not read; download it again",
            "speech: model_file: /m/a.gguf is a file of qwen3-asr, where a file of silero-vad is expected",
            // Neither a release that is not a number nor the words without one say "a later release".
            "speech: model_file: /m/a.gguf has layout 9 of x, which speech.cpp later and later read; this is 0.15.0",
            "speech: model_file: /m/a.gguf and later read; this is 0.15.0",
            "speech: model_file: /m/a.gguf has layout 9 of x, which speech.cpp 9.9.9 and later read; this is",
            "",
            // A path that holds speech.cpp's words is not its words: they count only at the end of
            // the line, and the path is never there.
            "speech: model_file: cannot read /m/which speech.cpp 9.9.9 and later read; this is 0.15.0.gguf as a GGUF file; check that it is a model file and that the download is complete",
            "speech: model_file: /m/a, which this build of speech.cpp does not run; it runs x.gguf is a file of qwen3-asr, where a file of silero-vad is expected",
            "speech: model_file: cannot read /m/speech.cpp reads only its own files; use a model file for speech.cpp from its Hugging Face repository, or a voice file made with speech voice.gguf as a GGUF file",
            // A family list is names alone.
            "speech: model_file: /m/a.gguf is a model of x, which this build of speech.cpp does not run; it runs ",
            "speech: model_file: /m/a.gguf is a model of x, which this build of speech.cpp does not run; it runs qwen3-asr,, silero-vad",
        ] {
            assert_eq!(code(line), Code::SpeechServerModelUnreadable, "{line}");
        }
        // The same words in the path leave a line that ends with them as it was, and a space or a
        // carriage return after them is not part of the words.
        assert_eq!(
            code("speech: model_file: /m/speech.cpp 1 and later read; this is 2/v5.gguf has layout 4 of irodori-tts, which speech.cpp 0.15.0 and later read; this is 0.11.4 \r"),
            Code::SpeechServerModelTooNew
        );
        assert_eq!(
            code("speech: model_file: /m/c.gguf is a model of cohere-transcribe, which this build of speech.cpp does not run; it runs qwen3-tts, irodori-tts, silero-vad\n"),
            Code::SpeechServerModelUnsupported
        );
    }

    #[test]
    fn only_three_engine_codes_have_a_code_of_their_own() {
        let mapped: Vec<_> = EngineCode::ALL.iter().filter_map(|code| code.code().map(|told| (*code, told))).collect();
        assert_eq!(
            mapped,
            [
                (EngineCode::OutOfMemory, Code::SpeechServerOutOfMemory),
                (EngineCode::Device, Code::SpeechServerDeviceFailed),
                (EngineCode::ModelFile, Code::SpeechServerModelUnreadable),
            ]
        );
    }
}
