// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A change of a WAF policy that traffic uses goes to a staged copy: the
//! prepare makes the copy, stores the change in it and applies it, and the
//! switch publishes the LTM policy that now enables the copy, with the
//! record of generations (layers.md "Names and records of copies").

use std::sync::Arc;

use bigip_adaptor::rest::RestCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::Call;
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::Device;
use serde_json::json;

const WAF: &str = "/P/waf1";
const LTM: &str = "/P/lp";

fn device() -> Device {
    let device = Device::default();
    device.add_waf_policy_at(
        "w1",
        WAF,
        &json!({"enforcementMode": "blocking", "virtualServers": ["/P/vs"]}),
    );
    device.add_ltm_policy(LTM, &[("r1", "0", WAF)]);
    device
}

fn appliance(device: &Device) -> Appliance {
    let codec = RestCodec::new(device.clone());
    let writes = Writes {
        transactions: Arc::new(codec.clone()),
        source: Arc::new(codec.clone()),
    };
    Appliance::new("east-a", Bound::Codec(Arc::new(codec)), Some(writes))
}

fn waf() -> ObjectRef {
    ObjectRef::new("asm/policy", WAF)
}

fn edits() -> Vec<Edit> {
    vec![Edit::Set {
        key: waf(),
        path: FieldPath::new(["enforcement-mode"]),
        value: Value::Text("transparent".into()),
    }]
}

fn waf_paths(device: &Device) -> Vec<String> {
    let state = device.state();
    let mut paths: Vec<String> = state
        .waf
        .by_id
        .values()
        .map(|p| p.full_path.clone())
        .collect();
    paths.sort();
    paths
}

#[test]
fn a_change_of_an_attached_waf_policy_switches_to_a_copy() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance
        .load(&call, &[waf(), ObjectRef::new("ltm/policy", LTM)])
        .unwrap();
    let edits = edits();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    // The preview shows what the device adds when the switch attaches the
    // copy.
    let effects: Vec<&str> = preview
        .units
        .iter()
        .flat_map(|u| u.native.split("; "))
        .filter(|n| n.starts_with("effect: "))
        .collect();
    assert_eq!(effects.len(), 1, "{:#?}", preview.units);
    assert!(effects[0].contains("ASM_<policy>") && effects[0].contains("/P/waf1_g"));
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-1", &preview, &edits).unwrap();
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:#?}");

    let paths = waf_paths(&device);
    assert_eq!(paths.len(), 2, "the source and one copy: {paths:?}");
    let copy = paths.iter().find(|p| p.as_str() != WAF).unwrap().clone();
    assert!(copy.starts_with("/P/waf1_g"), "{copy}");
    assert_eq!(bigip_adaptor::copy::logical_name(&copy), WAF);

    let state = device.state();
    let source = &state.waf.by_id["w1"];
    assert_eq!(
        source.fields["enforcementMode"], "blocking",
        "traffic kept the source"
    );
    let id = state.waf.id_of(&copy).unwrap();
    let staged = &state.waf.by_id[&id];
    assert_eq!(staged.fields["enforcementMode"], "transparent");
    assert!(!staged.modified, "the copy was applied before the switch");
    drop(state);

    assert_eq!(device.ltm_policy_waf(LTM, "r1", "0"), Some(copy.clone()));
    assert!(!device.state().ltm_policies.contains_key("/P/Drafts/lp"));
    let group = format!("/P/{}", bigip_adaptor::copy::generation_group(&waf()));
    let records = device.state().data_groups[&group].0.clone();
    assert_eq!(records["current"], copy);
    assert_eq!(records["previous"], WAF);
}

#[test]
fn a_copy_needs_the_ltm_policies_that_enable_it() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[waf()]).unwrap();
    // A load of a WAF policy reads the LTM policies too. Without them, as for
    // an account that cannot read their partition, the plan stops.
    let rest: Vec<_> = view
        .observations()
        .values()
        .filter(|o| o.key.kind.path() != "ltm/policy")
        .cloned()
        .collect();
    let view = bigip_adaptor::observed("east-a", rest).unwrap();
    let preview = appliance.preview(&view, &edits());
    let codes: Vec<&str> = preview.blockers.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, ["bigip.copy.cascade"]);
}
