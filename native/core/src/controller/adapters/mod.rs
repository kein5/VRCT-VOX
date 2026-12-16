//! The external adapters wired to their endpoints: OSC and OSCQuery towards VRChat, the
//! WebSocket server, the OBS browser source and the clipboard switch (`native/adapters`).
//!
//! The endpoints keep the rules of [`src-python/controller.py`] and the parts of [`model.py`] they
//! call: the same checks, error codes and `data` to roll back to, the same order of stopping
//! and restarting the servers, and the same notices at start-up. The clipboard switch is a
//! plain setting ([`mod@super::routes`]); the copy and paste run with the message pipeline.
//!
//! - [`osc`]: the destination, typing, the switch to VRChat, VRChat's presence, mic mute sync
//!   and the `/run/enable_osc_query` notifications.
//! - [`servers`]: the WebSocket server, its token and certificate, and the OBS page.
//!
//! What reaches the network goes through [`Osc`] (replaceable in [`super::AdapterPorts`]) and the
//! servers of the adapters crate, which listen on the address the user chose. Log lines are
//! fixed strings: no text, token, path or address goes into the log.
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py

mod osc;
mod servers;

use super::Core;
use super::routes::Builder;
use crate::config::Config;
use crate::dispatch::Output;
use serde_json::Value;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use astarot_adapters::osc::{AVATAR_PARAMETERS, OscArg, OscError, OscHandler, Target};
use crate::config::keys;

pub(crate) use osc::{AVATAR_CHANGE, MuteState};
pub(crate) use servers::{ObsSlot, StartupNotices};

/// How long the shutdown waits for each adapter to stop (`_SHUTDOWN_SERVICE_STOP_TIMEOUT_SEC`).
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// The OSC link to VRChat: sending to the chatbox and, when VRChat is on this PC, receiving its
/// parameters and asking it through OSCQuery. [`OscHandler`] is the real one; tests use a
/// stand-in so that nothing joins mDNS.
pub trait Osc: Send + Sync {
    /// Changes the destination; receiving restarts for it. On failure the old one is kept.
    fn set_ip_address(&self, ip_address: &str) -> Result<(), OscError>;
    fn set_port(&self, port: u16) -> Result<(), OscError>;
    fn send_typing(&self, typing: bool) -> io::Result<()>;
    /// Sends one avatar parameter's value to its address (#382).
    fn send_parameter(&self, address: &str, value: OscArg) -> io::Result<()>;
    /// Chooses the chatbox text right before sending. True when sent.
    fn send_message_with(&self, notification: bool, message: &dyn Fn() -> Option<String>) -> io::Result<bool>;
    /// Starts receiving `targets` (and OSCQuery) when the destination is this PC and OSCQuery
    /// is allowed.
    fn receive(&self, targets: Vec<(String, Target)>) -> Result<(), OscError>;
    /// Lets OSCQuery run or not (the setting `OSC_QUERY`, #559): off, receiving, the
    /// advertisement and the discovery stop and stay stopped; on, receiving starts again for the
    /// current destination with the targets last given. Sending is not affected.
    fn set_query_allowed(&self, allowed: bool) -> Result<(), OscError>;
    /// Receiving and OSCQuery run.
    fn query_enabled(&self) -> bool;
    /// Whether a VRChat with OSC on is seen on this PC; `None` when that cannot be known.
    fn vrchat_presence(&self) -> Option<bool>;
    /// `MuteSelf` of the local VRChat, through OSCQuery, within 2 seconds.
    fn mute_self(&self) -> Option<bool>;
    /// Refuses everything from now on, without waiting.
    fn request_stop(&self);
    /// Stops receiving and closes everything, waiting a few seconds at most.
    fn stop(&self) -> Result<(), OscError>;
}

impl Osc for OscHandler {
    fn set_ip_address(&self, ip_address: &str) -> Result<(), OscError> {
        self.set_osc_ip_address(ip_address)
    }

    fn set_port(&self, port: u16) -> Result<(), OscError> {
        self.set_osc_port(port)
    }

    fn send_typing(&self, typing: bool) -> io::Result<()> {
        OscHandler::send_typing(self, typing)
    }

    fn send_parameter(&self, address: &str, value: OscArg) -> io::Result<()> {
        OscHandler::send_parameter(self, address, value)
    }

    fn send_message_with(&self, notification: bool, message: &dyn Fn() -> Option<String>) -> io::Result<bool> {
        OscHandler::send_message_with(self, notification, message)
    }

    fn receive(&self, targets: Vec<(String, Target)>) -> Result<(), OscError> {
        self.set_dict_filter_and_target(targets);
        self.receive_osc_parameters()
    }

