//! Recorder pipeline: device selection, volume meter, energy and VAD segmentation, pause/resume,
//! queue dropping, failure handling, graceful stop with in-flight requests, and cloud recognition
//! against the shared `FakeCapture` and `FakeAsr` stand-ins.

mod common;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astarot_error_codes::UiErrorCode;
use astarot_test_fakes::asr::{FakeAsr, KEY};
use astarot_test_fakes::transcription_capture::{FakeCapture, quiet, speech};
use astarot_transcription::Transcript;
use astarot_transcription::capture::{Capture, CaptureError, CapturePlatform, OnAudio, OnError, Source, Target};
use astarot_transcription::providers::{ApiError, AsrFailed, Candidate, Endpoints, Engine, Recognizer};
use astarot_transcription::recorder::{Event, Failure, Hold, Recognize, Recorder, Settings};
use astarot_transcription::vad::{Cut, Noted, Segment, Segmenter, Segments, Vad, VadEngine};
use astarot_translation::http::loopback_only;
use common::{device, diagnostics, eventually_or};
use serde_json::json;

fn base_settings() -> Settings {
    Settings {
        threshold: 300.0,
        automatic_threshold: false,
        record_timeout: 1.0,
        phrase_timeout: 1.0,
        max_phrases: 3,
        vad: None,
        diagnostics: None,
    }
}

type EventCallback = Arc<dyn Fn(Event) + Send + Sync>;

fn event_sink() -> (EventCallback, Arc<Mutex<Vec<Event>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&events);
    let callback: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |event| {
        log.lock().unwrap().push(event);
    });
    (callback, events)
}

#[test]
fn start_picks_first_working_candidate_and_fails_when_none_open() {
    let capture = FakeCapture::new();
    let (on_event, _) = event_sink();

    // Empty candidate list -> StartFailure with Failure::OPEN.
    let err = Recorder::start(&capture, Source::Mic, &[], base_settings(), None, false, None, Arc::clone(&on_event))
        .err()
        .expect("empty candidates must fail");
    assert_eq!(err.failure, Failure::OPEN);
    assert!(!err.causes().is_empty());

    // First candidate refuses, second succeeds.
    capture.refuse("{mic-a}");
    let first = device("Mic A", Some("{mic-a}"));
    let second = device("Mic B", Some("{mic-b}"));
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[first.clone(), second.clone()],
        base_settings(),
        None,
        false,
        None,
        Arc::clone(&on_event),
    )
    .expect("second candidate should open");
    assert_eq!(recorder.device, second);
    assert!(recorder.running());
    assert!(recorder.settled());
    assert_eq!(capture.opened(), vec![(Source::Mic, "{mic-b}".to_string())]);
    assert!(recorder.stop());
    assert!(recorder.stop(), "calling stop a second time is idempotent");
    assert!(!recorder.running());

    // All candidates refuse -> StartFailure with Failure::OPEN.
    capture.refuse("{mic-b}");
    let err = Recorder::start(&capture, Source::Mic, &[first, second], base_settings(), None, false, None, on_event)
        .err()
        .expect("all refused must fail");
    assert_eq!(err.failure, Failure::OPEN);
    assert!(!err.causes().is_empty());
}

#[test]
fn volume_meter_mode_emits_energy_and_tracks_recent_level() {
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 48000, 1);
    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        base_settings(),
        None,
        true,
        None,
        on_event,
    )
    .unwrap();

    capture.hear(Source::Mic, &[speech(150), quiet(50)]);
    // Check immediately (<250 ms) so no audio sample can yet be older than LEVEL_WINDOW (500 ms).
    let started = std::time::Instant::now();
    eventually_or(
        "loud energy event",
        || events.lock().unwrap().iter().any(|e| matches!(e, Event::Energy(v) if *v >= 2000)),
        || format!("level={} events={:?}", recorder.level(), *events.lock().unwrap()),
    );
    assert!(
        started.elapsed() < Duration::from_millis(450),
        "level check must happen inside LEVEL_WINDOW"
    );
    assert!(
        recorder.level() >= 2000,
        "level must reflect recent loud block inside 500ms window, got {}",
        recorder.level()
    );
    assert!(!events.lock().unwrap().iter().any(|e| matches!(e, Event::Transcript(..) | Event::Failed(_))));

    // After LEVEL_WINDOW (500 ms) of silence, level drops back to 0.
    eventually_or(
        "level decays after 500ms window",
        || recorder.level() == 0,
        || format!("level={}", recorder.level()),
    );
    assert!(recorder.stop());
}

