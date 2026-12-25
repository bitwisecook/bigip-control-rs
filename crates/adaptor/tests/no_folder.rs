// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Changes of an object whose name has no folder, such as a user or a database
//! variable. Its lock and its fence go in `Common`.

use std::sync::{Arc, Mutex};

use bigip_adaptor::appliance::preview;
use bigip_adaptor::codec::{rest, rest::RestCodec, tmsh, tmsh::TmshCodec};
use bigip_adaptor::lock;
use bigip_adaptor::port::{ChangeSet, Transactions, Unit};
use bigip_call::{Call, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Provenance, Value};
use bigip_planner::{Change, Edit, FieldPath, Operation};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};

/// A kind, a name and a field that changes.
const OBJECTS: [[&str; 3]; 3] = [
    ["auth/ldap", "system-auth", "description"],
    ["auth/user", "labq_guest", "description"],
    ["sys/db", "lab.count", "value"],
];

/// A device without fences, with the requests that it got.
#[derive(Clone, Default)]
struct NoFences(Arc<Mutex<Vec<String>>>);

impl HttpExchange for NoFences {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.0.lock().unwrap().push(request.path.clone());
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: b"{}".to_vec(),
        })
    }
}

impl TmshCarrier for NoFences {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        self.0.lock().unwrap().push(format!("{request:?}"));
        Ok(TmshReply {
            stdout: String::new(),
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

#[test]
fn each_driver_finds_the_fences_in_common() {
    let device = NoFences::default();
    let codecs: [Box<dyn Transactions>; 2] = [
        Box::new(RestCodec::new(device.clone())),
        Box::new(TmshCodec::new(device.clone())),
    ];
    for codec in codecs {
        for [kind, name, _] in OBJECTS {
            let key = ObjectRef::new(kind, name);
            codec.fence_epoch(&Call::new(), &key).unwrap();
            let requests = std::mem::take(&mut *device.0.lock().unwrap());
            assert_eq!(requests.len(), 2, "{requests:?}");
            for request in requests {
                assert!(request.contains("Common"), "{request}");
                assert!(!request.contains(name), "{request}");
            }
        }
    }
}

/// Only the description of a user has evidence of a live write.
#[test]
fn a_change_that_can_lock_a_user_out_is_refused() {
    let key = ObjectRef::new("auth/user", "labq_guest");
    let provenance = Provenance {
        source: "rest".into(),
        revision: Some(1),
        complete: true,
    };
    let mut user = Observation::present("east", key.clone(), provenance);
    for field in ["description", "shell"] {
        let state = FieldState::explicit(Value::from("none"));
        user.fields.insert(field.into(), state);
    }
    let baselines = [(key.clone(), user)].into();
    let codes = |field: &str| {
        let edit = Edit::Set {
            key: key.clone(),
            path: FieldPath::new([field]),
            value: "bash".into(),
        };
        let preview = preview(&baselines, &[edit], None);
        let codes = preview.blockers.into_iter().map(|b| b.code);
        codes.collect::<Vec<_>>()
    };
    assert_eq!(codes("description"), [""; 0]);
    assert_eq!(codes("shell"), ["bigip.qualify.capability"]);
}

#[test]
fn each_driver_puts_the_lock_and_the_fence_in_common() {
    for [kind, name, field] in OBJECTS {
        let key = ObjectRef::new(kind, name);
        let provenance = Provenance {
            source: "rest".into(),
            revision: Some(1),
            complete: true,
        };
        let mut object = Observation::present("east", key.clone(), provenance);
        let state = FieldState::explicit(Value::from("old"));
        object.fields.insert(field.into(), state);
        let change = ChangeSet {
            baselines: vec![object],
            operations: vec![Operation {
                target: key.clone(),
                field: Some(field.into()),
                change: Change::Set("new".into()),
                inverse: Change::Set("old".into()),
            }],
        };
        assert_eq!(lock::partition(&key), "Common");
        let in_common = |units: Result<Vec<Unit>, Problem>| {
            let units = units.unwrap();
            assert_eq!(units.len(), 1, "{kind}");
            assert_eq!(units[0].partition(), "Common", "{kind}");
        };
        in_common(rest::units(&change));
        in_common(tmsh::units(&change));
    }
}
