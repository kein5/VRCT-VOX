//! The message box of the control panel: type a message, send it, and be told when it is longer
//! than VRChat's chatbox shows.
//!
//! The rules are the shipping app's (`MessageInputBox.tsx`, `chatboxLength.ts`, `useMessage.ts`):
//!
//! - A message is sent with `/run/send_message_box`, only by Enter or the send button. Blank
//!   text sends nothing. While a send waits for its answer, no other is sent.
//! - With "Enter does not send" chosen in the settings, only the button sends; with the button
//!   hidden, only Enter does.
//! - The length that counts is the typed text's, in UTF-16 units, as VRChat counts it: over
//!   [`CHATBOX_MAX_LENGTH`] a notice says so. The notice does not hold the send back.
//! - With "clear the box after sending" on, the box is emptied when the message is sent.
//! - VRChat's typing indicator is shown while non-blank text is being typed, asked for at most
//!   once every two seconds, and taken away when the box is blank, left, or sent.
//!
//! One thing differs, because this screen has no conversation log yet: a message the core
//! refused is put back in the box while the box is still empty, so that it is not lost.

pub mod conversion;
pub mod keyboard;

use std::time::{Duration, Instant};

use astarot_i18n::Key;
use astarot_i18n::keys::common_error;
use serde_json::json;

use crate::core_link::{CoreLink, RequestSlot, endpoint};

/// How many characters VRChat's chatbox shows, in UTF-16 units.
pub const CHATBOX_MAX_LENGTH: usize = 144;
/// How long before the typing indicator is asked for again while typing goes on.
pub const TYPING_EVERY: Duration = Duration::from_millis(2000);

/// The length of `text` as VRChat's chatbox counts it: UTF-16 units, so a character outside the
/// basic plane counts as two.
pub fn chatbox_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Whether `text` is longer than the chatbox shows.
pub fn is_too_long(text: &str) -> bool {
    chatbox_length(text) > CHATBOX_MAX_LENGTH
}

/// How the box sends, from the settings (`SEND_MESSAGE_BUTTON_TYPE`, `AUTO_CLEAR_MESSAGE_BOX`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendRules {
    /// Whether Enter sends.
    pub enter_sends: bool,
    /// Whether the send button is drawn.
    pub show_button: bool,
    /// Whether the box is emptied when a message is sent.
    pub clear_on_send: bool,
}

/// Keep the unavailable send action legible on the panel and in Quick Chat.
pub(crate) fn send_theme(base: cpui::Theme) -> cpui::Theme {
    cpui::Theme { disabled_opacity: 0.8, ..base }
}

impl Default for SendRules {
    fn default() -> Self {
        Self { enter_sends: true, show_button: true, clear_on_send: true }
    }
}

impl SendRules {
    /// The rules of a saved `SEND_MESSAGE_BUTTON_TYPE` and `AUTO_CLEAR_MESSAGE_BOX`.
    pub fn from_settings(button_type: &str, clear_on_send: bool) -> Self {
        Self {
            enter_sends: button_type != "show_and_disable_enter_key",
            show_button: button_type != "hide",
            clear_on_send,
        }
    }
}

/// The message box over a [`CoreLink`].
#[derive(Default)]
pub struct MessageBox {
    /// What is typed. The panel's field edits it in place.
    pub text: String,
    send: RequestSlot,
    /// The message on its way, to put back if the core refuses it.
    sent: Option<String>,
    /// Whether VRChat shows the typing indicator now.
    typing: bool,
    /// When the typing indicator was last asked for. Kept when the indicator goes, so that
    /// typing again at once does not ask twice within [`TYPING_EVERY`].
    typing_asked: Option<Instant>,
    failure: Option<String>,
    /// Numbers the messages of this run, for their ids.
    count: u64,
}

impl MessageBox {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append recognized lines without taking focus, signalling typing or submitting.
    /// Only the main panel receives these, never Quick Chat.
    pub fn receive_held(&mut self, link: &CoreLink) {
        // A failed send needs the empty draft back before held lines can be appended.
        if self.is_sending() {
            return;
        }
        let held = link.take_held_mic();
        if !held.is_empty() {
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(&held);
        }
    }

    /// Whether a message waits for the core's answer.
    pub fn is_sending(&self) -> bool {
        self.send.is_pending()
    }

