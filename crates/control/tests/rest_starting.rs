// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A REST service that starts does not have its paths yet. The replies are from
//! a restart of the service on 21.1.0.4. They say nothing about an object, so no
//! read takes one as absent, and no recovery settles by one.

#![expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]

use bigip_adaptor::codec::rest::ACCESS_APPLY_ROUTE;
use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::copy::{WAF_COPY_ROUTE, access::ACCESS_COPY_ROUTE};
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::{Appliance, Bound, Source, View, Writes};
use bigip_call::{Call, Class, Problem, RetryPolicy};
use bigip_driver_rest::{RestDriver, is_no_kind};
use bigip_object::{ObjectRef, Presence, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_fixture::{Device, Point};
use bigip_transport_shell_over_rest::ShellOverRest;
use serde_json::json;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// The name of a copy of an access profile.
const COPY: &str = "/P/portal_g0123456789ab";

#[derive(Clone, Copy, Debug)]
enum Starting {
    /// The path has no service, with this status.
    Private(u16),
    /// The path is not public yet. A module that is not provisioned has the
    /// same reply.
    Public,
    /// As `Public`, to a request without a `Content-Type`.
    Empty,
}

const ALL: [Starting; 4] = [
    Starting::Private(404),
    Starting::Private(400),
    Starting::Public,
    Starting::Empty,
];

impl HttpExchange for Starting {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let (status, message) = match self {
            Self::Empty => {
                return Ok(HttpReply {
                    status: 404,
                    headers: vec![("Content-Length".into(), "0".into())],
                    body: vec![],
                });
            }
            Self::Private(status) => (
                *status,
                format!(
                    "URI path {path} not registered.  Please verify URI is supported and wait for /available suffix to be responsive."
                ),
            ),
            Self::Public => (
                404,
                format!(
                    "Public URI path not registered: {}",
                    path.trim_start_matches("/mgmt")
                ),
            ),
        };
        let body = json!({"code": status, "message": message, "kind": ":resterrorresponse"});
        Ok(HttpReply {
            status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }

    fn protects_secrets(&self) -> bool {
        true
    }
}

fn call() -> Call {
    Call::new().retry(RetryPolicy::default().attempts(1))
}

/// A unit that changes a pool, with its fence.
fn unit() -> Unit {
    let codec = Arc::new(RestCodec::new(Device::with_pool("/P/a", &[])));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let view = appliance.load(&call(), &[pool("/P/a")]).unwrap();
    let edit = Edit::Set {
        key: pool("/P/a"),
        path: FieldPath::new(["description"]),
        value: Value::Text("new".into()),
    };
    let preview = appliance.preview(&view, &[edit]);
    preview.units_for_execution()[0].clone()
}

/// Loads one object with a REST codec, or with tmsh through REST.
fn load(starting: Starting, tmsh: bool, key: &ObjectRef) -> Result<View, Problem> {
    let bound = if tmsh {
        let shell = ShellOverRest::new(RestDriver::new(starting));
        Bound::Codec(Arc::new(TmshCodec::new(shell)))
    } else {
        Bound::Codec(Arc::new(RestCodec::new(starting)))
    };
    Appliance::new("east-a", bound, None).load(&call(), std::slice::from_ref(key))
}

fn not_available<T: std::fmt::Debug>(what: &str, starting: Starting, read: Result<T, Problem>) {
    let problem = read.expect_err(what);
    assert_eq!(problem.class, Class::Unavailable, "{what} {starting:?}");
}

#[test]
fn a_path_that_each_device_has_is_not_available() {
    for starting in ALL {
        let codec = RestCodec::new(starting);
        let call = call();
        let key = pool("/P/a");
        not_available("partition", starting, codec.sees_partition(&call, "P"));
        not_available("owner", starting, codec.folder_owner(&call, "/P/x.app"));
        not_available("license", starting, codec.license_status(&call));
        not_available("readiness", starting, codec.baseline_readiness(&call));
        not_available("lock", starting, codec.holds(&call, &key, "t1"));
        not_available("fences", starting, codec.fence_epoch(&call, &key));
        for (kind, name) in [
            ("ltm/data-group/internal", "/P/group"),
            ("ltm/pool", "/P/a"),
            ("net/vlan", "/P/v"),
            ("sys/folder", "/P"),
            ("sys/application/service", "/P/shop.app/shop"),
        ] {
            let read = load(starting, false, &ObjectRef::new(kind, name));
            not_available(kind, starting, read);
        }
        let receipt = Receipt::Rest {
            transaction: 1,
            queue: vec![],
            commit_sent: true,
            at: Some(0),
        };
        let unit = unit();
        let revoked = codec.revoke(&call, &unit, Some(&receipt));
        not_available("revoke", starting, revoked);
        not_available("fence", starting, codec.release(&call, &unit));
        let outcome = codec.resolve(&call, &unit, "run", "run.1", Some(&receipt));
        assert!(
            matches!(outcome, Outcome::InDoubt { .. }),
            "{starting:?} {outcome:?}"
        );
    }
}

#[test]
fn tmsh_over_rest_does_not_read_an_object_as_absent() {
    for starting in ALL {
        let read = load(starting, true, &pool("/P/a"));
        not_available("tmsh", starting, read);
    }
}

/// A device with LTM and no other module. Its LTM lists are empty.
struct OnlyLtm(Starting);

impl HttpExchange for OnlyLtm {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if !request.path.starts_with("/mgmt/tm/ltm/") {
            return self.0.exchange(call, request);
        }
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: json!({"items": []}).to_string().into_bytes(),
        })
    }
}

