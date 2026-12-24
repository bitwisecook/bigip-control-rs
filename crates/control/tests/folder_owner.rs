// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Direct edits of the objects and in the folder of an application that an
//! engine keeps.

use std::sync::{Arc, Mutex};

use bigip_control::application::native::{Document, Placement, compile};
use bigip_control::blocking::{Adaptor, Device, Providers, Transaction};
use bigip_control::driver::{rest::RestDriver, tmsh::TmshDriver};
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Edit, ObjectRef, Problem, pool};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use serde_json::{Value as Json, json};

/// The device marks the folder and each object with the path of the application.
const OWNER: &str = "/P/shop";

/// A partition with a declared application in `/P/shop`, an object of a user in
/// it, and the folder `/P/plain` with no owner. It answers only reads.
#[derive(Default)]
struct Reads(Mutex<Vec<String>>);

impl HttpExchange for Reads {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if let Some(reply) = bigip_transport_fixture::without_as3(request) {
            return Ok(reply);
        }
        assert_eq!(request.method, "GET");
        let path = request.path.split('?').next().unwrap();
        self.0.lock().unwrap().push(path.into());
        let pool = |name: &str, owner: Option<&str>| {
            let mut pool = json!({"fullPath": name, "generation": 7,
                "loadBalancingMode": "round-robin", "membersReference": {"items": []}});
            if let Some(owner) = owner {
                pool["appService"] = json!(owner);
            }
            pool
        };
        let (status, body): (u16, Json) = match path {
            "/mgmt/tm/ltm/pool/~P~shop~web" => (200, pool("/P/shop/web", Some(OWNER))),
            "/mgmt/tm/ltm/pool/~P~shop~manual" => (200, pool("/P/shop/manual", None)),
            "/mgmt/tm/sys/folder/~P" => (200, json!({"fullPath": "/P"})),
            "/mgmt/tm/sys/folder/~P~plain" => (200, json!({"fullPath": "/P/plain"})),
            "/mgmt/tm/sys/folder/~P~shop~inner" => (200, json!({"fullPath": "/P/shop/inner"})),
            "/mgmt/tm/sys/folder/~P~shop" => {
                (200, json!({"fullPath": "/P/shop", "appService": OWNER}))
            }
            "/mgmt/tm/sys/folder/~P~closed" => (403, json!({"code": 403, "message": "denied"})),
            _ => (
                404,
                json!({"code": 404, "message": "01020036:3: The requested object was not found."}),
            ),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

fn rest() -> (Device, Arc<Reads>) {
    let reads = Arc::new(Reads::default());
    let driver = RestDriver::new(Connection::exchange(Arc::clone(&reads)));
    let adaptor = Adaptor::open([("east", driver)], Providers::in_memory()).unwrap();
    (adaptor.device("east").unwrap(), reads)
}

fn blockers(mut transaction: Transaction) -> Vec<(Class, String)> {
    transaction.load(&Call::new()).unwrap();
    let preview = transaction.preview();
    assert_eq!(preview.is_ready(), preview.blockers.is_empty());
    preview
        .blockers
        .iter()
        .map(|problem| (problem.class, problem.message.clone()))
        .collect()
}

fn refused_for_owner(found: &[(Class, String)]) -> bool {
    matches!(found, [(Class::Conflict, message)]
        if message.ends_with(&format!("belongs to application service {OWNER}")))
}

fn create(device: &Device, name: &str) -> Transaction {
    let mut transaction = device.transaction(None);
    transaction.add(&pool(name), []);
    transaction
}

#[test]
fn a_direct_edit_of_a_declared_object_is_refused() {
    let (device, _) = rest();
    let web = pool("/P/shop/web");
    let member = web.clone().part("ltm/pool/members", "/P/node:80");
    let edits: [&dyn Fn(&mut Transaction); 4] = [
        &|tx| tx.set(&web, &["load-balancing-mode"], "ratio-member".into()),
        &|tx| tx.clear(&web, &["description"]),
        &|tx| tx.delete(&web),
        &|tx| tx.add(&member, []),
    ];
    for (index, edit) in edits.iter().enumerate() {
        let mut transaction = device.transaction(None);
        edit(&mut transaction);
        let found = blockers(transaction);
        assert!(refused_for_owner(&found), "edit {index}: {found:?}");
    }
    let mut transaction = device.transaction(None);
    transaction.push(Edit::RequirePresent { key: web });
    assert_eq!(blockers(transaction), []);
}

#[test]
fn a_create_in_the_folder_of_an_application_is_refused() {
    let (device, _) = rest();
    for name in ["/P/shop/new", "/P/shop/inner/new", "/P/shop/gone/new"] {
        let found = blockers(create(&device, name));
        assert!(refused_for_owner(&found), "{name}: {found:?}");
    }
    for name in ["/P/new", "/P/plain/new", "/P/absent/new"] {
        assert_eq!(blockers(create(&device, name)), [], "{name}");
    }
    assert_ne!(blockers(create(&device, "/P/closed/new")), []);
}

#[test]
fn an_object_of_a_user_in_that_folder_can_still_change() {
    let (device, reads) = rest();
    let mut transaction = device.transaction(None);
    transaction.set(
        &pool("/P/shop/manual"),
        &["load-balancing-mode"],
        "ratio-member".into(),
    );
    assert_eq!(blockers(transaction), []);
    let folders = |paths: &[String]| paths.iter().any(|path| path.contains("/sys/folder/"));
    assert!(!folders(&reads.0.lock().unwrap()));
}

#[test]
fn a_workload_can_use_a_declared_object_and_not_make_one_in_its_folder() {
    let (device, _) = rest();
    let document = |name: &str| {
        let text = format!(
            "version: 1\napplication: checkout\nowner: payments\ncomponents:\n  service:\n    \
             kind: ltm/pool\n    role: edge\n    name: {name}\n    \
             spec: {{load-balancing-mode: ratio-member}}\n  shared:\n    \
             kind: ltm/pool\n    name: /P/shop/web\n    management: borrowed\n"
        );
        let placement = Placement::from([("edge".into(), "east".into())]);
        let workload = compile(&Document::parse(&text).unwrap(), "east", &placement).unwrap();
        blockers(device.workload(&workload, None).unwrap())
    };
    assert_eq!(document("/P/service"), []);
    let found = document("/P/shop/service");
    assert!(refused_for_owner(&found), "{found:?}");
}

struct Shell;

impl TmshCarrier for Shell {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let as3 = bigip_transport_fixture::without_as3_tmsh;
        if let Some(reply) = request.command.as_deref().and_then(as3) {
            return Ok(reply);
        }
        let command = request.command.as_deref().unwrap();
        let folder = |name: &str, owner: &str| {
            format!("sys folder {name} {{\n    app-service {owner}\n    device-group none\n}}\n")
        };
        let found = [
            ("/P", folder("P", "none")),
            ("/P/shop", folder("P/shop", OWNER.trim_start_matches('/'))),
            ("/P/plain", folder("P/plain", "none")),
        ]
        .into_iter()
        .find(|(name, _)| command.contains(&format!("list sys folder {name} ")));
        let absent = "01020036:3: The requested object was not found.\n";
        let listing = command.contains("data-group");
        Ok(match found {
            Some((_, stdout)) => TmshReply {
                stdout,
                stderr: String::new(),
                exit: Some(0),
            },
            None => TmshReply {
                stdout: String::new(),
                stderr: if listing { "" } else { absent }.into(),
                exit: Some(i32::from(!listing)),
            },
        })
    }
}

#[test]
fn tmsh_reads_the_same_marker_of_a_folder() {
    let driver = TmshDriver::new(Connection::tmsh(Arc::new(Shell)));
    let adaptor = Adaptor::open([("east", driver)], Providers::in_memory()).unwrap();
    let device = adaptor.device("east").unwrap();
    let found = blockers(create(&device, "/P/shop/new"));
    assert!(refused_for_owner(&found), "{found:?}");
    assert_eq!(blockers(create(&device, "/P/plain/new")), []);
    let key = ObjectRef::new("ltm/pool", "/P/shop/new");
    let view = device
        .load(&Call::new(), std::slice::from_ref(&key))
        .unwrap();
    assert!(view.get(&key).is_none());
}
