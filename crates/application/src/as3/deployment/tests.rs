// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The replies have the form of the examples and the source of AS3 3.56.0.
//! A device has not shown them yet.

use serde_json::{Value, json};

use super::*;
use crate::document::Schema;

const SECRET: &str = "not-a-real-passphrase";

fn application() -> Value {
    json!({
        "class": "Application",
        "service": {"class": "Service_HTTP", "virtualAddresses": ["192.0.2.10"], "pool": "web"},
        "web": {"class": "Pool", "monitors": [{"use": "check"}]},
        "check": {
            "class": "Monitor",
            "monitorType": "http",
            "username": "probe",
            "passphrase": {"ciphertext": SECRET, "protected": "eyJhbGciOiJkaXIiLCJlbmMiOiJub25lIn0"},
        },
    })
}

fn document() -> Value {
    json!({
        "class": "ADC",
        "schemaVersion": "3.56.0",
        "id": "from-the-program",
        "label": "shop",
        "shop": {"class": "Tenant", "web": application()},
        "blog": {"class": "Tenant", "controls": {"class": "Controls", "userAgent": "test"}, "web": application()},
    })
}

fn split(document: Value) -> Result<Vec<TenantDocument>, DeploymentError> {
    TenantDocument::split(&Declaration::from_json(document)?)
}

fn shop() -> TenantDocument {
    split(document()).unwrap().remove(1)
}

#[test]
fn each_tenant_is_a_document_of_its_own() {
    let tenants = split(document()).unwrap();
    let names: Vec<_> = tenants.iter().map(TenantDocument::tenant).collect();
    assert_eq!(names, ["blog", "shop"]);
    let blog = tenants[0].declaration();
    assert!(blog.get("shop").is_none());
    assert_eq!(blog["label"], "shop");
    assert_eq!(tenants[1].id(), Some("from-the-program"));
}

#[test]
fn a_deployment_names_the_attempt_and_never_saves_the_device() {
    let request = shop().deploy("run-1", Some("key"));
    assert_eq!(request["action"], "deploy");
    assert_eq!(request["persist"], false);
    let declaration = &request["declaration"];
    assert_eq!(declaration["id"], "run-1");
    assert_eq!(declaration["updateMode"], "selective");
    assert_eq!(declaration["shop"]["optimisticLockKey"], "key");
    let first = shop().deploy("run-1", None);
    assert!(
        first["declaration"]["shop"]
            .get("optimisticLockKey")
            .is_none()
    );
}

#[test]
fn a_dry_run_asks_for_the_difference_and_keeps_the_other_controls() {
    let blog = split(document()).unwrap().remove(0);
    let request = blog.dry_run();
    assert_eq!(request["action"], "dry-run");
    let controls = &request["declaration"]["blog"]["controls"];
    assert_eq!(
        *controls,
        json!({"class": "Controls", "userAgent": "test", "traceResponse": true})
    );
}

#[test]
fn each_request_follows_the_types_of_as3() {
    for request in [
        shop().dry_run(),
        shop().deploy("run-1", None),
        removal("3.56.0", "run-2"),
    ] {
        assert_eq!(Schema::as3().check(&request), []);
    }
}

#[test]
fn a_setting_that_the_request_decides_is_refused() {
    let wrapped = |name: &str, value: Value| {
        let mut request = json!({"class": "AS3", "declaration": document()});
        request[name] = value;
        request
    };
    let with = |pointer: &str, value: Value| {
        let mut document = document();
        let (block, name) = pointer.rsplit_once('/').unwrap();
        document.pointer_mut(block).unwrap()[name] = value;
        document
    };
    let controls = |name: &str| json!({"class": "Controls", name: true});
    for (document, path) in [
        (wrapped("persist", true.into()), "/persist"),
        (wrapped("action", "remove".into()), "/action"),
        (
            wrapped("syncToGroup", "/Common/pair".into()),
            "/syncToGroup",
        ),
        (wrapped("targetHost", "192.0.2.1".into()), "/targetHost"),
        (wrapped("trace", true.into()), "/trace"),
        (with("/updateMode", "complete".into()), "/updateMode"),
        (with("/controls", controls("dryRun")), "/controls/dryRun"),
        (
            with("/shop/controls", controls("traceResponse")),
            "/shop/controls/traceResponse",
        ),
        (
            with("/shop/optimisticLockKey", "key".into()),
            "/shop/optimisticLockKey",
        ),
    ] {
        match split(document) {
            Err(DeploymentError::Setting { path: found, .. }) => assert_eq!(found, path),
            other => panic!("{path}: {other:?}"),
        }
    }
    let plain = json!({"class": "AS3", "action": "deploy", "persist": false, "syncToGroup": "", "declaration": document()});
    assert_eq!(split(plain).unwrap().len(), 2);
}

#[test]
fn the_shared_tenant_and_an_empty_declaration_are_refused() {
    let mut common = document();
    common["Common"] =
        json!({"class": "Tenant", "Shared": {"class": "Application", "template": "shared"}});
    assert_eq!(split(common), Err(DeploymentError::Common));
    let empty = json!({"class": "ADC", "schemaVersion": "3.56.0"});
    assert_eq!(split(empty), Err(DeploymentError::NoTenant));
}

fn stored() -> StoredTenant {
    let mut reply = document();
    reply["id"] = "run-1".into();
    reply["updateMode"] = "selective".into();
    reply["shop"]["optimisticLockKey"] = "key".into();
    StoredTenant::from_reply("shop", reply).unwrap()
}

