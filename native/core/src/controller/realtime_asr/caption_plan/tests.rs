use super::*;
use crate::config::{Config, Environment, Platform};
use crate::controller::Services;
use astarot_test_fakes::{asr::FakeAsr, transcription_capture::FakeCapture};

#[test]
fn validation_precedes_acquisition() {
    fn reject(change: impl FnOnce(&mut Plan), reason: Failure) {
        let mut runtime = Runtime::default();
        change(&mut runtime.plan);
        assert_eq!(runtime.start(Captions, |_| panic!("opened"), |_| panic!("closed")), Err(reason));
        assert!(runtime.users.is_empty());
    }
    reject(
        |p| {
            p.dependencies.insert(SpeechCpp, Some(Recognition));
        },
        Failure::Cycle,
    );
    reject(
        |p| {
            p.inputs.insert(Mic, Some(Recognize));
        },
        Failure::Cycle,
    );
    reject(
        |p| {
            p.dependencies.remove(&SpeechCpp);
        },
        Failure::Missing,
    );
    reject(
        |p| {
            p.inputs.insert(Captions, Some(Mic));
        },
        Failure::PortMismatch,
    );
    reject(|p| p.mic_allowed = false, Failure::Denied);
    reject(|p| p.registered_revision += 1, Failure::Incompatible);
}

#[test]
fn failed_start_unwinds_only_its_own_acquisitions() {
    let mut runtime = Runtime::default();
    let mut opened = Vec::new();
    let mut closed = Vec::new();
    let failure = runtime.start(
        Captions,
        |r| {
            if r == Connect(Mic) {
                return Err(Failure::Start(Mic));
            }
            opened.push(r);
            Ok(())
        },
        |r| closed.push(r),
    );
    assert_eq!(failure, Err(Failure::Start(Mic)));
    assert_eq!(opened, [Prepare(CaptionView), Prepare(SpeechCpp), Prepare(Recognition), Connect(Captions), Connect(Recognize)]);
    assert!(closed.into_iter().eq(opened.into_iter().rev()));
    assert!(runtime.users.is_empty() && runtime.leases.is_empty());

    runtime.start(FinalText, |_| Ok(()), |_| unreachable!()).unwrap();
    let before = runtime.users.clone();
    let mut released = Vec::new();
    let failure = runtime.start(
        Captions,
        |r| match r {
            Prepare(CaptionView) => Ok(()),
            Connect(Captions) => Err(Failure::Start(Captions)),
            _ => panic!("reopened {r:?}"),
        },
        |r| released.push(r),
    );
    assert_eq!(failure, Err(Failure::Start(Captions)));
    assert_eq!(released, [Prepare(CaptionView)]);
    assert_eq!(runtime.users, before);
    let mut last = Vec::new();
    runtime.stop(FinalText, |r| last.push(r));
    assert_eq!(
        last,
        [Connect(Mic), Connect(Recognize), Connect(FinalText), Prepare(Recognition), Prepare(SpeechCpp), Prepare(TextConsumer)]
    );
    assert!(runtime.users.is_empty());
}

struct Rows(mpsc::Sender<Value>);

impl crate::dispatch::Output for Rows {
    fn answer(&self, _: u16, endpoint: Option<&str>, result: &Value) {
        if endpoint == Some("/run/realtime_caption") && matches!(result["state"].as_str(), Some("partial" | "final")) {
            let _ = self.0.send(result.clone());
        }
    }
    fn received(&self, _: &str, _: &Value) {}
    fn note(&self, _: &str) {}
}

const WAIT: Duration = Duration::from_secs(5);

fn exercise(planned: bool) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    let mic = capture.clone();
    let mut services = Services::default();
    services.transcription.capture = Arc::new(move |_| Arc::new(mic.clone()));
    let env = Environment {
        version: "0.0.0".into(),
        state_dir: dir.path().into(),
        app_dir: dir.path().join("app"),
        data_dir: dir.path().join("data"),
        platform: Platform::Linux,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".into()),
    };
    let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
    let socket = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    config.write(keys::OSC_PORT, i64::from(socket.local_addr().unwrap().port())).unwrap();
    let mut settings = RealtimeAsrSettings {
        server: RealtimeServer::External,
        base_url: asr.base(),
        model: "haas-ja".into(),
        ..Default::default()
    };
    settings.mic.language = "ja".into();
    settings.mic.follow_default = true;
    settings.mic.follow_devices = false;
    config.write(SETTINGS_KEY, settings).unwrap();
    let (tx, rows) = mpsc::channel();
    let core = Core::new(config, Arc::new(crate::log::Log::disabled()), Arc::new(Rows(tx)), services);
    let _ = crate::controller::routes(&core);
    let mut runtime = Runtime::default();
    let (send, finals) = mpsc::channel();
    if planned {
        *core.realtime().route.lock().unwrap() = Route::Planned(BTreeMap::new());
        runtime.attach(&core, None).unwrap();
        runtime.attach(&core, Some(send)).unwrap();
    } else {
        enable(&core).unwrap();
    }
    let announce = |n| {
        *asr.behaviour.text.lock().unwrap() = format!("発話{n}");
        asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    };
    announce(1);
    let mut seen = Vec::new();
    for state in ["partial", "final"] {
        let row = rows.recv_timeout(WAIT).unwrap();
        assert_eq!(row["state"], state);
        seen.push(json!([row["source"], row["state"], row["text"], row["revision"]]));
    }
    if planned {
        assert_eq!(finals.recv_timeout(WAIT).unwrap(), "発話1");
        let old = core.realtime().route.lock().unwrap().ticket().unwrap();
        runtime.detach(&core, Captions);
        assert_eq!(capture.running(Source::Mic), 1);
        announce(2);
        assert_eq!(finals.recv_timeout(WAIT).unwrap(), "発話2");
        runtime.attach(&core, None).unwrap();
        assert!(!old.publish(&json!({"state":"partial"})));
        runtime.revoke(&core, CaptionView);
        assert_eq!(runtime.attach(&core, None), Err(Failure::Missing));
        assert_eq!(capture.running(Source::Mic), 1);
        runtime.revoke(&core, SpeechCpp);
        assert!(!old.publish(&json!({"state":"final","text":"late"})));
        assert!(runtime.users.is_empty());
        assert!(matches!(finals.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
    } else {
        disconnect(&core, Connect(Mic));
    }
    assert_eq!(capture.opened().len(), 1);
    assert_eq!(capture.running(Source::Mic), 0);
    assert!(rows.try_recv().is_err());
    seen
}

#[test]
fn planned_and_existing_captions_match_and_only_the_last_user_stops_capture() {
    assert_eq!(exercise(false), exercise(true));
}
