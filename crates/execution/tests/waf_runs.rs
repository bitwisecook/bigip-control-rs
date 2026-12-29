// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A change to a WAF policy: the stores and the apply in one bulk task, a
//! refusal when another writer's change waits for an apply, and a lost reply
//! that resolves by the mark of the task without a second send.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::{Call, Class, Problem};
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_fixture::Device;
use serde_json::json;

const ID: &str = "wpid";
const POLICY: &str = "/P/wp";

fn device() -> Device {
    let device = Device::default();
    device.add_waf_policy_at(
        ID,
        POLICY,
        &json!({"enforcementMode": "blocking", "description": "start"}),
    );
    let mut state = device.state();
    let policy = state.waf.by_id.get_mut(ID).unwrap();
    policy.parts.insert(
        "urls".into(),
        vec![json!({"id": "u1", "name": "/a", "protocol": "http", "isAllowed": true, "performStaging": false})],
    );
    policy.parts.insert(
        "signature-sets".into(),
        vec![json!({"id": "s1", "alarm": true, "block": true, "learn": true,
            "signatureSetReference": {"link": "https://localhost/mgmt/tm/asm/signature-sets/g", "name": "Generic"}})],
    );
    drop(state);
    device
}

fn appliance(device: &Device) -> Appliance {
    over(device.clone())
}

fn over(exchange: impl HttpExchange + Clone + 'static) -> Appliance {
    let codec = RestCodec::new(exchange);
    let writes = Writes {
        transactions: Arc::new(codec.clone()),
        source: Arc::new(codec.clone()),
    };
    Appliance::new("east-a", Bound::Codec(Arc::new(codec)), Some(writes))
}

fn policy() -> ObjectRef {
    ObjectRef::new("asm/policy", POLICY)
}

fn edits() -> Vec<Edit> {
    vec![
        Edit::Set {
            key: policy(),
            path: FieldPath::new(["enforcement-mode"]),
            value: Value::Text("transparent".into()),
        },
        Edit::Set {
            key: policy(),
            path: FieldPath::new(["urls", "http:/a", "perform-staging"]),
            value: Value::Flag(true),
        },
        Edit::Add {
            key: policy().part("asm/policy/url", "https:/new"),
            fields: BTreeMap::from([("is-allowed".into(), Value::Flag(true))]),
        },
        Edit::Set {
            key: policy(),
            path: FieldPath::new(["signature-sets", "Generic", "block"]),
            value: Value::Flag(false),
        },
    ]
}

fn bulk_posts(device: &Device) -> usize {
    device
        .state()
        .log
        .iter()
        .filter(|(m, p)| m == "POST" && p == "/mgmt/tm/asm/tasks/bulk")
        .count()
}

#[test]
fn a_policy_reads_with_its_parts_named_by_their_keys() {
    let device = device();
    let view = appliance(&device).load(&Call::new(), &[policy()]).unwrap();
    let observation = view.observation(&policy()).expect("the policy");
    assert_eq!(
        observation.field("enforcement-mode").value(),
        Some(&Value::Text("blocking".into()))
    );
    let names: Vec<&str> = observation.parts.keys().map(AsRef::as_ref).collect();
    assert_eq!(names, ["signature-sets/Generic", "urls/http:/a"]);
}

#[test]
fn every_change_and_the_apply_go_in_one_bulk_task() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[policy()]).unwrap();
    let edits = edits();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let units = preview.units_for_execution();
    assert_eq!(units.len(), 1, "one bulk task");
    let last = units[0].steps.last().unwrap().native();
    assert!(last.contains("/mgmt/tm/asm/tasks/apply-policy"), "{last}");
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-waf", &preview, &edits).unwrap();
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:?}");
    assert_eq!(bulk_posts(&device), 1);
    let state = device.state();
    let policy = &state.waf.by_id[ID];
    assert_eq!(policy.fields["enforcementMode"], "transparent");
    assert!(!policy.modified, "the apply ran");
    assert_eq!(state.waf.applies, 1);
    let urls = &policy.parts["urls"];
    assert_eq!(urls[0]["performStaging"], true);
    assert!(
        urls.iter()
            .any(|u| u["name"] == "/new" && u["protocol"] == "https")
    );
    assert_eq!(policy.parts["signature-sets"][0]["block"], false);
}