/// The same reply can say that a module is not provisioned. The object is then
/// not known, and never absent.
#[test]
fn a_kind_of_a_module_is_not_known() {
    for (kind, name) in [
        ("apm/policy/policy-item", "/P/item"),
        ("asm/policy", "/P/waf"),
        ("gtm/pool/a", "/Common/a"),
    ] {
        let key = ObjectRef::new(kind, name);
        for starting in [Starting::Public, Starting::Empty] {
            let codec = Arc::new(RestCodec::new(OnlyLtm(starting)));
            let appliance = Appliance::new("east-a", Bound::Codec(codec), None);
            match appliance.load(&call(), std::slice::from_ref(&key)) {
                Ok(view) => {
                    let found = view.observation(&key).unwrap();
                    assert!(matches!(found.presence, Presence::Unknown(_)), "{found:?}");
                }
                Err(problem) => assert!(is_no_kind(&problem), "{kind}: {problem:?}"),
            }
        }
    }
}

/// A run made the copy, so the device has the module.
#[test]
fn a_copy_that_was_possibly_made_stays_in_doubt() {
    for starting in ALL {
        let codec = RestCodec::new(starting);
        for route in [WAF_COPY_ROUTE, ACCESS_COPY_ROUTE] {
            let mut unit = unit();
            unit.route = route.into();
            let outcome = codec.resolve(&call(), &unit, "run", "run.1", None);
            assert!(
                matches!(outcome, Outcome::InDoubt { .. }),
                "{route} {starting:?} {outcome:?}"
            );
        }
    }
}

/// The device does not know the transaction or the import, and has no copy. The
/// attempt ends only when its request can no longer take effect.
#[test]
fn an_unknown_copy_is_settled_by_the_time_of_its_request() {
    let codec = RestCodec::new(Device::default());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    for (at, ends) in [(now.as_secs(), false), (now.as_secs() - 600, true)] {
        let access = Receipt::Rest {
            transaction: 7,
            queue: vec![],
            commit_sent: true,
            at: Some(at),
        };
        let waf = Receipt::Apply {
            owner: ObjectRef::new("asm/policy", COPY),
            task: None,
            active_before: None,
            sent: true,
            at: Some(at),
        };
        for (route, receipt) in [(ACCESS_COPY_ROUTE, access), (WAF_COPY_ROUTE, waf)] {
            let mut unit = unit();
            unit.route = route.into();
            unit.key = ObjectRef::new("apm/profile/access", COPY);
            let outcome = codec.resolve(&call(), &unit, "run", "run.1", Some(&receipt));
            assert_eq!(
                matches!(outcome, Outcome::NotCommitted { .. }),
                ends,
                "{route} {outcome:?}"
            );
            assert!(
                ends || matches!(
                    outcome,
                    Outcome::InDoubt {
                        receipt: Some(_),
                        ..
                    }
                )
            );
        }
    }
}

