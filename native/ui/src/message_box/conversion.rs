//! Conversion for one message field. Keep this on an input worker: starting the
//! local server and exchanging Mozc requests can block. The shipping CPUI fields
//! keep handling their own input until the keyboard is connected (ADR-020 D5).
//!
//! The caller owns the draft and selection. Only insert `committed` at the
//! caret. Draw preedit and candidates separately, and leave unconsumed keys to
//! the field. Committing a composition never sends the message.

use std::path::PathBuf;
use trimasel_conversion::{ConversionEngine, SessionHandle};
pub use trimasel_conversion::{
    ConversionState, EngineAction, EngineError, EngineResult, Key, KeyStroke,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputMethod {
    #[default]
    System,
    Trimasel,
}

/// Paths supplied by the host after verifying the pinned Mozkey bundle.
/// The profile must be private to this instance, separate from the OS IME.
pub struct Mozkey {
    pub server_dir: PathBuf,
    pub profile_dir: PathBuf,
}

#[cfg(windows)]
use trimasel_platform::windows::SingleInstanceLock;

struct DirectEngine {
    engine: Box<dyn ConversionEngine>,
    // Released after Session::drop stops the child, including on a lost request.
    #[cfg(windows)]
    _owner: Option<SingleInstanceLock>,
}

impl Mozkey {
    #[cfg(windows)]
    fn config(self) -> EngineResult<trimasel_mozc::MozcBackendConfig> {
        use trimasel_conversion::EngineFlavor;
        use trimasel_mozc::MozcBackendConfig;

        if !self.server_dir.is_absolute() || !self.profile_dir.is_absolute() {
            return Err(EngineError::Rejected(
                "Mozkey requires absolute paths".into(),
            ));
        }
        let mut config =
            MozcBackendConfig::new(EngineFlavor::Mozkey, self.server_dir, self.profile_dir);
        config.history_learning = false;
        config.zenz.enabled = false;
        Ok(config)
    }

    #[cfg(windows)]
    fn open(self) -> EngineResult<DirectEngine> {
        self.open_with_lock(SingleInstanceLock::DEFAULT_NAME)
    }

    #[cfg(windows)]
    fn open_with_lock(self, name: &str) -> EngineResult<DirectEngine> {
        let config = self.config()?;
        // Same guard as TRIMASEL run_vr. The v1 pipe reservation is separate
        // and only exists after the overlay has started conversion.
        let owner = SingleInstanceLock::acquire(name)
            .map_err(|e| EngineError::Unavailable(e.to_string()))?
            .ok_or_else(|| EngineError::Unavailable("TRIMASEL is already running".into()))?;
        Ok(DirectEngine {
            engine: Box::new(trimasel_mozc::WindowsMozcBackend::windows(config)),
            _owner: Some(owner),
        })
    }

    #[cfg(not(windows))]
    fn open(self) -> EngineResult<DirectEngine> {
        Err(EngineError::Unsupported("TRIMASEL requires Windows"))
    }
}

struct Session {
    direct: DirectEngine,
    handle: SessionHandle,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Even if the server has stopped answering, release its process group.
        let _ = self.direct.engine.delete_session(self.handle);
        self.direct.engine.stop();
    }
}

#[derive(Default)]
pub struct Conversion {
    session: Option<Session>,
    preedit: String,
}

impl Conversion {
    pub fn selected(&self) -> InputMethod {
        if self.session.is_some() {
            InputMethod::Trimasel
        } else {
            InputMethod::System
        }
    }

    /// On a switch or a failed request, recover the last composition once as
    /// editable text. A successful commit has already cleared its preedit.
    pub fn take_interrupted_text(&mut self) -> Option<String> {
        (self.session.is_none() && !self.preedit.is_empty())
            .then(|| std::mem::take(&mut self.preedit))
    }

    /// Re-selecting the active method preserves its composition. Switching back
    /// discards the session's candidates. Keep the last visible preedit as
    /// editable text in the field when switching away or reporting an error.
    pub fn select(
        &mut self,
        method: InputMethod,
        bundle: impl FnOnce() -> EngineResult<Mozkey>,
    ) -> EngineResult<()> {
        self.select_with(method, || bundle()?.open())
    }

