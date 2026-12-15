//! XDG portal transport. Each feature opens its own connection, tries to register the
//! app before using the portal and keeps its own request and session handles.
mod desktop;
pub mod screencast;
mod helpers;
use helpers::{HOLDERS_TIMEOUT, backends_with, portal_owner_lost};

use crate::wait::{Timeout, wait_until};
use astarot_error_codes::DiagnosticCause;
use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};
use zbus::export::futures_core::Stream;
use zbus::message::Sequence;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant, Proxy, Variant};

pub const APP_ID: &str = astarot_app_identity::APP_ID.current();
pub const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const BACKENDS: &str = "org.freedesktop.impl.portal.desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const DBUS: &str = "org.freedesktop.DBus";

/// Older portal frontends may implement a feature without the optional method.
/// Neither a permission error nor a timeout proves that a method is absent.
pub(crate) fn unsupported_method(error: &zbus::Error) -> bool {
    use zbus::fdo::Error::{NotSupported, UnknownInterface, UnknownMethod};
    match error {
        zbus::Error::FDO(e) => matches!(
            e.as_ref(),
            UnknownMethod(_) | UnknownInterface(_) | NotSupported(_)
        ),
        zbus::Error::MethodError(name, _, _) => {
            name.as_str() == "org.freedesktop.portal.Error.NotSupported"
        }
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    ScreenCast,
    GlobalShortcuts,
}

impl Feature {
    pub const fn interface(self) -> &'static str {
        match self {
            Self::ScreenCast => "org.freedesktop.portal.ScreenCast",
            Self::GlobalShortcuts => "org.freedesktop.portal.GlobalShortcuts",
        }
    }

    fn failure(self, step: &'static str) -> impl FnOnce(zbus::Error) -> Error {
        move |err| Error::Bus(self.cause(step, err))
    }

    fn cause(self, step: &'static str, err: zbus::Error) -> DiagnosticCause {
        let origin = match self {
            Self::ScreenCast => "app.screencast",
            Self::GlobalShortcuts => "app.portal",
        };
        match err {
            zbus::Error::InputOutput(e) => DiagnosticCause::io(origin, step, &e),
            _ => DiagnosticCause::new(origin, step),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Desktop(DiagnosticCause),
    Bus(DiagnosticCause),
    Registration(DiagnosticCause),
    RequestFailed(DiagnosticCause),
    Unavailable,
    Request,
    Timeout,
    Cancelled,
}

impl From<Timeout> for Error {
    fn from(_: Timeout) -> Self {
        Self::Timeout
    }
}

type Check<'a> = &'a dyn Fn() -> Result<(), Error>;
type Results = HashMap<String, OwnedVariant>;

/// One listener per connection. The shortcut worker can move it to another
/// thread while the screen reader can poll it between frames.
pub struct Signals {
    connection: Connection,
    signals: MessageStream,
    owners: MessageStream,
    registered_at: Sequence,
    backends: MessageStream,
    state: Arc<Mutex<Session>>,
}

#[derive(Default)]
struct Session {
    path: Option<OwnedObjectPath>,
    holders: Vec<String>,
}

#[derive(Debug)]
pub enum Event {
    Closed,
    Lost,
    Signal(zbus::Message),
}

impl Signals {
    pub(crate) fn signal_capacity(&self) -> usize {
        self.signals.max_queued().get()
    }

    pub fn is_current(&self, path: &OwnedObjectPath) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.path.as_ref() == Some(path))
    }

    pub async fn next_event(&mut self) -> Event {
        let mut closed = std::pin::pin!(self.connection.closed());
        loop {
            let event = poll_fn(|cx| {
                if closed.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(None);
                }
                for stream in [&mut self.owners, &mut self.backends, &mut self.signals] {
                    if let Poll::Ready(event) = Pin::new(stream).poll_next(cx) {
                        return Poll::Ready(event);
                    }
                }
                Poll::Pending
            })
            .await;
            let Some(Ok(message)) = event else {
                return Event::Lost;
            };
            let header = message.header();
            match (
                header.interface().map(|n| n.as_str()),
                header.member().map(|n| n.as_str()),
            ) {
                (Some(DBUS), Some("NameOwnerChanged")) => {
                    let Ok((name, old, _)) =
                        message.body().deserialize::<(String, String, String)>()
                    else {
                        return Event::Lost;
                    };
                    if name == DESTINATION && message.recv_position() <= self.registered_at {
                        continue;
                    }
                    if portal_owner_lost(&name, &old, &self.state.lock().unwrap().holders) {
                        return Event::Lost;
                    }
                }
                (Some(SESSION), Some("Closed")) => {
                    let mut state = self.state.lock().unwrap();
                    if state.path.as_ref().is_some_and(|path| {
                        Some(path.as_str()) == header.path().map(|p| p.as_str())
                    }) {
                        state.path = None;
                        return Event::Closed;
                    }
                }
                _ => return Event::Signal(message),
            }
        }
    }
}

