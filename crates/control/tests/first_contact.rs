// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use bigip_control::baseline::first_contact::CredentialState;
use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::secret::{SecretLookup, SecretToken};
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};

const EXPIRED: &str = r#"{"code":401,"message":"Authentication failed: Password expired. Update password via /mgmt/shared/authz/users."}"#;
const ACTIVE: &str = r#"{"entries":{"local":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}"#;
const AUTHORIZATION: &str = "Basic YWRtaW46ZHVtbXktcGFzc3dvcmQ=";

struct Exchange {
    verified: bool,
    reply: Result<HttpReply, Problem>,
    requests: Arc<AtomicUsize>,
}

impl HttpExchange for Exchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/mgmt/tm/sys/version");
        assert_eq!(request.header_value("Authorization"), Some(AUTHORIZATION));
        assert!(!format!("{request:?}").contains(AUTHORIZATION));
        assert_eq!(request.body, [] as [u8; 0]);
        self.reply.clone()
    }

    fn protects_secrets(&self) -> bool {
        self.verified
    }
}

fn open(
    verified: bool,
    reply: Result<HttpReply, Problem>,
    requests: &Arc<AtomicUsize>,
    resolutions: &Arc<AtomicUsize>,
) -> Device {
    let connection = Connection::exchange(Exchange {
        verified,
        reply,
        requests: requests.clone(),
    })
    .with_account("admin");
    let resolutions = resolutions.clone();
    let resolver = move |lookup: &SecretLookup| {
        assert_eq!(lookup.location, "bootstrap");
        resolutions.fetch_add(1, Ordering::SeqCst);
        Ok(Some("dummy-password".to_owned().into()))
    };
    let providers = Providers::in_memory().secrets(Arc::new(resolver));
    Adaptor::open([("edge", RestDriver::new(connection))], providers)
        .unwrap()
        .device("edge")
        .unwrap()
}

fn reply(status: u16, body: &str) -> HttpReply {
    HttpReply {
        status,
        headers: vec![],
        body: body.as_bytes().to_vec(),
    }
}

