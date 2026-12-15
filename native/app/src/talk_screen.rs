//! Adapt the desktop chooser to the core's screen worker.
use crate::startup_log;
use astarot_core::controller::{
    Services,
    talk_ai::{BgrImage, ScreenReader, SharedWindowCapture},
};
use astarot_error_codes::UiErrorCode;
use astarot_platform::hotkey_x11::{HotkeySession, this_hotkey_session};
use astarot_platform::portal::{
    Error,
    screencast::{Capture, Source},
};
use std::path::Path;
use std::sync::Arc;

pub fn install(services: Services, app_dir: &Path) -> Services {
    for_session(services, app_dir, this_hotkey_session())
}

fn for_session(mut services: Services, app_dir: &Path, session: HotkeySession) -> Services {
    if session == HotkeySession::WaylandPortal {
        let native = services.talk_ai.screen;
        let app_dir = app_dir.to_owned();
        services.talk_ai.screen = Arc::new(move |source, stop| {
            let (kind, error) = match source {
                "window" => (Source::Window, UiErrorCode::TalkWindowUnavailable),
                "monitor" => (Source::Monitor, UiErrorCode::TalkMonitorUnavailable),
                _ => return native(source, stop),
            };
            let error = error.as_str();
            let helper = astarot_core::resources::locate(&app_dir, "build/astarot-screen-capture");
            if !helper.is_file() {
                startup_log::line("Talk AI: screen capture helper missing");
                return Err(error);
            }
            let capture = Capture::open(&helper, kind, stop)
                .map_err(|reason| selection_error(reason, error))?;
            let reader = SharedWindowCapture::new(Some(capture.frame_path()));
            Ok(Box::new(Screen {
                capture,
                reader,
                error,
            }))
        });
    }
    services
}

fn selection_error(reason: Error, unavailable: &'static str) -> &'static str {
    match reason {
        Error::Cancelled => {
            startup_log::line("Talk AI: screen selection cancelled");
            return UiErrorCode::TalkScreenCancelled.as_str();
        }
        Error::Timeout => startup_log::line("Talk AI: screen selection timed out"),
        _ => startup_log::line("Talk AI: screen capture unavailable"),
    }
    unavailable
}

struct Screen {
    capture: Capture,
    reader: SharedWindowCapture,
    error: &'static str,
}

impl ScreenReader for Screen {
    fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
        self.capture.check().map_err(|_| self.error)?;
        let frame = read_frame(&mut self.reader).map_err(|_| self.error)?;
        self.capture.check().map_err(|_| self.error)?;
        Ok(frame)
    }
}

fn read_frame(reader: &mut SharedWindowCapture) -> Result<Option<BgrImage>, ()> {
    let frame = reader.capture().map_err(|_| ())?;
    // An unchanged picture stays valid until the writer or its file goes away.
    reader.is_active().then_some(frame).ok_or(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_platform::hotkey_x11::hotkey_session;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn cancelling_the_picker_is_distinct_from_capture_failure() {
        for source in [UiErrorCode::TalkWindowUnavailable, UiErrorCode::TalkMonitorUnavailable] {
            assert_eq!(selection_error(Error::Cancelled, source.as_str()), "talk_screen_cancelled");
            for reason in [Error::Timeout, Error::Unavailable, Error::Request] {
                assert_eq!(selection_error(reason, source.as_str()), source.as_str());
            }
        }
    }

    #[test]
    fn only_wayland_windows_and_monitors_leave_the_native_factory() {
        let dir = tempfile::tempdir().unwrap();
        let mut services = Services::default();
        services.talk_ai.screen = Arc::new(|_, _| Err("native"));
        let stop = AtomicBool::new(false);
        let services = for_session(services, dir.path(), HotkeySession::X11);
        for source in ["monitor", "window", "vr"] {
            assert_eq!(
                (services.talk_ai.screen)(source, &stop).err(),
                Some("native")
            );
        }
        let services = for_session(services, dir.path(), hotkey_session(None, true, true));
        let screen = services.talk_ai.screen;
        assert_eq!(screen("vr", &stop).err(), Some("native"));
        assert_eq!(
            screen("window", &stop).err(),
            Some("talk_window_unavailable")
        );
        assert_eq!(
            screen("monitor", &stop).err(),
            Some("talk_monitor_unavailable")
        );
    }

    #[test]
    fn unchanged_pixels_stay_valid_until_the_share_ends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("talk-screen");
        let mut reader = SharedWindowCapture::new(Some(path.clone()));
        let mut bytes = vec![0u8; 64];
        bytes[..8].copy_from_slice(b"ASTRSCR1");
        bytes[20..24].copy_from_slice(&std::process::id().to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        assert!(read_frame(&mut reader).unwrap().is_none());
        bytes[8] = 2;
        bytes[24] = 1;
        bytes[28] = 1;
        bytes[32] = 4;
        bytes[36] = 2;
        bytes.extend([1, 2, 3, 255]);
        std::fs::write(&path, &bytes).unwrap();
        for _ in 0..2 {
            assert_eq!(read_frame(&mut reader).unwrap().unwrap().data, [3, 2, 1]);
        }
        bytes[16..24].fill(0);
        std::fs::write(&path, &bytes).unwrap();
        assert!(read_frame(&mut reader).is_err());
        std::fs::remove_file(path).unwrap();
        assert!(read_frame(&mut reader).is_err());
    }
}
