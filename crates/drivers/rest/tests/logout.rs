// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Each token of a login goes back to the device.

#![expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bigip_call::{Call, Class, Problem};
use bigip_driver_rest::{Credentials, Session, logout};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};

const KIND: &str = "shared:authz:tokens:authtokenitemstate";
const TOKENS: &str = "/mgmt/shared/authz/tokens/";

/// What a logout meets.
#[derive(Clone, Copy, Default, PartialEq)]
enum End {
    #[default]
    Revoked,
    Silent,
    Lost,
    Panic,
}

#[derive(Default)]
struct State {
    logins: usize,
    deletes: usize,
    valid: BTreeSet<String>,
    life: Option<u64>,
    end: End,
}

/// A device that keeps the tokens that it gave.
#[derive(Default)]
struct Device {
    state: Mutex<State>,
    /// A read of `/slow` tells that it started, and ends when told.
    slow: Mutex<Option<(Sender<()>, Receiver<()>)>>,
}

impl Device {
    fn new() -> Arc<Self> {
        Arc::default()
    }

    /// The logins, the deletes and the tokens that are valid.
    fn count(&self) -> (usize, usize, usize) {
        let state = self.state.lock().unwrap();
        (state.logins, state.deletes, state.valid.len())
    }

    fn login(self: &Arc<Self>) -> Session<Arc<Self>> {
        Session::new(
            Arc::clone(self),
            Credentials::Login {
                user: "admin".into(),
                password: "right".into(),
                provider: "tmos".into(),
            },
        )
    }
}

fn reply(status: u16, body: &Value) -> HttpReply {
    HttpReply {
        status,
        headers: vec![],
        body: body.to_string().into_bytes(),
    }
}

impl HttpExchange for Device {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if request.path == "/slow"
            && let Some((started, end)) = self.slow.lock().unwrap().take()
        {
            started.send(()).unwrap();
            end.recv().unwrap();
        }
        let mut state = self.state.lock().unwrap();
        if request.path == "/mgmt/shared/authn/login" {
            state.logins += 1;
            let token = format!("secret-{}", state.logins);
            state.valid.insert(token.clone());
            let life = state.life.unwrap_or(1200);
            return Ok(reply(
                200,
                &json!({"token": {"token": token, "timeout": life, "kind": KIND}}),
            ));
        }
        let token = request.header_value("X-F5-Auth-Token").unwrap_or_default();
        if request.method == "DELETE"
            && let Some(name) = request.path.strip_prefix(TOKENS)
        {
            state.deletes += 1;
            assert_eq!(name, token);
            let end = state.end;
            if end == End::Revoked {
                state.valid.remove(name);
            }
            drop(state);
            return match end {
                End::Revoked => Ok(reply(200, &json!({"token": name, "kind": KIND}))),
                End::Silent => {
                    std::thread::sleep(Duration::from_secs(20));
                    Ok(reply(200, &json!({})))
                }
                End::Lost => Err(Problem::new(
                    Class::Unavailable,
                    "bigip.transport.connect",
                    "no route",
                )),
                End::Panic => panic!("the exchange broke"),
            };
        }
        if request.header_value("Authorization").is_none() && !state.valid.contains(token) {
            return Ok(reply(401, &json!({"code": 401})));
        }
        let status = if request.path == "/broken" { 500 } else { 200 };
        Ok(reply(status, &json!({"token": token})))
    }
}

fn read(session: &impl HttpExchange, path: &str) -> Result<HttpReply, Problem> {
    session.exchange(&Call::new(), &HttpRequest::new("GET", path))
}

#[test]
fn many_short_sessions_leave_no_token() {
    let device = Device::new();
    for path in ["/ok", "/broken"].iter().cycle().take(150) {
        read(&device.login(), path).unwrap();
    }
    assert_eq!(device.count(), (150, 150, 0));
    // A session without a login has nothing to give back.
    drop(device.login());
    assert_eq!(device.count(), (150, 150, 0));
}