pub struct Portal {
    feature: Feature,
    connection: Connection,
    destination: String,
    sender: String,
    counter: u64,
    owners: Option<MessageStream>,
    registered_at: Sequence,
    state: Arc<Mutex<Session>>,
    registered: bool,
}

async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// Check both sides of each completed call. zbus queues messages from the
/// same connection in receive order, so a loss preceding a late Response
/// must be visible by the time the Response has been read.
async fn while_owned<T>(
    owners: &mut Option<MessageStream>,
    registered_at: Sequence,
    call: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    let mut call = std::pin::pin!(call);
    poll_fn(|cx| {
        let mut check_owner = |cx: &mut std::task::Context<'_>| {
            let stream = owners.as_mut().ok_or(Error::Unavailable)?;
            while let Poll::Ready(event) = Pin::new(&mut *stream).poll_next(cx) {
                // This match covers only the portal name. At the baseline
                // it already has an owner, so the first later change ends it.
                if matches!(event, Some(Ok(message)) if message.recv_position() <= registered_at) {
                    continue;
                }
                *owners = None;
                return Err(Error::Unavailable);
            }
            Ok(())
        };
        check_owner(cx)?;
        let result = std::task::ready!(call.as_mut().poll(cx));
        check_owner(cx)?;
        Poll::Ready(result)
    })
    .await
}

impl Portal {
    /// Evaluate the connection deadline after preparing the desktop file.
    /// Shortcut binds still pass their original absolute operation deadline.
    pub fn open(
        feature: Feature,
        deadline: impl FnOnce() -> Instant,
        check: Check<'_>,
    ) -> Result<(Self, Signals), Error> {
        check()?;
        desktop::ensure_desktop_file()?;
        Self::connect(feature, deadline(), check, Connection::session())
    }