#[test]
fn another_writers_change_that_waits_for_an_apply_refuses_the_plan() {
    let device = device();
    device.state().waf.by_id.get_mut(ID).unwrap().modified = true;
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[policy()]).unwrap();
    let edits = edits();
    let refused = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap_err();
    assert_eq!(refused.code, "bigip.cycle.pending");
    assert_eq!(bulk_posts(&device), 0);
}

#[test]
fn a_lost_reply_resolves_by_the_mark_and_sends_nothing_again() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[policy()]).unwrap();
    let edits = edits();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-lost", &preview, &edits).unwrap();
    device.fault("POST", "/mgmt/tm/asm/tasks/bulk", true);
    let first = executor.drive(&call, &run).unwrap();
    assert_eq!(first.state, RunState::InDoubt, "{first:?}");
    let second = executor.drive(&call, &run).unwrap();
    assert_eq!(second.state, RunState::Committed, "{second:?}");
    assert_eq!(bulk_posts(&device), 1, "the task went one time");
    assert_eq!(device.state().waf.applies, 1);
}

/// Another writer makes the signature `mine` just before the bulk task. Then no
/// read of a signature gets a reply while `busy` is true.
#[derive(Clone)]
struct Busy {
    device: Device,
    busy: Arc<AtomicBool>,
}

impl HttpExchange for Busy {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        const SIGNATURES: &str = "/mgmt/tm/asm/signatures";
        if request.method == "POST" && request.path == "/mgmt/tm/asm/tasks/bulk" {
            let other = json!({"name": "mine", "rule": "content:\"other\";"});
            let mut state = self.device.state();
            state.waf.command("POST", SIGNATURES, &other).unwrap();
        }
        let read = request.method == "GET" && request.path.starts_with(SIGNATURES);
        if read && self.busy.load(Ordering::Relaxed) && bulk_posts(&self.device) > 0 {
            return Err(Problem::new(Class::Unavailable, "test.busy", "busy"));
        }
        self.device.exchange(call, request)
    }
}

#[test]
fn a_failed_task_without_a_readback_is_not_a_task_that_runs() {
    let device = device();
    let busy = Arc::new(AtomicBool::new(true));
    let appliance = over(Busy {
        device: device.clone(),
        busy: Arc::clone(&busy),
    });
    let call = Call::new();
    let signature = ObjectRef::new("asm/signatures", "mine");
    let edits = vec![Edit::Add {
        key: signature.clone(),
        fields: BTreeMap::from([("rule".into(), Value::Text("content:\"mine\";".into()))]),
    }];
    let view = appliance.load(&call, &[signature]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-busy", &preview, &edits).unwrap();
    let first = executor.drive(&call, &run).unwrap();
    assert_eq!(first.state, RunState::InDoubt, "{first:?}");
    let code = |cause: &Option<(String, String)>| cause.clone().unwrap_or_default().0;
    assert_eq!(code(&first.cause), "test.busy");
    busy.store(false, Ordering::Relaxed);
    let second = executor.drive(&call, &run).unwrap();
    assert_eq!(second.state, RunState::Refused, "{second:?}");
    assert_eq!(code(&second.cause), "bigip.waf.bulk-failed");
    assert_eq!(bulk_posts(&device), 1, "the task went one time");
}

/// Without an error, the task gives no proof of what the service did.
#[test]
fn a_failed_task_without_an_error_is_settled_by_the_device() {
    for is_gone in [false, true] {
        let device = device();
        let appliance = appliance(&device);
        let call = Call::new();
        let view = appliance.load(&call, &[policy()]).unwrap();
        let edits = edits();
        let preview = appliance
            .qualify(&call, &appliance.preview(&view, &edits), &edits)
            .unwrap();
        let store = MemoryStore::default();
        let executor = Executor::new(&store, &appliance);
        let run = executor.admit("req-silent", &preview, &edits).unwrap();
        device.fault("POST", "/mgmt/tm/asm/tasks/bulk", true);
        let first = executor.drive(&call, &run).unwrap();
        assert_eq!(first.state, RunState::InDoubt, "{first:?}");
        {
            let mut state = device.state();
            for task in state.bulk_tasks.values_mut() {
                task["status"] = json!("FAILURE");
            }
            if is_gone {
                state.waf.by_id.clear();
            }
        }
        let second = executor.drive(&call, &run).unwrap();
        let expected = if is_gone {
            RunState::InDoubt
        } else {
            RunState::Committed
        };
        assert_eq!(second.state, expected, "{second:?}");
        assert_eq!(bulk_posts(&device), 1, "the task went one time");
    }
}
