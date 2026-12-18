// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::Arc,
    sync::atomic::{AtomicUsize, Ordering},
};

use bigip_device::{
    api::{Api, Change as RestChange, Class, Error as ApiError},
    appliance::Appliance,
    http::{HeaderMap, Method},
    http::{Request, Response},
    managed::{
        ReadError, TmshList, TmshTransport,
        tmsh::{Argument, Change, ChangeError, ChangeTransport, Command, Query, Verb, Writer},
    },
    routes::bind_uncatalogued,
    secrets::{SecretField, SecretState, SecretWriteError},
    transport::{self, Authentication, Client, Delivery, Options, Transport},
};
use bigip_model::{
    Report,
    secret::{SecretLookup, SecretToken},
};
use bigip_secrets::{ResolverError, SecretValue};
use serde_json::{Value, json};

use crate::{Script, Step, answered, identity, local_device, lost_response};

const VALUE: &str = "sentinel-hunter2";
const MONITOR: &str = "/Common/probe";
const PATH: &str = "/mgmt/tm/ltm/monitor/http/~Common~probe";

type Resolved = Result<Option<SecretValue>, ResolverError>;
type Resolver = fn(&SecretLookup) -> Resolved;

#[expect(clippy::unnecessary_wraps, reason = "a resolver returns a result")]
fn found(lookup: &SecretLookup) -> Resolved {
    assert_eq!(lookup.location, "checkout-probe");
    Ok(Some(VALUE.to_owned().into()))
}

fn token() -> SecretToken {
    SecretToken::new("checkout-probe").unwrap()
}

fn field(name: &str) -> SecretField {
    SecretField::new("ltm monitor http".parse().unwrap(), MONITOR, name).unwrap()
}

fn report(error: &(dyn std::error::Error + 'static)) -> String {
    let text = format!("{} {error:?}", Report::new(error));
    assert!(!text.contains("sentinel"), "{text}");
    text
}

#[test]
fn the_driver_gets_the_value_only_for_the_request() {
    let script = Script::new([Step::json("PATCH", PATH, &json!({}))
        .sending(json!({"username": "probe", "password": VALUE}))]);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let api = Api::new(&script).with_secrets(move |lookup: &SecretLookup| {
        counter.fetch_add(1, Ordering::Relaxed);
        found(lookup)
    });
    let endpoint = bind_uncatalogued("/mgmt/tm/ltm/monitor/http/{id}", &[MONITOR]).unwrap();
    let payload = json!({"username": "probe", "password": token()});
    api.change(&endpoint, RestChange::Modify(&payload), HeaderMap::new())
        .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(payload["password"], json!({"secret": "checkout-probe"}));
    api.check_secret(&token()).unwrap();
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_token_that_has_no_value_sends_nothing() {
    let script = Script::new([]);
    let endpoint = bind_uncatalogued("/mgmt/tm/ltm/monitor/http/{id}", &[MONITOR]).unwrap();
    let send = |api: &Api<&Script>, payload: Value| {
        let error = api
            .change(&endpoint, RestChange::Modify(&payload), HeaderMap::new())
            .unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
        error
    };
    let password = json!({"password": token()});
    let without = Api::new(&script);
    let Err(error) = without.check_secret(&token()) else {
        panic!("there is no resolver");
    };
    assert_eq!(error.reason(), "no_resolver");
    assert!(matches!(
        send(&without, password.clone()),
        ApiError::Secret(_)
    ));
    let resolvers: [(&str, Resolver); 3] = [
        ("not_found", |_| Ok(None)),
        ("resolver_failed", |_| Err(format!("bad {VALUE}").into())),
        ("invalid_value", |_| {
            Ok(Some("$M$ab$sentinel".to_owned().into()))
        }),
    ];
    for (reason, resolver) in resolvers {
        let error = send(&Api::new(&script).with_secrets(resolver), password.clone());
        let ApiError::Secret(secret) = &error else {
            panic!("{error}");
        };
        assert_eq!(secret.reason(), reason);
        assert!(!Report::new(&error).to_string().contains("sentinel"));
    }
    let api = Api::new(&script).with_secrets(found);
    for payload in [
        json!({"description": token()}),
        json!({"password": {"secret": 1}}),
    ] {
        assert!(matches!(send(&api, payload), ApiError::Token(_)));
    }
}

#[test]
fn a_transaction_gets_no_secret() {
    let script = Script::new([Step::json(
        "POST",
        "/mgmt/tm/transaction",
        &json!({"kind": "tm:transactionstate", "transId": 42, "state": "STARTED"}),
    )
    .sending(json!({}))]);
    let api = Api::new(&script).with_secrets(found);
    let id = api.begin().unwrap();
    let payload = json!({"password": token()});
    let error = api
        .enqueue(id, Method::PATCH, PATH, &payload, HeaderMap::new())
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
    assert!(matches!(error, ApiError::SecretInTransaction(field) if field == "/password"));
}

/// A value written in place of a token is a secret too.
#[test]
fn a_transaction_gets_no_literal_secret() {
    let script = Script::new([Step::json(
        "POST",
        "/mgmt/tm/transaction",
        &json!({"kind": "tm:transactionstate", "transId": 42, "state": "STARTED"}),
    )
    .sending(json!({}))]);
    let api = Api::new(&script);
    let id = api.begin().unwrap();
    let payload = json!({"description": "probe", "password": VALUE});
    let error = api
        .enqueue(id, Method::PATCH, PATH, &payload, HeaderMap::new())
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
    assert!(!Report::new(&error).to_string().contains("hunter2"));
    assert!(matches!(error, ApiError::SecretInTransaction(field) if field == "/password"));
}

/// A transport that does not verify the certificate of a remote appliance.
struct Unverified<'a>(&'a Script);

impl Transport for Unverified<'_> {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        self.0.send(request)
    }

    fn protects_secrets(&self) -> bool {
        false
    }
}