    fn connect(
        feature: Feature,
        deadline: Instant,
        check: Check<'_>,
        connect: impl Future<Output = zbus::Result<Connection>>,
    ) -> Result<(Self, Signals), Error> {
        wait_until(deadline, check, async {
            let connection = connect.await.map_err(feature.failure("session_bus"))?;
            // Subscribe before Register, which may itself activate the portal.
            let changes = || {
                MatchRule::builder()
                    .msg_type(zbus::message::Type::Signal)
                    .sender(DBUS)
                    .interface(DBUS)
                    .member("NameOwnerChanged")
            };
            let rule = changes()
                .add_arg(DESTINATION)
                .build()
                .map_err(feature.failure("owner_rule"))?;
            // Each consumer needs a counted subscription. Cloning a MessageStream
            // in zbus 6.5 would remove the same match twice on drop.
            let request_owners =
                MessageStream::for_match_rule(rule.clone(), &connection, NonZeroUsize::new(8))
                    .await
                    .map_err(feature.failure("owner_stream"))?;
            let owners = MessageStream::for_match_rule(rule, &connection, NonZeroUsize::new(8))
                .await
                .map_err(feature.failure("owner_stream"))?;
            let rule = changes()
                .arg0ns(BACKENDS)
                .build()
                .map_err(feature.failure("backend_rule"))?;
            let backends = MessageStream::for_match_rule(rule, &connection, NonZeroUsize::new(8))
                .await
                .map_err(feature.failure("backend_stream"))?;
            check()?;
            let registration = connection
                .call_method(
                    Some(DESTINATION),
                    DESKTOP,
                    Some("org.freedesktop.host.portal.Registry"),
                    "Register",
                    &(APP_ID, HashMap::<&str, Variant>::new()),
                )
                .await;
            // GlobalShortcuts predates Registry. Without it, use the owner
            // lookup below as the start of this connection's signal history.
            let registration = match registration {
                Ok(message) => Some(message),
                Err(e) if feature == Feature::ScreenCast || unsupported_method(&e) => None,
                Err(e) => return Err(Error::Registration(feature.cause("register_app_id", e))),
            };
            let reply = connection
                .call_method(
                    Some(DBUS),
                    "/org/freedesktop/DBus",
                    Some(DBUS),
                    "GetNameOwner",
                    &(DESTINATION,),
                )
                .await
                .map_err(feature.failure("name_owner"))?;
            let destination: String = reply
                .body()
                .deserialize()
                .map_err(feature.failure("name_owner_answer"))?;
            // Ignore changes queued before this registration, but never transfer
            // a registration to a replacement between Register and GetNameOwner.
            let registered_at = if let Some(message) = &registration {
                if message.header().sender().map(|id| id.as_str()) != Some(destination.as_str()) {
                    return Err(Error::Unavailable);
                }
                message.recv_position()
            } else {
                reply.recv_position()
            };
            let rule = MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender(destination.as_str());
            let rule = match feature {
                Feature::ScreenCast => rule.interface(SESSION).member("Closed"),
                Feature::GlobalShortcuts => rule,
            }
            .build()
            .map_err(feature.failure("signal_rule"))?
            .to_owned();
            let signals = MessageStream::for_match_rule(rule, &connection, NonZeroUsize::new(64))
                .await
                .map_err(feature.failure("signal_stream"))?;
            let sender = connection
                .unique_name()
                .ok_or(Error::Unavailable)?
                .trim_start_matches(':')
                .replace('.', "_");
            let state = Arc::<Mutex<Session>>::default();
            Ok((
                Self {
                    feature,
                    connection: connection.clone(),
                    destination,
                    sender,
                    counter: 0,
                    owners: Some(request_owners),
                    state: state.clone(),
                    registered: registration.is_some(),
                    registered_at,
                },
                Signals {
                    connection,
                    state,
                    signals,
                    owners,
                    registered_at,
                    backends,
                },
            ))
        })?
    }

    pub fn registered(&self) -> bool {
        self.registered
    }
    pub fn connection(&self) -> &Connection {
        &self.connection
    }
    pub fn destination(&self) -> &str {
        &self.destination
    }
    /// Discover the backend after the first bind or share has activated it.
    /// If discovery times out, any backend loss ends the session.
    pub fn identify_backends(&self) {
        let interface = match self.feature {
            Feature::ScreenCast => "org.freedesktop.impl.portal.ScreenCast",
            Feature::GlobalShortcuts => "org.freedesktop.impl.portal.GlobalShortcuts",
        };
        let holders = wait_until(
            Instant::now() + HOLDERS_TIMEOUT,
            || Ok::<_, Error>(()),
            backends_with(&self.connection, interface),
        )
        .unwrap_or_default();
        self.state.lock().unwrap().holders = holders;
    }

    pub fn token(&mut self) -> String {
        self.counter += 1;
        format!("astarot_{}_{}", std::process::id(), self.counter)
    }

    pub fn create_session(
        &mut self,
        deadline: Instant,
        check: Check<'_>,
    ) -> Result<OwnedObjectPath, Error> {
        check()?;
        let token = self.token();
        let session_token = self.token();
        // Record the predicted handle before sending, even if the reply never arrives.
        let expected =
            OwnedObjectPath::try_from(format!("{DESKTOP}/session/{}/{session_token}", self.sender))
                .map_err(|_| Error::Request)?;
        let mut current = self.state.lock().unwrap();
        if current.path.is_some() {
            return Err(Error::Request);
        }
        // Keep the previous backend filter until the new bind can refresh it.
        current.path = Some(expected);
        drop(current);
        let options = HashMap::from([
            ("handle_token", Variant::from(token.as_str())),
            (
                "session_handle_token",
                Variant::from(session_token.as_str()),
            ),
        ]);
        let result = self
            .request(deadline, check, "CreateSession", &token, &(options,))
            .and_then(|values| helpers::session_handle(&values));
        match &result {
            Ok(path) => {
                // The shortcut listener may have already received Closed.
                let mut state = self.state.lock().unwrap();
                if state.path.is_none() {
                    return Err(Error::Unavailable);
                }
                state.path = Some(path.clone());
            }
            Err(_) => {
                let _ = self.close_session();
            }
        }
        result
    }

