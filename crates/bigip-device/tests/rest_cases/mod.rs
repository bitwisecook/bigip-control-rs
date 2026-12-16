// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The REST operations that apply to any endpoint.
//!
//! The answers have the shapes that 21.1.0.1 gives.

use std::cell::RefCell;

use bigip_device::{
    api::{Api, Change, Class, Error, TransactionId, TransactionState},
    http::{HeaderMap, Method, Request, Response},
    routes::{EndpointPath, RouteCatalogue},
    transport::{self, Transport},
};
use serde_json::{Map, Value, json};

use super::{Script, Step, TX, TX_ID, answered, tx};

const POOLS: &str = "/mgmt/tm/ltm/pool";
const POOL: &str = "/mgmt/tm/ltm/pool/~Common~web";
const TASKS: &str = "/mgmt/tm/task/sys/config";
const TASK: &str = "/mgmt/tm/task/sys/config/7";
const RESULT: &str = "/mgmt/tm/task/sys/config/7/result";

fn endpoint(template: &str, parameters: &[&str]) -> EndpointPath {
    RouteCatalogue::v21()
        .endpoint(template)
        .unwrap()
        .bind(parameters)
        .unwrap()
}

fn class_of(method: &'static str, path: &'static str, status: u16, body: &Value) -> Class {
    let script = Script::new([answered(method, path, status, body)]);
    let error = Api::new(&script)
        .object(bigip_device::api::ObjectRequest {
            method: Method::from_bytes(method.as_bytes()).unwrap(),
            path,
            payload: None,
            kind: "tm:example:state",
            full_path: None,
            projected: false,
        })
        .unwrap_err();
    error.class().unwrap()
}

#[test]
fn each_service_has_its_own_collection_shape() {
    for (path, kind, body, count) in [
        (
            POOLS,
            "tm:ltm:pool:poolcollectionstate",
            json!({"kind": "tm:ltm:pool:poolcollectionstate", "selfLink": "https://localhost/mgmt/tm/ltm/pool?ver=21.1.0.1", "items": [{"name": "web"}]}),
            1,
        ),
        (
            POOLS,
            "tm:ltm:pool:poolcollectionstate",
            json!({"kind": "tm:ltm:pool:poolcollectionstate", "selfLink": "https://localhost/mgmt/tm/ltm/pool?ver=21.1.0.1"}),
            0,
        ),
        (
            "/mgmt/tm/asm/attack-types",
            "tm:asm:attack-types:attack-typecollectionstate",
            json!({"kind": "tm:asm:attack-types:attack-typecollectionstate", "totalItems": 2, "items": [{}, {}]}),
            2,
        ),
        (
            "/mgmt/shared/authz/tokens?$top=1",
            "shared:authz:tokens:authtokencollectionstate",
            json!({"kind": "shared:authz:tokens:authtokencollectionstate", "items": [], "totalItems": 0, "startIndex": 0, "itemsPerPage": 1}),
            0,
        ),
        (
            "/mgmt/tm/cloud/templates/iapp",
            "",
            json!({"items": [{"name": "f5.http"}]}),
            1,
        ),
    ] {
        let script = Script::new([Step::json("GET", path, &body)]);
        let collection = Api::new(&script).collection(path, kind).unwrap();
        assert_eq!(collection.items.len(), count, "{path}");
        assert!(script.0.borrow().is_empty());
    }
}

#[test]
fn an_incomplete_collection_is_an_error() {
    let kind = "tm:sys:proc-info:proc-infocollectionstats";
    for body in [
        json!({"kind": kind, "totalItems": 3}),
        json!({"kind": kind, "totalItems": 3, "items": [{}]}),
        json!({"kind": kind, "items": [{}], "nextLink": "https://localhost/mgmt/tm/sys/proc-info?$skip=1"}),
        json!({"kind": "tm:sys:other:othercollectionstate", "items": []}),
    ] {
        let script = Script::new([Step::json("GET", "/mgmt/tm/sys/proc-info", &body)]);
        assert!(
            Api::new(&script)
                .collection("/mgmt/tm/sys/proc-info", kind)
                .is_err(),
            "{body}"
        );
    }
}

