// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A create without proof that it committed, when the device has an object
//! with its name.

use std::collections::BTreeMap;

use bigip_adaptor::codec::{rest, tmsh};
use bigip_adaptor::port::{ChangeSet, Outcome, Receipt, Transactions, Unit};
use bigip_call::{Call, Problem};
use bigip_object::{ObjectRef, Observation, Presence, Provenance, Value};
use bigip_planner::{Change, Operation};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use serde_json::json;

const POOL: &str = "/P/shop";

/// A device with one pool, which has this description.
struct Other(&'static str);

impl HttpExchange for Other {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET", "a recovery sends no change");
        let pool = request.path.starts_with("/mgmt/tm/ltm/pool/~P~shop");
        let body = if pool {
            json!({
                "kind": "tm:ltm:pool:poolstate", "name": "shop", "partition": "P",
                "fullPath": POOL, "generation": 7, "description": self.0,
                "membersReference": {"isSubcollection": true, "items": []},
            })
        } else {
            json!({"code": 404, "message": "01020036:3: not found"})
        };
        Ok(HttpReply {
            status: if pool { 200 } else { 404 },
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

impl TmshCarrier for Other {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().expect("a recovery only reads");
        let stdout = if command.contains("list ltm pool") {
            format!("ltm pool P/shop {{\n    description {}\n}}\n", self.0)
        } else {
            String::new()
        };
        Ok(TmshReply {
            stdout,
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

fn create() -> ChangeSet {
    let key = ObjectRef::new("ltm/pool", POOL);
    let provenance = Provenance {
        source: "fixture".into(),
        revision: None,
        complete: true,
    };
    let mut absent = Observation::present("east-a", key.clone(), provenance);
    absent.presence = Presence::Absent;
    let fields = BTreeMap::from([("description".into(), Value::from("ours"))]);
    ChangeSet {
        baselines: vec![absent],
        operations: vec![Operation {
            target: key,
            field: None,
            change: Change::Create(fields),
            inverse: Change::Delete,
        }],
    }
}

fn check(driver: &str, codec: &dyn Transactions, unit: &Unit, equal: bool) {
    let outcome = codec.resolve(&Call::new(), unit, "run", "attempt", None);
    match outcome {
        Outcome::Satisfied { readback } => {
            assert!(equal, "{driver}: the object has other content");
            let audit = readback.audit.unwrap();
            let paths: Vec<_> = audit.fields.iter().map(|f| f.path.as_str()).collect();
            assert_eq!(paths, ["ltm pool /P/shop", "ltm pool /P/shop.description"]);
        }
        Outcome::NotCommitted { .. } => assert!(!equal, "{driver}"),
        other => panic!("{driver}: {other:?}"),
    }
}

#[test]
fn an_object_with_other_content_does_not_satisfy_a_create() {
    for (description, equal) in [("ours", true), ("theirs", false)] {
        let unit = rest::units(&create()).unwrap().remove(0);
        check(
            "rest",
            &rest::RestCodec::new(Other(description)),
            &unit,
            equal,
        );
        let unit = tmsh::units(&create()).unwrap().remove(0);
        check(
            "tmsh",
            &tmsh::TmshCodec::new(Other(description)),
            &unit,
            equal,
        );
    }
}

#[test]
fn a_lost_create_without_its_fence_stays_in_doubt() {
    let sent = Receipt::Rest {
        transaction: 7,
        queue: vec![],
        commit_sent: true,
        at: None,
    };
    let submitted = Receipt::Tmsh { submit_sent: true };
    for description in ["ours", "theirs"] {
        let unit = rest::units(&create()).unwrap().remove(0);
        let codec = rest::RestCodec::new(Other(description));
        let outcome = codec.resolve(&Call::new(), &unit, "run", "attempt", Some(&sent));
        assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
        let unit = tmsh::units(&create()).unwrap().remove(0);
        let codec = tmsh::TmshCodec::new(Other(description));
        let outcome = codec.resolve(&Call::new(), &unit, "run", "attempt", Some(&submitted));
        assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
    }
}