    fn select_with(
        &mut self,
        method: InputMethod,
        open: impl FnOnce() -> EngineResult<DirectEngine>,
    ) -> EngineResult<()> {
        if method == self.selected() {
            return Ok(());
        }
        if method == InputMethod::System {
            self.session = None;
            return Ok(());
        }
        if !self.preedit.is_empty() {
            return Err(EngineError::Rejected(
                "recover interrupted input first".into(),
            ));
        }
        let mut direct = open()?;
        let engine = &mut direct.engine;
        match engine.start().and_then(|()| engine.create_session()) {
            Ok(handle) => {
                self.session = Some(Session { direct, handle });
                Ok(())
            }
            Err(error) => {
                engine.stop();
                Err(error)
            }
        }
    }

    /// None means the existing field handles the key unchanged.
    pub fn key(&mut self, key: KeyStroke) -> EngineResult<Option<ConversionState>> {
        self.request(|s| s.direct.engine.send_key(s.handle, key))
    }

    /// None means there is no update to the current composition.
    pub fn action(&mut self, action: EngineAction) -> EngineResult<Option<ConversionState>> {
        // Mozc returns an empty state for a zero resize without changing the preedit.
        if action == EngineAction::ResizeSegment(0) {
            return Ok(None);
        }
        self.request(|s| s.direct.engine.send_action(s.handle, action))
    }

