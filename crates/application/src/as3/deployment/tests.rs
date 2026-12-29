// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The replies have the form that AS3 3.56.0 gave on 21.1.0.4, with invented
//! names.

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
            "passphrase": {"secret": "probe", "version": "1", "ignoreChanges": true},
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
    for mut request in [
        shop().dry_run(),
        shop().deploy("run-1", None),
        removal("shop", "run-1", None),
    ] {
        let own = request["declaration"]["shop"]["web"].is_object();
        let filled = |protected| fill(&mut request, protected, b"abc");
        assert_eq!(shop().protected().iter().all(filled), own);
        assert_eq!(Schema::as3().check(&request), []);
    }
}

/// AS3 removes every tenant for `action: remove`, also with a tenant in the path.
#[test]
fn a_removal_names_its_tenant_and_leaves_the_others() {
    let request = removal("shop", "run-1", Some("key"));
    assert_eq!(
        request,
        json!({"class": "AS3", "action": "deploy", "persist": false, "declaration": {
            "class": "ADC", "schemaVersion": "3.0.0", "id": "run-1", "updateMode": "selective",
            "shop": {"class": "Tenant", "optimisticLockKey": "key"},
        }})
    );
}

#[test]
fn a_setting_that_the_request_decides_is_refused() {
    let wrapped = |name: &str, value: Value| {
        let mut request = json!({"class": "AS3", "declaration": document()});
        request[name] = value;
        request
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
fn a_stored_declaration_gives_its_attempt_and_its_key() {
    let stored = stored();
    assert_eq!((stored.id(), stored.lock_key()), (Some("run-1"), "key"));
    assert!(
        stored.declaration()["shop"]
            .get("optimisticLockKey")
            .is_none()
    );
    let missing = StoredTenant::from_reply("other", document());
    assert_eq!(missing, Err(UnknownReply("tenant")));
    let keyless = StoredTenant::from_reply("shop", document());
    assert_eq!(keyless, Err(UnknownReply("lock key")));
}

/// The document with a value in the place of the passphrase, or beside it.
fn with(pointer: &str, value: Value) -> Value {
    let mut document = document();
    let (block, name) = pointer.rsplit_once('/').unwrap();
    document.pointer_mut(block).unwrap()[name] = value;
    document
}

#[test]
fn only_the_copy_of_the_driver_has_the_secret() {
    let shop = shop();
    let [protected] = shop.protected() else {
        panic!("{:?}", shop.protected());
    };
    assert_eq!(protected.path, "/shop/web/check/passphrase");
    assert_eq!(protected.token.reference(), "probe");
    let mut request = shop.deploy("run-1", None);
    assert!(fill(&mut request, protected, b"abc"));
    assert_eq!(
        request["declaration"]["shop"]["web"]["check"]["passphrase"],
        json!({"ciphertext": "YWJj", "protected": "eyJhbGciOiJkaXIiLCJlbmMiOiJub25lIn0", "ignoreChanges": true})
    );
    assert_eq!(Schema::as3().check(&request), []);
}

#[test]
fn a_certificate_takes_its_key_as_text_and_a_pkcs12_file_as_base64() {
    let token = |name: &str| json!({"secret": name, "version": "1"});
    let document = with(
        "/shop/web/tls",
        json!({"class": "Certificate", "certificate": {"bigip": "/Common/default.crt"}, "privateKey": token("key"), "pkcs12": token("file")}),
    );
    let shop = split(document).unwrap().remove(1);
    let mut request = shop.deploy("run-1", None);
    for protected in shop.protected() {
        assert!(fill(&mut request, protected, b"abc"));
    }
    let tls = &request["declaration"]["shop"]["web"]["tls"];
    assert_eq!(tls["privateKey"], "abc");
    assert_eq!(tls["pkcs12"], json!({"base64": "YWJj"}));
}

#[test]
fn a_secret_value_is_refused_and_is_not_in_the_error() {
    const PLACE: &str = "/shop/web/check/passphrase";
    let code = json!({"ciphertext": SECRET, "protected": "eyJhbGciOiJkaXIiLCJlbmMiOiJub25lIn0"});
    let certificate = json!({"class": "Certificate", "certificate": {"bigip": "/Common/default.crt"}, "privateKey": SECRET});
    for (path, at, value) in [
        (PLACE, PLACE, code.clone()),
        ("/shop/web/tls", "/shop/web/tls/privateKey", certificate),
        (
            "/constants",
            "/constants/note",
            json!({"class": "Constants", "note": code}),
        ),
        (
            "/shop/web/check/newPassword",
            "/shop/web/check/newPassword",
            SECRET.into(),
        ),
    ] {
        let error = split(with(path, value)).unwrap_err();
        assert_eq!(error, DeploymentError::Value(at.into()));
        assert!(!format!("{error} {error:?}").contains(SECRET));
    }
    let unversioned = split(with(PLACE, json!({"secret": "probe"})));
    assert_eq!(unversioned, Err(DeploymentError::Version(PLACE.into())));
    let mixed = json!({"secret": "probe", "version": "1", "ciphertext": SECRET});
    let mixed = split(with(PLACE, mixed));
    assert_eq!(mixed, Err(DeploymentError::Token(PLACE.into())));
}

#[test]
fn a_reference_to_a_secret_is_not_a_value() {
    const PLACE: &str = "/shop/web/check/passphrase";
    for value in [
        json!({"reuseFrom": "/shop/web/other/passphrase"}),
        json!({"url": "https://192.0.2.5/secret"}),
    ] {
        let shop = split(with(PLACE, value)).unwrap().remove(1);
        assert_eq!(shop.protected(), []);
    }
    let token = json!({"secret": "login", "version": "1"});
    let login = |passphrase: Value| {
        let login = json!({"method": "basic", "username": "u", "passphrase": passphrase});
        json!({
            "class": "Certificate",
            "certificate": {"bigip": "/Common/default.crt"},
            "privateKey": {"url": {"url": "https://192.0.2.5/key", "authentication": login}},
        })
    };
    let shop = split(with("/shop/web/tls", login(token)))
        .unwrap()
        .remove(1);
    let paths: Vec<_> = shop.protected().iter().map(|p| p.path.as_str()).collect();
    let inner = "/shop/web/tls/privateKey/url/authentication/passphrase";
    assert!(paths.contains(&inner), "{paths:?}");
    let value = login(json!({"ciphertext": SECRET}));
    let refused = split(with("/shop/web/tls", value));
    assert_eq!(refused, Err(DeploymentError::Value(inner.into())));
}

#[test]
fn a_task_shows_the_attempt_only_when_it_is_finished() {
    let reply = |message: &str| {
        json!({
            "id": "8c56", "declaration": {},
            "results": [{"message": message, "tenant": "", "host": "", "runTime": 0, "code": 0}],
        })
    };
    let mut first = reply("Declaration successfully submitted");
    first["results"][0]["declarationId"] = "run-1".into();
    assert_eq!(accepted(&first).unwrap(), "8c56");
    let running = Task::from_reply(&reply("in progress")).unwrap();
    assert_eq!(running.state, TaskState::Running);
    assert_eq!(
        (running.attempt.clone(), running.outcome("shop")),
        (None, None)
    );
    let cancelled = Task::from_reply(&reply("task cancelled")).unwrap();
    assert_eq!(cancelled.state, TaskState::Cancelled);
    assert_eq!(cancelled.outcome("shop"), None);
    let all = Task::list_from_reply(&json!({"items": [reply("in progress")]})).unwrap();
    assert_eq!(all, [running]);
    assert!(Task::from_reply(&reply("something new")).is_err());
    let result = json!([{"code": 200, "message": "success", "dryRun": true, "tenant": "shop", "declarationId": "run-1"}]);
    let dry = finished(&result, Value::Null);
    assert_eq!((dry.dry_run, dry.attempt.as_deref()), (true, Some("run-1")));
}

#[test]
fn a_failure_has_its_reason_and_the_number_of_the_message() {
    let result = |code: u16, message: &str, tenant: Value| json!([{"code": code, "message": message, "host": "localhost", "tenant": tenant}]);
    let list = json!(["shop"]);
    for (code, message, tenant, reason) in [
        (
            503,
            "Error: Configuration operation in progress on device localhost, please try again in 2 minutes",
            list.clone(),
            Failure::Busy,
        ),
        (
            422,
            "The hash you submitted does not match the hash on the current Tenant. Text.",
            "shop".into(),
            Failure::Changed,
        ),
        (
            422,
            "declaration is invalid",
            list.clone(),
            Failure::Invalid,
        ),
        (
            500,
            "execute bash command response=403 body={\"message\":\"Direct access to /mgmt/tm/util/ is not permitted.\"}",
            list,
            Failure::Unsupported,
        ),
        (
            400,
            "for action \"remove\", a declaration is not allowed.",
            Value::Null,
            Failure::Unknown,
        ),
    ] {
        let task = finished(&result(code, message, tenant), Value::Null);
        assert_eq!(task.outcome("shop"), Some(Outcome::Failed(reason)));
        assert_eq!(task.results[0].message_id, None);
    }
    let mut refused = result(422, "declaration failed", "shop".into());
    refused[0]["response"] =
        "0107176c:3: Invalid Virtual Address, the IP address 192.0.2.40 already exists.".into();
    let task = finished(&refused, Value::Null);
    assert_eq!(
        task.outcome("shop"),
        Some(Outcome::Failed(Failure::Refused))
    );
    assert_eq!(task.results[0].message_id.as_deref(), Some("0107176c"));
    assert!(!format!("{task:?}").contains("192.0.2.40"));
}

#[test]
fn the_stored_declaration_goes_back_with_a_new_id_and_the_key_of_now() {
    let request = stored().restore("run-2", Some("now"));
    let declaration = &request["declaration"];
    assert_eq!(
        (&declaration["id"], &request["persist"]),
        (&"run-2".into(), &false.into())
    );
    assert_eq!(declaration["shop"]["optimisticLockKey"], "now");
    let stored = stored();
    assert_eq!(
        declaration["shop"]["web"],
        stored.declaration()["shop"]["web"]
    );
}

fn finished(results: &Value, traces: Value) -> Task {
    let mut reply = json!({"id": "8c56", "results": results, "declaration": document()});
    if !traces.is_null() {
        reply["traces"] = traces;
    }
    Task::from_reply(&reply).unwrap()
}

#[test]
fn a_failure_decides_and_has_no_text_of_the_device() {
    let response = format!("0107176c:3: {SECRET}");
    let result = |code: u16, message: &str| json!({"code": code, "message": message, "tenant": "shop", "response": response});
    let task = finished(
        &json!([result(200, "success"), result(422, "declaration failed")]),
        Value::Null,
    );
    assert_eq!(
        task.outcome("shop"),
        Some(Outcome::Failed(Failure::Refused))
    );
    assert_eq!(task.outcome("blog"), None);
    assert!(!serde_json::to_string(&task).unwrap().contains(SECRET));
    let same = finished(&json!([result(200, "no change")]), Value::Null);
    assert_eq!(same.outcome("shop"), Some(Outcome::NoChange));
    assert_eq!(same.changes, None);
    let invalid =
        json!([{"code": 422, "errors": ["/shop/web: no"], "message": "declaration is invalid"}]);
    let early = finished(&invalid, Value::Null);
    assert_eq!(
        early.outcome("shop"),
        Some(Outcome::Failed(Failure::Invalid))
    );
    // The second removal of a tenant names no tenant.
    let gone = finished(
        &json!([{"message": "no change", "host": "localhost", "code": 200}]),
        Value::Null,
    );
    assert_eq!(gone.outcome("shop"), Some(Outcome::NoChange));
}

#[test]
fn a_difference_has_each_object_once_and_no_value() {
    let entry = |kind: &str, path: Value, command: &str| json!({"kind": kind, "path": path, "command": command, "lhs": SECRET, "rhs": {"properties": {"password": SECRET}}, "tags": ["tmsh"]});
    let monitor = "/shop/web/check";
    let task = finished(
        &json!([{"code": 200, "message": "success", "tenant": "shop"}]),
        json!({
            "shopDesired": {monitor: {"properties": {"password": SECRET}}},
            "shopCurrent": {},
            "shopDiff": [
                entry("N", json!(["/shop/"]), "auth partition"),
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

/// The reply of 21.1.0.4 for a syntax error in an iRule.
#[test]
fn a_script_that_big_ip_does_not_take_is_a_refusal() {
    let response = "POST http://localhost:8100/mgmt/tm/sys/config merge cli script response=400 body={\"code\":400,\"message\":\"incomplete command\",\"errorStack\":[],\"apiError\":26214401}";
    let result = json!([{"code": 400, "message": "declaration failed", "response": response, "tenant": "shop"}]);
    let refused = Some(Outcome::Failed(Failure::Refused));
    assert_eq!(finished(&result, Value::Null).outcome("shop"), refused);
}

#[test]
fn a_word_as_the_code_of_one_task_leaves_the_list_readable() {
    let odd = json!([{"code": "ECONNRESET", "message": "read ECONNRESET", "tenant": "shop"}]);
    let good = json!([{"code": 200, "message": "success", "tenant": "shop"}]);
    let tasks = json!({"items": [{"id": "1", "results": odd}, {"id": "2", "results": good}]});
    let tasks = Task::list_from_reply(&tasks).unwrap();
    let outcomes: Vec<_> = tasks
        .iter()
        .map(|task| task.outcome("shop").unwrap())
        .collect();
    assert_eq!(
        outcomes,
        [Outcome::Failed(Failure::Unknown), Outcome::Success]
    );
}

#[test]
fn a_failure_of_a_call_that_as3_makes_proves_nothing() {
    for (code, message, response) in [
        (429, "Too Many Requests", ""),
        (503, "Service Unavailable", ""),
        (422, "declaration failed", "socket hang up"),
        (422, "declaration failed", "response=429 body="),
        (500, "socket hang up", ""),
        (
            400,
            "declaration failed",
            "run cli script response=400 body={\"code\":400,\"message\":\"x\"}",
        ),
        (
            400,
            "declaration failed",
            "/mgmt/tm/sys/config merge cli script response=400 body={\"code\":400,\"message\":\"\"}",
        ),
    ] {
        let result =
            json!([{"code": code, "message": message, "response": response, "tenant": "shop"}]);
        let task = finished(&result, Value::Null);
        let unknown = Some(Outcome::Failed(Failure::Unknown));
        assert_eq!(task.outcome("shop"), unknown, "{code} {message}");
    }
}
