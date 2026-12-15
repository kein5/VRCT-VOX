use super::*;
use crate::portal::screencast::{Capture, Source};
use std::os::unix::{fs::PermissionsExt, net::UnixStream};
use std::path::Path;

fn answer(desktop: &Desktop, msg: Message, options: Results) -> OwnedObjectPath {
    let sender = msg
        .header()
        .sender()
        .unwrap()
        .trim_start_matches(':')
        .replace('.', "_");
    let token = <&str>::try_from(&options["handle_token"]).unwrap();
    let request = OwnedObjectPath::try_from(format!("{DESKTOP}/request/{sender}/{token}")).unwrap();
    run(desktop.service.reply(&msg.header(), &request));
    request
}

fn chooser(desktop: &mut Desktop, source: Source) -> Handles {
    let interface = Feature::ScreenCast.interface();
    let get = desktop.call("GetAll", "org.freedesktop.DBus.Properties");
    assert_eq!(get.body().deserialize::<String>().unwrap(), interface);
    let properties = HashMap::from([
        ("AvailableSourceTypes", Variant::from(3u32)),
        ("AvailableCursorModes", Variant::from(1u32)),
    ]);
    run(desktop.service.reply(&get.header(), &properties));
    let (msg, handles) = desktop.create(Feature::ScreenCast);
    run(desktop.service.reply(&msg.header(), &handles.request));
    desktop.respond(&handles, 0);

    let select = desktop.call("SelectSources", interface);
    let (session, options): (OwnedObjectPath, Results) = select.body().deserialize().unwrap();
    assert_eq!(session, handles.session);
    assert_eq!(options.len(), 4); // no restore_token or persist_mode
    assert_eq!(u32::try_from(&options["types"]).unwrap(), source as u32);
    assert!(!bool::try_from(&options["multiple"]).unwrap());
    assert_eq!(u32::try_from(&options["cursor_mode"]).unwrap(), 1);
    let request = answer(desktop, select, options);
    let selection = Handles { request, session };
    desktop.respond(&selection, 0);
    let start = desktop.call("Start", interface);
    let (session, parent, options): (OwnedObjectPath, String, Results) =
        start.body().deserialize().unwrap();
    assert!(parent.is_empty());
    assert_eq!(session, handles.session);
    assert_eq!(options.len(), 1);
    Handles {
        request: answer(desktop, start, options),
        session,
    }
}

fn streams(desktop: &Desktop, handles: &Handles, sources: &[Source], serial: Option<u64>) {
    let streams: Vec<_> = sources
        .iter()
        .map(|source| {
            let mut props =
                HashMap::from([("source_type".to_string(), Variant::from(*source as u32))]);
            if let Some(serial) = serial {
                props.insert("pipewire-serial".into(), Variant::from(serial));
            }
            (41u32, props)
        })
        .collect();
    let results = HashMap::from([
        ("streams", Variant::from(streams)),
        ("restore_token", Variant::from("never-reuse")),
    ]);
    run(desktop.service.emit_signal(
        None::<&str>,
        handles.request.as_str(),
        REQUEST,
        "Response",
        &(0u32, results),
    ));
}

#[test]
fn stop_during_selection_closes_the_request_and_ignores_late_success() {
    let mut desktop = Desktop::new();
    let (portal, signals) = desktop.open(Feature::ScreenCast);
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let task = scope.spawn(|| {
            Capture::start(
                Path::new("/missing"),
                Source::Window,
                &stop,
                portal,
                signals,
            )
        });
        let handles = chooser(&mut desktop, Source::Window);
        stop.store(true, Ordering::Release);
        desktop.close(REQUEST, &handles.request);
        streams(&desktop, &handles, &[Source::Window], None);
        desktop.close(SESSION, &handles.session);
        assert!(matches!(task.join().unwrap(), Err(Error::Cancelled)));
    });
}

