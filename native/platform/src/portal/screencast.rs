//! One non-persistent Talk AI share. The caller owns the reader and polls it
//! on the screen worker. Dropping it releases the helper, frame and session.
use super::*;
use std::cell::RefCell;
use std::io::{BufRead, BufReader};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

const SETUP: Duration = Duration::from_secs(15);
const DIALOG: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Monitor = 1,
    Window = 2,
}

struct Target {
    node: u32,
    serial: Option<u64>,
}

fn target(mut results: Results, source: Source) -> Result<Target, Error> {
    let streams = Vec::<(u32, Results)>::try_from(results.remove("streams").ok_or(Error::Request)?)
        .map_err(|_| Error::Request)?;
    let [(node, properties)] = streams.as_slice() else {
        return Err(Error::Request);
    };
    if *node == u32::MAX
        || properties
            .get("source_type")
            .is_some_and(|kind| u32::try_from(kind).ok() != Some(source as u32))
    {
        return Err(Error::Request);
    }
    let serial = properties
        .get("pipewire-serial")
        .map(u64::try_from)
        .transpose()
        .map_err(|_| Error::Request)?;
    Ok(Target {
        node: *node,
        serial,
    })
}

fn select(
    portal: &mut Portal,
    source: Source,
    check: Check<'_>,
) -> Result<(Target, OwnedFd), Error> {
    let feature = Feature::ScreenCast;
    let properties = wait_until(
        Instant::now() + SETUP,
        check,
        portal.connection.call_method(
            Some(portal.destination()),
            DESKTOP,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(feature.interface(),),
        ),
    )?
    .map_err(feature.failure("properties"))?;
    let values: Results = properties
        .body()
        .deserialize()
        .map_err(feature.failure("properties_answer"))?;
    let flags = |name: &str| {
        values
            .get(name)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0)
    };
    if flags("AvailableSourceTypes") & source as u32 == 0 {
        return Err(Error::Unavailable);
    }
    let session = portal.create_session(Instant::now() + SETUP, check)?;
    let token = portal.token();
    let mut options = HashMap::from([
        ("handle_token", Variant::from(token.as_str())),
        ("types", Variant::from(source as u32)),
        ("multiple", Variant::from(false)),
    ]);
    if flags("AvailableCursorModes") & 1 != 0 {
        options.insert("cursor_mode", Variant::from(1u32));
    }
    portal.request(
        Instant::now() + SETUP,
        check,
        "SelectSources",
        &token,
        &(&session, options),
    )?;
    let token = portal.token();
    let options = HashMap::from([("handle_token", Variant::from(token.as_str()))]);
    let results = portal.request(
        Instant::now() + DIALOG,
        check,
        "Start",
        &token,
        &(&session, "", options),
    )?;
    let target = target(results, source)?;
    let reply = wait_until(
        Instant::now() + SETUP,
        check,
        portal.connection.call_method(
            Some(portal.destination()),
            DESKTOP,
            Some(feature.interface()),
            "OpenPipeWireRemote",
            &(&session, HashMap::<&str, Variant>::new()),
        ),
    )?
    .map_err(feature.failure("pipewire_remote"))?;
    let fd: zbus::OwnedFd = reply
        .body()
        .deserialize()
        .map_err(feature.failure("pipewire_remote_answer"))?;
    portal.identify_backends();
    check()?;
    Ok((target, fd.into()))
}

fn active(signals: &mut Signals) -> Result<(), Error> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    if std::pin::pin!(signals.next_event())
        .as_mut()
        .poll(&mut cx)
        .is_ready()
    {
        return Err(Error::Unavailable);
    }
    Ok(())
}

pub struct Capture {
    child: Child,
    directory: tempfile::TempDir,
    signals: Signals,
    _portal: Portal,
}

impl Capture {
    pub fn open(program: &Path, source: Source, stop: &AtomicBool) -> Result<Self, Error> {
        let (portal, signals) =
            Portal::open(Feature::ScreenCast, || Instant::now() + SETUP, &|| {
                running(stop)
            })?;
        Self::start(program, source, stop, portal, signals)
    }

    pub(super) fn start(
        program: &Path,
        source: Source,
        stop: &AtomicBool,
        mut portal: Portal,
        signals: Signals,
    ) -> Result<Self, Error> {
        let signals = RefCell::new(signals);
        let check = || {
            running(stop)?;
            active(&mut signals.borrow_mut())
        };
        let (target, remote) = select(&mut portal, source, &check)?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(std::env::temp_dir);
        let directory = tempfile::Builder::new()
            .prefix("astarot-talk-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(runtime)
            .map_err(|_| Error::Unavailable)?;
        let mut command = Command::new(program);
        command
            .arg(std::process::id().to_string())
            .arg(target.node.to_string())
            .arg(directory.path().join("talk-screen"))
            .arg("250")
            .stdin(Stdio::from(remote))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(serial) = target.serial {
            command.arg(serial.to_string());
        }
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        check()?;
        let child = command.spawn().map_err(|_| Error::Unavailable)?;
        let mut capture = Self {
            child,
            directory,
            signals: signals.into_inner(),
            _portal: portal,
        };
        capture.wait_streaming(stop)?;
        Ok(capture)
    }

    fn wait_streaming(&mut self, stop: &AtomicBool) -> Result<(), Error> {
        let stderr = self.child.stderr.take().ok_or(Error::Unavailable)?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("screen-capture-status".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if line == "streaming" {
                        let _ = tx.send(());
                    } else if line.starts_with("screen_capture_") {
                        break;
                    }
                }
            })
            .map_err(|_| Error::Unavailable)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            running(stop)?;
            self.check()?;
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(()) => {
                    running(stop)?;
                    return self.check();
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::Unavailable),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    pub fn frame_path(&self) -> PathBuf {
        self.directory.path().join("talk-screen")
    }

    pub fn check(&mut self) -> Result<(), Error> {
        active(&mut self.signals)?;
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            _ => Err(Error::Unavailable),
        }
    }
}

fn running(stop: &AtomicBool) -> Result<(), Error> {
    if stop.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        drop(self.child.stdout.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
