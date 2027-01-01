// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Objects that a device makes below another object, such as the active
//! firewall rules of a self IP, over the generated types only.

use bigip_control::blocking::{Adaptor, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::model::{self, ltm, net};
use bigip_control::transport::{Connection, HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Error, Problem, Read, View};
use serde_json::{Value as Json, json};

struct Objects;

impl HttpExchange for Objects {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let kind = match path {
            "/mgmt/tm/net/self" => "tm:net:self:selfcollectionstate",
            "/mgmt/tm/ltm/virtual" => "tm:ltm:virtual:virtualcollectionstate",
            _ => panic!("no reply for {path}"),
        };
        let item = |name: &str, more: Json| {
            let mut item = json!({"kind": kind.replace("collection", ""), "name": name, "partition": "Common",
                "fullPath": format!("/Common/{name}")});
            item.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            item
        };
        let rule = json!({"name": "allow_web",
            "fullPath": "allow_web", "action": "accept", "ipProtocol": "tcp",
            "destination": {"ports": [{"name": "443"}]}});
        let body = json!({"kind": kind, "items": [
            item("guarded", json!({"fwActiveReference": {"isSubcollection": true, "items": [rule]}})),
            item("open", json!({"fwActiveReference": {"isSubcollection": true}})),
            item("plain", json!({})),
        ]});
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

fn loaded() -> Result<View, Error> {
    let connections = [("edge", Connection::exchange(Objects))];
    let device = Adaptor::open(connections, Providers::in_memory())?.device("edge")?;
    device.load(
        &Call::new(),
        Read::all_of([net::SelfObject::KIND, ltm::Virtual::KIND]),
    )
}

#[test]
fn an_object_gives_the_rules_that_the_device_made_for_it() -> Result<(), Error> {
    let view = loaded()?;
    let addresses = model::all::<net::SelfObject>(&view)?;
    let rules = addresses["/Common/guarded"].fw_active()?;
    let rule = &rules["allow_web"];
    assert_eq!(rule.ip_protocol()?.as_deref(), Some("tcp"));
    let ports = rule.destination()?.expect("a destination").ports()?;
    assert_eq!(ports.keys().collect::<Vec<_>>(), [&"443"]);
    assert!(addresses["/Common/open"].fw_active()?.is_empty());
    let servers = model::all::<ltm::Virtual>(&view)?;
    let rules = servers["/Common/guarded"].fw_active()?;
    assert_eq!(rules.keys().collect::<Vec<_>>(), [&"allow_web"]);
    Ok(())
}

#[test]
fn rules_that_the_reply_does_not_have_are_not_an_empty_list() -> Result<(), Error> {
    let view = loaded()?;
    let addresses = model::all::<net::SelfObject>(&view)?;
    let error = addresses["/Common/plain"].fw_active().unwrap_err();
    assert_eq!(&*error.problem().code, "bigip.view.not-provided");
    Ok(())
}

#[test]
fn a_saved_file_does_not_tell_that_there_are_no_rules() -> Result<(), Error> {
    const SAVED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/checkout.scf");
    let driver = Driver::archive(
        &ArchiveDriver::new(Connection::file(SAVED)),
        Some(Format::Scf),
        None,
    );
    let device = Adaptor::open([("backup", driver)], Providers::in_memory())?.device("backup")?;
    let view = device.load(&Call::new(), Read::all_of([ltm::Virtual::KIND]))?;
    for server in model::all::<ltm::Virtual>(&view)?.values() {
        let error = server.fw_active().unwrap_err();
        assert_eq!(&*error.problem().code, "bigip.view.not-provided");
    }
    Ok(())
}
