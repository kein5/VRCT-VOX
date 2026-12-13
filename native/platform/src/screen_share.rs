//! Sharing one window with the app through the desktop's own dialog.
//!
//! A native Wayland window (VRChat inside gamescope, or with Wine's Wayland driver) cannot be
//! read by its name: the user picks it in the desktop's dialog (the XDG ScreenCast portal), and
//! its frames then arrive over PipeWire. Chat reading and Talk AI's screen use such a shared
//! window. This is the boundary the screens that offer the button will call; the Tauri shell's
//! side of it is `src-tauri/src/portal_screencast.rs`.
//!
//! The Linux portal transport is in `portal`. The CPUI service still reports
//! "not supported" until it can select a source and start the frame helper.
//!
//! Sharing starts only on the user's request: a call to [`ScreenShareService::start`] opens the
//! desktop's dialog, so nothing calls it but the button for it (and turning chat reading on
//! where a window was shared before, with the token the desktop gave then).

/// Whether the button for sharing a window belongs on this desktop, and whether a window is
/// shared now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenShareSupport {
    pub supported: bool,
    pub active: bool,
}

/// A sharing that started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenShareStarted {
    /// What the desktop gives to share the same window again without asking: kept in the
    /// settings by the caller. `None` where the desktop gives none.
    pub restore_token: Option<String>,
}

/// Why no window is shared. Fixed names: nothing here carries a window's title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenShareError {
    /// This desktop has no way to share a window with the app.
    Unsupported,
    /// The user closed the desktop's dialog without choosing.
    Cancelled,
    /// The desktop or the frame helper failed at the named step.
    Failed(&'static str),
}

/// Why a sharing ended after it had started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenShareEnded {
    /// [`ScreenShareService::stop`] was called, or a new sharing replaced this one.
    Stopped,
    /// The shared window closed, or the desktop ended the session.
    SourceGone,
    /// The frame helper failed.
    Failed,
}

/// Receives how a request to share ended, on a thread of the service: the desktop's dialog
/// stays open for as long as the user takes.
pub type ScreenShareReply = Box<dyn FnOnce(Result<ScreenShareStarted, ScreenShareError>) + Send>;
/// Told when a running sharing ends, on a thread of the service.
pub type ScreenShareEndedHandler = std::sync::Arc<dyn Fn(ScreenShareEnded) + Send + Sync>;

/// Sharing one window with the app.
pub trait ScreenShareService: Send + Sync {
    fn support(&self) -> ScreenShareSupport;

    /// Asks the desktop to share one window. Returns at once; `reply` gets the answer. A
    /// sharing that is already running is replaced. `restore_token` asks for the window shared
    /// before, where the desktop still allows it.
    fn start(&self, restore_token: Option<String>, reply: ScreenShareReply);

    /// Ends the sharing: the frames stop and the desktop is told the session is over. Also
    /// called when the app exits, so that a window does not stay shared after it.
    fn stop(&self);

    /// Sets who is told when a running sharing ends by itself.
    fn on_ended(&self, handler: ScreenShareEndedHandler);
}

/// No sharing: the answer of every platform until the portal is implemented.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopScreenShare;

impl ScreenShareService for NoopScreenShare {
    fn support(&self) -> ScreenShareSupport {
        ScreenShareSupport::default()
    }

    fn start(&self, _restore_token: Option<String>, reply: ScreenShareReply) {
        reply(Err(ScreenShareError::Unsupported));
    }

    fn stop(&self) {}

    fn on_ended(&self, _handler: ScreenShareEndedHandler) {}
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn without_a_portal_nothing_is_offered_and_a_request_is_refused_at_once() {
        let share = NoopScreenShare;
        assert_eq!(share.support(), ScreenShareSupport { supported: false, active: false });
        let (sender, answer) = mpsc::channel();
        share.start(Some("token".to_owned()), Box::new(move |result| sender.send(result).unwrap()));
        assert_eq!(answer.try_recv(), Ok(Err(ScreenShareError::Unsupported)), "answered before start returns");
        share.stop();
        assert_eq!(share.support().active, false);
    }
}