#[test]
fn records_speech_converts_to_mono_and_delivers_transcript_through_fake_asr() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "hello from cloud".into();
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 48000, 2);

    let endpoints = Endpoints::all_at(&asr.base());
    let recognizer = Recognizer::new(
        Engine::Compatible {
            name: "OpenAI_Whisper".into(),
            key: KEY.into(),
            base_url: endpoints.openai,
            model: "whisper-1".into(),
        },
        loopback_only(),
    );
    let candidates = vec![Candidate {
        language: "Japanese".into(),
        google: "ja-JP".into(),
        whisper: "ja".into(),
        engine: "ja".into(),
    }];
    let table = json!({
        "Japanese": { "Japan": { "Google": "ja-JP", "Whisper": "ja", "OpenAI_Whisper": "ja" } }
    });
    let seen_calls = Arc::new(Mutex::new(Vec::<(usize, u32)>::new()));
    let calls_log = Arc::clone(&seen_calls);
    let recognize: Recognize = Box::new(move |mono, rate| {
        calls_log.lock().unwrap().push((mono.len(), rate));
        recognizer.recognize(mono, rate, &candidates, -0.8, 0.6, &table)
    });

    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        base_settings(),
        Some(recognize),
        false,
        None,
        on_event,
    )
    .unwrap();

    capture.hear(Source::Mic, &[speech(400), quiet(900)]);
    eventually_or(
        "cloud transcript",
        || {
            events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, Event::Transcript(t, _, _) if t.text == "hello from cloud"))
        },
        || format!("events={:?}", *events.lock().unwrap()),
    );

    let evs = events.lock().unwrap().clone();
    // energy=false suppresses Event::Energy.
    assert!(!evs.iter().any(|e| matches!(e, Event::Energy(_))));
    let transcript = evs
        .iter()
        .find_map(|e| match e {
            Event::Transcript(t, _, _) => Some(t),
            _ => None,
        })
        .unwrap();
    assert_eq!(transcript.text, "hello from cloud");
    assert_eq!(transcript.language.as_deref(), Some("Japanese"));
    let calls = seen_calls.lock().unwrap();
    assert!(!calls.is_empty());
    assert_eq!(calls[0].1, 48000);
    assert!(calls[0].0 > 0);
    assert!(recorder.stop());
}

#[test]
fn engine_none_is_silent_and_engine_error_fails_once_with_cause() {
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 48000, 1);
    let step = Arc::new(AtomicUsize::new(0));
    let step_for_fn = Arc::clone(&step);
    let recognize: Recognize = Box::new(move |_, _| {
        let n = step_for_fn.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            Ok(None)
        } else {
            Err(AsrFailed { error: ApiError::RateLimited })
        }
    });

    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        base_settings(),
        Some(recognize),
        false,
        None,
        on_event,
    )
    .unwrap();

    // First utterance returns Ok(None): no transcript, recorder keeps running.
    capture.hear(Source::Mic, &[speech(400), quiet(900)]);
    eventually_or(
        "first recognition call",
        || step.load(Ordering::SeqCst) >= 1,
        || format!("calls={}", step.load(Ordering::SeqCst)),
    );
    assert!(recorder.running());
    assert!(events.lock().unwrap().is_empty());

    // Second utterance returns Err(RateLimited): emits Event::Failed once with cause and stops.
    capture.hear(Source::Mic, &[speech(400), quiet(900)]);
    eventually_or(
        "asr failure event",
        || events.lock().unwrap().iter().any(|e| matches!(e, Event::Failed(_))),
        || format!("events={:?}", *events.lock().unwrap()),
    );
    assert!(!recorder.running());
    let expected = Failure {
        code: UiErrorCode::AsrError,
        stage: "asr",
        cause: Some(UiErrorCode::TranscriptionApiRateLimited),
    };
    assert_eq!(Failure::asr(ApiError::RateLimited), expected);
    assert_eq!(*events.lock().unwrap(), vec![Event::Failed(expected)]);

    // Breaking device after failure does not emit a second failure.
    capture.break_device(Source::Mic);
    assert!(recorder.stop());
    assert_eq!(events.lock().unwrap().len(), 1);
}