    fn request(
        &mut self,
        send: impl FnOnce(&mut Session) -> EngineResult<ConversionState>,
    ) -> EngineResult<Option<ConversionState>> {
        let Some(session) = self.session.as_mut() else {
            return Ok(None);
        };
        // Never replay a possibly committed key. Let the next key go to the
        // system field, and require explicit selection before another launch.
        let result = send(session);
        match &result {
            Ok(state) => self.preedit = state.preedit.text(),
            Err(_) => self.session = None,
        }
        result.map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trimasel_conversion::{AsciiFallbackEngine, SharedEngine};

    const LETTER: KeyStroke = KeyStroke::plain(Key::Char('a'));

    fn connect(input: &mut Conversion) -> SharedEngine {
        let engine = SharedEngine::new(Box::new(AsciiFallbackEngine::new()));
        input
            .select_with(InputMethod::Trimasel, || {
                Ok(DirectEngine {
                    engine: Box::new(engine.clone()),
                    #[cfg(windows)]
                    _owner: None,
                })
            })
            .unwrap();
        engine
    }

    #[test]
    fn system_input_never_looks_for_a_bundle_or_consumes_keys() {
        let mut input = Conversion::default();
        assert_eq!(input.selected(), InputMethod::System);
        input
            .select(InputMethod::System, || panic!("unexpected lookup"))
            .unwrap();
        assert_eq!(input.key(LETTER), Ok(None));
        assert_eq!(input.action(EngineAction::Convert), Ok(None));
    }

    #[test]
    fn switch_live_without_reopening_or_leaking_sessions() {
        let mut input = Conversion::default();
        let mut observer = connect(&mut input);
        let handle = input.session.as_ref().unwrap().handle;
        input
            .select(InputMethod::Trimasel, || panic!("already selected"))
            .unwrap();
        let state = input.key(LETTER).unwrap().unwrap();
        assert!(state.consumed);
        assert_eq!(state.committed.as_deref(), Some("a"));
        assert!(
            !input
                .key(KeyStroke::plain(Key::Enter))
                .unwrap()
                .unwrap()
                .consumed
        );
        assert!(
            input
                .action(EngineAction::Revert)
                .unwrap()
                .unwrap()
                .is_idle()
        );

        input
            .select(InputMethod::System, || panic!("unexpected lookup"))
            .unwrap();
        assert_eq!(
            observer.send_key(handle, LETTER),
            Err(EngineError::UnknownSession(handle))
        );
        assert_eq!(input.key(LETTER), Ok(None));
        let mut next = connect(&mut input);
        let next_handle = input.session.as_ref().unwrap().handle;
        drop(input);
        assert_eq!(
            next.send_key(next_handle, LETTER),
            Err(EngineError::UnknownSession(next_handle))
        );
    }

    #[test]
    fn a_failed_lookup_or_lost_session_leaves_the_next_key_to_the_field() {
        let mut input = Conversion::default();
        assert_eq!(
            input.select(InputMethod::Trimasel, || Err(EngineError::Timeout)),
            Err(EngineError::Timeout)
        );
        assert_eq!(input.key(LETTER), Ok(None));
        let mut observer = connect(&mut input);
        let handle = input.session.as_ref().unwrap().handle;
        observer.delete_session(handle).unwrap();
        assert_eq!(input.key(LETTER), Err(EngineError::UnknownSession(handle)));
        assert_eq!(input.selected(), InputMethod::System);
        assert_eq!(input.key(LETTER), Ok(None));
    }

    #[test]
    fn zero_resize_preserves_uncommitted_text_across_a_switch() {
        let mut input = Conversion::default();
        connect(&mut input);
        input.preedit = "かな".into();

        let update = input.action(EngineAction::ResizeSegment(0)).unwrap();
        assert_eq!(input.selected(), InputMethod::Trimasel);
        input
            .select(InputMethod::System, || unreachable!())
            .unwrap();
        assert_eq!(input.take_interrupted_text().as_deref(), Some("かな"));
        assert_eq!(input.take_interrupted_text(), None);
        assert_eq!(update, None);
    }

    #[test]
    fn switching_or_losing_the_server_returns_only_uncommitted_text_once() {
        use trimasel_conversion::{PreeditSegment, SegmentStyle};

        for disconnect in [false, true] {
            let mut input = Conversion::default();
            connect(&mut input);
            let mut state = ConversionState {
                committed: Some("a".into()),
                ..Default::default()
            };
            state.preedit.segments.push(PreeditSegment {
                text: "かな".into(),
                reading: None,
                style: SegmentStyle::Underline,
            });
            input.request(|_| Ok(state)).unwrap();
            assert_eq!(input.take_interrupted_text(), None);
            if disconnect {
                assert_eq!(
                    input.request(|_| Err(EngineError::Timeout)),
                    Err(EngineError::Timeout)
                );
            } else {
                input
                    .select(InputMethod::System, || unreachable!())
                    .unwrap();
            }
            assert!(
                input
                    .select(InputMethod::Trimasel, || unreachable!())
                    .is_err()
            );
            assert_eq!(input.take_interrupted_text().as_deref(), Some("かな"));
            assert_eq!(input.take_interrupted_text(), None);
            connect(&mut input);
        }
    }

    #[test]
    fn unsupported_platform_or_relative_bundle_cannot_start_a_server() {
        let mut input = Conversion::default();
        let result = input.select(InputMethod::Trimasel, || {
            Ok(Mozkey {
                server_dir: "relative".into(),
                profile_dir: "profile".into(),
            })
        });
        #[cfg(windows)]
        assert!(matches!(result, Err(EngineError::Rejected(_))));
        #[cfg(not(windows))]
        assert!(matches!(result, Err(EngineError::Unsupported(_))));
        assert_eq!(input.selected(), InputMethod::System);
    }

    #[cfg(windows)]
    #[test]
    fn only_one_direct_owner_and_no_learning_or_rescoring() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = || Mozkey {
            server_dir: dir.path().join("bundle"),
            profile_dir: dir.path().join("profile"),
        };
        let config = bundle().config().unwrap();
        assert!(!config.history_learning);
        assert!(!config.zenz.enabled);
        let name = format!(r"Local\astarot-test-{}", std::process::id());
        let overlay = SingleInstanceLock::acquire(&name).unwrap().unwrap();
        assert!(matches!(
            bundle().open_with_lock(&name),
            Err(EngineError::Unavailable(_))
        ));
        drop(overlay);
        let direct = bundle().open_with_lock(&name).unwrap();
        assert!(SingleInstanceLock::acquire(&name).unwrap().is_none());
        drop(direct);
        assert!(SingleInstanceLock::acquire(&name).unwrap().is_some());
    }
}