#[test]
fn only_the_last_handle_gives_the_token_back() {
    let device = Device::new();
    let session = Arc::new(device.login());
    let clone = Arc::clone(&session);
    read(&session, "/ok").unwrap();
    drop(session);
    read(&clone, "/ok").unwrap();
    assert_eq!(device.count(), (1, 0, 1));
    drop(clone);
    assert_eq!(device.count(), (1, 1, 0));
}

#[test]
fn a_closed_session_logs_in_again() {
    let device = Device::new();
    let session = device.login();
    read(&session, "/ok").unwrap();
    session.close();
    session.close();
    assert_eq!(device.count(), (1, 1, 0));
    assert_eq!(read(&session, "/ok").unwrap().status, 200);
    drop(session);
    assert_eq!(device.count(), (2, 2, 0));
}

fn write(session: &impl HttpExchange, path: &str) -> Result<HttpReply, Problem> {
    session.exchange(&Call::new(), &HttpRequest::new("PATCH", path))
}

#[test]
fn a_close_does_not_wait_for_a_read() {
    let device = Device::new();
    let session = device.login();
    read(&session, "/ok").unwrap();
    let (started, wait) = channel();
    let (go, end) = channel();
    *device.slow.lock().unwrap() = Some((started, end));
    std::thread::scope(|scope| {
        let slow = scope.spawn(|| read(&session, "/slow").unwrap().status);
        wait.recv().unwrap();
        session.close();
        assert_eq!(device.count(), (1, 1, 0));
        go.send(()).unwrap();
        // The fixture looks at the token at the end, so the read logs in again.
        assert_eq!(slow.join().unwrap(), 200);
    });
    drop(session);
    assert_eq!(device.count(), (2, 2, 0));
}

#[test]
fn a_close_during_a_write_waits_for_its_end() {
    let device = Device::new();
    let session = device.login();
    read(&session, "/ok").unwrap();
    let (started, wait) = channel();
    let (go, end) = channel();
    *device.slow.lock().unwrap() = Some((started, end));
    std::thread::scope(|scope| {
        let slow = scope.spawn(|| write(&session, "/slow").unwrap().status);
        wait.recv().unwrap();
        session.close();
        assert_eq!(device.count(), (1, 0, 1));
        go.send(()).unwrap();
        assert_eq!(slow.join().unwrap(), 200);
        assert_eq!(device.count(), (1, 1, 0));
    });
}

#[test]
fn a_new_login_gives_the_old_token_back() {
    let device = Device::new();
    device.state.lock().unwrap().life = Some(2);
    let session = device.login();
    read(&session, "/ok").unwrap();
    // Nine tenths of its life: the token must renew, and is still valid.
    std::thread::sleep(Duration::from_millis(1850));
    read(&session, "/ok").unwrap();
    assert_eq!(device.count(), (2, 1, 1));
    drop(session);
    assert_eq!(device.count(), (2, 2, 0));
}

#[test]
fn supplied_credentials_send_nothing() {
    for credentials in [
        Credentials::Token("secret-mine".into()),
        Credentials::Basic {
            user: "admin".into(),
            password: "right".into(),
        },
    ] {
        let device = Device::new();
        device
            .state
            .lock()
            .unwrap()
            .valid
            .insert("secret-mine".into());
        let session = Session::new(Arc::clone(&device), credentials);
        assert_eq!(read(&session, "/ok").unwrap().status, 200);
        session.close();
        drop(session);
        assert_eq!(device.count(), (0, 0, 1));
    }
}

#[test]
fn a_device_that_does_not_answer_stops_no_drop() {
    for end in [End::Silent, End::Lost, End::Panic] {
        let device = Device::new();
        let sessions: Vec<_> = (0..5).map(|_| device.login()).collect();
        for session in &sessions {
            read(session, "/ok").unwrap();
        }
        device.state.lock().unwrap().end = end;
        let start = Instant::now();
        logout::together(|| drop(sessions));
        assert!(start.elapsed() < logout::LIMIT + Duration::from_secs(1));
        assert_eq!(device.count().1, 5);
    }
}

#[test]
fn the_debug_text_has_no_token() {
    let session = Device::new().login();
    read(&session, "/ok").unwrap();
    assert!(!format!("{session:?}").contains("secret"));
}