    fn set_query_allowed(&self, allowed: bool) -> Result<(), OscError> {
        self.set_osc_query_allowed(allowed)
    }

    fn query_enabled(&self) -> bool {
        self.is_osc_query_enabled()
    }

    fn vrchat_presence(&self) -> Option<bool> {
        self.local_vrchat_presence()
    }

    fn mute_self(&self) -> Option<bool> {
        self.get_osc_parameter_mute_self()
    }

    fn request_stop(&self) {
        OscHandler::request_stop(self)
    }

    fn stop(&self) -> Result<(), OscError> {
        self.osc_server_stop()
    }
}

/// Opens an OSC link for an address and a port ([`super::AdapterPorts::osc`]).
pub type OpenOsc = Arc<dyn Fn(&str, u16) -> io::Result<Arc<dyn Osc>> + Send + Sync>;

/// Opens the real OSC link (`OSCHandler(config.OSC_IP_ADDRESS, config.OSC_PORT)`).
pub fn open_osc(ip_address: &str, port: u16) -> io::Result<Arc<dyn Osc>> {
    Ok(Arc::new(OscHandler::new(ip_address, port)?))
}

/// What mic mute sync tells the microphone's recognition (#1355). The core wires the
/// recognition's own hooks to the adapters when it makes them ([`Core::new`] does not change the
/// services afterwards); [`super::AdapterPorts::mic_mute`] hears the same after it.
///
/// Both are called under the mute lock: they must not block or call back into the adapters.
#[derive(Clone)]
pub struct MicMuteHooks {
    /// VRChat's mute holds the microphone back (`true`) or lets it go: on the first report and
    /// on each change.
    pub held_back: Arc<dyn Fn(bool) + Send + Sync>,
    /// Mute sync was lost: the microphone's recognition turns off (`setDisableTranscriptionSend`).
    /// What it would stop waits for the source's lock on a thread of its own.
    pub sync_lost: Arc<dyn Fn() + Send + Sync>,
}

impl MicMuteHooks {
    /// Hooks that do nothing.
    pub fn none() -> Self {
        Self { held_back: Arc::new(|_| {}), sync_lost: Arc::new(|| {}) }
    }

    /// These hooks, then `after`'s.
    pub(crate) fn then(self, after: &MicMuteHooks) -> Self {
        let (held_back, after_held_back) = (self.held_back, Arc::clone(&after.held_back));
        let (sync_lost, after_sync_lost) = (self.sync_lost, Arc::clone(&after.sync_lost));
        Self {
            held_back: Arc::new(move |held| {
                held_back(held);
                after_held_back(held);
            }),
            sync_lost: Arc::new(move || {
                sync_lost();
                after_sync_lost();
            }),
        }
    }
}

/// What hears VRChat's avatar parameters and avatar changes for the avatar link (#382): the
/// address and its arguments, on OSC's receive thread. It must not block.
pub(crate) type AvatarHook = Arc<dyn Fn(&str, &[OscArg]) + Send + Sync>;

/// The default OSC destination (`OSC_IP_ADDRESS`): VRChat on this PC.
const DEFAULT_OSC_IP: &str = "127.0.0.1";

/// What the adapters keep between requests.
pub(crate) struct Adapters {
    config: Arc<Config>,
    output: Arc<dyn Output>,
    /// Opens the OSC link for a destination ([`super::AdapterPorts::osc`]).
    open_osc: OpenOsc,
    /// What mute sync tells the microphone's recognition, then the services' hook.
    mic_mute: MicMuteHooks,
    /// `None` when the saved destination could not be opened; a new destination opens it.
    osc: Mutex<Option<Arc<dyn Osc>>>,
    /// The saved destination could not be opened at start-up: told to the UI after the start.
    osc_unopened: AtomicBool,
    /// `_OSC_CONTROL_LOCK`: the destination, receive start-up and enabling mute sync.
    pub(crate) osc_revision: std::sync::atomic::AtomicU64,
    pub(crate) osc_control: Mutex<()>,
    osc_shutdown: AtomicBool,
    /// `_typing_lock` with `_typing_active`.
    typing: Mutex<bool>,
    /// The mic lock of mute sync, with VRChat's mute as last known.
    mute: Mutex<MuteState>,
    websocket: Mutex<Option<Arc<astarot_adapters::websocket::WebSocketServer>>>,
    obs: Mutex<Option<ObsSlot>>,
    /// Set at the core's shutdown before the servers stop. A start reads it under the slot of its
    /// server, which the stop takes after setting it, so a start either sees it and refuses or
    /// comes first and is stopped (#2056).
    servers_closed: AtomicBool,
    startup: Mutex<StartupNotices>,
    /// The avatar link's ear (#382), set once the core has made it.
    avatar: RwLock<Option<AvatarHook>>,
}

