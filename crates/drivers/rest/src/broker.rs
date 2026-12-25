// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shared sessions: one login that more than one process uses.
//!
//! BIG-IP limits the number of tokens for each user. A host that starts a
//! process for each task, such as Ansible, thus shares one session. The
//! process that opened the session exports it to a broker, and gets a
//! [`SessionHandle`]: an opaque reference with an expiry and the scope of
//! its principal and authority. Another process imports the handle, and
//! sends each request through the broker. The token and the password stay in
//! the broker. Only the process that exported the session revokes it.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bigip_call::{Advice, Call, Class, Delivery, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};
use zeroize::Zeroizing;

/// A reference to a shared session in a broker. It is a bearer credential:
/// keep it as a secret, not in a document. `Debug` does not show its ID.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionHandle {
    broker: String,
    id: Zeroizing<String>,
    authority: String,
    principal: String,
    expires: u64,
}

fn bad_handle(message: &str) -> Problem {
    let mut problem = Problem::new(Class::Invalid, "bigip.session.handle", message);
    problem.retry = Advice::Never;
    problem
}

impl SessionHandle {
    /// The name of the broker.
    #[must_use]
    pub fn broker(&self) -> &str {
        &self.broker
    }

    /// The authority of the device.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The account of the session.
    #[must_use]
    pub fn principal(&self) -> &str {
        &self.principal
    }

    /// When the handle expires.
    #[must_use]
    pub fn expires(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.expires)
    }

    /// Whether the handle has expired.
    #[must_use]
    pub fn expired(&self) -> bool {
        bigip_call::clock::wall_time() >= self.expires()
    }

    /// The text form, for the process that imports it. Give it to that
    /// process as a secret, such as in its environment.
    #[must_use]
    pub fn to_text(&self) -> Zeroizing<String> {
        Zeroizing::new(
            json!({
                "broker": self.broker,
                "id": self.id.as_str(),
                "authority": self.authority,
                "principal": self.principal,
                "expires": self.expires,
            })
            .to_string(),
        )
    }

    /// Reads the text form.
    ///
    /// # Errors
    /// `invalid`, code `bigip.session.handle`, for text that is not a handle.
    /// The error does not contain the text.
    pub fn parse(text: &str) -> Result<Self, Problem> {
        let value: Value =
            serde_json::from_str(text).map_err(|_| bad_handle("the text is not a handle"))?;
        let field = |name: &str| -> Result<String, Problem> {
            value[name]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(Into::into)
                .ok_or_else(|| bad_handle("the handle has no broker, ID, authority or principal"))
        };
        Ok(Self {
            broker: field("broker")?,
            id: Zeroizing::new(field("id")?),
            authority: field("authority")?,
            principal: field("principal")?,
            expires: value["expires"]
                .as_u64()
                .ok_or_else(|| bad_handle("the handle has no expiry"))?,
        })
    }
}

impl fmt::Debug for SessionHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionHandle")
            .field("broker", &self.broker)
            .field("authority", &self.authority)
            .field("principal", &self.principal)
            .field("expires", &self.expires)
            .finish_non_exhaustive()
    }
}

/// A broker of shared sessions: it sends a request with the login of the
/// session of a handle.
pub trait Broker: Send + Sync {
    /// Sends a request with the login of the session of the handle.
    ///
    /// # Errors
    /// `unauthenticated`, code `bigip.session.handle`, for a handle that the
    /// broker does not have, that expired or that was revoked, with nothing
    /// sent; or the problem of the session.
    fn exchange(
        &self,
        call: &Call,
        handle: &SessionHandle,
        request: &HttpRequest,
    ) -> Result<HttpReply, Problem>;

    /// Whether the carrier of the session of the handle protects a secret.
    fn protects_secrets(&self, handle: &SessionHandle) -> bool;
}

struct Shared {
    session: Arc<dyn HttpExchange>,
    handle: SessionHandle,
}

/// A broker in this process. A host serves it to its other processes.
pub struct LocalBroker {
    name: String,
    sessions: Mutex<Vec<Shared>>,
}

impl fmt::Debug for LocalBroker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        formatter
            .debug_struct("LocalBroker")
            .field("name", &self.name)
            .field("sessions", &count)
            .finish()
    }
}

