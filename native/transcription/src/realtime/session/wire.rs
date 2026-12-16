//! Private app-to-child protocol. Only the child talks WebSocket. One pipe
//! per connection makes the process lifetime the mute and session boundary.
use super::{Cancel, Duration, Instant, Message, Socket, Value, base64, json, open_socket};
use std::{
    io::{self, Read, Write},
    process::Stdio,
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
};
type Error = tungstenite::Error;
type Result<T> = std::result::Result<T, Error>;
fn bad() -> Error {
    io::Error::from(io::ErrorKind::InvalidData).into()
}
const MAX: usize = super::MAX_EVENT;
pub const CHILD_ARG: &str = "--mic-caption-worker";

fn write(w: &mut impl Write, b: &[u8]) -> io::Result<()> {
    if b.is_empty() || b.len() > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    w.write_all(&(b.len() as u32).to_be_bytes())?;
    w.write_all(b)?;
    w.flush()
}
fn read(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut n = [0; 4];
    r.read_exact(&mut n)?;
    let n = u32::from_be_bytes(n) as usize;
    if !(1..=MAX).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; n];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn hello() -> Value {
    json!([1, "B", 24000, 1, "s16le"])
}
fn append(s: String) -> Message {
    Message::text(json!({"type":"input_audio_buffer.append","audio":s}).to_string())
}
fn unpack(b: &[u8], seq: u64) -> Result<String> {
    if b.len() > 2048 {
        return Err(bad());
    }
    let mut parts = b.splitn(2, |x| *x == 0);
    let head: Value = serde_json::from_slice(parts.next().unwrap()).map_err(|_| bad())?;
    let n = head[4].as_u64().ok_or_else(bad)?;
    if !(1..=480).contains(&n) || head[0] != "pcm" || head[1] != seq || !head[2].is_u64() || !head[3].is_boolean() {
        return Err(bad());
    }
    match parts.next() {
        Some(p) if head.as_array().is_some_and(|a| a.len() == 5) && p.len() == 2 * n as usize => Ok(base64(p)),
        _ => Err(bad()),
    }
}