impl Adapters {
    fn new(core: &Core, open_osc: OpenOsc, mic_mute: MicMuteHooks) -> Arc<Self> {
        let config = Arc::clone(core.config());
        let ip = config.read(keys::OSC_IP_ADDRESS);
        let port = config.read_json(keys::OSC_PORT).as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(9000);
        let (osc, osc_unopened) = match open_osc(&ip, port) {
            Ok(osc) => (Some(osc), false),
            Err(_) => {
                // Python could not start at all here (a hand-edited `config.json`, say). The
                // destination goes back to VRChat on this PC so that sending and receiving work;
                // the UI is told once it has the settings (#394).
                core.step("OSC: the saved destination could not be opened");
                let fallback = (ip != DEFAULT_OSC_IP)
                    .then(|| open_osc(DEFAULT_OSC_IP, port).ok())
                    .flatten();
                if fallback.is_some() {
                    let _ = config.write_json(keys::OSC_IP_ADDRESS, serde_json::json!(DEFAULT_OSC_IP));
                    core.step("OSC: the destination moved back to this PC");
                }
                (fallback, true)
            }
        };
        // OSCQuery turned off in the settings (#559) never starts, not even at start-up.
        if let Some(osc) = osc.as_ref().filter(|_| !config.read(keys::OSC_QUERY)) {
            let _ = osc.set_query_allowed(false);
        }
        Arc::new(Self {
            config,
            output: Arc::clone(&core.output),
            open_osc,
            mic_mute,
            osc: Mutex::new(osc),
            osc_unopened: AtomicBool::new(osc_unopened),
            osc_revision: Default::default(),
            osc_control: Mutex::new(()),
            osc_shutdown: AtomicBool::new(false),
            typing: Mutex::new(false),
            mute: Mutex::new(MuteState::default()),
            websocket: Mutex::new(None),
            obs: Mutex::new(None),
            servers_closed: AtomicBool::new(false),
            startup: Mutex::new(StartupNotices::default()),
            avatar: RwLock::new(None),
        })
    }

    fn step(&self, text: &str) {
        self.output.note(text);
    }

    /// A notification on an endpoint (`controller.run`).
    fn run(&self, status: u16, endpoint: &str, result: Value) {
        self.output.answer(status, Some(endpoint), &result);
    }

    fn osc(&self) -> Option<Arc<dyn Osc>> {
        self.osc.lock().unwrap().clone()
    }

    /// Lets the avatar link hear VRChat's avatar parameters and avatar changes (#382).
    pub(crate) fn set_avatar_hook(&self, hook: AvatarHook) {
        *self.avatar.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(hook);
    }

    fn hear_avatar(&self, address: &str, args: &[OscArg]) {
        let hook = self.avatar.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if let Some(hook) = hook {
            hook(address, args);
        }
    }

    /// Sends one avatar parameter, `name` below `/avatar/parameters/` (#382). False when there is
    /// no OSC link, the run is ending or the packet could not go out.
    pub(crate) fn send_avatar_parameter(&self, name: &str, value: OscArg) -> bool {
        if self.shutting_down() {
            return false;
        }
        self.osc().is_some_and(|osc| osc.send_parameter(&format!("{AVATAR_PARAMETERS}{name}"), value).is_ok())
    }

    fn shutting_down(&self) -> bool {
        self.osc_shutdown.load(Ordering::SeqCst)
    }
}

/// Registers the endpoints of the adapters (an entry of `routes::AREAS`).
pub(crate) fn add(b: &mut Builder<'_>) {
    let core = Arc::clone(b.core);
    // Mute sync tells the microphone's recognition first, then the services' hook.
    let ports = &core.services().adapters;
    let mic_mute = core.transcription.mic_mute_hooks().then(&ports.mic_mute);
    let adapters = Adapters::new(&core, Arc::clone(&ports.osc), mic_mute);
    if core.adapters.set(Arc::clone(&adapters)).is_err() {
        return;
    }
    // The adapters crate logs a few fixed lines; they go to this run's log.
    let log = Arc::downgrade(core.log());
    astarot_adapters::log::set_sink(move |line| {
        if let Some(log) = log.upgrade() {
            log.step(line, None);
        }
    });
    osc::add(b);
    servers::add(b);
}

impl Core {
    pub(crate) fn adapters(&self) -> Option<&Arc<Adapters>> {
        self.adapters.get()
    }