fn unknown_handle() -> Problem {
    let mut problem = Problem::new(
        Class::Unauthenticated,
        "bigip.session.handle",
        "the broker has no session for the handle: it expired, it was revoked, or it is of another broker",
    );
    problem.retry = Advice::Never;
    problem.delivered(Delivery::NotSent)
}

impl LocalBroker {
    /// A broker with this name, such as the path of its socket.
    #[must_use]
    pub fn new(name: &str) -> Arc<Self> {
        Arc::new(Self {
            name: name.into(),
            sessions: Mutex::new(Vec::new()),
        })
    }

    /// Exports a session of the account `principal` on `authority` for
    /// `life`. The result keeps the right to revoke it.
    ///
    /// # Errors
    /// `unavailable` when the system has no random numbers for the ID.
    pub fn export(
        self: &Arc<Self>,
        session: Arc<dyn HttpExchange>,
        authority: &str,
        principal: &str,
        life: Duration,
    ) -> Result<Exported, Problem> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        getrandom::fill(bytes.as_mut()).map_err(|_| {
            Problem::new(
                Class::Unavailable,
                "bigip.session.random",
                "the system gave no random numbers for the ID of a handle",
            )
        })?;
        let mut id = String::with_capacity(64);
        for byte in bytes.iter() {
            id.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            id.push(char::from(b"0123456789abcdef"[usize::from(byte & 15)]));
        }
        let expires = (bigip_call::clock::wall_time() + life)
            .duration_since(UNIX_EPOCH)
            .map_or(0, |at| at.as_secs());
        let handle = SessionHandle {
            broker: self.name.clone(),
            id: Zeroizing::new(id),
            authority: authority.into(),
            principal: principal.into(),
            expires,
        };
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Shared {
                session,
                handle: handle.clone(),
            });
        Ok(Exported {
            broker: Arc::clone(self),
            handle,
        })
    }

    fn session(&self, handle: &SessionHandle) -> Option<Arc<dyn HttpExchange>> {
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.retain(|shared| !shared.handle.expired());
        let shared = sessions
            .iter()
            .find(|shared| shared.handle.id == handle.id)?;
        // The scope is the one of the export, whatever the handle says.
        (shared.handle == *handle).then(|| Arc::clone(&shared.session))
    }
}

impl Broker for LocalBroker {
    fn exchange(
        &self,
        call: &Call,
        handle: &SessionHandle,
        request: &HttpRequest,
    ) -> Result<HttpReply, Problem> {
        let session = self.session(handle).ok_or_else(unknown_handle)?;
        session.exchange(call, request)
    }

    fn protects_secrets(&self, handle: &SessionHandle) -> bool {
        self.session(handle)
            .is_some_and(|session| session.protects_secrets())
    }
}

/// A session that this process exported. It keeps the right to revoke it.
#[derive(Debug)]
pub struct Exported {
    broker: Arc<LocalBroker>,
    handle: SessionHandle,
}

impl Exported {
    /// The handle, for the processes that import the session.
    #[must_use]
    pub fn handle(&self) -> &SessionHandle {
        &self.handle
    }

    /// Revokes the handle: the broker refuses it from now on. The process
    /// then closes its session, which revokes the token on the device.
    pub fn revoke(self) {
        self.broker
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|shared| shared.handle.id != self.handle.id);
    }
}

/// An exchange through a session of a broker, for a process that imported
/// its handle.
pub struct Imported {
    broker: Arc<dyn Broker>,
    handle: SessionHandle,
}

impl fmt::Debug for Imported {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Imported")
            .field("handle", &self.handle)
            .finish_non_exhaustive()
    }
}

impl Imported {
    /// The exchange of a handle through its broker.
    ///
    /// # Errors
    /// `invalid`, code `bigip.session.handle`, for a handle of another
    /// broker; `unauthenticated` for a handle that expired.
    pub fn new(
        broker: Arc<dyn Broker>,
        name: &str,
        handle: SessionHandle,
    ) -> Result<Self, Problem> {
        if handle.broker != name {
            return Err(bad_handle("the handle is of another broker"));
        }
        if handle.expired() {
            return Err(unknown_handle());
        }
        Ok(Self { broker, handle })
    }
}

