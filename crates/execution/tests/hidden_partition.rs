// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An object in a partition that the account does not see reads as absent. It
//! is not proof for a create, or for a delete whose reply was lost.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::Call;
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{ObjectRef, Presence, UnreadReason, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::{Device, Point};

const POOL: &str = "/P/checkout";
const PROBE: &str = "/P/probe";

fn appliances(device: &Device) -> [(&'static str, Appliance); 2] {
    let rest = Arc::new(RestCodec::new(device.clone()));
    let tmsh = Arc::new(TmshCodec::new(device.clone()));
    let writes = |transactions, source| {
        Some(Writes {
            transactions,
            source,
        })
    };
    [
        (
            "/mgmt/tm/transaction/",
            Appliance::new(
                "east-a",
                Bound::Codec(rest.clone()),
                writes(rest.clone(), rest),
            ),
        ),
        (
            "submit cli transaction",
            Appliance::new(
                "east-a",
                Bound::Codec(tmsh.clone()),
                writes(tmsh.clone(), tmsh),
            ),
        ),
    ]
}

fn probe() -> ObjectRef {
    ObjectRef::new("ltm/monitor/http", PROBE)
}

#[test]
fn a_create_needs_a_partition_that_the_account_sees() {
    let device = Device::with_pool(POOL, &[]);
    let edits = [Edit::Add {
        key: probe(),
        fields: BTreeMap::new(),
    }];
    for (route, appliance) in appliances(&device) {
        let presence = |hidden: bool| {
            device.state().hidden = hidden.then(|| "P".to_owned()).into_iter().collect();
            let view = appliance.load(&Call::new(), &[probe()]).unwrap();
            let blocked = appliance
                .preview(&view, &edits)
                .blockers
                .iter()
                .any(|blocker| blocker.code == "bigip.preview.incomplete-baseline");
            (
                view.observation(&probe()).unwrap().presence.clone(),
                blocked,
            )
        };
        assert_eq!(presence(false), (Presence::Absent, false), "{route}");
        let hidden = Presence::Unknown(UnreadReason::NotVisible);
        assert_eq!(presence(true), (hidden, true), "{route}");
    }
}

#[test]
fn no_edit_in_a_hidden_partition_says_that_the_object_is_absent() {
    let device = Device::with_pool(POOL, &[("web1:80", 1)]);
    device.state().hidden.insert("P".into());
    let pool = ObjectRef::new("ltm/pool", POOL);
    let member = pool.clone().part("ltm/pool/members", "/P/web1:80");
    let path = |field: &str| FieldPath::new([field]);
    let value = Value::from("text");
    let edits = [
        Edit::Set {
            key: pool.clone(),
            path: path("description"),
            value,
        },
        Edit::Clear {
            key: pool.clone(),
            path: path("description"),
        },
        Edit::Delete { key: pool.clone() },
        Edit::Ensure {
            key: pool.clone(),
            fields: BTreeMap::new(),
        },
        Edit::RequirePresent { key: pool.clone() },
        Edit::Add {
            key: member.clone(),
            fields: BTreeMap::new(),
        },
        Edit::Delete { key: member },
    ];
    for (route, appliance) in appliances(&device) {
        let view = appliance
            .load(&Call::new(), std::slice::from_ref(&pool))
            .unwrap();
        for edit in &edits {
            let preview = appliance.preview(&view, std::slice::from_ref(edit));
            let codes: Vec<_> = preview.blockers.iter().map(|b| &*b.code).collect();
            assert_eq!(
                codes,
                ["bigip.preview.incomplete-baseline"],
                "{route}: {edit:?}"
            );
            assert!(preview.requirements.is_empty(), "{route}: {edit:?}");
        }
    }
}

#[test]
fn a_lost_delete_in_a_hidden_partition_stays_in_doubt() {
    for index in 0..2 {
        let device = Device::with_pool(POOL, &[]);
        device.add_monitor(PROBE, 5);
        let (route, appliance) = appliances(&device).into_iter().nth(index).unwrap();
        let call = Call::new();
        let edits = [Edit::Delete { key: probe() }];
        let view = appliance.load(&call, &[probe()]).unwrap();
        let preview = appliance.preview(&view, &edits);
        let store = MemoryStore::default();
        let executor = Executor::new(&store, &appliance);
        let run = executor.admit("req-1", &preview, &edits).unwrap();
        // The request is lost, and the account loses its role.
        let method = if index == 0 { "PATCH" } else { "TMSH" };
        device.fault_at(method, route, Point::AfterSend);
        executor.drive(&call, &run).unwrap();
        device.state().hidden.insert("P".into());
        executor.recover(&call, Duration::from_secs(3600)).unwrap();
        let record = executor.status(&run).unwrap();
        assert_eq!(record.state, RunState::InDoubt, "{route}: {record:#?}");
        assert!(device.state().monitors.contains_key(PROBE), "{route}");
    }
}