#[test]
fn a_service_that_limits_a_page_must_say_if_more_items_exist() {
    let kind = "shared:authz:roles:rolescollectionstate";
    for (path, count, complete) in [
        ("/mgmt/shared/authz/roles", 2, true),
        ("/mgmt/shared/authz/roles?$top=3", 2, true),
        ("/mgmt/shared/authz/roles?$top=2", 2, false),
        ("/mgmt/shared/authz/roles?%24top=2", 2, false),
        ("/mgmt/shared/authz/roles?$top=1", 2, true),
        ("/mgmt/shared/authz/roles?$skip=1&$top=3", 2, false),
    ] {
        let body = json!({"kind": kind, "items": vec![json!({}); count]});
        let script = Script::new([Step::json("GET", path, &body)]);
        let result = Api::new(&script).collection(path, kind);
        assert_eq!(result.is_ok(), complete, "{path}");
    }
}

#[test]
fn only_the_answers_of_an_absent_resource_are_not_found() {
    let rest = |code: u16, message: &str| json!({"code": code, "message": message, "referer": "https://localhost", "restOperationId": 1, "kind": ":resterrorresponse"});
    let mcpd = "01020036:3: The requested Pool (/Common/web) was not found.";
    for (method, path, status, body) in [
        (
            "GET",
            POOL,
            404,
            json!({"code": 404, "message": mcpd, "errorStack": [], "apiError": 3}),
        ),
        (
            "DELETE",
            POOL,
            404,
            json!({"code": 404, "message": mcpd, "errorStack": [], "apiError": 3}),
        ),
        (
            "GET",
            TASK,
            404,
            json!({"code": 404, "message": "Task not found - ID: 7 user: admin", "errorStack": [], "apiError": 1}),
        ),
        (
            "GET",
            "/mgmt/shared/authz/tokens/none",
            404,
            rest(404, "shared/authz/tokens/none"),
        ),
        (
            "GET",
            "/mgmt/tm/asm/policies/none",
            404,
            rest(
                404,
                "Could not get the Policy, No matching record was found.",
            ),
        ),
        (
            "DELETE",
            "/mgmt/tm/transaction/42/commands/9",
            404,
            json!({"code": 404, "message": "there is no command with the command id 9 in the transaction.", "errorStack": [], "apiError": 2}),
        ),
        (
            "DELETE",
            RESULT,
            400,
            json!({"code": 400, "message": "Task result DELETE operation requires a result", "errorStack": [], "apiError": 2}),
        ),
    ] {
        assert_eq!(
            class_of(method, path, status, &body),
            Class::NotFound,
            "{path}"
        );
    }
    for (method, path, status, body) in [
        // A change can name a different object that is absent.
        (
            "PATCH",
            POOL,
            404,
            json!({"code": 404, "message": mcpd, "errorStack": [], "apiError": 3}),
        ),
        // This object can exist and have no statistics.
        (
            "GET",
            "/mgmt/tm/ltm/monitor/dns/~Common~dns/stats",
            404,
            json!({"code": 404, "message": "Object not found - /Common/dns", "errorStack": [], "apiError": 1}),
        ),
        (
            "GET",
            "/mgmt/tm/ltm/no-such-route",
            400,
            json!({"code": 400, "message": "Found unexpected URI tmapi_mapper/ltm/no-such-route.", "errorStack": [], "apiError": 26_214_401}),
        ),
        (
            "GET",
            "/mgmt/shared/no-such-route",
            404,
            rest(404, "URI path /shared/no-such-route not registered"),
        ),
        (
            "GET",
            "/mgmt/tm/asm/no-such-route",
            501,
            rest(501, "Invalid Path"),
        ),
        ("GET", POOL, 404, json!({"message": mcpd})),
    ] {
        assert_ne!(
            class_of(method, path, status, &body),
            Class::NotFound,
            "{path}"
        );
    }
}