#[test]
fn the_probe_distinguishes_expiration_from_ordinary_refusal_and_login() {
    for (http, expected) in [
        (reply(401, EXPIRED), CredentialState::Expired),
        (reply(200, ACTIVE), CredentialState::Active),
        (
            reply(401, r#"{"code":401,"message":"unauthorized"}"#),
            CredentialState::Unconfirmed { status: 401 },
        ),
        (
            reply(200, "<html>proxy page</html>"),
            CredentialState::Unconfirmed { status: 200 },
        ),
        (
            reply(503, EXPIRED),
            CredentialState::Unconfirmed { status: 503 },
        ),
    ] {
        let requests = Arc::new(AtomicUsize::new(0));
        let resolutions = Arc::new(AtomicUsize::new(0));
        let device = open(true, Ok(http), &requests, &resolutions);
        let token = SecretToken::new("bootstrap").unwrap();
        assert_eq!(
            device.first_contact(&Call::new(), &token).unwrap(),
            expected
        );
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        assert_eq!(resolutions.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn an_unverified_connection_and_a_cancelled_probe_are_refused_before_resolution() {
    let requests = Arc::new(AtomicUsize::new(0));
    let resolutions = Arc::new(AtomicUsize::new(0));
    let token = SecretToken::new("bootstrap").unwrap();
    let device = open(false, Ok(reply(401, EXPIRED)), &requests, &resolutions);
    let error = device.first_contact(&Call::new(), &token).unwrap_err();
    assert_eq!(error.problem().code, "bigip.secret.not-allowed");

    let call = Call::new();
    call.cancel();
    let device = open(true, Ok(reply(401, EXPIRED)), &requests, &resolutions);
    let error = device.first_contact(&call, &token).unwrap_err();
    assert_eq!(error.problem().class, Class::Cancelled);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_eq!(resolutions.load(Ordering::SeqCst), 0);
}

#[test]
fn an_exchange_failure_keeps_delivery_and_redacts_the_entire_error_chain() {
    let requests = Arc::new(AtomicUsize::new(0));
    let resolutions = Arc::new(AtomicUsize::new(0));
    let native = Problem::new(Class::Unavailable, "fixture.error", AUTHORIZATION)
        .delivered(Delivery::MaybeDelivered)
        .caused_by(Problem::new(
            Class::Internal,
            "fixture.cause",
            "dummy-password",
        ));
    let device = open(true, Err(native), &requests, &resolutions);
    let error = device
        .first_contact(&Call::new(), &SecretToken::new("bootstrap").unwrap())
        .unwrap_err();
    assert_eq!(error.problem().delivery, Delivery::MaybeDelivered);
    let rendered = format!("{error:?} {error}");
    assert!(!rendered.contains(AUTHORIZATION) && !rendered.contains("dummy-password"));
    assert_eq!(requests.load(Ordering::SeqCst), 1);
}

mod rotation {
    use super::*;
    use bigip_control::Error;
    use bigip_execution::{FileStore, RunState, Store, run_id};

    const NEW: &str = "Basic YWRtaW46bmV4dC1wYXNzcGhyYXNl";
    const CHANGE: &str = "/mgmt/shared/authz/users/admin";

    #[derive(Debug)]
    enum Apply {
        Answered,
        LoseAcknowledgement,
        LoseBeforeEffect,
    }

    struct Lab {
        journal: std::path::PathBuf,
        mode: Apply,
        patches: AtomicUsize,
        changed: std::sync::atomic::AtomicBool,
    }

    impl HttpExchange for Lab {
        fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let auth = request.header_value("Authorization");
            if request.method == "GET" && request.path == "/mgmt/tm/sys/version" {
                if self.changed.load(Ordering::SeqCst) {
                    return Ok(if auth == Some(NEW) {
                        reply(200, ACTIVE)
                    } else {
                        reply(401, "{}")
                    });
                }
                return Ok(if auth == Some(AUTHORIZATION) {
                    reply(401, EXPIRED)
                } else {
                    reply(401, "{}")
                });
            }
            assert_eq!(request.method, "PATCH");
            assert_eq!(request.path, CHANGE);
            assert_eq!(auth, Some(AUTHORIZATION));
            let description = format!("{request:?}");
            assert!(
                !description.contains(AUTHORIZATION) && !description.contains("next-passphrase")
            );
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&request.body).unwrap(),
                serde_json::json!({"oldPassword":"dummy-password","password":"next-passphrase"})
            );
            let store = FileStore::open(&self.journal).unwrap();
            let record = store.get(&run_id("rotate")).unwrap().unwrap();
            assert_eq!(
                record.attempts[0].receipt,
                Some(
                    bigip_adaptor::port::Receipt::Single {
                        step: 1,
                        sent: true
                    }
                    .to_json()
                )
            );
            assert_eq!(self.patches.fetch_add(1, Ordering::SeqCst), 0);
            if !matches!(self.mode, Apply::LoseBeforeEffect) {
                self.changed.store(true, Ordering::SeqCst);
            }
            match self.mode {
                Apply::Answered => Ok(reply(200, r#"{"encryptedPassword":"sentinel-for-log"}"#)),
                _ => Err(
                    Problem::new(Class::Unavailable, "fixture.lost", "body withheld")
                        .delivered(Delivery::MaybeDelivered),
                ),
            }
        }

        fn protects_secrets(&self) -> bool {
            true
        }
    }

    fn adaptor(lab: &Arc<Lab>, providers: Providers) -> Adaptor {
        adaptor_at(lab, providers, "bigip.example:443")
    }

    fn adaptor_at(lab: &Arc<Lab>, providers: Providers, origin: &str) -> Adaptor {
        let connection = Connection::exchange(lab.clone())
            .with_account("admin")
            .with_authority(origin)
            .unwrap();
        let resolver = |lookup: &SecretLookup| {
            assert_eq!(lookup.version.as_deref(), Some("v1"));
            Ok(Some(
                match lookup.location.as_str() {
                    "bootstrap" => "dummy-password",
                    "next" => "next-passphrase",
                    _ => panic!("unexpected lookup"),
                }
                .to_owned()
                .into(),
            ))
        };
        Adaptor::open(
            [("edge", RestDriver::new(connection))],
            providers.secrets(Arc::new(resolver)),
        )
        .unwrap()
    }

    fn token(name: &str) -> SecretToken {
        SecretToken::new(name).unwrap().with_version("v1").unwrap()
    }

    #[test]
    fn the_expired_password_change_is_durable_and_an_uncertain_send_is_never_replayed() {
        for (index, mode) in [
            Apply::Answered,
            Apply::LoseAcknowledgement,
            Apply::LoseBeforeEffect,
        ]
        .into_iter()
        .enumerate()
        {
            let journal = std::env::temp_dir().join(format!(
                "bigip-first-contact-{}-{index}",
                std::process::id()
            ));
            std::fs::create_dir(&journal).unwrap();
            let lab = Arc::new(Lab {
                journal: journal.clone(),
                mode,
                patches: AtomicUsize::new(0),
                changed: std::sync::atomic::AtomicBool::new(false),
            });
            let adaptor_first = adaptor(&lab, Providers::journal(&journal).unwrap());
            let device = adaptor_first.device("edge").unwrap();
            let call = Call::new();
            let mut tx = device
                .first_contact_password(token("bootstrap"), token("next"), Some("rotate"))
                .unwrap();
            assert!(tx.preview().is_ready(), "{:?}", tx.preview().blockers);
            assert_eq!(
                tx.preview().units[0].writes,
                ["device.management-account.admin.password"]
            );
            assert_eq!(tx.preview().irreversible.len(), 1);
            let preview = tx.stored().to_string();
            assert!(!preview.contains("dummy-password") && !preview.contains("bigip.example:443"));
            let blocked = tx.submit(&call).unwrap_err();
            assert_eq!(blocked.problem().code, "bigip.qualify.irreversible");
            tx.accept_irreversible();
            tx.set_audit(bigip_control::AuditPolicy::Always);
            let result = tx.commit(&call);
            let id = tx.run().unwrap().id().to_owned();
            drop(tx);
            drop(adaptor_first);
            let reopened = adaptor(&lab, Providers::journal(&journal).unwrap());
            let run = reopened.run(&id).unwrap();

            match lab.mode {
                Apply::Answered => {
                    assert!(result.unwrap().is_committed());
                    assert!(run.outcome(&call).unwrap().is_committed());
                }
                Apply::LoseAcknowledgement => {
                    assert!(matches!(result, Err(Error::InDoubt(_))));
                    let without_account = Adaptor::open(
                        [("edge", RestDriver::new(Connection::exchange(lab.clone())))],
                        Providers::journal(&journal).unwrap(),
                    )
                    .unwrap();
                    assert!(matches!(
                        without_account.run(&id).unwrap().outcome(&call),
                        Err(Error::InDoubt(_))
                    ));
                    assert!(!run.outcome(&call).unwrap().is_committed());
                    let record = FileStore::open(&journal)
                        .unwrap()
                        .get(&id)
                        .unwrap()
                        .unwrap();
                    assert_eq!(record.state, RunState::Satisfied);
                }
                Apply::LoseBeforeEffect => {
                    assert!(matches!(result, Err(Error::InDoubt(_))));
                    for _ in 0..2 {
                        assert!(matches!(run.outcome(&call), Err(Error::InDoubt(_))));
                    }
                }
            }
            assert_eq!(lab.patches.load(Ordering::SeqCst), 1);
            let persisted = std::fs::read_to_string(journal.join(format!("{id}.json"))).unwrap();
            for value in [
                "dummy-password",
                "next-passphrase",
                "sentinel-for-log",
                AUTHORIZATION,
                NEW,
            ] {
                assert!(!persisted.contains(value));
            }
            std::fs::remove_dir_all(&journal).unwrap();
        }
    }

    #[test]
    fn only_a_durable_run_on_the_reviewed_origin_can_change_an_expired_password() {
        let journal = std::env::temp_dir().join(format!(
            "bigip-first-contact-qualify-{}",
            std::process::id()
        ));
        std::fs::create_dir(&journal).unwrap();
        let lab = Arc::new(Lab {
            journal: journal.clone(),
            mode: Apply::Answered,
            patches: AtomicUsize::new(0),
            changed: std::sync::atomic::AtomicBool::new(true),
        });
        let call = Call::new();
        let memory = adaptor(&lab, Providers::in_memory());
        let device = memory.device("edge").unwrap();
        let mut tx = device
            .first_contact_password(token("bootstrap"), token("next"), Some("rotate"))
            .unwrap();
        tx.accept_irreversible();
        let blocked = tx.submit(&call).unwrap_err();
        assert_eq!(blocked.problem().code, "bigip.qualify.capability");

        let different = adaptor_at(
            &lab,
            Providers::journal(&journal).unwrap(),
            "other.example:443",
        );
        let mut restored = different
            .device("edge")
            .unwrap()
            .restore(&tx.stored())
            .unwrap();
        restored.accept_irreversible();
        let blocked = restored.submit(&call).unwrap_err();
        assert_eq!(blocked.problem().code, "bigip.preview.changed");

        let normal = adaptor(&lab, Providers::journal(&journal).unwrap());
        let mut restored = normal
            .device("edge")
            .unwrap()
            .restore(&tx.stored())
            .unwrap();
        restored.accept_irreversible();
        let blocked = restored.commit(&call).unwrap_err();
        assert_eq!(blocked.problem().code, "bigip.preview.changed");
        assert_eq!(lab.patches.load(Ordering::SeqCst), 0);
        std::fs::remove_dir_all(&journal).unwrap();
    }
}
