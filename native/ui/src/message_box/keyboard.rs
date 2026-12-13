//! TRIMASEL M5 v1 client for an input worker (ADR-020 D5). Each field gets a
//! fresh connection. Only the overlay owns conversion and uncommitted drafts.
//! Reopen explicitly after a disconnect. Never replay a commit or launch Mozc.
mod wire;

use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, ErrorKind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use trimasel_platform::IpcStream;
use wire::Wire;

const TIMEOUT: Duration = Duration::from_secs(3);
const IDLE: Duration = Duration::from_secs(30);

/// Positions count Unicode scalar values, including for a reversed selection.
#[derive(Clone, Default)]
pub struct Field {
    pub text: String,
    pub cursor: u32,
    pub selection_end: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Chat,
    Password,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Edit {
    InsertAtCursor,
    ReplaceSelection,
    ReplaceAll,
}

#[derive(Deserialize)]
struct Commit {
    commit_id: u64,
    edit_mode: Edit,
    text: String,
    cursor_pos: Option<u32>,
    submit_field: bool,
}

impl Field {
    fn range(&self) -> (u32, u32) {
        let end = self.selection_end.unwrap_or(self.cursor);
        (self.cursor.min(end), self.cursor.max(end))
    }

    fn context(&self, kind: Kind) -> String {
        match kind {
            Kind::Chat => self.text.clone(),
            Kind::Password => "*".repeat(self.text.chars().count()),
        }
    }

