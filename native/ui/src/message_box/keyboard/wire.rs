//! One blocking I/O worker per keyboard. A deadline also covers partial lines
//! and blocked writes. Shutdown interrupts both through the platform clone.
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use trimasel_platform::IpcStream;

const LIMIT: usize = 1 << 20;

fn read(reader: &mut impl BufRead) -> io::Result<Value> {
    let mut line = Vec::new();
    loop {
        line.clear();
        reader
            .take((LIMIT + 2) as u64)
            .read_until(b'\n', &mut line)?;
        if line.pop() != Some(b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.len() > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if !line.is_empty() {
            let message: Value =
                serde_json::from_slice(&line).map_err(|_| io::ErrorKind::InvalidData)?;
            if message["v"] != 1 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            return Ok(message);
        }
    }
}

enum Request {
    Read,
    Write(Vec<u8>),
}

pub(super) struct Wire {
    request: Sender<Request>,
    reply: Receiver<io::Result<Value>>,
    shutdown: Box<dyn Fn() + Send>,
}

impl Wire {
    pub fn new(stream: impl IpcStream) -> io::Result<Self> {
        let closer = stream.try_clone()?;
        let (request, commands) = mpsc::channel();
        let (send, reply) = mpsc::channel();
        std::thread::Builder::new()
            .name("trimasel-v1".into())
            .spawn(move || {
                let mut reader = BufReader::new(stream);
                for command in commands {
                    let result = match command {
                        Request::Read => read(&mut reader),
                        Request::Write(bytes) => {
                            reader.get_mut().write_all(&bytes).map(|()| Value::Null)
                        }
                    };
                    if send.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            request,
            reply,
            shutdown: Box::new(move || closer.shutdown()),
        })
    }

    fn exchange(&self, request: Request, timeout: Duration) -> io::Result<Value> {
        self.request
            .send(request)
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        self.reply.recv_timeout(timeout).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut,
            mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe,
        })?
    }

    pub fn send(&self, message: Value, timeout: Duration) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(&message)?;
        if bytes.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        bytes.push(b'\n');
        self.exchange(Request::Write(bytes), timeout).map(|_| ())
    }

    pub fn receive(&self, timeout: Duration) -> io::Result<Value> {
        self.exchange(Request::Read, timeout)
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        (self.shutdown)();
    }
}

#[test]
fn only_complete_bounded_v1_frames_are_delivered() {
    let mut frame = br#"{"v":1}"#.to_vec();
    frame.resize(LIMIT, b' ');
    frame.extend_from_slice(b"\r\n");
    assert_eq!(read(&mut frame.as_slice()).unwrap()["v"], 1);
    frame.insert(0, b' ');
    assert!(read(&mut frame.as_slice()).is_err());
    assert!(read(&mut &b"{\"v\":1}"[..]).is_err());
    assert!(read(&mut &b"{\"v\":2}\n"[..]).is_err());
}