#[test]
fn refusal_or_wrong_number_or_kind_never_opens_pipewire() {
    let mut desktop = Desktop::new();
    for (code, sources, expected) in [
        (1, vec![], Error::Cancelled),
        (2, vec![], Error::Request),
        (0, vec![], Error::Request),
        (0, vec![Source::Monitor], Error::Request),
        (0, vec![Source::Window; 2], Error::Request),
    ] {
        let (portal, signals) = desktop.open(Feature::ScreenCast);
        thread::scope(|scope| {
            let task = scope.spawn(|| {
                Capture::start(
                    Path::new("/missing"),
                    Source::Window,
                    &AtomicBool::new(false),
                    portal,
                    signals,
                )
            });
            let handles = chooser(&mut desktop, Source::Window);
            if code == 0 {
                streams(&desktop, &handles, &sources, None);
            } else {
                desktop.respond(&handles, code);
            }
            desktop.close(SESSION, &handles.session);
            assert_eq!(task.join().unwrap().err(), Some(expected));
        });
    }
}

#[test]
fn fresh_selection_and_private_helper_on_each_start_even_with_an_ocr_share() {
    let mut desktop = Desktop::new();
    let (mut ocr, mut events) = desktop.open(Feature::ScreenCast);
    let ocr_session = thread::scope(|scope| {
        let creating = scope.spawn(|| ocr.create_session(deadline(), &|| Ok(())));
        let (call, handles) = desktop.create(Feature::ScreenCast);
        run(desktop.service.reply(&call.header(), &handles.request));
        desktop.respond(&handles, 0);
        creating.join().unwrap().unwrap()
    });
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("helper");
    let ocr_frame = dir.path().join("screen-frame");
    std::fs::write(&ocr_frame, "ocr").unwrap();
    std::fs::write(
        &program,
        r#"#!/bin/sh
test "$1" = "$PPID" && test "$2" = 41 && test "$4" = 250 || exit 1
echo "$5" > "$3"
echo streaming >&2
read -r end
"#,
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut previous = None;
    for (source, serial) in [
        (Source::Window, Some(8589934593u64)),
        (Source::Monitor, None),
    ] {
        let (portal, signals) = desktop.open(Feature::ScreenCast);
        thread::scope(|scope| {
            let task = scope.spawn(|| {
                Capture::start(&program, source, &AtomicBool::new(false), portal, signals)
            });
            let handles = chooser(&mut desktop, source);
            assert_ne!(handles.session, ocr_session);
            streams(&desktop, &handles, &[source], serial);
            let call = desktop.call("OpenPipeWireRemote", Feature::ScreenCast.interface());
            let (session, options): (OwnedObjectPath, Results) = call.body().deserialize().unwrap();
            assert_eq!(session, handles.session);
            assert!(options.is_empty());
            let (peer, socket) = UnixStream::pair().unwrap();
            let fd = zbus::OwnedFd::from(std::os::fd::OwnedFd::from(socket));
            run(desktop.service.reply(&call.header(), &fd));
            let mut capture = task.join().unwrap().unwrap();
            capture.check().unwrap();
            let frame = capture.frame_path();
            assert_ne!(previous.as_ref(), Some(&frame));
            previous = Some(frame.clone());
            assert_eq!(
                frame
                    .parent()
                    .unwrap()
                    .metadata()
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::read_to_string(&frame).unwrap().trim(),
                serial.map(|s| s.to_string()).unwrap_or_default()
            );
            if serial.is_some() {
                run(desktop.service.emit_signal(
                    None::<&str>,
                    session.as_str(),
                    SESSION,
                    "Closed",
                    &(),
                ));
            } else {
                peer.shutdown(std::net::Shutdown::Both).unwrap();
            }
            let limit = deadline();
            while capture.check().is_ok() {
                assert!(Instant::now() < limit, "source loss went unnoticed");
                thread::yield_now();
            }
            let done = scope.spawn(move || drop(capture));
            if serial.is_none() {
                desktop.close(SESSION, &session);
            }
            done.join().unwrap();
            assert!(!frame.parent().unwrap().exists());
            assert_eq!(std::fs::read_to_string(&ocr_frame).unwrap(), "ocr");
            assert_idle(&mut events);
            assert!(events.is_current(&ocr_session));
        });
    }
    thread::scope(|scope| {
        scope.spawn(move || drop(ocr));
        desktop.close(SESSION, &ocr_session);
    });
}