#[test]
fn a_change_that_the_appliance_examined_and_refused_is_rejected() {
    let error = |code: u16, api: u32, message: &str| json!({"code": code, "message": message, "errorStack": [], "apiError": api});
    let used = "01070110:3: Node address '/Common/192.0.2.10' is referenced by a member of pool '/Common/web'.";
    let monitor = "01070022:3: The monitor template /Common/none was not found.";
    for (method, path, status, api, message, class) in [
        (
            "POST",
            POOLS,
            409,
            3,
            "01020066:3: The requested Pool (/Common/web) already exists in partition Common.",
            Class::Rejected,
        ),
        (
            "PATCH",
            POOL,
            404,
            3,
            "01020036:3: The requested Pool (/Common/web) was not found.",
            Class::Rejected,
        ),
        ("PUT", POOL, 400, 3, monitor, Class::Rejected),
        (
            "DELETE",
            "/mgmt/tm/ltm/node/~Common~192.0.2.10",
            400,
            3,
            used,
            Class::Rejected,
        ),
        (
            "PATCH",
            TX_ID,
            400,
            2,
            &format!("transaction failed:{monitor}"),
            Class::Rejected,
        ),
        // These do not come from the configuration daemon.
        (
            "PATCH",
            POOL,
            400,
            26_214_401,
            "one or more properties must be specified",
            Class::Unrecognised,
        ),
        (
            "PATCH",
            TX_ID,
            404,
            2,
            "Missing transaction ID for this call.",
            Class::Unrecognised,
        ),
        (
            "PATCH",
            TX_ID,
            500,
            2,
            "transaction failed:the process did not answer",
            Class::Unrecognised,
        ),
        // A read cannot be a refused change.
        ("GET", POOL, 400, 3, monitor, Class::Unrecognised),
    ] {
        assert_eq!(
            class_of(method, path, status, &error(status, api, message)),
            class,
            "{method} {message}"
        );
    }
}