#[test]
fn capture_error_emits_read_failure_once_and_clean_disconnect_does_not_fail() {
    let capture = FakeCapture::new();
    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        base_settings(),
        None,
        false,
        None,
        on_event,
    )
    .unwrap();

    capture.break_device(Source::Mic);
    eventually_or(
        "read failure",
        || events.lock().unwrap().contains(&Event::Failed(Failure::READ)),
        || format!("events={:?}", *events.lock().unwrap()),
    );
    assert!(!recorder.running());
    assert_eq!(*events.lock().unwrap(), vec![Event::Failed(Failure::READ)]);
    assert!(recorder.stop());

    // Clean disconnect exits listener without emitting Failed.
    let capture2 = FakeCapture::new();
    let (on_event2, events2) = event_sink();
    let mut recorder2 = Recorder::start(
        &capture2,
        Source::Mic,
        &[device("Mic", Some("{m2}"))],
        base_settings(),
        None,
        false,
        None,
        on_event2,
    )
    .unwrap();
    capture2.disconnect(Source::Mic);
    eventually_or(
        "capture thread exited",
        || capture2.running(Source::Mic) == 0,
        || format!("running={}", capture2.running(Source::Mic)),
    );
    assert!(recorder2.stop());
    assert!(!events2.lock().unwrap().iter().any(|e| matches!(e, Event::Failed(_))));
}

#[test]
fn pause_holds_back_events_while_keeping_level_and_resume_resets_utterance() {
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 48000, 1);
    let paused = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_fn = Arc::clone(&calls);
    let recognize: Recognize = Box::new(move |_, _| {
        let n = calls_fn.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Some(Transcript { text: format!("heard-{n}"), language: None, asr_ms: 1 }))
    });

    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        base_settings(),
        Some(recognize),
        true,
        Some(Hold { paused: Arc::clone(&paused), ..Hold::default() }),
        on_event,
    )
    .unwrap();

    // Let audio initialize the listener first, then pause (exercises `listener.reset()`).
    eventually_or(
        "initial energy event before pause",
        || events.lock().unwrap().iter().any(|e| matches!(e, Event::Energy(_))),
        || format!("events={:?}", *events.lock().unwrap()),
    );
    paused.store(true, Ordering::SeqCst);
    // Stall briefly to exercise `RecvTimeoutError::Timeout` in `listen`, then unstall while paused.
    capture.stall(Source::Mic, true);
    std::thread::sleep(Duration::from_millis(130));
    capture.stall(Source::Mic, false);
    events.lock().unwrap().clear();

    // While paused, audio updates `level()` but produces no Energy or Transcript events.
    capture.hear(Source::Mic, &[speech(160), quiet(300)]);
    eventually_or(
        "level rises while paused",
        || recorder.level() >= 2000,
        || format!("level={}", recorder.level()),
    );
    eventually_or(
        "level decays after paused speech",
        || recorder.level() == 0,
        || format!("level={}", recorder.level()),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(events.lock().unwrap().is_empty());

    // Resume: fresh speech is recognized cleanly.
    paused.store(false, Ordering::SeqCst);
    capture.hear(Source::Mic, &[speech(400), quiet(900)]);
    eventually_or(
        "post-resume transcript",
        || events.lock().unwrap().iter().any(|e| matches!(e, Event::Transcript(t, _, _) if t.text == "heard-1")),
        || format!("events={:?}", *events.lock().unwrap()),
    );
    assert!(events.lock().unwrap().iter().any(|e| matches!(e, Event::Energy(_))));
    assert!(recorder.stop());
}