/// Another host could read a secret over a connection that does not verify
/// the certificate, so a request with one is not sent. Other requests are.
#[test]
fn a_secret_needs_a_verified_connection() {
    let script = Script::new([]);
    let api = Api::new(Unverified(&script)).with_secrets(found);
    let endpoint = bind_uncatalogued("/mgmt/tm/ltm/monitor/http/{id}", &[MONITOR]).unwrap();
    for payload in [json!({"password": token()}), json!({"password": VALUE})] {
        let error = api
            .change(&endpoint, RestChange::Modify(&payload), HeaderMap::new())
            .unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
        assert!(matches!(error, ApiError::SecretWithoutTls(field) if field == "/password"));
    }

    let options = |verify_tls| Options {
        verify_tls,
        ..Options::default()
    };
    let basic = || Authentication::Basic {
        user: "admin",
        password: "x",
    };
    for (authority, verify_tls, protects) in [
        ("bigip.example:443", true, true),
        ("bigip.example:443", false, false),
        ("192.0.2.1:443", false, false),
        // This host, without the variable of a test fixture.
        ("127.0.0.1:8443", false, false),
    ] {
        let client = Client::new(authority, basic(), &options(verify_tls)).unwrap();
        assert_eq!(client.protects_secrets(), protects, "{authority}");
    }
}

/// The steps of one write. The last read shows these fields.
fn write(after: &Value) -> Vec<Step> {
    let mut object = json!({"fullPath": MONITOR, "name": "probe"});
    let before = Step::json("GET", PATH, &object);
    object
        .as_object_mut()
        .unwrap()
        .extend(after.as_object().unwrap().clone());
    let mut steps = Vec::from(local_device("lab"));
    steps.extend([
        before,
        Step::json("PATCH", PATH, &json!({})).sending(json!({"password": VALUE})),
        Step::json("GET", PATH, &object),
    ]);
    steps.extend(local_device("lab"));
    steps
}

fn appliance(script: &Script) -> Appliance<&Script> {
    Appliance::for_test(
        Api::new(script).with_secrets(found),
        identity("machineId:lab"),
    )
}