impl HttpExchange for Imported {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if self.handle.expired() {
            return Err(unknown_handle());
        }
        self.broker.exchange(call, &self.handle, request)
    }

    fn protects_secrets(&self) -> bool {
        self.broker.protects_secrets(&self.handle)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::{Credentials, Session};

    /// A device that gives one token for each login, and counts the logins.
    #[derive(Default)]
    struct Device {
        logins: AtomicUsize,
    }

    impl HttpExchange for Device {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let body = if request.path == crate::session::LOGIN {
                let n = self.logins.fetch_add(1, Ordering::SeqCst);
                json!({"token": {"token": format!("TOKEN{n}"), "timeout": 1200,
                    "kind": "shared:authz:tokens:authtokenitemstate"}})
            } else {
                let token = request
                    .headers
                    .iter()
                    .find(|(name, _)| name == crate::session::TOKEN_HEADER)
                    .map(|(_, value)| value.clone());
                json!({"token": token})
            };
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: body.to_string().into_bytes(),
            })
        }
    }

    fn session(device: &Arc<Device>) -> Arc<dyn HttpExchange> {
        Arc::new(Session::new(
            Arc::clone(device),
            Credentials::Login {
                user: "dummy-user".into(),
                password: "dummy-password".into(),
                provider: "tmos".into(),
            },
        ))
    }

    fn get(exchange: &dyn HttpExchange) -> Result<Value, Problem> {
        let reply = exchange.exchange(
            &Call::new(),
            &HttpRequest::new("GET", "/mgmt/tm/sys/version"),
        )?;
        Ok(serde_json::from_slice(&reply.body).unwrap())
    }

    #[test]
    fn processes_share_one_login_through_the_broker() {
        let device = Arc::new(Device::default());
        let broker = LocalBroker::new("/run/bigip/broker.sock");
        let exported = broker
            .export(
                session(&device),
                "east-a",
                "dummy-user",
                Duration::from_secs(600),
            )
            .unwrap();
        let text = exported.handle().to_text();
        assert!(!text.contains("dummy-password") && !text.contains("TOKEN"));
        // Another process imports the text of the handle.
        let handle = SessionHandle::parse(&text).unwrap();
        assert_eq!(handle.principal(), "dummy-user");
        let a = Imported::new(broker.clone(), "/run/bigip/broker.sock", handle.clone()).unwrap();
        let b = Imported::new(broker.clone(), "/run/bigip/broker.sock", handle).unwrap();
        assert_eq!(get(&a).unwrap()["token"], "TOKEN0");
        assert_eq!(get(&b).unwrap()["token"], "TOKEN0");
        assert_eq!(device.logins.load(Ordering::SeqCst), 1);
        let debug = format!("{:?}", exported.handle());
        assert!(!debug.contains(exported.handle().id.as_str()), "{debug}");
        // Only the owner revokes it; then the broker sends nothing.
        exported.revoke();
        let refused = get(&a).unwrap_err();
        assert_eq!(refused.class, Class::Unauthenticated);
        assert_eq!(refused.code, "bigip.session.handle");
        assert_eq!(refused.delivery, Delivery::NotSent);
    }

    #[test]
    fn a_handle_of_another_scope_or_broker_or_past_its_expiry_is_refused() {
        let device = Arc::new(Device::default());
        let broker = LocalBroker::new("broker-a");
        let exported = broker
            .export(
                session(&device),
                "east-a",
                "dummy-user",
                Duration::from_secs(600),
            )
            .unwrap();
        // A handle that names a wider scope is not the one of the export.
        let mut wider = exported.handle().clone();
        wider.authority = "east-b".into();
        let imported = Imported::new(broker.clone(), "broker-a", wider).unwrap();
        assert_eq!(get(&imported).unwrap_err().code, "bigip.session.handle");
        assert!(Imported::new(broker.clone(), "broker-b", exported.handle().clone()).is_err());
        let expired = broker
            .export(session(&device), "east-a", "dummy-user", Duration::ZERO)
            .unwrap();
        assert!(Imported::new(broker.clone(), "broker-a", expired.handle().clone()).is_err());
        assert!(SessionHandle::parse("{\"id\": \"x\"}").is_err());
        assert_eq!(device.logins.load(Ordering::SeqCst), 0);
    }
}