#[test]
fn stop_within_reports_in_flight_request_and_drops_late_result() {
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 48000, 1);
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let release_rx = Mutex::new(release_rx);
    let recognize: Recognize = Box::new(move |_, _| {
        let _ = entered_tx.send(());
        let _ = release_rx.lock().unwrap().recv();
        Ok(Some(Transcript { text: "late-result".into(), language: None, asr_ms: 10 }))
    });

    let (diag, log) = diagnostics();
    let mut settings = base_settings();
    settings.diagnostics = Some(diag);

    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        settings,
        Some(recognize),
        false,
        None,
        on_event,
    )
    .unwrap();

    capture.hear(Source::Mic, &[speech(400), quiet(900)]);
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("recognizer should enter");
    assert!(!recorder.settled());

    // Stopping with a short wait returns false while the request is still in flight.
    assert!(!recorder.stop_within(Duration::from_millis(40)));
    assert!(!recorder.running());
    assert!(!recorder.settled());

    // Release the in-flight request: settled becomes true, result is dropped, diagnostics flushed.
    release_tx.send(()).unwrap();
    eventually_or(
        "recorder settles after in-flight request returns",
        || recorder.settled(),
        || format!("settled={}", recorder.settled()),
    );
    // Give the transcriber loop a moment to exit and flush if needed.
    eventually_or(
        "diagnostics flushed",
        || !log.lock().unwrap().is_empty(),
        || format!("log={:?}", *log.lock().unwrap()),
    );
    assert!(!events.lock().unwrap().iter().any(|e| matches!(e, Event::Transcript(..))));
}

#[test]
fn stop_returns_false_when_capture_fails_to_release_and_drop_stops_capture() {
    let capture = FakeCapture::new();
    capture.fail_stop(Source::Mic, true);
    let (on_event, _) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        base_settings(),
        None,
        false,
        None,
        Arc::clone(&on_event),
    )
    .unwrap();
    assert!(!recorder.stop(), "capture.stop() returned false");
    assert!(recorder.settled());

    // Dropping a Recorder without calling stop() calls `capture.request_stop()` via Recorder::drop,
    // even when the Capture's own Drop does not stop itself.
    struct ManualStopCapture {
        requested: Arc<AtomicBool>,
    }
    impl Capture for ManualStopCapture {
        fn request_stop(&self) {
            self.requested.store(true, Ordering::SeqCst);
        }
        fn stop(&mut self) -> bool {
            self.request_stop();
            true
        }
    }
    struct ErrorAfterStopPlatform {
        requested: Arc<AtomicBool>,
        error_cb: Mutex<Option<OnError>>,
    }
    impl CapturePlatform for ErrorAfterStopPlatform {
        fn open(
            &self,
            _: Source,
            _: &Target,
            _: Duration,
            _: OnAudio,
            on_error: OnError,
        ) -> Result<Box<dyn Capture>, CaptureError> {
            *self.error_cb.lock().unwrap() = Some(on_error);
            Ok(Box::new(ManualStopCapture { requested: Arc::clone(&self.requested) }))
        }
        fn endpoints(&self, _: Source) -> Result<Vec<(astarot_audio_routing::graph::Endpoint, String)>, CaptureError> {
            Ok(Vec::new())
        }
        fn default_endpoint(&self, _: Source) -> Result<astarot_audio_routing::graph::Endpoint, CaptureError> {
            Err(astarot_transcription::capture::Code::RealtimeDefaultEndpointMissing.into())
        }
    }

    let requested = Arc::new(AtomicBool::new(false));
    let platform = ErrorAfterStopPlatform {
        requested: Arc::clone(&requested),
        error_cb: Mutex::new(None),
    };
    let (on_event2, events2) = event_sink();
    {
        let _recorder = Recorder::start(
            &platform,
            Source::Mic,
            &[device("Mic", Some("{m2}"))],
            base_settings(),
            None,
            false,
            None,
            on_event2,
        )
        .unwrap();
        assert!(!requested.load(Ordering::SeqCst));
    }
    assert!(requested.load(Ordering::SeqCst), "Recorder::drop must call capture.request_stop()");
    // Firing `on_error` after the recorder has already stopped must NOT emit `Event::Failed`.
    if let Some(mut cb) = platform.error_cb.lock().unwrap().take() {
        cb(&CaptureError::Own(astarot_transcription::capture::Code::AsrCaptureStreamCreateFailed));
    }
    assert!(
        events2.lock().unwrap().is_empty(),
        "stopped recorder must ignore subsequent capture errors: {:?}",
        *events2.lock().unwrap()
    );
}

