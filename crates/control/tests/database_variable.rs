// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A database variable through the public types: its key, and its value in the
//! type of its range.

use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::model::{self, sys};
use bigip_control::transport::{Connection, HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Error, ObjectRef, Problem, ValueRange, VariableValue};
use serde_json::json;

struct Variable;

impl HttpExchange for Variable {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        assert_eq!(path, "/mgmt/tm/sys/db/lab.count");
        let body = json!({"kind": "tm:sys:db:dbstate", "name": "lab.count",
            "fullPath": "lab.count", "generation": 1, "value": "4", "defaultValue": "2",
            "selfLink": "https://localhost/mgmt/tm/sys/db/lab.count?ver=21.1.0.4",
            "scfConfig": "true", "valueRange": "integer min:0 max:16"});
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

fn device() -> Result<Device, Error> {
    let connections = [("east", Connection::exchange(Variable))];
    Adaptor::open(connections, Providers::in_memory())?.device("east")
}

#[test]
fn a_number_is_a_number() -> Result<(), Error> {
    let device = device()?;
    let key = device.key(sys::Db::KIND, "lab.count")?;
    let view = device.load(&Call::new(), std::slice::from_ref(&key))?;
    let count: sys::Db = model::get(&view, &key)?;
    assert_eq!(count.typed_value()?, VariableValue::Number(4));
    assert_eq!(count.typed_default()?, VariableValue::Number(2));
    assert_eq!(count.range()?, ValueRange::read("integer min:0 max:16"));
    assert_eq!(count.value()?.as_deref(), Some("4"));
    Ok(())
}

#[test]
fn an_object_in_no_folder_has_a_key() -> Result<(), Error> {
    let device = device()?;
    for (kind, name) in [
        ("sys/db", "lab.count"),
        ("net/interface", "1.1"),
        ("net/trunk", "up"),
    ] {
        assert_eq!(device.key(kind, name)?, ObjectRef::new(kind, name));
    }
    for kind in ["ltm/pool", "net/vlan"] {
        let refused = device.key(kind, "web").unwrap_err();
        assert_eq!(refused.problem().code, "bigip.key.invalid", "{kind}");
    }
    Ok(())
}

#[test]
fn a_key_needs_the_lower_case_name() -> Result<(), Error> {
    for name in ["Lab.Count", ""] {
        let refused = device()?.key(sys::Db::KIND, name).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.key.invalid", "{name}");
    }
    Ok(())
}