#[test]
fn a_transaction_is_discarded_in_each_state() {
    let script = Script::new([
        Step::json("DELETE", TX_ID, &json!({})),
        answered(
            "DELETE",
            TX_ID,
            404,
            &json!({"code": 404, "message": "Task not found - ID: 42 user: admin", "errorStack": [], "apiError": 1}),
        ),
        tx("DELETE", TX_ID, "ROLLED_BACK"),
        Step::json("DELETE", TX_ID, &json!({"other": 1})),
    ]);
    let api = Api::new(&script);
    for _ in 0..3 {
        api.discard(TransactionId(42)).unwrap();
    }
    assert!(api.discard(TransactionId(42)).is_err());
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_task_without_a_result_gives_an_error_and_can_be_discarded() {
    let state = |state: &str| json!({"_taskId": 7, "_taskState": state, "_taskTimeInStateMs": 0});
    let script = Script::new([
        Step::json("GET", RESULT, &state("STARTED")),
        Step::json("GET", RESULT, &state("FAILED")),
        Step::json("GET", RESULT, &state("COMPLETED")),
        answered(
            "DELETE",
            RESULT,
            400,
            &json!({"code": 400, "message": "Task result DELETE operation requires a result", "errorStack": [], "apiError": 2}),
        ),
        Step::json("DELETE", TASK, &json!({})),
    ]);
    let api = Api::new(&script);
    let tasks = endpoint(TASKS, &[]);
    for found in [false, false, true] {
        assert_eq!(api.task_result(&tasks, 7).is_ok(), found);
    }
    api.discard_task(&tasks, 7).unwrap();
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_request_limit_and_a_background_task_are_busy() {
    let mut limited = answered("PATCH", POOL, 429, &Value::Null);
    limited.reply = Ok(Response::builder()
        .status(429)
        .body(b"<html><title>429 Too Many Requests</title></html>".to_vec())
        .unwrap());
    let script = Script::new([
        limited.sending(json!({})),
        answered(
            "PATCH",
            POOL,
            503,
            &json!({"code": 503, "message": "There is an active asynchronous task executing.", "errorStack": [], "apiError": 1}),
        )
        .sending(json!({})),
    ]);
    let api = Api::new(&script);
    let pool = endpoint("/mgmt/tm/ltm/pool/{resource-id}", &["/Common/web"]);
    for _ in 0..2 {
        let error = api
            .change(&pool, Change::Modify(&json!({})), HeaderMap::new())
            .unwrap_err();
        assert_eq!(error.class(), Some(Class::Busy));
    }
    // A change has no automatic retry.
    assert!(script.0.borrow().is_empty());
}

#[test]
fn each_change_has_its_own_method() {
    let mut deleted = Step::json("DELETE", POOL, &Value::Null);
    deleted.reply = Ok(Response::new(Vec::new()));
    let mut guarded = Step::json("PUT", POOL, &json!({"name": "web"})).sending(json!({"a": 3}));
    guarded.if_match = Some("\"1\"");
    let script = Script::new([
        Step::json("GET", POOL, &json!({"name": "web"})),
        Step::json("POST", POOLS, &json!({"name": "web"})).sending(json!({"a": 1})),
        Step::json("PATCH", POOL, &json!({"name": "web"})).sending(json!({"a": 2})),
        guarded,
        deleted,
        answered(
            "POST",
            POOLS,
            200,
            &json!({"code": 400, "message": "refused", "apiError": 1}),
        )
        .sending(json!({"a": 1})),
    ]);
    let api = Api::new(&script);
    let pools = endpoint(POOLS, &[]);
    let pool = endpoint("/mgmt/tm/ltm/pool/{resource-id}", &["/Common/web"]);
    let mut condition = HeaderMap::new();
    condition.insert("if-match", "\"1\"".parse().unwrap());

    assert_eq!(api.read(&pool).unwrap().body()["name"], "web");
    for (path, change, headers) in [
        (&pools, Change::Create(&json!({"a": 1})), HeaderMap::new()),
        (&pool, Change::Modify(&json!({"a": 2})), HeaderMap::new()),
        (&pool, Change::Replace(&json!({"a": 3})), condition),
    ] {
        assert_eq!(
            api.change(path, change, headers).unwrap().body()["name"],
            "web"
        );
    }
    let deleted = api.change(&pool, Change::Delete, HeaderMap::new()).unwrap();
    assert!(deleted.body().is_null());
    assert!(
        api.change(&pools, Change::Create(&json!({"a": 1})), HeaderMap::new())
            .is_err()
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_command_gives_its_text_and_must_be_the_same_command() {
    const PING: &str = "/mgmt/tm/util/ping";
    let sent = json!({"command": "run", "utilCmdArgs": "-c 1 192.0.2.1"});
    let script = Script::new([
        Step::json(
            "POST",
            PING,
            &json!({"kind": "tm:util:ping:runstate", "command": "run", "utilCmdArgs": "-c 1 192.0.2.1", "commandResult": "1 received\n"}),
        )
        .sending(sent.clone()),
        Step::json(
            "POST",
            PING,
            &json!({"kind": "tm:util:ping:runstate", "command": "run"}),
        )
        .sending(sent.clone()),
        Step::json("POST", PING, &json!({"command": "save"})).sending(sent),
    ]);
    let api = Api::new(&script);
    let ping = endpoint(PING, &[]);
    let arguments = Map::from_iter([("utilCmdArgs".into(), "-c 1 192.0.2.1".into())]);
    let run = || api.run_command(&ping, "run", &arguments);
    assert_eq!(run().unwrap().output.as_deref(), Some("1 received\n"));
    assert_eq!(run().unwrap().output, None);
    assert!(run().is_err());
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_task_runs_from_its_creation_to_its_removal() {
    let payload = json!({"command": "save"});
    let absent = json!({"code": 404, "message": "Task not found - ID: 7 user: admin", "errorStack": [], "apiError": 1});
    let script = Script::new([
        Step::json(
            "POST",
            TASKS,
            &json!({"_taskId": 7, "_taskState": "UPDATING", "command": "save"}),
        )
        .sending(payload.clone()),
        answered(
            "PUT",
            TASK,
            202,
            &json!({"code": 202, "message": "Task will execute asynchronously.", "errorStack": []}),
        )
        .sending(json!({"_taskState": "VALIDATING"})),
        Step::json(
            "GET",
            TASK,
            &json!({"_taskID": "7", "_taskState": "COMPLETED", "_taskTimeInStateMs": 12}),
        ),
        Step::json("GET", RESULT, &json!({"command": "save"})),
        answered("DELETE", RESULT, 404, &absent),
        answered("DELETE", TASK, 404, &absent),
        Step::json(
            "GET",
            TASK,
            &json!({"_taskId": 8, "_taskState": "UPDATING"}),
        ),
    ]);
    let api = Api::new(&script);
    let tasks = endpoint(TASKS, &[]);
    let task = api.create_task(&tasks, &payload).unwrap();
    assert_eq!((task.id, task.state), (7, TransactionState::Updating));
    api.start_task(&tasks, task.id).unwrap();
    let task = api.task(&tasks, task.id).unwrap();
    assert_eq!(task.state, TransactionState::Completed);
    assert_eq!(task.milliseconds_in_state, 12);
    assert_eq!(
        api.task_result(&tasks, 7).unwrap().body()["command"],
        "save"
    );
    api.discard_task(&tasks, 7).unwrap();
    assert!(api.task(&tasks, 7).is_err(), "a different task answered");
    assert!(script.0.borrow().is_empty());
}

#[test]
fn the_queue_of_a_transaction_can_change_before_the_commit() {
    const COMMANDS: &str = "/mgmt/tm/transaction/42/commands";
    const COMMAND: &str = "/mgmt/tm/transaction/42/commands/2";
    let mut removed = Step::json("DELETE", COMMAND, &Value::Null);
    removed.reply = Ok(Response::new(Vec::new()));
    let script = Script::new([
        Step::json(
            "GET",
            TX,
            &json!({"kind": "tm:transactioncollectionstate", "items": [{"transId": 42, "state": "STARTED"}]}),
        ),
        Step::json("GET", TX, &json!({"kind": "tm:transactioncollectionstate"})),
        Step::json(
            "GET",
            COMMANDS,
            &json!({"items": [
                {"commandId": 1, "evalOrder": 1, "method": "POST", "uri": "https://localhost/mgmt/tm/ltm/pool", "body": {"name": "web"}},
                {"commandId": 2, "evalOrder": 2, "method": "DELETE", "uri": "https://localhost/mgmt/tm/ltm/pool/old"},
            ]}),
        ),
        Step::json("PATCH", COMMAND, &json!({"commandId": 2, "evalOrder": 1}))
            .sending(json!({"evalOrder": 1})),
        removed,
        tx("PATCH", TX_ID, "COMPLETED")
            .sending(json!({"state": "VALIDATING", "validateOnly": true})),
        answered(
            "PATCH",
            TX_ID,
            202,
            &json!({"code": 202, "message": "Task will execute asynchronously.", "errorStack": []}),
        )
        .sending(json!({"state": "VALIDATING", "asyncExecution": true})),
    ]);
    let api = Api::new(&script);
    let id = TransactionId(42);
    assert_eq!(api.transactions().unwrap()[0].id, id);
    assert_eq!(api.transactions().unwrap(), []);
    let commands = api.transaction_commands(id).unwrap();
    assert_eq!(commands[0].body["name"], "web");
    assert_eq!((commands[1].id, commands[1].evaluation_order), (2, 2));
    assert!(commands[1].body.is_null());
    api.move_transaction_command(id, 2, 1).unwrap();
    api.remove_transaction_command(id, 2).unwrap();
    assert_eq!(api.validate(id).unwrap().state, TransactionState::Completed);
    api.commit_in_background(id).unwrap();
    assert!(script.0.borrow().is_empty());
}

/// Receives an upload, and gives the number of bytes that remain.
#[derive(Default)]
struct Receiver {
    ranges: RefCell<Vec<String>>,
    bytes: RefCell<Vec<u8>>,
    lost: u64,
}

impl Transport for &Receiver {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        assert_eq!(request.method(), Method::POST);
        assert_eq!(request.uri(), "/mgmt/shared/file-transfer/uploads/lab.bin");
        assert_eq!(
            request.headers()["content-type"],
            "application/octet-stream"
        );
        let range = request.headers()["content-range"].to_str().unwrap();
        let total: u64 = range.split_once('/').unwrap().1.parse().unwrap();
        self.ranges.borrow_mut().push(range.to_owned());
        let mut bytes = self.bytes.borrow_mut();
        bytes.extend(request.body());
        let remaining = total - u64::try_from(bytes.len()).unwrap() + self.lost;
        let reply =
            json!({"remainingByteCount": remaining, "totalByteCount": total, "generation": 0});
        Ok(Response::new(reply.to_string().into_bytes()))
    }
}

#[test]
fn an_upload_sends_each_byte_once_and_compares_the_remaining_count() {
    let path = endpoint("/mgmt/shared/file-transfer/uploads/{file}", &["lab.bin"]);
    let file: Vec<u8> = (0..=u8::MAX).cycle().take(1024 * 1024 + 1000).collect();
    let size = u64::try_from(file.len()).unwrap();
    let receiver = Receiver::default();
    Api::new(&receiver).upload(&path, &file[..], size).unwrap();
    assert_eq!(
        *receiver.ranges.borrow(),
        ["0-1048575/1049576", "1048576-1049575/1049576"]
    );
    assert!(*receiver.bytes.borrow() == file);

    let incomplete = Receiver {
        lost: 1,
        ..Receiver::default()
    };
    assert!(
        Api::new(&incomplete)
            .upload(&path, &file[..], size)
            .is_err()
    );
    assert_eq!(incomplete.ranges.borrow().len(), 1);

    let unused = Receiver::default();
    let api = Api::new(&unused);
    assert!(api.upload(&path, &file[..0], 0).is_err());
    let short = api.upload(&path, &file[..10], 20).unwrap_err();
    assert!(matches!(short, Error::Read(_)));
    assert!(unused.ranges.borrow().is_empty());
}