/// A deterministic scripted VAD engine for exercising the VAD path, diagnostics (`noticed`/`noted`),
/// format changes, and queue overflow in `recorder.rs`.
struct ScriptedVad {
    outputs: Arc<Mutex<VecDeque<Segments>>>,
    resets: Arc<AtomicUsize>,
    created: Arc<Mutex<Vec<(u32, usize)>>>,
}

struct ScriptedSegmenter {
    outputs: Arc<Mutex<VecDeque<Segments>>>,
    resets: Arc<AtomicUsize>,
}

impl Segmenter for ScriptedSegmenter {
    fn feed(&mut self, _samples: &[i16]) -> Segments {
        self.outputs.lock().unwrap().pop_front().unwrap_or_default()
    }

    fn reset(&mut self) {
        self.resets.fetch_add(1, Ordering::SeqCst);
    }
}

impl VadEngine for ScriptedVad {
    fn segmenter(
        &self,
        rate: u32,
        channels: usize,
        _max_speech_seconds: f64,
        _fallback: Box<dyn Segmenter>,
    ) -> Box<dyn Segmenter> {
        self.created.lock().unwrap().push((rate, channels));
        Box::new(ScriptedSegmenter {
            outputs: Arc::clone(&self.outputs),
            resets: Arc::clone(&self.resets),
        })
    }
}