    /// The message pipeline's outputs: the chatbox, the WebSocket clients, mic mute sync.
    pub(crate) fn chatbox_send(&self, message: &dyn Fn() -> Option<String>) -> io::Result<bool> {
        match self.adapters() {
            Some(adapters) => adapters.send_chatbox(None, message),
            None => Ok(false),
        }
    }

    pub(crate) fn websocket_send(&self, message: &str) -> Option<Result<(), astarot_adapters::websocket::SendError>> {
        self.adapters()?.websocket_send(message)
    }

    /// Whether the WebSocket server runs (`checkWebSocketServerAlive`).
    pub(crate) fn websocket_alive(&self) -> bool {
        self.adapters().is_some_and(|adapters| adapters.websocket_alive())
    }

    pub(crate) fn mic_held_back(&self) -> bool {
        self.adapters().is_some_and(|adapters| adapters.mic_held_back())
    }

    /// Start-up (`Controller.init`): OSC receive starts in the background, then the WebSocket
    /// and OBS servers start from the saved settings, before the settings snapshot.
    pub(crate) fn start_adapters(&self) {
        let Some(adapters) = self.adapters() else { return };
        self.step("Init OSC Receive (Background)");
        let background = Arc::clone(adapters);
        let spawned = std::thread::Builder::new().name("osc_init_receive".into()).spawn(move || background.init_osc_receive());
        if spawned.is_err() {
            self.step("OSC: receive/advertisement setup failed");
        }
        self.step("Init WebSocket Server");
        adapters.start_servers();
    }

    /// The notices of the start-up, once the UI has the settings (after `initialization_complete`).
    pub(crate) fn notify_adapters_started(&self) {
        if let Some(adapters) = self.adapters() {
            adapters.notify_osc_startup();
            adapters.notify_startup();
        }
    }

    /// Stops OSC, then the OBS page, then the WebSocket server (`Controller.shutdown`). Each stop
    /// may take a few seconds at most; one that hangs is left behind. Neither server starts again
    /// afterwards: a switch that comes after the stop is refused.
    pub(crate) fn stop_adapters(&self) {
        let Some(adapters) = self.adapters() else { return };
        adapters.servers_closed.store(true, Ordering::SeqCst);
        adapters.request_osc_stop();
        let osc = Arc::clone(adapters);
        stop_within(adapters, "OSC receive server", move || osc.stop_osc());
        let obs = Arc::clone(adapters);
        stop_within(adapters, "OBS browser source server", move || obs.stop_obs());
        let websocket = Arc::clone(adapters);
        stop_within(adapters, "WebSocket server", move || websocket.stop_websocket());
    }
}

/// `_stopServiceForShutdown`: runs `stop` on its own thread and waits at most [`STOP_TIMEOUT`].
fn stop_within(adapters: &Adapters, label: &'static str, stop: impl FnOnce() + Send + 'static) {
    let (done, finished) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("adapter_stop".into()).spawn(move || {
        stop();
        let _ = done.send(());
    });
    if spawned.is_err() || finished.recv_timeout(STOP_TIMEOUT).is_err() {
        adapters.step(match label {
            "OSC receive server" => "shutdown: the OSC receive server did not stop in time",
            "OBS browser source server" => "shutdown: the OBS browser source server did not stop in time",
            _ => "shutdown: the WebSocket server did not stop in time",
        });
    }
}

/// `int(value)` for a port already checked by `is_valid_port`.
fn port_of(value: &Value) -> u16 {
    value.as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::MicMuteHooks;
    use std::sync::{Arc, Mutex};

    fn recording(name: &'static str, heard: &Arc<Mutex<Vec<String>>>) -> MicMuteHooks {
        let (held, lost) = (Arc::clone(heard), Arc::clone(heard));
        MicMuteHooks {
            held_back: Arc::new(move |on| held.lock().unwrap().push(format!("{name} held {on}"))),
            sync_lost: Arc::new(move || lost.lock().unwrap().push(format!("{name} lost"))),
        }
    }

    /// The recognition hears mute sync before the services' hook (#1355): a test that records
    /// the hook sees what the recognition has already done.
    #[test]
    fn chained_hooks_tell_the_first_then_the_second() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hooks = recording("recognition", &heard).then(&recording("services", &heard));
        (hooks.held_back)(true);
        (hooks.sync_lost)();
        assert_eq!(
            *heard.lock().unwrap(),
            ["recognition held true", "services held true", "recognition lost", "services lost"]
        );
        let none = MicMuteHooks::none();
        (none.held_back)(false);
        (none.sync_lost)();
    }
}
