use super::*;
use std::io::{BufRead, BufReader, Write};
use trimasel_platform::IpcListener;

#[cfg(unix)]
fn pair() -> (impl IpcStream, impl IpcStream) {
    use trimasel_platform::unix::{UnixSocketListener, UnixSocketStream};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sock");
    let listener = UnixSocketListener::bind(path.to_str().unwrap()).unwrap();
    let client = UnixSocketStream::connect(listener.endpoint()).unwrap();
    (client, listener.accept().unwrap())
}

#[cfg(windows)]
fn pair() -> (impl IpcStream, impl IpcStream) {
    use trimasel_platform::windows::{NamedPipeListener, NamedPipeStream};
    static ID: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        r"\\.\pipe\astarot-test-{}-{}",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    );
    let listener = NamedPipeListener::bind(&name).unwrap();
    let client = NamedPipeStream::connect(&name, TIMEOUT).unwrap();
    (client, listener.accept().unwrap())
}

struct Peer<S>(BufReader<S>);

impl<S: IpcStream> Peer<S> {
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        let frame: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(frame["v"], 1);
        frame
    }

    fn send(&mut self, message: Value) {
        writeln!(self.0.get_mut(), "{message}").unwrap();
    }
}

fn open<'a>(
    field: &'a mut Field,
    kind: Kind,
) -> (Keyboard<'a>, Peer<impl IpcStream + use<>>, Value) {
    let (stream, server) = pair();
    let host = std::thread::spawn(move || {
        let mut peer = Peer(BufReader::new(server));
        assert_eq!(
            peer.read(),
            json!({"v":1,"type":"hello","client_name":"astarot"})
        );
        peer.0.get_mut().write_all(b"\r\n").unwrap();
        peer.send(
            json!({"v":1,"type":"welcome","protocol_version":1,"server_version":"0.1.0",
            "engine_status":"ready","capabilities":["edit_mode","submit_field"]}),
        );
        let open = peer.read();
        assert_eq!(open["type"], "open_keyboard");
        assert_eq!(open["field_id"], "field");
        peer.send(json!({"v":1,"type":"keyboard_opened","session_id":open["session_id"]}));
        (peer, open)
    });
    let keyboard = Keyboard::start(stream, "field", kind, field, TIMEOUT).unwrap();
    let (peer, open) = host.join().unwrap();
    (keyboard, peer, open)
}

fn commit(open: &Value, id: u64, text: &str, mode: &str) -> Value {
    json!({"v":1,"type":"commit","session_id":open["session_id"],"commit_id":id,
        "text":text,"edit_mode":mode,"submit_field":false})
}

#[test]
fn context_ack_refusal_and_submit_are_distinct() {
    let mut field = Field {
        text: "🐾ab後".into(),
        cursor: 3,
        selection_end: Some(1),
    };
    let (mut keyboard, mut peer, request) = open(&mut field, Kind::Chat);
    assert_eq!(request["field_hint"], "chat");
    assert_eq!(request["initial_text"], "🐾ab後");
    assert_eq!(request["cursor_pos"], 3);
    assert_eq!(request["selection_end"], 1);
    peer.send(json!({"v":1,"type":"ping","ts_ms":42}));
    assert_eq!(
        keyboard.step(|_, _| unreachable!()).unwrap(),
        Event::Waiting
    );
    assert_eq!(peer.read(), json!({"v":1,"type":"pong","ts_ms":42}));
    peer.send(commit(&request, 1, "字", "replace_selection"));
    assert_eq!(keyboard.step(|_, submit| !submit).unwrap(), Event::Accepted);
    let mut ack = json!({"v":1,"type":"commit_ack","session_id":request["session_id"],
        "commit_id":1,"accepted":true,"updated_text":"🐾字後","updated_cursor_pos":2});
    assert_eq!(peer.read(), ack);
    peer.send(commit(&request, 2, "x", "insert_at_cursor"));
    assert_eq!(keyboard.step(|_, _| false).unwrap(), Event::Refused);
    ack["commit_id"] = json!(2);
    ack["accepted"] = json!(false);
    assert_eq!(peer.read(), ack);
    let mut delete = commit(&request, 3, "🐾後", "replace_all");
    delete["cursor_pos"] = json!(1);
    peer.send(delete);
    assert_eq!(keyboard.step(|_, _| true).unwrap(), Event::Accepted);
    assert_eq!(peer.read()["updated_cursor_pos"], 1);
    let mut submit = commit(&request, 4, "", "insert_at_cursor");
    submit["submit_field"] = json!(true);
    peer.send(submit);
    assert_eq!(
        keyboard
            .step(|f, submit| submit && f.text == "🐾後")
            .unwrap(),
        Event::Accepted
    );
    assert_eq!(peer.read()["updated_text"], "🐾後");
    peer.send(
        json!({"v":1,"type":"keyboard_closed","session_id":request["session_id"],
        "reason":"submitted","has_draft":true}),
    );
    assert_eq!(
        keyboard.step(|_, _| unreachable!()).unwrap(),
        Event::Closed { has_draft: true }
    );
    assert_eq!(
        keyboard.step(|_, _| unreachable!()).unwrap_err().kind(),
        ErrorKind::NotConnected
    );
}