#[test]
fn vad_path_records_diagnostics_drops_oldest_on_queue_full_and_handles_format_change() {
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 16000, 1);

    let outputs = Arc::new(Mutex::new(VecDeque::new()));
    let resets = Arc::new(AtomicUsize::new(0));
    let created = Arc::new(Mutex::new(Vec::new()));
    let vad = Vad(Arc::new(ScriptedVad {
        outputs: Arc::clone(&outputs),
        resets: Arc::clone(&resets),
        created: Arc::clone(&created),
    }));

    // Seed initial VAD batch: [Cut::Limit, Cut::Silence] in one batch exercises Accumulate +
    // Finalize; a standalone Cut::Limit exercises Interim; and a 16s Cut::Limit exercises
    // SafetyFinalize.
    let one_second = vec![1000i16; 16000];
    let long_chunk = vec![1000i16; 16000 * 16];
    outputs.lock().unwrap().push_back(Segments {
        energies: vec![500],
        segments: vec![
            Segment { speech: (1, 0), samples: one_second.clone(), cut: Cut::Limit },
            Segment { speech: (1, 0), samples: one_second.clone(), cut: Cut::Silence },
        ],
        noted: vec![
            Noted::Start,
            Noted::End {
                cut: Cut::Limit,
                length: Duration::from_millis(1000),
                waited: Duration::ZERO,
            },
            Noted::End {
                cut: Cut::Silence,
                length: Duration::from_millis(1000),
                waited: Duration::from_millis(300),
            },
        ],
    });
    // Push 22 silence-cut segments in one batch while recognizer is blocked so AUDIO_QUEUE (20)
    // overflows and drops oldest clips.
    let (block_entered_tx, block_entered_rx) = channel();
    let (unblock_tx, unblock_rx) = channel();
    let unblock_rx = Mutex::new(unblock_rx);
    let recognized_count = Arc::new(AtomicUsize::new(0));
    let count_fn = Arc::clone(&recognized_count);
    let recognized_samples = Arc::new(Mutex::new(Vec::<usize>::new()));
    let samples_fn = Arc::clone(&recognized_samples);
    let recognize: Recognize = Box::new(move |samples, _rate| {
        let n = count_fn.fetch_add(1, Ordering::SeqCst);
        samples_fn.lock().unwrap().push(samples.len());
        if n == 0 {
            let _ = block_entered_tx.send(());
            let _ = unblock_rx.lock().unwrap().recv();
        }
        Ok(Some(Transcript {
            text: format!("seg-{n}-{}", samples.len()),
            language: None,
            asr_ms: 1,
        }))
    });

    let (diag, log) = diagnostics();
    let settings = Settings {
        threshold: 300.0,
        automatic_threshold: false,
        record_timeout: 0.25,
        phrase_timeout: 0.25,
        max_phrases: 3,
        vad: Some(vad),
        diagnostics: Some(diag),
    };

    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        settings,
        Some(recognize),
        true,
        None,
        on_event,
    )
    .unwrap();

    block_entered_rx.recv_timeout(Duration::from_secs(5)).expect("first VAD utterance recognized");

    // While recognizer is blocked, push 22 segments so the 20-slot queue drops the oldest 2.
    let overflow_segments: Vec<Segment> = (0..22)
        .map(|i| Segment { speech: (1, 0), samples: vec![(i + 1) as i16; 1600], cut: Cut::Silence })
        .collect();
    outputs.lock().unwrap().push_back(Segments {
        energies: Vec::new(),
        segments: overflow_segments,
        noted: Vec::new(),
    });
    eventually_or(
        "overflow batch consumed by listener",
        || outputs.lock().unwrap().is_empty(),
        || format!("remaining outputs={}", outputs.lock().unwrap().len()),
    );

    let transcript_count = || {
        events.lock().unwrap().iter().filter(|e| matches!(e, Event::Transcript(..))).count()
    };

    // Unblock recognizer and wait until all 21 transcripts (1 initial + 20 queued after dropping 2)
    // have been emitted, guaranteeing sample lengths and diagnostics are recorded.
    unblock_tx.send(()).unwrap();
    eventually_or(
        "drained after overflow",
        || transcript_count() >= 21,
        || format!("transcripts={} recognized={}", transcript_count(), recognized_count.load(Ordering::SeqCst)),
    );

    // Also exercise Interim (standalone short Limit), then a second Silence cut at the SAME format
    // to verify `Phrases` kept the accumulated interim audio instead of recreating itself.
    let before_interim = transcript_count();
    outputs.lock().unwrap().push_back(Segments {
        energies: Vec::new(),
        segments: vec![Segment { speech: (1, 0), samples: one_second.clone(), cut: Cut::Limit }],
        noted: Vec::new(),
    });
    eventually_or(
        "interim transcript emitted",
        || transcript_count() > before_interim,
        || format!("transcripts={}", transcript_count()),
    );

    let before_joined = transcript_count();
    outputs.lock().unwrap().push_back(Segments {
        energies: Vec::new(),
        segments: vec![Segment { speech: (1, 0), samples: one_second, cut: Cut::Silence }],
        noted: Vec::new(),
    });
    eventually_or(
        "joined silence transcript emitted",
        || transcript_count() > before_joined,
        || format!("transcripts={}", transcript_count()),
    );
    // 16000 (prior Limit) + 16000 (Silence) + 12800 (0.8s silence padding at 16 kHz) = 44800.
    // If `Phrases` had been recreated without a format change, only 28800 samples would be sent.
    assert_eq!(
        *recognized_samples.lock().unwrap().last().unwrap(),
        44800,
        "Phrases must keep the prior Limit segment when format is unchanged"
    );

    let before_safety = transcript_count();
    outputs.lock().unwrap().push_back(Segments {
        energies: Vec::new(),
        segments: vec![Segment { speech: (1, 0), samples: long_chunk, cut: Cut::Limit }],
        noted: Vec::new(),
    });
    eventually_or(
        "safety-net finalize transcript emitted",
        || transcript_count() > before_safety,
        || format!("transcripts={}", transcript_count()),
    );

    // Change device format mid-stream (48000 Hz stereo): listener recreates segmenter.
    capture.set_format(Source::Mic, 48000, 2);
    eventually_or(
        "segmenter recreated on format change",
        || created.lock().unwrap().contains(&(48000, 2)),
        || format!("created={:?}", *created.lock().unwrap()),
    );

    assert!(recorder.stop());

    // Check diagnostics logged queue overflow, exact drop count, and exact millisecond timings.
    let lines = log.lock().unwrap().clone();
    assert!(
        lines.iter().any(|l| l.contains("audio_queue is full; dropped the oldest queued chunk")),
        "expected queue overflow line: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("[utterance-summary][mic] reason=stop")
            && l.contains("speech_start=1")
            && l.contains("speech_end=2")
            && l.contains("vad_accumulate=1")
            && l.contains("vad_interim=1")
            && l.contains("vad_finalize=22")
            && l.contains("vad_safety_finalize=1")
            && l.contains("audio_drop=2 ")
            && l.contains("segment_ms(n=2,samples=2,p50=1000.0,p95=1000.0,max=1000.0)")
            && l.contains("vad_wait_ms(n=2,samples=2,p50=0.0,p95=300.0,max=300.0)")),
        "expected exact VAD, queue drop, and timing summary: {lines:?}"
    );
    assert!(events.lock().unwrap().iter().any(|e| matches!(e, Event::Transcript(..))));
}