#[test]
fn the_stored_declaration_goes_back_with_a_new_attempt() {
    let stored = stored();
    assert_eq!((stored.id(), stored.lock_key()), (Some("run-1"), "key"));
    let back = TenantDocument::from_stored(&stored).unwrap();
    assert_eq!(back.tenant(), "shop");
    let request = back.deploy("undo-1", Some("newer"));
    let tenant = &request["declaration"]["shop"];
    assert_eq!(tenant["web"], application());
    assert_eq!(tenant["optimisticLockKey"], "newer");
    let missing = StoredTenant::from_reply("other", document());
    assert_eq!(missing, Err(UnknownReply("tenant")));
    let keyless = StoredTenant::from_reply("shop", document());
    assert_eq!(keyless, Err(UnknownReply("lock key")));
}

#[test]
fn a_task_shows_the_attempt_while_it_runs() {
    let reply = |message: &str| {
        json!({
            "id": "8c56", "declaration": {},
            "results": [{"message": message, "tenant": "", "host": "", "runTime": 0, "code": 0, "declarationId": "run-1"}],
        })
    };
    let running = Task::from_reply(&reply("in progress")).unwrap();
    assert_eq!(running.state, TaskState::Running);
    assert_eq!(running.attempt.as_deref(), Some("run-1"));
    assert_eq!(running.outcome("shop"), None);
    let cancelled = Task::from_reply(&reply("task cancelled")).unwrap();
    assert_eq!(cancelled.state, TaskState::Cancelled);
    assert_eq!(cancelled.outcome("shop"), None);
    let all = Task::list_from_reply(&json!({"items": [reply("in progress")]})).unwrap();
    assert_eq!(all, [running]);
    assert!(Task::from_reply(&reply("something new")).is_err());
}

fn finished(results: Value, traces: Value) -> Task {
    let mut reply = json!({"id": "8c56", "results": results, "declaration": document()});
    if !traces.is_null() {
        reply["traces"] = traces;
    }
    Task::from_reply(&reply).unwrap()
}

#[test]
fn a_failure_decides_and_has_no_text_of_the_device() {
    let result = |code: u16, message: &str| json!({"code": code, "message": message, "tenant": "shop", "response": SECRET});
    let task = finished(
        json!([result(200, "success"), result(422, "declaration failed")]),
        Value::Null,
    );
    assert_eq!(task.outcome("shop"), Some(Outcome::Failed));
    assert_eq!(task.outcome("blog"), None);
    assert!(!serde_json::to_string(&task).unwrap().contains(SECRET));
    let same = finished(json!([result(200, "no change")]), Value::Null);
    assert_eq!(same.outcome("shop"), Some(Outcome::NoChange));
    assert_eq!(same.changes, None);
    let invalid =
        json!([{"code": 422, "errors": ["/shop/web: no"], "message": "declaration is invalid"}]);
    let early = finished(invalid, Value::Null);
    assert_eq!(early.outcome("shop"), Some(Outcome::Failed));
}

#[test]
fn a_difference_has_each_object_once_and_no_value() {
    let entry = |kind: &str, path: Value, command: &str| json!({"kind": kind, "path": path, "command": command, "lhs": SECRET, "rhs": {"properties": {"password": SECRET}}, "tags": ["tmsh"]});
    let monitor = "/shop/web/check";
    let task = finished(
        json!([{"code": 200, "message": "success", "tenant": "shop"}]),
        json!({
            "shopDesired": {monitor: {"properties": {"password": SECRET}}},
            "shopCurrent": {},
            "shopDiff": [
                entry("N", json!(["shop"]), "auth partition"),
                entry("N", json!(["/shop/web/"]), "sys folder"),
                entry("D", json!(["/shop/web/old"]), "ltm pool"),
                entry("E", json!([monitor, "properties", "password"]), "ltm monitor http"),
                entry("N", json!([monitor, "properties", "headers", SECRET]), "ltm monitor http"),
                entry("N", json!(["/Common/192.0.2.20"]), "ltm node"),
            ],
        }),
    );
    let changes = task.changes.clone().unwrap();
    let seen: Vec<_> = changes
        .iter()
        .map(|c| (c.effect, c.kind.as_str(), c.path.as_str(), c.is_in("shop")))
        .collect();
    assert_eq!(
        seen,
        [
            (Effect::Create, "ltm node", "/Common/192.0.2.20", false),
            (Effect::Create, "auth partition", "/shop", true),
            (Effect::Create, "sys folder", "/shop/web", true),
            (Effect::Change, "ltm monitor http", monitor, true),
            (Effect::Delete, "ltm pool", "/shop/web/old", true),
        ]
    );
    let names: Vec<_> = changes[3].properties.iter().collect();
    assert_eq!(names, ["headers", "password"]);
    assert!(!changes[1].is_in("sho"));
    assert!(!format!("{task:?}").contains(SECRET));
}

#[test]
fn the_debug_text_of_a_document_has_no_secret() {
    let text = format!("{:?} {:?}", shop(), stored());
    assert!(text.contains("shop") && !text.contains(SECRET), "{text}");
}

#[test]
fn the_versions_come_from_the_info_reply() {
    let reply = json!({"version": "3.56.0", "release": 10, "schemaCurrent": "3.56.0", "schemaMinimum": "3.0.0"});
    let info = Info::from_reply(&reply).unwrap();
    assert_eq!((&*info.version, &*info.release), ("3.56.0", "10"));
    assert!(Info::from_reply(&json!({})).is_err());
}