fn receive(s: &mut Socket) -> Result<Option<String>> {
    match s.read() {
        // A literal null is reserved for a poll with no event.
        Ok(Message::Text(t)) if t.as_str() != "null" => Ok(Some(t.to_string())),
        Ok(Message::Ping(_) | Message::Pong(_)) => Ok(None),
        Err(Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(None),
        _ => Err(bad()),
    }
}
pub fn caption_address(url: &str) -> bool {
    url.strip_prefix("http://127.0.0.1:").and_then(|s| s.parse::<u16>().ok()).is_some_and(|port| port != 0)
}

/// Entry point before app initialization. No device, model or route selection.
pub fn child() -> Result<()> {
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let cfg: Value = serde_json::from_slice(&read(&mut input)?).map_err(|_| bad())?;
    let url = cfg[1].as_str().ok_or_else(bad)?;
    if cfg[0] != hello() || !caption_address(url) {
        return Err(bad());
    }
    let mut ws =
        open_socket(url, Some(cfg[2].as_str().ok_or_else(bad)?), Duration::from_secs(2), None).ok_or_else(bad)?;
    ws.get_mut().set_read_wait(Some(Duration::from_millis(10)));
    write(&mut out, hello().to_string().as_bytes())?;
    let mut seq = 0;
    let mut configured = false;
    loop {
        let b = read(&mut input)?;
        match b.as_slice() {
            b"poll" => {
                let t = receive(&mut ws)?;
                write(&mut out, t.as_deref().unwrap_or("null").as_bytes())?
            }
            b"close" => {
                let _ = ws.close(None);
                let _ = ws.flush();
                return Ok(());
            }
            _ if b.starts_with(b"{") => {
                let v: Value = serde_json::from_slice(&b).map_err(|_| bad())?;
                if v["type"] != "session.update" || configured {
                    return Err(bad());
                }
                ws.send(Message::text(v.to_string()))?;
                configured = true;
            }
            _ if !configured => return Err(bad()),
            _ => {
                seq += 1;
                let s = unpack(&b, seq)?;
                ws.send(append(s))?
            }
        }
    }
}
pub(super) struct Pipe {
    cancel: Cancel,
    // Drop kills and reaps the worker before queued audio can drain.
    _child: astarot_ops::process::OwnedChild,
    tx: SyncSender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    seq: u64,
}
impl Pipe {
    fn post(&self, b: Vec<u8>) -> Result<()> {
        self.tx.try_send(b).map_err(|_| bad())
    }
    fn answer(&self) -> Result<Vec<u8>> {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !self.cancel.is_cancelled() && Instant::now() < deadline {
            match self.rx.recv_timeout(Duration::from_millis(10)) {
                Ok(data) => return Ok(data),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            }
        }
        Err(bad())
    }
}
pub(super) enum Link {
    Direct(Box<Socket>),
    Via(Pipe),
}
impl Link {
    pub fn open(
        worker: Option<super::CaptionWorker>,
        url: &str,
        id: &str,
        wait: Duration,
        cancel: &Cancel,
    ) -> Option<Self> {
        let Some(executable) = worker else {
            return open_socket(url, Some(id), wait, Some(cancel)).map(|s| Self::Direct(Box::new(s)));
        };
        if !caption_address(url) {
            return None;
        }
        let mut command = executable().ok()?;
        command.arg(CHILD_ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let child = astarot_ops::process::OwnedChild::spawn(command).ok()?;
        let mut input = child.take_stdin()?;
        let mut out = child.take_stdout()?;
        let (tx, q) = sync_channel::<Vec<u8>>(32);
        let (res, rx) = sync_channel(2);
        let pipe = Pipe { cancel: cancel.clone(), _child: child, tx, rx, seq: 0 };
        std::thread::Builder::new()
            .spawn(move || {
                while let Ok(b) = q.recv() {
                    if write(&mut input, &b).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        std::thread::Builder::new()
            .spawn(move || {
                while let Ok(b) = read(&mut out) {
                    if res.send(b).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        pipe.post(json!([hello(), url, id]).to_string().into_bytes()).ok()?;
        if pipe.answer().ok()? != hello().to_string().as_bytes() {
            return None;
        }
        Some(Self::Via(pipe))
    }
    pub fn send(&mut self, m: Message) -> Result<()> {
        match self {
            Self::Direct(s) => s.send(m),
            Self::Via(p) => p.post(m.into_data().to_vec()),
        }
    }
    pub fn audio(&mut self, pcm: &[u8]) -> Result<()> {
        match self {
            Self::Direct(s) => s.send(append(base64(pcm))),
            Self::Via(p) => {
                p.seq += 1;
                // speech.cpp determines utterance boundaries after receiving audio.
                // Zero and false mean no client-side utterance or commit.
                let mut b = json!(["pcm", p.seq, 0, false, pcm.len() / 2]).to_string().into_bytes();
                b.push(0);
                b.extend_from_slice(pcm);
                p.post(b)
            }
        }
    }
    pub fn read(&mut self) -> Result<Message> {
        match self {
            Self::Direct(s) => s.read(),
            Self::Via(p) => {
                p.post(b"poll".to_vec())?;
                let b = p.answer()?;
                if b == b"null" {
                    return Err(io::Error::from(io::ErrorKind::WouldBlock).into());
                }
                Ok(Message::text(String::from_utf8(b).map_err(|_| bad())?))
            }
        }
    }
    pub fn streaming(&mut self) {
        if let Self::Direct(s) = self {
            s.get_mut().set_cancel(Cancel::new());
            s.get_mut().set_read_wait(Some(Duration::from_millis(10)))
        }
    }
    pub fn close(&mut self) {
        if let Self::Direct(s) = self {
            let _ = s.close(None);
            let _ = s.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_is_bounded_sequenced_and_encoded_only_after_validation() {
        for samples in 1..=480 {
            let pcm: Vec<_> = (0..samples * 2).map(|n| n as u8).collect();
            let mut b = json!(["pcm", 1, 0, false, samples]).to_string().into_bytes();
            b.push(0);
            b.extend_from_slice(&pcm);
            assert_eq!(unpack(&b, 1).unwrap(), base64(&pcm));
            assert!(unpack(&b, 2).is_err());
            b.pop();
            assert!(unpack(&b, 1).is_err());
        }
        for invalid in [0, 481, u64::MAX] {
            let b = format!("[\"pcm\",1,0,false,{invalid}]\0");
            assert!(unpack(b.as_bytes(), 1).is_err());
        }
    }

    #[test]
    fn reject_empty_oversized_truncated_and_malformed_frames() {
        for size in [0, MAX as u32 + 1, u32::MAX, 4] {
            assert!(read(&mut &size.to_be_bytes()[..]).is_err());
        }
        let mut framed = Vec::new();
        write(&mut framed, b"invalid").unwrap();
        assert_eq!(&framed[..4], &[0, 0, 0, 7]);
        assert!(unpack(&read(&mut &framed[..]).unwrap(), 1).is_err());
    }

    #[test]
    fn accepts_only_the_loopback_listener() {
        assert!(caption_address("http://127.0.0.1:8080"));
        for url in [
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:80@host",
            "http://127.0.0.1:1/x",
            "http://example.org:8080",
        ] {
            assert!(!caption_address(url));
        }
    }
}