    fn apply(&self, commit: Commit, kind: Kind) -> Option<Self> {
        if commit.submit_field {
            return (commit.text.is_empty() && matches!(commit.edit_mode, Edit::InsertAtCursor))
                .then(|| self.clone());
        }
        let (mut start, mut end) = self.range();
        let mut insert = commit.text;
        if matches!(commit.edit_mode, Edit::ReplaceAll) {
            let pos = commit.cursor_pos?;
            if kind == Kind::Chat {
                return (pos as usize <= insert.chars().count()).then_some(Self {
                    text: insert,
                    cursor: pos,
                    selection_end: None,
                });
            }
            // Backspace/Delete echo a masked field. Apply only the deletion
            // to the real value. Never install the mask as a new password.
            if start == end {
                if pos == start {
                    end = end.checked_add(1)?;
                } else {
                    start = start.checked_sub(1)?;
                }
            }
            if pos != start
                || insert.chars().count() + (end - start) as usize != self.text.chars().count()
            {
                return None;
            }
            insert.clear();
        } else if kind == Kind::Password
            && (insert.len() != 1 || !(b' '..=b'~').contains(&insert.as_bytes()[0]))
        {
            return None;
        }
        let mut text: String = self.text.chars().take(start as usize).collect();
        text.push_str(&insert);
        let cursor = text.chars().count().try_into().ok()?;
        text.extend(self.text.chars().skip(end as usize));
        Some(Self {
            text,
            cursor,
            selection_end: None,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Waiting,
    Accepted,
    Refused,
    Closed { has_draft: bool },
}

pub struct Keyboard<'a> {
    field: &'a mut Field,
    kind: Kind,
    session: String,
    next: u64,
    wire: Option<Wire>,
}

impl<'a> Keyboard<'a> {
    /// Connect only to the current user's overlay. No fallback to direct conversion.
    pub fn open(id: &str, kind: Kind, field: &'a mut Field) -> io::Result<Self> {
        #[cfg(windows)]
        let stream = {
            use trimasel_platform::windows::{NamedPipeStream, local_protocol_endpoint};
            NamedPipeStream::connect(&local_protocol_endpoint()?, TIMEOUT)
        };
        #[cfg(unix)]
        let stream = {
            use trimasel_platform::unix::{UnixSocketStream, local_protocol_endpoint};
            UnixSocketStream::connect(&local_protocol_endpoint()?)
        };
        Self::start(stream.map_err(io::Error::other)?, id, kind, field, TIMEOUT)
    }

    fn start(
        stream: impl IpcStream,
        id: &str,
        kind: Kind,
        field: &'a mut Field,
        timeout: Duration,
    ) -> io::Result<Self> {
        static SESSION: AtomicU64 = AtomicU64::new(1);
        if !(1..=256).contains(&id.chars().count())
            || field.range().1 as usize > field.text.chars().count()
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        let session = format!(
            "{}-{}",
            std::process::id(),
            SESSION.fetch_add(1, Ordering::Relaxed)
        );
        let wire = Wire::new(stream)?;
        wire.send(
            json!({"v":1,"type":"hello","client_name":"astarot"}),
            timeout,
        )?;
        let welcome = handshake(&wire, timeout)?;
        if welcome["type"] != "welcome" || welcome["protocol_version"] != 1 {
            return Err(ErrorKind::InvalidData.into());
        }
        let hint = match kind {
            Kind::Chat => "chat",
            Kind::Password => "password",
        };
        wire.send(
            json!({"v":1,"type":"open_keyboard","session_id":session,"field_id":id,
            "field_hint":hint,"initial_text":field.context(kind),"cursor_pos":field.cursor,
            "selection_end":field.selection_end}),
            timeout,
        )?;
        let opened = handshake(&wire, timeout)?;
        if opened["type"] != "keyboard_opened" || opened["session_id"] != session {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(Self {
            field,
            kind,
            session,
            next: 1,
            wire: Some(wire),
        })
    }

    pub fn field(&self) -> &Field {
        self.field
    }

    /// Process one frame. The host decides whether to apply the proposed edit
    /// or honor an explicit submit (second argument). No implicit chat sends.
    /// On error keep the last applied field, even if its ack failed.
    pub fn step(&mut self, accept: impl FnOnce(&Field, bool) -> bool) -> io::Result<Event> {
        let wire = self.wire.take().ok_or(ErrorKind::NotConnected)?;
        let message = wire.receive(IDLE)?;
        let event = if pong(&wire, &message)? {
            Event::Waiting
        } else {
            if message["session_id"] != self.session {
                return Err(ErrorKind::InvalidData.into());
            }
            match message["type"].as_str() {
                Some("composition_update") => Event::Waiting,
                Some("keyboard_closed") => {
                    return Ok(Event::Closed {
                        has_draft: self.kind != Kind::Password && message["has_draft"] == true,
                    });
                }
                Some("commit") => {
                    let commit: Commit =
                        serde_json::from_value(message).map_err(|_| ErrorKind::InvalidData)?;
                    if commit.commit_id != self.next {
                        return Err(ErrorKind::InvalidData.into());
                    }
                    let submit = commit.submit_field;
                    let accepted = if let Some(candidate) = self.field.apply(commit, self.kind)
                        && accept(&candidate, submit)
                    {
                        *self.field = candidate;
                        true
                    } else {
                        // A v1 ack carries only a caret. TRIMASEL clears the
                        // selection even on refusal, so keep the same caret here.
                        self.field.cursor = self.field.range().0;
                        self.field.selection_end = None;
                        false
                    };
                    wire.send(json!({"v":1,"type":"commit_ack","session_id":self.session,
                        "commit_id":self.next,"accepted":accepted,"updated_text":self.field.context(self.kind),
                        "updated_cursor_pos":self.field.range().0}), TIMEOUT)?;
                    self.next += 1;
                    if accepted {
                        Event::Accepted
                    } else {
                        Event::Refused
                    }
                }
                _ => return Err(ErrorKind::InvalidData.into()),
            }
        };
        self.wire = Some(wire);
        Ok(event)
    }

    pub fn close(mut self) -> io::Result<()> {
        if let Some(wire) = self.wire.take() {
            wire.send(json!({"v":1,"type":"close_keyboard","session_id":self.session,"reason":"field_closed"}), TIMEOUT)?;
        }
        Ok(())
    }
}

fn pong(wire: &Wire, message: &Value) -> io::Result<bool> {
    if message["type"] != "ping" {
        return Ok(false);
    }
    let ts = message["ts_ms"].as_u64().ok_or(ErrorKind::InvalidData)?;
    wire.send(json!({"v":1,"type":"pong","ts_ms":ts}), TIMEOUT)?;
    Ok(true)
}

fn handshake(wire: &Wire, timeout: Duration) -> io::Result<Value> {
    let deadline = Instant::now() + timeout;
    loop {
        let message = wire.receive(
            deadline
                .checked_duration_since(Instant::now())
                .ok_or(ErrorKind::TimedOut)?,
        )?;
        if !pong(wire, &message)? {
            return Ok(message);
        }
    }
}

#[cfg(test)]
mod tests;