#[test]
fn volume_meter_mode_does_not_queue_vad_segments() {
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 16000, 1);
    let outputs = Arc::new(Mutex::new(VecDeque::new()));
    let resets = Arc::new(AtomicUsize::new(0));
    let created = Arc::new(Mutex::new(Vec::new()));
    let vad = Vad(Arc::new(ScriptedVad {
        outputs: Arc::clone(&outputs),
        resets,
        created,
    }));
    outputs.lock().unwrap().push_back(Segments {
        energies: vec![400],
        segments: (0..22).map(|_| Segment { speech: (1, 0), samples: vec![1; 160], cut: Cut::Silence }).collect(),
        noted: Vec::new(),
    });
    let (diag, log) = diagnostics();
    let settings = Settings { vad: Some(vad), diagnostics: Some(diag), ..base_settings() };
    let (on_event, events) = event_sink();
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        settings,
        None,
        true,
        None,
        on_event,
    )
    .unwrap();
    eventually_or(
        "meter energy emitted",
        || events.lock().unwrap().contains(&Event::Energy(400)),
        || format!("events={:?}", *events.lock().unwrap()),
    );
    assert!(recorder.stop());
    let lines = log.lock().unwrap().clone();
    assert!(
        !lines.iter().any(|l| l.contains("audio_queue is full") || l.contains("audio_drop=")),
        "volume-meter mode must not enqueue segments: {lines:?}"
    );
}

