// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An adaptor over HTTPS gives the tokens of its logins back.

use std::collections::BTreeSet;
use std::future::Future;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

use bigip_control::blocking::{Adaptor, Providers};
use bigip_control::credential::Password;
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::https::Options;
use bigip_control::transport::{Connection, HttpExchange, HttpRequest};
use bigip_control::{Call, Class, Problem};
use rustls::pki_types::PrivateKeyDer;

/// The number of logins, and the tokens that the device still has.
#[derive(Default)]
struct Tokens {
    logins: usize,
    valid: BTreeSet<String>,
    refuses: bool,
}

#[derive(Clone)]
struct Device {
    port: u16,
    tokens: Arc<Mutex<Tokens>>,
}

/// A TLS server that logs in, takes tokens back, and refuses each read.
fn device() -> Device {
    let site = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let config = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![site.cert.der().clone()],
                PrivateKeyDer::Pkcs8(site.signing_key.serialize_der().into()),
            )
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let device = Device {
        port: listener.local_addr().unwrap().port(),
        tokens: Arc::default(),
    };
    let tokens = Arc::clone(&device.tokens);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let session = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut stream = rustls::StreamOwned::new(session, stream.unwrap());
            let mut reader = BufReader::new(&mut stream);
            let (mut first, mut length) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let (status, body) = answer(&mut tokens.lock().unwrap(), &first);
            write!(
                stream,
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            stream.conn.send_close_notify();
            stream.flush().unwrap();
        }
    });
    device
}

fn answer(tokens: &mut Tokens, first: &str) -> (u16, String) {
    if first.starts_with("POST /mgmt/shared/authn/login ") {
        tokens.logins += 1;
        if tokens.refuses {
            return (
                401,
                r#"{"code":401,"message":"Authentication failed."}"#.into(),
            );
        }
        let token = format!("T{}", tokens.logins);
        let body = serde_json::json!({"token": {
            "token": token, "timeout": 1200, "kind": "shared:authz:tokens:authtokenitemstate",
        }});
        tokens.valid.insert(token);
        return (200, body.to_string());
    }
    if let Some(token) = first.strip_prefix("DELETE /mgmt/shared/authz/tokens/") {
        let known = tokens.valid.remove(token.split(' ').next().unwrap());
        return (if known { 200 } else { 404 }, "{}".into());
    }
    (500, r#"{"code":500,"message":"broken"}"#.into())
}

impl Device {
    fn connect(&self) -> Connection {
        let options = Options {
            verify_tls: false,
            ..Options::default()
        };
        Connection::https(&format!("localhost:{}", self.port), "admin", &options).unwrap()
    }

    fn drivers(connection: &Connection) -> [(&'static str, RestDriver<Connection>); 1] {
        [("east", RestDriver::new(connection.clone()))]
    }

    /// The logins, and the tokens that are left.
    fn count(&self) -> (usize, usize) {
        let tokens = self.tokens.lock().unwrap();
        (tokens.logins, tokens.valid.len())
    }
}

fn providers() -> Providers {
    Providers::in_memory().credentials(Arc::new(|_: &Call, _: &str, _: &str| {
        Ok::<_, Problem>(Password::new("right"))
    }))
}

fn read(connection: &Connection) {
    connection
        .exchange(&Call::new(), &HttpRequest::new("GET", "/mgmt/tm/sys"))
        .unwrap();
}

#[test]
fn many_adaptors_leave_no_token_after_a_failure() {
    let device = device();
    for _ in 0..20 {
        let connection = device.connect();
        let adaptor = Adaptor::open(Device::drivers(&connection), providers()).unwrap();
        let east = adaptor.device("east").unwrap();
        let pool = east.key("ltm/pool", "/Common/web").unwrap();
        east.load(&Call::new(), &[pool]).unwrap_err();
    }
    assert_eq!(device.count(), (20, 0));
}

#[test]
fn a_kept_handle_logs_in_again_after_the_close() {
    let device = device();
    let connection = device.connect();
    let adaptor = Adaptor::open(Device::drivers(&connection), providers()).unwrap();
    read(&connection);
    drop(adaptor.clone());
    assert_eq!(device.count(), (1, 1));
    adaptor.close();
    assert_eq!(device.count(), (1, 0));
    drop(adaptor);
    read(&connection);
    assert_eq!(device.count(), (2, 1));
    drop(connection);
    assert_eq!(device.count(), (2, 0));
}

#[test]
fn an_account_in_each_request_makes_no_login() {
    let device = device();
    let connection = device.connect().with_account_in_each_request();
    let connection = connection.with_account("reader");
    let shell = Connection::shell_over_rest(&connection).unwrap();
    let adaptor = Adaptor::open(Device::drivers(&connection), providers()).unwrap();
    read(&connection);
    shell
        .shell_rest_origin()
        .unwrap()
        .exchange(&Call::new(), &HttpRequest::new("GET", "/mgmt/tm/sys"))
        .unwrap();
    adaptor.close();
    assert_eq!(device.count(), (0, 0));
}

#[test]
fn the_shell_over_rest_shares_the_login() {
    let device = device();
    let connection = device.connect();
    let shell = Connection::shell_over_rest(&connection).unwrap();
    let adaptor = Adaptor::open(
        [(
            "east",
            bigip_control::driver::tmsh::TmshDriver::new(shell.clone()),
        )],
        providers(),
    )
    .unwrap();
    read(&connection);
    drop(connection);
    assert_eq!(device.count(), (1, 1));
    adaptor.close();
    assert_eq!(device.count(), (1, 0));
}

#[test]
fn a_refused_login_goes_once_for_each_load() {
    let device = device();
    device.tokens.lock().unwrap().refuses = true;
    let connection = device.connect();
    let adaptor = Adaptor::open(Device::drivers(&connection), providers()).unwrap();
    let east = adaptor.device("east").unwrap();
    let pool = east.key("ltm/pool", "/Common/web").unwrap();
    for loads in 1..=2 {
        let error = east
            .load(&Call::new(), std::slice::from_ref(&pool))
            .unwrap_err();
        assert_eq!(error.problem().class, Class::Unauthenticated, "{error:?}");
        assert_eq!(device.count(), (loads, 0));
    }
}

#[test]
fn each_adaptor_uses_its_own_provider_or_is_refused() {
    let connection = device().connect();
    let open = |providers| Adaptor::open(Device::drivers(&connection), providers);
    let shared = providers();
    let first = open(shared.clone()).unwrap();
    let same = open(shared).unwrap();
    let refused = open(providers()).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.credentials.shared");
    first.close();
    drop(same);
    open(providers()).unwrap();
}

struct Unpark(std::thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn wait<T>(work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    loop {
        if let Poll::Ready(value) = work.as_mut().poll(&mut Context::from_waker(&waker)) {
            return value;
        }
        std::thread::park();
    }
}

#[test]
fn the_async_adaptor_closes_and_drops() {
    let device = device();
    wait(async {
        for close in [true, false] {
            let connection = device.connect();
            let drivers = vec![(
                "east".to_owned(),
                RestDriver::new(connection.clone()).into(),
            )];
            let adaptor = bigip_control::Adaptor::open(drivers, providers())
                .await
                .unwrap();
            read(&connection);
            if close {
                adaptor.close().await;
                assert_eq!(device.count(), (1, 0));
            }
        }
    });
    assert_eq!(device.count(), (2, 0));
}
