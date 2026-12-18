// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::Mutex;

use bigip_call::{Call, Class, Delivery, Problem, RetryClass};
use bigip_transport::{WafExchange, WafReply, WafRequest};
use serde_json::{Value, json};

use super::*;

/// Gives the replies in order, and records each request.
#[derive(Default)]
struct Script {
    replies: Mutex<Vec<Result<WafReply, Problem>>>,
    sent: Mutex<Vec<WafRequest>>,
}

impl Script {
    fn new(replies: Vec<Result<WafReply, Problem>>) -> Self {
        Self {
            replies: Mutex::new(replies),
            sent: Mutex::default(),
        }
    }

    fn paths(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.path.clone())
            .collect()
    }
}

impl WafExchange for Script {
    fn exchange(&self, _call: &Call, request: &WafRequest) -> Result<WafReply, Problem> {
        self.sent.lock().unwrap().push(request.clone());
        self.replies.lock().unwrap().remove(0)
    }
}

type Reply = Result<WafReply, Problem>;

#[expect(clippy::unnecessary_wraps, reason = "a scripted reply is a result")]
fn ok(body: &Value) -> Reply {
    Ok(WafReply {
        status: 200,
        body: serde_json::to_vec(body).unwrap(),
    })
}

fn lost() -> Result<WafReply, Problem> {
    Err(
        Problem::new(Class::Unavailable, "bigip.transport.lost", "lost")
            .delivered(Delivery::MaybeDelivered),
    )
}

#[test]
fn a_read_goes_again_after_a_lost_reply_and_a_write_does_not() {
    let driver = WafDriver::new(Script::new(vec![lost(), ok(&json!({"id": "a"}))]));
    assert_eq!(
        driver.get(&Call::new(), "/mgmt/tm/asm/policies/a").unwrap()["id"],
        "a"
    );
    assert_eq!(driver.exchange().paths().len(), 2);
    let driver = WafDriver::new(Script::new(vec![lost(), ok(&json!({}))]));
    let write = WafRequest::new("POST", "/mgmt/tm/asm/tasks/bulk").body("{}");
    let problem = driver
        .send(&Call::new(), &write, RetryClass::Once)
        .unwrap_err();
    assert_eq!(problem.delivery, Delivery::MaybeDelivered);
    assert_eq!(driver.exchange().paths().len(), 1, "a write goes one time");
}

#[test]
fn a_collection_is_read_page_by_page() {
    let first: Vec<Value> = (0..PAGE).map(|n| json!({"id": n})).collect();
    let driver = WafDriver::new(Script::new(vec![
        ok(&json!({"items": first})),
        ok(&json!({"items": [{"id": "last"}]})),
    ]));
    let items = driver
        .collection(&Call::new(), "/mgmt/tm/asm/policies/a/urls")
        .unwrap();
    assert_eq!(items.len(), PAGE + 1);
    assert!(driver.exchange().paths()[1].ends_with(&format!("%24skip={PAGE}")));
}

#[test]
fn a_policy_is_found_by_its_full_path() {
    let driver = WafDriver::new(Script::new(vec![ok(&json!({"items": [
        {"id": "x", "fullPath": "/P/other"},
        {"id": "y", "fullPath": "/P/wp"}
    ]}))]));
    let id = driver.policy_id(&Call::new(), "/P/wp").unwrap();
    assert_eq!(id.as_deref(), Some("y"));
    assert!(driver.exchange().paths()[0].contains("fullPath%20eq%20%27%2FP%2Fwp%27"));
}

#[test]
fn a_failure_status_is_a_native_error_with_its_class() {
    let driver = WafDriver::new(Script::new(vec![Ok(WafReply {
        status: 404,
        body: br#"{"code":404,"message":"Could not find the policy"}"#.to_vec(),
    })]));
    let problem = driver
        .get(&Call::new(), "/mgmt/tm/asm/policies/z")
        .unwrap_err();
    assert_eq!(problem.class, Class::NotFound);
    assert_eq!(problem.native.status, Some(404));
}