/// RR-02 (#1999): once the owner's delivery epoch moves, what was heard before it is neither
/// asked about nor joined to what is heard after it, and each transcript carries the epoch its
/// audio was heard in.
#[test]
fn a_revocation_drops_what_was_heard_before_it_and_transcripts_carry_their_epoch() {
    let capture = FakeCapture::new();
    capture.set_format(Source::Mic, 16000, 1);
    let outputs = Arc::new(Mutex::new(VecDeque::new()));
    let resets = Arc::new(AtomicUsize::new(0));
    let vad = Vad(Arc::new(ScriptedVad {
        outputs: Arc::clone(&outputs),
        resets: Arc::clone(&resets),
        created: Arc::new(Mutex::new(Vec::new())),
    }));
    // The VAD cuts `segments` at the next piece of audio. An empty batch after them tells when
    // the listener has queued them and looked at the epoch again.
    let cut = |segments: Vec<Segment>| {
        {
            let mut outputs = outputs.lock().unwrap();
            outputs.push_back(Segments { energies: Vec::new(), segments, noted: Vec::new() });
            outputs.push_back(Segments::default());
        }
        eventually_or(
            "the listener took what the VAD cut",
            || outputs.lock().unwrap().is_empty(),
            || format!("outputs={}", outputs.lock().unwrap().len()),
        );
    };
    let segment = |samples: usize, cut: Cut| Segment { speech: (1, 0), samples: vec![1000; samples], cut };

    // The first request holds its answer until the test lets it go.
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (answer, answered) = channel::<()>();
    let recognize: Recognize = {
        let asked = Arc::clone(&asked);
        Box::new(move |samples, _| {
            let count = {
                let mut asked = asked.lock().unwrap();
                asked.push(samples.len());
                asked.len()
            };
            if count == 1 {
                let _ = answered.recv_timeout(Duration::from_secs(10));
            }
            Ok(Some(Transcript { text: samples.len().to_string(), language: None, asr_ms: 1 }))
        })
    };
    let hold = Hold::default();
    let (on_event, events) = event_sink();
    let transcripts = || -> Vec<(String, u64)> {
        events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                Event::Transcript(transcript, heard_in, _) => Some((transcript.text.clone(), *heard_in)),
                _ => None,
            })
            .collect()
    };
    let mut recorder = Recorder::start(
        &capture,
        Source::Mic,
        &[device("Mic", Some("{m}"))],
        Settings { vad: Some(vad), ..base_settings() },
        Some(recognize),
        false,
        Some(hold.clone()),
        on_event,
    )
    .unwrap();

    // A is asked about. B is heard while A's request runs, and then delivery is revoked.
    cut(vec![segment(16000, Cut::Silence)]);
    eventually_or("A was asked about", || asked.lock().unwrap().len() == 1, || format!("asked={:?}", *asked.lock().unwrap()));
    cut(vec![segment(8000, Cut::Silence)]);
    hold.epoch.fetch_add(1, Ordering::SeqCst);
    cut(Vec::new());
    answer.send(()).unwrap();
    eventually_or("A's transcript", || transcripts().len() == 1, || format!("transcripts={:?}", transcripts()));

    // C starts an utterance after the revocation, and its interim result is asked about. Then
    // delivery is revoked again, and D ends the utterance.
    cut(vec![segment(4800, Cut::Limit)]);
    eventually_or("C's transcript", || transcripts().len() == 2, || format!("transcripts={:?}", transcripts()));
    hold.epoch.fetch_add(1, Ordering::SeqCst);
    cut(Vec::new());
    cut(vec![segment(1600, Cut::Silence)]);
    eventually_or("D's transcript", || transcripts().len() == 3, || format!("transcripts={:?}", transcripts()));
    assert!(recorder.stop());

    // Each request has 0.8 s of quiet (12800 samples) around what was heard. B (8000) is never
    // asked about, and D is not joined to C (4800 + 1600).
    assert_eq!(*asked.lock().unwrap(), [28800, 17600, 14400], "audio heard before a revocation was asked about");
    assert_eq!(
        transcripts(),
        [("28800".to_string(), 0), ("17600".to_string(), 1), ("14400".to_string(), 2)],
        "a transcript does not carry the epoch its audio was heard in"
    );
    assert_eq!(resets.load(Ordering::SeqCst), 2, "the VAD kept what it gathered across a revocation");
}
