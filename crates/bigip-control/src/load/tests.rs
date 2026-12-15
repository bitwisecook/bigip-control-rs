// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{cell::RefCell, collections::BTreeMap};

use bigip_model::object::{Object, ObjectRef, Reason, Via};
use serde_json::json;

use super::*;
use crate::{
    http::{Request, Response},
    transport,
};

const TEXT: &str = include_str!("../../../../fixtures/objects/checkout.conf");
const REST: &str = include_str!("../../../../fixtures/objects/checkout.json");
const FOLLOW: [&str; 4] = [
    "default-pool.members.node",
    "default-pool.monitor",
    "rules",
    "default-pool.members.node.monitor",
];

/// Answers collection reads from the fixture, two objects to a page.
struct Device {
    collections: BTreeMap<String, Vec<Value>>,
    /// Change a pool before each of this many readings of the pools.
    changes: RefCell<u64>,
}

impl Device {
    fn new(changes: u64) -> Self {
        Self {
            collections: serde_json::from_str(REST).unwrap(),
            changes: RefCell::new(changes),
        }
    }

    fn answer(&self, uri: &str) -> Value {
        let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
        let path = path.strip_prefix("/mgmt/tm/").unwrap();
        match path {
            "sys/version" => {
                return json!({"entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": "21.1.0"}, "Build": {"description": "0.0.26"},
                }}}}});
            }
            "cm/device" => {
                return json!({"items": [{"selfDevice": true, "machineId": "fixture"}]});
            }
            "ltm/monitor" => {
                let monitors = self.collections.keys().filter(|k| k.starts_with("ltm/mon"));
                let link = |path| format!("https://localhost/mgmt/tm/{path}?ver=21.1.0");
                let items = monitors.map(|k| json!({"reference": {"link": link(k)}}));
                return json!({"kind": "index", "items": items.collect::<Vec<_>>()});
            }
            _ => {}
        }
        assert!(query.starts_with("expandSubcollections=true&"), "{uri}");
        let skip: usize = query.rsplit_once("%24skip=").unwrap().1.parse().unwrap();
        let mut items = self.collections[path].clone();
        if path == "ltm/pool" && skip == 0 && *self.changes.borrow() > 0 {
            *self.changes.borrow_mut() -= 1;
            items[0]["membersReference"]["items"][0]["generation"] =
                json!(100 + *self.changes.borrow());
        }
        let total = items.len();
        let page: Vec<_> = items.into_iter().skip(skip).take(2).collect();
        let last = path.rsplit('/').next().unwrap();
        let kind = format!("tm:{}:{last}collectionstate", path.replace('/', ":"));
        json!({"kind": kind, "totalItems": total, "items": page})
    }
}

impl Transport for &Device {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        let reply = self.answer(&request.uri().to_string());
        Ok(Response::new(reply.to_string().into_bytes()))
    }
}

fn request(follow: &[&str], whole: bool) -> Load {
    Load {
        authority: "east".into(),
        kind: Kind::new(ltm::VIRTUAL),
        follow: follow.iter().map(ToString::to_string).collect(),
        whole,
    }
}

fn from_rest(device: &Device, request: &Load) -> Result<View, ReadError> {
    let appliance = Appliance::connect(Api::new(device)).unwrap();
    let kinds = kinds(&ltm::schema(), request)?;
    from_device(&appliance, request, &kinds)
}

fn find<'v>(view: &'v View, kind: &str, name: &str) -> Object<'v> {
    view.get(&ObjectRef::new(kind, name)).unwrap()
}

/// Everything known about an object, apart from what its text mentions.
fn show(object: Object<'_>) -> Vec<String> {
    let mut lines: Vec<_> = object
        .values()
        .map(|(field, value)| format!("{object} {field} = {value:?}"))
        .collect();
    let known = object.view().schema().get(object.kind());
    for field in known.into_iter().flat_map(|known| &known.fields) {
        match object.links(&field.name) {
            Ok(targets) => {
                lines.extend(
                    targets
                        .iter()
                        .map(|t| format!("{object} {} -> {t}", field.name)),
                );
            }
            // The two sources can have different reasons.
            Err(error) => lines.push(format!("{object} {} !> {:?}", field.name, error.target)),
        }
    }
    lines.push(object.to_string());
    lines
}