#[test]
fn password_context_is_masked_even_on_refusal_and_delete() {
    let mut field = Field {
        text: "ab".into(),
        cursor: 1,
        selection_end: None,
    };
    let (mut keyboard, mut peer, request) = open(&mut field, Kind::Password);
    assert_eq!(request["field_hint"], "password");
    assert_eq!(request["initial_text"], "**");
    peer.send(commit(&request, 1, "あ", "insert_at_cursor"));
    assert_eq!(
        keyboard.step(|_, _| unreachable!()).unwrap(),
        Event::Refused
    );
    assert_eq!(peer.read()["updated_text"], "**");
    peer.send(commit(&request, 2, "c", "insert_at_cursor"));
    assert_eq!(keyboard.step(|_, _| true).unwrap(), Event::Accepted);
    assert_eq!(peer.read()["updated_text"], "***");
    assert_eq!(keyboard.field().text, "acb");
    let mut delete = commit(&request, 3, "**", "replace_all");
    delete["cursor_pos"] = json!(1);
    peer.send(delete);
    assert_eq!(keyboard.step(|_, _| true).unwrap(), Event::Accepted);
    assert_eq!(peer.read()["updated_text"], "**");
    assert_eq!(keyboard.field().text, "ab");
    keyboard.close().unwrap();
    assert_eq!(
        peer.read(),
        json!({"v":1,"type":"close_keyboard","session_id":request["session_id"],"reason":"field_closed"})
    );
}

#[test]
fn disconnect_keeps_only_accepted_text_and_reopen_rejects_old_frames() {
    let mut field = Field::default();
    let (mut keyboard, mut peer, request) = open(&mut field, Kind::Chat);
    peer.send(commit(&request, 1, "a", "insert_at_cursor"));
    keyboard.step(|_, _| true).unwrap();
    assert_eq!(peer.read()["updated_text"], "a");
    peer.send(
        json!({"v":1,"type":"composition_update","session_id":request["session_id"],
        "preedit":"x","cursor":1,"segments":[],"active_segment":null}),
    );
    assert_eq!(
        keyboard.step(|_, _| unreachable!()).unwrap(),
        Event::Waiting
    );
    drop(peer);
    assert!(keyboard.step(|_, _| unreachable!()).is_err());
    drop(keyboard);
    let (mut next, mut peer, reopened) = open(&mut field, Kind::Chat);
    assert_ne!(request["session_id"], reopened["session_id"]);
    assert_eq!(reopened["initial_text"], "a");
    peer.send(commit(&request, 1, "a", "insert_at_cursor"));
    assert_eq!(
        next.step(|_, _| unreachable!()).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(next.field().text, "a");
}

#[test]
fn duplicate_commit_is_never_applied_twice() {
    let mut field = Field::default();
    let (mut keyboard, mut peer, request) = open(&mut field, Kind::Chat);
    let first = commit(&request, 1, "x", "insert_at_cursor");
    peer.send(first.clone());
    keyboard.step(|_, _| true).unwrap();
    assert_eq!(peer.read()["accepted"], true);
    peer.send(first);
    assert!(keyboard.step(|_, _| unreachable!()).is_err());
    assert_eq!(keyboard.field().text, "x");
}

#[test]
fn a_silent_peer_times_out_without_receiving_context() {
    let (stream, server) = pair();
    let mut field = Field::default();
    let error = Keyboard::start(
        stream,
        "field",
        Kind::Chat,
        &mut field,
        Duration::from_millis(100),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    let mut peer = Peer(BufReader::new(server));
    assert_eq!(peer.read()["type"], "hello");
    assert_eq!(peer.0.read_line(&mut String::new()).unwrap(), 0);
}

#[test]
fn incompatible_welcome_never_receives_field_context() {
    let (stream, server) = pair();
    let mut peer = Peer(BufReader::new(server));
    peer.send(json!({"v":1,"type":"welcome","protocol_version":2}));
    let mut field = Field {
        text: "private".into(),
        ..Field::default()
    };
    let error = Keyboard::start(stream, "field", Kind::Chat, &mut field, TIMEOUT)
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_eq!(peer.read()["type"], "hello");
    assert_eq!(peer.0.read_line(&mut String::new()).unwrap(), 0);
}

#[test]
fn refused_replacement_collapses_selection_before_the_next_insert() {
    for (cursor, end) in [(1, 3), (3, 1)] {
        let mut field = Field {
            text: "abcd".into(),
            cursor,
            selection_end: Some(end),
        };
        let (mut keyboard, mut peer, request) = open(&mut field, Kind::Chat);
        peer.send(commit(&request, 1, "X", "replace_selection"));
        assert_eq!(keyboard.step(|_, _| false).unwrap(), Event::Refused);
        let ack = peer.read();
        assert_eq!(ack["accepted"], false);
        assert_eq!(ack["updated_text"], "abcd");
        assert_eq!(ack["updated_cursor_pos"], 1);
        let refused = keyboard.field().clone();

        peer.send(commit(&request, 2, "Y", "insert_at_cursor"));
        assert_eq!(keyboard.step(|_, _| true).unwrap(), Event::Accepted);
        assert_eq!(keyboard.field().text, "aYbcd");
        let ack = peer.read();
        assert_eq!(ack["updated_text"], "aYbcd");
        assert_eq!(ack["updated_cursor_pos"], 2);
        assert_eq!(refused.text, "abcd");
        assert_eq!(refused.cursor, 1);
        assert_eq!(refused.selection_end, None);
    }
}
