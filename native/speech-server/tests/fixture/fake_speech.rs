//! Stands in for the speech.cpp executable in the tests: `fake-speech serve MODEL ...`.
//! The stem of MODEL's file name picks what it does. No model, GPU or audio.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// `<MODEL>.held`: written when a mode below holds a request without answering it, so that a test
/// knows the request waits (#1342).
static HELD: OnceLock<String> = OnceLock::new();
/// The standby requests answered so far (`irodori_standby_hold`).
static STANDBY_ANSWERED: AtomicUsize = AtomicUsize::new(0);
/// How many standby requests `irodori_standby_hold` answers before it holds the next one.
const STANDBY_ANSWERS: usize = 2;

/// Reads nothing more and answers nothing: the request waits on its read until the app gives up
/// or ends this process. The connection stays open meanwhile.
fn hold(stream: TcpStream) {
    if let Some(path) = HELD.get() {
        let _ = std::fs::write(path, b"");
    }
    std::thread::sleep(Duration::from_secs(30));
    drop(stream);
}

fn stem(path: Option<&String>) -> String {
    path.and_then(|path| Path::new(path).file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, extra: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn handle(mut stream: TcpStream, mode: &str, diarization: bool) {
    let mut request = Vec::new();
    let mut block = [0u8; 65536];
    let (head_end, length) = loop {
        let Ok(read) = stream.read(&mut block) else { return };
        if read == 0 {
            return;
        }
        request.extend_from_slice(&block[..read]);
        if let Some(end) = request.windows(4).position(|four| four == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (end, length);
        }
    };
    while request.len() < head_end + 4 + length {
        let Ok(read) = stream.read(&mut block) else { return };
        if read == 0 {
            return;
        }
        request.extend_from_slice(&block[..read]);
    }
    let line = String::from_utf8_lossy(&request[..head_end]).lines().next().unwrap_or("").to_owned();
    let body = &request[head_end + 4..];
    if line.starts_with("GET ") {
        if mode == "badhealth" {
            return respond(&mut stream, "500 Internal Server Error", "text/plain", "", b"");
        }
        if line.starts_with("GET /health ") {
            return respond(&mut stream, "200 OK", "application/json", "", br#"{"status":"ok"}"#);
        }
        let mut tasks = if mode == "asr" { vec!["recognition", "detection"] } else { vec!["synthesis"] };
        if mode == "asr" && diarization {
            tasks.push("diarization");
        }
        if mode == "wrong" {
            tasks.clear();
        }
        let architecture = if mode.starts_with("irodori") { "irodori-tts" } else { "other" };
        let device = if mode == "irodori_cpu" { "CPU" } else { "Vulkan0" };
        let rows: Vec<String> = tasks
            .iter()
            .map(|task| {
                format!(r#"{{"id":"{task}","speech":{{"task":"{task}","architecture":"{architecture}","device":"{device}","options":[{{"name":"seed","type":"int"}}]}}}}"#)
            })
            .collect();
        return respond(
            &mut stream,
            "200 OK",
            "application/json",
            "",
            format!(r#"{{"data":[{}]}}"#, rows.join(",")).as_bytes(),
        );
    }
    if line.starts_with("POST /v1/audio/transcriptions ") {
        // The warm-up sends a WAVE file in a multipart body.
        let sent = body.windows(4).any(|four| four == b"RIFF");
        return respond(
            &mut stream,
            if sent { "200 OK" } else { "400 Bad Request" },
            "application/json",
            "",
            br#"{"text":""}"#,
        );
    }
    if line.starts_with("POST /v1/audio/speech ") {
        let text = String::from_utf8_lossy(body);
        // `warm_hold` holds every sentence, the warm-up's first; `irodori_standby_hold` answers
        // the warm-up and the first standby requests, then holds the next standby request.
        let standby = text.contains("あ。");
        if mode == "warm_hold"
            || (mode == "irodori_standby_hold" && standby && STANDBY_ANSWERED.fetch_add(1, Ordering::SeqCst) >= STANDBY_ANSWERS)
        {
            return hold(stream);
        }
        // The standby's one-syllable request names seed 0; no request names a voice.
        let valid = text.contains(r#""voice":"none""#) && (!text.contains("あ。") || text.contains(r#""seed":0"#));
        let pcm = [1u8, 0].repeat(480);
        return respond(
            &mut stream,
            if valid { "200 OK" } else { "400 Bad Request" },
            "audio/pcm",
            "X-Sample-Rate: 48000\r\n",
            &pcm,
        );
    }
    respond(&mut stream, "404 Not Found", "text/plain", "", b"");
}

/// A file beside this executable, for a copy of it that plays one bundled build.
fn beside(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.is_file().then_some(path)
}

/// A Vulkan build on a PC without `libvulkan.so.1`: the dynamic loader's own message and status.
fn without_loader() {
    if beside("no-loader").is_some() {
        eprintln!(
            "speech: error while loading shared libraries: libvulkan.so.1: cannot open shared object file: No such file or directory"
        );
        std::process::exit(127);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `devices [--json]` answers only for a copy with `devices.json` beside it: its rows, as
    // JSON or as the text lines speech.cpp prints. Any other copy refuses it.
    if args.get(1).map(String::as_str) == Some("devices") {
        without_loader();
        let Some(rows) = beside("devices.json").and_then(|path| std::fs::read_to_string(path).ok()) else {
            std::process::exit(2);
        };
        if args.get(2).map(String::as_str) == Some("--json") {
            println!("{rows}");
        } else {
            let value: serde_json::Value = serde_json::from_str(&rows).expect("devices.json");
            for row in value["devices"].as_array().into_iter().flatten() {
                let (name, kind, label) = (&row["name"], &row["kind"], &row["description"]);
                println!("{}    {}   {}, 8.0 GB, 7.5 GB free", name.as_str().unwrap(), kind.as_str().unwrap(), label.as_str().unwrap());
            }
        }
        return;
    }
    if args.get(1).map(String::as_str) != Some("serve") {
        std::process::exit(2);
    }
    without_loader();
    let mode = stem(args.get(2));
    if let Some(model) = args.get(2) {
        let _ = HELD.set(format!("{model}.held"));
    }
    let diarization = stem(args.get(4)) == "diarization";
    let fail = |message: &str, newline: bool| -> ! {
        eprint!("{message}{}", if newline { "\n" } else { "" });
        std::process::exit(1);
    };
    // A VAD model cut short, in the words of speech.cpp 0.11.2 to 0.18.0 (#517).
    if stem(args.get(3)) == "vad_cut" {
        fail(&format!("speech: model_file: cannot read the tensor encoder.2.weight of {}; the file is shorter than its header says", args[3]), true);
    }
    match mode.as_str() {
        "crash" => std::process::exit(1),
        "oom" => fail("speech: out_of_memory: cannot allocate /private/model.gguf on Vulkan0", true),
        "oom_ansi" => {
            fail("\x1b[31mspeech: out_of_memory: cannot allocate /private/model.gguf on Vulkan0\x1b[0m", true)
        }
        "oom_unterminated" => fail("speech: out_of_memory: cannot allocate /private/model.gguf on Vulkan0", false),
        "device" => fail("speech: device: the device Vulkan0 failed to compute a graph: /private/model.gguf", true),
        "device_option" => fail("speech: device (--device): no device is named /private/Vulkan9", true),
        // A failure with no code of its own in the app: a file speech.cpp cannot open.
        "io" => fail("speech: io: cannot open /private/model.gguf; check the path and that the file can be read", true),
        // The words of speech.cpp 0.11.2 to 0.18.0 for a model file that is not GGUF (#517).
        "unreadable" => fail(&format!("speech: model_file: cannot read {} as a GGUF file; check that it is a model file and that the download is complete", args[2]), true),
        // The words of speech.cpp 0.15.0 for a file a later release reads and for a kind of model
        // it does not run (#2006).
        "too_new" => fail(&format!("speech: model_file: {} has layout 99 of qwen3-asr, which speech.cpp 9.9.9 and later read; this is 0.15.0", args[2]), true),
        "unsupported" => fail(&format!("speech: model_file: {} is a model of future-family, which this build of speech.cpp does not run; it runs qwen3-asr, silero-vad", args[2]), true),
        "wait" => {
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        "overflow" => {
            eprint!("{}", "x".repeat(70000));
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        _ => {}
    }
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    eprintln!("    API at http://127.0.0.1:{port}/v1; Ctrl-C stops the server");
    for stream in listener.incoming().flatten() {
        let mode = mode.clone();
        std::thread::spawn(move || handle(stream, &mode, diarization));
    }
}