    /// Why the last message was not sent, in words, until the next send.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Once a frame: takes the answer to the message on its way. Says whether the core handled
    /// the message, in the frame its answer comes; none in the other frames.
    pub fn poll(&mut self, link: &CoreLink) -> Option<bool> {
        let reply = self.send.poll(link)?;
        let sent = self.sent.take();
        let handled = match &reply.outcome {
            // A core that is shutting down answers with nothing: the message was not handled.
            Ok(answer) => !answer.is_null(),
            Err(error) => {
                let code = error.error_code().map(str::to_owned).unwrap_or_else(|| reply.endpoint.clone());
                self.failure = Some(failure_words(error.status(), &code));
                false
            }
        };
        // Not lost: back in the box, unless something else was typed meanwhile.
        if !handled
            && self.text.is_empty()
            && let Some(sent) = sent
        {
            self.text = sent;
        }
        Some(handled)
    }

    /// Enter or the send button: sends what is typed. True when a message was sent. Blank text
    /// sends nothing and empties the box; while a message is on its way nothing is sent.
    pub fn submit(&mut self, link: &CoreLink, rules: SendRules) -> bool {
        if self.is_sending() || !link.is_ready() {
            return false;
        }
        self.stop_typing(link);
        if self.text.trim().is_empty() {
            self.text.clear();
            return false;
        }
        self.failure = None;
        self.count += 1;
        // Unique among the messages of every run: the time of day and this run's count.
        let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let id = format!("cpui-message-{}-{}", since_epoch.as_millis(), self.count);
        let request = json!({ "id": id, "message": self.text });
        self.send.send(link, &endpoint::run("send_message_box"), Some(&request));
        self.sent = Some(self.text.clone());
        if rules.clear_on_send {
            self.text.clear();
        }
        true
    }

    /// The text was edited: shows VRChat's typing indicator while it is not blank, asking at
    /// most once every [`TYPING_EVERY`], and takes it away once it is blank.
    pub fn edited(&mut self, link: &CoreLink, now: Instant) {
        if !link.is_ready() {
            return;
        }
        if self.text.trim().is_empty() {
            self.stop_typing(link);
        } else if self.typing_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= TYPING_EVERY) {
            self.typing_asked = Some(now);
            self.typing = true;
            link.send(&endpoint::run("typing_message_box"), None);
        }
    }

    /// The keyboard left the box: the typing indicator goes.
    pub fn left(&mut self, link: &CoreLink) {
        self.stop_typing(link);
    }

    fn stop_typing(&mut self, link: &CoreLink) {
        if std::mem::take(&mut self.typing) && link.is_ready() {
            link.send(&endpoint::run("stop_typing_message_box"), None);
        }
    }
}

/// The words for a message the core did not take, as the shipping app's notice says them: the
/// code's own words where it has some, the words of a busy core for a 423, and otherwise the
/// general ones with the code to report.
fn failure_words(status: Option<u16>, code: &str) -> String {
    if let Some(key) = Key::find(&format!("backend_errors.{code}")).filter(|key| key.variables().is_empty()) {
        return key.to_string();
    }
    if status == Some(423) {
        return common_error::REQUEST_423.to_string();
    }
    common_error::UNEXPECTED_ERROR.message().arg("code", code.to_owned()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_is_counted_in_utf16_units_as_the_chatbox_counts_it() {
        assert_eq!(chatbox_length(""), 0);
        assert_eq!(chatbox_length("abc"), 3);
        assert_eq!(chatbox_length("こんにちは"), 5);
        assert_eq!(chatbox_length("😀"), 2, "outside the basic plane: two units");
        assert_eq!(chatbox_length("e\u{301}"), 2, "a combining mark counts by itself");
    }

    #[test]
    fn the_notice_starts_one_past_144() {
        let at_limit = "あ".repeat(CHATBOX_MAX_LENGTH);
        assert!(!is_too_long(&at_limit));
        assert!(is_too_long(&format!("{at_limit}a")));
        // 72 emoji are 144 units; one more character is over.
        let emoji = "😀".repeat(72);
        assert!(!is_too_long(&emoji));
        assert!(is_too_long(&format!("{emoji}!")));
    }

    #[test]
    fn the_rules_follow_the_saved_button_type() {
        assert_eq!(SendRules::from_settings("show", true), SendRules::default());
        let no_enter = SendRules::from_settings("show_and_disable_enter_key", false);
        assert!(!no_enter.enter_sends && no_enter.show_button && !no_enter.clear_on_send);
        let hidden = SendRules::from_settings("hide", true);
        assert!(hidden.enter_sends && !hidden.show_button);
    }

    #[test]
    fn a_refusal_is_said_in_words() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(failure_words(Some(423), "/run/send_message_box"), common_error::REQUEST_423.to_string());
        let unknown = failure_words(Some(500), "/run/send_message_box");
        assert!(unknown.contains("/run/send_message_box"), "{unknown}");
    }
}