#[test]
fn a_write_reads_the_field_again() {
    for (after, state) in [
        (json!({"password": "$M$ab$sealed"}), SecretState::Encrypted),
        (
            json!({"passwordEncrypted": "$M$ab$sealed"}),
            SecretState::Encrypted,
        ),
        (json!({}), SecretState::NotShown),
        (json!({"password": "****"}), SecretState::NotShown),
    ] {
        let script = Script::new(write(&after));
        let result = appliance(&script).write_secret(&field("password"), &token());
        assert_eq!(result.unwrap(), state);
        assert!(script.0.borrow().is_empty());
    }
    let script = Script::new(write(&json!({"password": VALUE})));
    let error = appliance(&script)
        .write_secret(&field("password"), &token())
        .unwrap_err();
    assert_eq!(error.reason(), "not_encrypted");
    report(&error);
}

#[test]
fn a_write_tells_how_far_it_came() {
    /// Replaces one step, and removes the steps after it.
    fn failed_at(index: usize, change: impl FnOnce(&mut Step)) -> SecretWriteError {
        let mut steps = write(&json!({}));
        steps.truncate(index + 1);
        change(&mut steps[index]);
        let script = Script::new(steps);
        let error = appliance(&script)
            .write_secret(&field("password"), &token())
            .unwrap_err();
        assert!(script.0.borrow().is_empty());
        report(&error);
        error
    }
    let absent = json!({"code": 404, "apiError": 3, "message": "01020036:3: The requested Monitor (/Common/probe) was not found."});
    let error = failed_at(2, |step| *step = answered("GET", PATH, 404, &absent));
    assert_eq!(error.reason(), "not_written");
    assert_eq!(error.class(), Some(Class::NotFound));

    let error = failed_at(3, |step| step.reply = Err(lost_response()));
    assert_eq!(error.reason(), "uncertain");
    assert_eq!(error.delivery(), Delivery::MaybeDelivered);

    let refused = json!({"code": 400, "message": format!("{VALUE} is not valid")});
    let error = failed_at(3, |step| {
        step.reply = answered("PATCH", PATH, 400, &refused).reply;
    });
    assert_eq!(error.reason(), "refused");

    let error = failed_at(4, |step| step.reply = Err(lost_response()));
    assert_eq!(error.reason(), "unconfirmed");

    let mut steps = write(&json!({}));
    steps.truncate(3);
    let script = Script::new(steps);
    let without = Appliance::for_test(Api::new(&script), identity("machineId:lab"));
    let error = without
        .write_secret(&field("password"), &token())
        .unwrap_err();
    assert_eq!(error.reason(), "no_resolver");
}

#[test]
fn only_a_field_for_a_secret_of_one_object_is_possible() {
    let select = |object: &str, field: &str| {
        SecretField::new("ltm monitor http".parse().unwrap(), object, field).is_ok()
    };
    assert!(select(MONITOR, "password") && select(MONITOR, "api-password"));
    assert!(!select(MONITOR, "description") && !select(MONITOR, "a b password"));
    assert!(!select("", "password") && !select("/Common/*", "password"));
    let parts = json!({"component": "ltm rule", "object": "/Common/r", "field": "description"});
    assert!(serde_json::from_value::<SecretField>(parts).is_err());
}

/// Answers each read with the next text, and keeps each change.
struct Tmsh {
    answers: RefCell<VecDeque<&'static str>>,
    sent: RefCell<Vec<String>>,
}

impl Tmsh {
    fn new(answers: impl IntoIterator<Item = &'static str>) -> Self {
        Self {
            answers: RefCell::new(answers.into_iter().collect()),
            sent: RefCell::default(),
        }
    }
}

impl TmshTransport for &Tmsh {
    fn list(&self, _: &TmshList) -> Result<String, ReadError> {
        let answer = self.answers.borrow_mut().pop_front();
        answer
            .map(Into::into)
            .ok_or_else(|| ReadError::TmshRefused("not found".into()))
    }
}

impl ChangeTransport for &Tmsh {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        let command = change.shell_command();
        assert!(!command.contains(VALUE));
        if change.has_secret() {
            let input = change.input().unwrap_or_default().into();
            self.sent.borrow_mut().push(input);
            return Ok(String::new());
        }
        // The monitor has two options for a secret.
        let option = command.trim_end_matches('\'').rsplit(' ').next().unwrap();
        Err(ChangeError::Refused {
            message: if ["password", "api-password"].contains(&option) {
                format!("Syntax Error: \"{option}\" requires a value")
            } else {
                "Syntax Error: one or more properties must be specified".into()
            },
            change: command.into(),
        })
    }
}

