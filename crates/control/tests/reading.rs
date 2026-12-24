// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Opening a device from its connections, a load that a source refuses in
//! part, and one read of every device of an estate.

use std::collections::BTreeMap;

use bigip_control::blocking::{Adaptor, Device, Drivers, Estate, Providers};
use bigip_control::model::{self, ltm};
use bigip_control::transport::{Connection, HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Class, Delivery, Error, Kind, Problem, Read};
use serde_json::{Value as Json, json};

const ARCHIVE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/tls-path/backup.ucs"
);

/// A device with a pool, where the role of the account can't read iRules.
#[derive(Default)]
struct Limited {
    down: bool,
}

impl HttpExchange for Limited {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if self.down {
            let mut problem = Problem::new(Class::Unavailable, "bigip.test.down", "no answer");
            problem.delivery = Delivery::NotSent;
            return Err(problem);
        }
        let path = request.path.split('?').next().unwrap_or_default();
        let list = |name: &str, items: Json| {
            json!({
                "kind": format!("tm:ltm:{name}:{name}collectionstate"),
                "selfLink": format!("https://localhost/mgmt/tm/ltm/{name}?ver=21.1.0"),
                "items": items,
            })
        };
        let (status, body) = match path {
            "/mgmt/tm/ltm/pool" => (
                200,
                list(
                    "pool",
                    json!([{"kind": "tm:ltm:pool:poolstate", "name": "web",
                        "fullPath": "/Common/web", "partition": "Common", "generation": 1}]),
                ),
            ),
            "/mgmt/tm/ltm/rule" => (403, json!({"code": 403, "message": "not permitted"})),
            _ => (404, json!({"code": 404, "message": "not here"})),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

fn device(source: Limited) -> Result<Device, Error> {
    let connections = [("east", Connection::exchange(source))];
    Adaptor::open(connections, Providers::in_memory())?.device("east")
}

#[test]
fn a_partial_load_keeps_what_the_device_gives() -> Result<(), Error> {
    let device = device(Limited::default())?;
    let both = Read::all_of(["ltm/pool", "ltm/rule"]);
    let whole = device.load(&Call::new(), both.clone());
    assert_eq!(whole.expect_err("refused").problem().class, Class::Denied);

    let view = device.load(&Call::new(), both.partial())?;
    let pools = model::all::<ltm::Pool>(&view)?;
    assert_eq!(pools.keys().collect::<Vec<_>>(), [&"/Common/web"]);
    assert_eq!(
        view.refused().keys().collect::<Vec<_>>(),
        [&Kind::new("ltm/rule")]
    );
    let rules = model::all::<ltm::Rule>(&view).expect_err("a refused kind is no empty list");
    assert_eq!(rules.problem().class, Class::Denied);
    Ok(())
}

#[test]
fn connections_give_an_ordered_list_of_drivers() -> Result<(), Error> {
    let down = Connection::exchange(Limited { down: true });
    let up = Connection::exchange(Limited::default());
    let drivers = Drivers::over([down, up]);
    let device = Adaptor::open([("east", drivers)], Providers::in_memory())?.device("east")?;
    let view = device.load(&Call::new(), Read::kind("ltm/pool"))?;
    assert_eq!(model::all::<ltm::Pool>(&view)?.len(), 1);
    Ok(())
}

#[test]
fn a_kind_that_was_not_read_is_no_empty_list() -> Result<(), Error> {
    let view = device(Limited::default())?.load(&Call::new(), Read::kind("ltm/pool"))?;
    let nodes = model::all::<ltm::Node>(&view).expect_err("not read");
    assert_eq!(nodes.problem().code, "bigip.view.not-loaded");
    Ok(())
}

#[test]
fn a_partial_load_fails_when_the_device_does_not_answer() -> Result<(), Error> {
    let device = device(Limited { down: true })?;
    let read = Read::all_of(["ltm/pool", "ltm/rule"]).partial();
    let error = device.load(&Call::new(), read).expect_err("down");
    assert_eq!(error.problem().class, Class::Unavailable);
    let error = device.identity(&Call::new()).expect_err("down");
    assert_eq!(error.problem().class, Class::Unavailable);
    Ok(())
}

#[test]
fn an_estate_gives_the_view_or_the_error_of_each_device() -> Result<(), Error> {
    let down = Limited { down: true };
    let connections = [
        ("archive", Connection::file(ARCHIVE)),
        ("east", Connection::exchange(Limited::default())),
        ("west", Connection::exchange(down)),
    ];
    let adaptor = Adaptor::open(connections, Providers::in_memory())?;
    let estate = Estate::new(adaptor, vec![]);
    let views = estate.load(&Call::new(), Read::kind("ltm/pool"));
    let counted: BTreeMap<&str, Option<usize>> = views
        .iter()
        .map(|(name, view)| {
            let pools = view.as_ref().ok().map(model::all::<ltm::Pool>);
            (&**name, pools.map(|pools| pools.expect("read").len()))
        })
        .collect();
    assert_eq!(counted["east"], Some(1));
    assert!(counted["archive"].is_some());
    assert_eq!(counted["west"], None);
    Ok(())
}

#[test]
fn an_archive_has_no_account_and_no_identity() -> Result<(), Error> {
    let connections = [("backup", Connection::file(ARCHIVE))];
    let device = Adaptor::open(connections, Providers::in_memory())?.device("backup")?;
    assert_eq!(device.access(&Call::new())?, None);
    let error = device.identity(&Call::new()).expect_err("an archive");
    assert_eq!(error.problem().class, Class::Unsupported);
    Ok(())
}