/// An object that exists, whose first read comes while the service starts. The
/// create and the delete of it must not look right.
#[test]
fn a_preview_does_not_take_an_empty_reply_as_absence() {
    for name in ["/Common/a", "/P/a"] {
        let device = Device::with_pool(name, &[]);
        let codec = Arc::new(RestCodec::new(device.clone()));
        let writes = Writes {
            transactions: codec.clone(),
            source: codec.clone(),
        };
        let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
        let key = pool(name);
        device.fault_at("GET", "/ltm/pool/", Point::Reply(404, ""));
        let first = appliance.load(&call(), std::slice::from_ref(&key));
        not_available(name, Starting::Empty, first);

        // A second try finds the object.
        let view = appliance.load(&call(), std::slice::from_ref(&key)).unwrap();
        let create = Edit::Add {
            key: key.clone(),
            fields: std::collections::BTreeMap::new(),
        };
        assert_ne!(appliance.preview(&view, &[create]).blockers, []);
        let delete = Edit::Delete { key: key.clone() };
        let preview = appliance.preview(&view, &[delete]);
        assert_eq!(preview.units_for_execution().len(), 1);
    }
}

/// A service that has its own paths, but not yet those of the traffic modules.
/// It has no data group.
struct WithoutModules(Starting);

impl HttpExchange for WithoutModules {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if !request.path.contains("/ltm/data-group/") {
            return self.0.exchange(call, request);
        }
        let body = json!({"code": 404, "message": "01020036:3: The object was not found."});
        Ok(HttpReply {
            status: 404,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

/// The unit that makes a draft of an LTM policy.
fn draft() -> Unit {
    let device = Device::with_pool("/P/a", &[]);
    device.add_ltm_policy("/P/lp", &[]);
    let codec = Arc::new(RestCodec::new(device));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let key = ObjectRef::new("ltm/policy", "/P/lp");
    let view = appliance.load(&call(), std::slice::from_ref(&key)).unwrap();
    let edit = Edit::Set {
        key,
        path: FieldPath::new(["strategy"]),
        value: Value::Text("/Common/all-match".into()),
    };
    let preview = appliance.preview(&view, &[edit]);
    preview.units_for_execution()[0].clone()
}

#[test]
fn a_copy_or_a_draft_does_not_count_as_removed() {
    let mut copy = unit();
    copy.route = ACCESS_COPY_ROUTE.into();
    copy.key = ObjectRef::new("apm/profile/access", COPY);
    assert_ne!(bigip_adaptor::copy::logical_name(COPY), COPY);
    let draft = draft();
    assert!(bigip_adaptor::copy::made_draft(&draft).is_some());
    for starting in ALL {
        let codec = RestCodec::new(WithoutModules(starting));
        for unit in [&copy, &draft] {
            let removed = codec.unstage(&call(), unit);
            assert!(removed.is_err(), "{} {starting:?}", unit.key);
        }
    }
}

struct NoReceipt;

impl Recorder for NoReceipt {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        panic!("sent {receipt:?}")
    }
}

/// Without the active generation, the apply of a profile has nothing to compare
/// its result with, so it does not start.
#[test]
fn an_apply_needs_the_active_generation() {
    let mut unit = unit();
    unit.route = ACCESS_APPLY_ROUTE.into();
    unit.key = ObjectRef::new("apm/profile/access", "/P/portal");
    for starting in ALL {
        let codec = RestCodec::new(WithoutModules(starting));
        let outcome = codec.submit(&call(), &unit, "run", "run.1", &NoReceipt);
        let Outcome::NotCommitted { proof, cause } = outcome else {
            panic!("{starting:?} {outcome:?}");
        };
        assert_eq!(proof, Proof::NotSent);
        let text = cause.native.text.unwrap_or_default();
        let empty = matches!(starting, Starting::Empty);
        assert!(empty || text.contains("/apm/profile/access/"), "{text}");
    }
}