const BEFORE: &str = "ltm monitor http /Common/probe {\n    interval 5\n}\n";
const AFTER: &str = "ltm monitor http /Common/probe {\n    api-password $M$ab$sealed\n}\n";
const HIDDEN: &str = "ltm monitor http /Common/probe {\n    api-password \"****\"\n}\n";
const CLEAR: &str = "ltm monitor http /Common/probe {\n    api-password sentinel\n}\n";

#[test]
fn tmsh_gets_the_value_on_its_input() {
    let device = Tmsh::new([BEFORE, AFTER]);
    let writer = Writer::new(&device).with_secrets(found);
    let state = writer.write_secret(&field("apiPassword"), &token());
    assert_eq!(state.unwrap(), SecretState::Encrypted);
    assert_eq!(
        device.sent.take(),
        [format!(
            "modify ltm monitor http {MONITOR} api-password {VALUE}\n"
        )]
    );

    let device = Tmsh::new([BEFORE, CLEAR]);
    let writer = Writer::new(&device).with_secrets(found);
    let error = writer
        .write_secret(&field("api-password"), &token())
        .unwrap_err();
    assert!(matches!(error, SecretWriteError::NotEncrypted(_)));
    report(&error);

    let device = Tmsh::new([]);
    let writer = Writer::new(&device).with_secrets(found);
    let error = writer
        .write_secret(&field("password"), &token())
        .unwrap_err();
    assert_eq!(error.reason(), "not_written");

    let device = Tmsh::new([BEFORE]);
    let absent = |_: &SecretLookup| -> Resolved { Ok(None) };
    let error = Writer::new(&device)
        .with_secrets(absent)
        .write_secret(&field("password"), &token())
        .unwrap_err();
    assert_eq!(error.reason(), "not_found");
    assert_eq!(device.sent.take(), [""; 0]);
}

#[test]
fn tmsh_gets_no_value_for_an_option_that_does_not_exist() {
    let device = Tmsh::new([BEFORE]);
    let error = Writer::new(&device)
        .with_secrets(found)
        .write_secret(&field("secret"), &token())
        .unwrap_err();
    assert_eq!(error.reason(), "not_written");
    assert!(report(&error).contains("one or more properties"));
    assert_eq!(device.sent.take(), [""; 0]);
}

#[test]
fn a_role_that_sees_no_secret_is_not_an_error() {
    let device = Tmsh::new([BEFORE, HIDDEN]);
    let state = Writer::new(&device)
        .with_secrets(found)
        .write_secret(&field("api-password"), &token());
    assert_eq!(state.unwrap(), SecretState::NotShown);
}

#[test]
fn tmsh_gets_a_token_only_after_an_option_for_a_secret() {
    let device = Tmsh::new([]);
    let command = || Command::new(Verb::Create, "ltm monitor http".parse().unwrap()).named(MONITOR);
    let refused = |writer: &Writer<&Tmsh>, command: &Command| {
        let error = writer.run(command).unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
        report(&error)
    };
    let writer = Writer::new(&device);
    let text = refused(&writer, &command().argument("password").argument(token()));
    assert!(text.contains("needs a secret resolver"), "{text}");
    let writer = Writer::new(&device).with_secrets(found);
    let text = refused(
        &writer,
        &command().argument("description").argument(token()),
    );
    assert!(
        text.contains("is not after an option for a secret"),
        "{text}"
    );
    let word_none = |_: &SecretLookup| -> Resolved { Ok(Some("none".to_owned().into())) };
    let none = Writer::new(&device).with_secrets(word_none);
    refused(&none, &command().argument("password").argument(token()));
    assert_eq!(device.sent.take(), [""; 0]);

    let nested = Argument::block([Argument::from("passphrase"), Argument::from(token())]);
    writer
        .run(&command().argument("cert").argument(nested))
        .unwrap();
    let sent = device.sent.take();
    assert!(
        sent[0].ends_with(&format!("cert {{ passphrase {VALUE} }}\n")),
        "{sent:?}"
    );

    let query = Query::list("ltm monitor http".parse().unwrap()).argument(token());
    assert!(writer.read(&query).is_err());
}