    pub fn request<B: serde::Serialize + zbus::zvariant::DynamicType>(
        &mut self,
        deadline: Instant,
        check: Check<'_>,
        method: &str,
        token: &str,
        body: &B,
    ) -> Result<Results, Error> {
        self.request_with_position(deadline, check, method, token, body).map(|(results, _)| results)
    }

    pub(crate) fn request_with_position<B: serde::Serialize + zbus::zvariant::DynamicType>(
        &mut self,
        deadline: Instant,
        check: Check<'_>,
        method: &str,
        token: &str,
        body: &B,
    ) -> Result<(Results, Sequence), Error> {
        check()?;
        let path = format!("{DESKTOP}/request/{}/{token}", self.sender);
        let feature = self.feature;
        let mut pending = None;
        let result = wait_until(deadline, check, async {
            // Listen on the exact path and unique owner before dispatch. A Response
            // may arrive before the method returns its request handle.
            let request = Proxy::new(
                &self.connection,
                self.destination.as_str(),
                path.as_str(),
                REQUEST,
            )
            .await
            .map_err(feature.failure("request_proxy"))?;
            let mut responses = request
                .receive_signal("Response")
                .await
                .map_err(feature.failure("response_signal"))?;
            let portal = Proxy::new(
                &self.connection,
                self.destination.as_str(),
                DESKTOP,
                feature.interface(),
            )
            .await
            .map_err(feature.failure("portal_proxy"))?;
            let call = async {
                check()?;
                pending = Some(path.clone());
                let handle: OwnedObjectPath = portal
                    .call(method, body)
                    .await
                    .map_err(|e| Error::RequestFailed(feature.cause("request_call", e)))?;
                if handle.as_str() != path {
                    pending = Some(handle.to_string());
                    return Err(Error::Request);
                }
                let response = next(&mut responses).await.ok_or(Error::Request)?;
                let (code, values): (u32, Results) = response
                    .body()
                    .deserialize()
                    .map_err(|e| Error::RequestFailed(feature.cause("response_body", e)))?;
                Ok((code, values, response.recv_position()))
            };
            let (code, values, position) = while_owned(&mut self.owners, self.registered_at, call).await?;
            pending = None;
            match code {
                0 => Ok((values, position)),
                1 => Err(Error::Cancelled),
                _ => Err(Error::Request),
            }
        });
        if let Some(path) = pending {
            let _ = self.close_path(&path, REQUEST);
        }
        result?
    }

    fn close_path(&self, path: &str, interface: &str) -> Result<(), Error> {
        // The operation's own deadline or cancellation must not prevent cleanup.
        wait_until(
            Instant::now() + Duration::from_secs(1),
            || Ok::<_, Error>(()),
            self.connection.call_method(
                Some(self.destination.as_str()),
                path,
                Some(interface),
                "Close",
                &(),
            ),
        )?
        .map_err(self.feature.failure("close"))?;
        Ok(())
    }

    pub fn close_session(&mut self) -> Result<(), Error> {
        let old = self.state.lock().unwrap().path.take();
        if let Some(path) = old {
            self.close_path(path.as_str(), SESSION)?;
        }
        Ok(())
    }
}

impl Drop for Portal {
    fn drop(&mut self) {
        let _ = self.close_session();
        let _ = wait_until(
            Instant::now() + Duration::from_secs(1),
            || Ok::<_, Error>(()),
            self.connection.clone().close(),
        );
    }
}

#[cfg(test)]
mod tests;