#[test]
fn text_and_rest_give_the_same_objects_and_links() {
    let text = from_text("east", TEXT, true).unwrap();
    let rest = from_rest(&Device::new(0), &request(&FOLLOW, true)).unwrap();
    for kind in [ltm::VIRTUAL, ltm::POOL, ltm::MEMBER, ltm::NODE, ltm::RULE] {
        let kind = Kind::new(kind);
        let lines = |view: &View| -> Vec<_> { view.of_kind(&kind).flat_map(show).collect() };
        // REST also returns the monitors that BIG-IP supplies, and not the VLAN,
        // which nothing asked for.
        let (text, rest) = (lines(&text), lines(&rest));
        let stated = |line: &&String| {
            let skipped = [" monitor -> ", " monitor !> ", " vlans -> ", " vlans !> "];
            !skipped.iter().any(|link| line.contains(link))
        };
        let (text, rest): (Vec<_>, Vec<_>) = (
            text.iter().filter(stated).collect(),
            rest.iter().filter(stated).collect(),
        );
        assert_ne!(text.len(), 0);
        assert_eq!(text, rest);
    }
    let pool = |view: &View| {
        let pool = find(view, ltm::POOL, "/Shop/blue");
        (
            pool.value("monitor").cloned(),
            pool.links("monitor").map(|m| m.len()),
        )
    };
    assert_eq!(pool(&rest), (Some(1.into()), Ok(2)));
    let (least, monitors) = pool(&text);
    assert_eq!(least, Some(1.into()));
    assert_eq!(monitors.unwrap_err().reason, Reason::NotLoaded);
}

#[test]
fn a_link_chain_reaches_an_address() {
    for view in [
        from_text("east", TEXT, true).unwrap(),
        from_rest(&Device::new(0), &request(&FOLLOW, true)).unwrap(),
    ] {
        let server = find(&view, ltm::VIRTUAL, "/Shop/checkout");
        let pool = server.link("default-pool").unwrap();
        let ends: Vec<_> = pool
            .parts()
            .map(ltm::destination)
            .map(Option::unwrap)
            .collect();
        let ends: Vec<_> = ends.iter().map(ToString::to_string).collect();
        assert_eq!(
            ends,
            ["10.3.29.10:8443", "10.3.29.11:8443", "2001:db8::99%5.8443"]
        );
        let stray = pool.parts().last().unwrap().link("node").unwrap_err();
        assert_eq!(stray.reason, Reason::NotFound);
        let broken = find(&view, ltm::VIRTUAL, "/Shop/checkout_v6");
        assert_eq!(
            broken.link("default-pool").unwrap_err().to_string(),
            "ltm virtual /Shop/checkout_v6 default-pool -> /Shop/gone: not found"
        );
        // The iRule uses a short name, which is looked up from the virtual's folder.
        let green = find(&view, ltm::POOL, "/Shop/green");
        let uses: Vec<_> = green
            .used_by()
            .map(|u| (u.object.to_string(), u.via))
            .collect();
        assert_eq!(uses, [("ltm rule /Shop/route".to_owned(), Via::Text)]);
    }
}

#[test]
fn nothing_is_proved_unless_the_source_is_whole() {
    for view in [
        from_text("east", TEXT, false).unwrap(),
        from_rest(&Device::new(0), &request(&FOLLOW, false)).unwrap(),
    ] {
        let broken = find(&view, ltm::VIRTUAL, "/Shop/checkout_v6");
        let error = broken.link("default-pool").unwrap_err();
        assert_eq!(error.reason, Reason::NotLoaded);
        assert!(!find(&view, ltm::POOL, "/Shop/images").users_known());
    }
    // The LTM policy that uses this pool is not read over REST, so even a whole
    // account cannot prove that nothing uses it.
    let view = from_rest(&Device::new(0), &request(&FOLLOW, true)).unwrap();
    let images = find(&view, ltm::POOL, "/Shop/images");
    assert_eq!(images.used_by().count(), 0);
    assert!(!images.users_known());
    let view = from_text("east", TEXT, true).unwrap();
    let images = find(&view, ltm::POOL, "/Shop/images");
    let user = images.used_by().next().unwrap();
    assert_eq!(user.object.to_string(), "ltm policy /Shop/paths");
}

#[test]
fn a_device_that_changes_is_read_again() {
    let device = Device::new(2);
    assert!(from_rest(&device, &request(&FOLLOW, true)).is_ok());
    assert_eq!(*device.changes.borrow(), 0);
    let error = from_rest(&Device::new(100), &request(&FOLLOW, true)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the configuration kept changing while it was read"
    );
}

#[test]
fn only_known_links_can_be_followed() {
    let schema = ltm::schema();
    let read = kinds(&schema, &request(&FOLLOW, true)).unwrap();
    let names: Vec<_> = read.iter().map(Kind::as_str).collect();
    assert_eq!(
        names,
        [
            "ltm monitor *",
            "ltm node",
            "ltm pool",
            "ltm rule",
            "ltm virtual"
        ]
    );
    for path in ["pool", "default-pool.member", "destination", "rules.x"] {
        assert!(kinds(&schema, &request(&[path], true)).is_err(), "{path}");
    }
}
