// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An edit of the source or the description of a firewall rule, over REST and tmsh, in
//! automatic and on-demand mode.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{Appliance, Bound, Preview, Writes};
use bigip_call::Call;
use bigip_execution::{Executor, MemoryStore, RunRecord, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::{
    Device, Point,
    firewall::{Module, Rule},
};

const POLICY: &str = "/P/edge";
const OLD: &str = "/P/partners";
const NEW: &str = "/P/dns-clients";

struct Bench {
    device: Device,
    appliance: Appliance,
    store: MemoryStore,
}

impl Bench {
    fn new(tmsh: bool, on_demand: [bool; 2]) -> Self {
        let device = Device::default();
        let rule = |list: &str| Rule {
            action: "accept".into(),
            lists: vec![list.into()],
            description: None,
        };
        let rules = BTreeMap::from([
            ("allow-dns".to_owned(), rule(OLD)),
            ("other".to_owned(), rule(OLD)),
        ]);
        {
            let mut state = device.state();
            state.firewall.stored.insert(POLICY.into(), rules);
            state.firewall.enforced = state.firewall.stored.clone();
            state.firewall.on_demand = on_demand;
        }
        let appliance = if tmsh {
            let codec = Arc::new(TmshCodec::new(device.clone()));
            let writes = Writes {
                transactions: codec.clone(),
                source: codec.clone(),
            };
            Appliance::new("east-a", Bound::Codec(codec), Some(writes))
        } else {
            let codec = Arc::new(RestCodec::new(device.clone()));
            let writes = Writes {
                transactions: codec.clone(),
                source: codec.clone(),
            };
            Appliance::new("east-a", Bound::Codec(codec), Some(writes))
        };
        Self {
            device,
            appliance,
            store: MemoryStore::default(),
        }
    }

    fn preview(&self) -> Preview {
        self.preview_of(&edits())
    }

    fn preview_of(&self, edits: &[Edit]) -> Preview {
        let view = self.appliance.load(&Call::new(), &[policy()]).unwrap();
        self.appliance.preview(&view, edits)
    }

    fn drive(&self) -> RunRecord {
        self.drive_of(&edits())
    }

    fn drive_of(&self, edits: &[Edit]) -> RunRecord {
        let preview = self.preview_of(edits);
        assert!(preview.is_ready(), "{:?}", preview.blockers);
        let preview = (self.appliance)
            .qualify(&Call::new(), &preview, edits)
            .unwrap();
        let executor = Executor::new(&self.store, &self.appliance);
        let run = executor.admit("edit", &preview, edits).unwrap();
        executor.drive(&Call::new(), &run).unwrap()
    }

    /// Recovers a run that has no final state yet.
    fn unsettled(&self) -> Option<RunState> {
        let executor = Executor::new(&self.store, &self.appliance);
        let late = Duration::from_secs(300);
        let runs = executor.recover(&Call::new(), late).unwrap();
        runs.first().map(|run| run.state)
    }

    /// The address lists in effect for the changed rule and the other one.
    fn enforced(&self) -> [String; 2] {
        let state = self.device.state();
        let rules = &state.firewall.enforced[POLICY];
        ["allow-dns", "other"].map(|rule| rules[rule].lists.join(" "))
    }

    fn runs(&self) -> u32 {
        self.device.state().firewall.runs
    }
}

fn policy() -> ObjectRef {
    ObjectRef::new("security/firewall/policy", POLICY)
}

fn edits() -> [Edit; 1] {
    [Edit::Set {
        key: policy(),
        path: FieldPath::new(["rules", "allow-dns", "source-address-lists"]),
        value: Value::List(vec![NEW.into()]),
    }]
}

#[test]
fn the_edit_is_in_effect_when_the_run_commits() {
    for tmsh in [false, true] {
        for (on_demand, runs) in [([false; 2], 0), ([true, false], 1), ([true; 2], 2)] {
            let bench = Bench::new(tmsh, on_demand);
            let units = bench.preview().units_for_execution().to_vec();
            assert_eq!(units.len(), 2);
            assert_eq!(units[1].steps.is_empty(), runs == 0);
            let record = bench.drive();
            assert_eq!(record.state, RunState::Committed, "{record:#?}");
            assert_eq!(bench.enforced(), [NEW, OLD]);
            assert_eq!(bench.runs(), runs);
        }
    }
}

/// The device shows the text with its backslashes, and the program reads and
/// writes it without them.
#[test]
fn the_description_of_a_rule_keeps_its_quotation_marks() {
    const PLAIN: &str = r#"a "b" \ c?"#;
    const SHOWN: &str = r#"a \"b\" \\ c\?"#;
    for tmsh in [false, true] {
        let bench = Bench::new(tmsh, [false; 2]);
        let edit = Edit::Set {
            key: policy(),
            path: FieldPath::new(["rules", "allow-dns", "description"]),
            value: Value::Text(PLAIN.into()),
        };
        let record = bench.drive_of(&[edit]);
        assert_eq!(record.state, RunState::Committed, "{record:#?}");
        assert_eq!(bench.enforced(), [OLD, OLD]);
        let rule = bench.device.state().firewall.stored[POLICY]["allow-dns"].clone();
        assert_eq!(rule.description.as_deref(), Some(SHOWN));
        let view = bench.appliance.load(&Call::new(), &[policy()]).unwrap();
        let mut rules = view.get(&policy()).unwrap().parts();
        let rule = rules.find(|rule| rule.name() == Some("allow-dns")).unwrap();
        assert_eq!(rule.value("description"), Some(&Value::Text(PLAIN.into())));
    }
}

#[test]
fn an_edit_without_a_capability_record_is_refused_and_nothing_is_sent() {
    for tmsh in [false, true] {
        let bench = Bench::new(tmsh, [false; 2]);
        let [Edit::Set { key, path, .. }] = edits() else {
            unreachable!()
        };
        let clear = [Edit::Clear { key, path }];
        let view = bench.appliance.load(&Call::new(), &[policy()]).unwrap();
        let preview = bench.appliance.preview(&view, &clear);
        let refused = bench.appliance.qualify(&Call::new(), &preview, &clear);
        assert_eq!(refused.unwrap_err().code, "bigip.qualify.capability");
        let state = bench.device.state();
        assert_eq!(
            (state.commits, state.firewall.state),
            (0, Some("quiescent"))
        );
    }
}

#[test]
fn a_change_of_another_writer_that_waits_blocks_the_edit() {
    let bench = Bench::new(false, [true; 2]);
    bench.device.state().firewall.state = Some("pending-compilation");
    let blockers = bench.preview().blockers;
    assert_eq!(blockers[0].code, "bigip.cycle.pending");
}

#[test]
fn a_lost_run_is_never_sent_again() {
    let command = "run security firewall on-demand-compilation";
    let path = "/mgmt/tm/security/firewall/on-demand-compilation";
    for tmsh in [false, true] {
        let (method, text) = if tmsh {
            ("TMSH", command)
        } else {
            ("POST", path)
        };
        for (point, runs) in [(Point::AfterApply, 1), (Point::AfterSend, 0)] {
            let bench = Bench::new(tmsh, [true, false]);
            bench.device.fault_at(method, text, point);
            let record = bench.drive();
            assert_eq!(record.state, RunState::InDoubt, "{record:#?}");
            // Each recovery reads the state one time.
            let states: Vec<_> = (0..4).map_while(|_| bench.unsettled()).collect();
            if runs == 1 {
                assert_eq!(states.last(), Some(&RunState::Committed), "{states:?}");
            } else {
                // The run can still arrive.
                assert_eq!(states, [RunState::InDoubt; 4]);
            }
            assert_eq!(bench.runs(), runs);
        }
    }
}

#[test]
fn a_run_with_nothing_to_do_waits_for_the_run_of_another_writer() {
    for tmsh in [false, true] {
        for on_demand in [[true, false], [false, true]] {
            let bench = Bench::new(tmsh, on_demand);
            bench.device.state().firewall.taken = true;
            let record = bench.drive();
            assert_eq!(record.state, RunState::Satisfied, "{record:#?}");
            assert_eq!(bench.enforced(), [NEW, OLD]);
            assert_eq!(bench.runs(), 0);
        }
    }
}

#[test]
fn a_failed_compile_is_an_error_of_the_run() {
    let bench = Bench::new(false, [false; 2]);
    bench.device.state().firewall.fails = true;
    let record = bench.drive();
    assert_eq!(record.state, RunState::Refused);
    let (code, message) = record.cause.unwrap();
    assert_eq!(code, "bigip.commit.failed");
    assert!(message.contains("failed-compilation"), "{message}");
    assert_eq!(bench.enforced(), [OLD, OLD]);
}

#[test]
fn a_new_schedule_is_refused_only_while_the_compile_waits_for_a_run() {
    let key = ObjectRef::new("security/firewall/schedule", "/P/office-hours");
    let fields = BTreeMap::from([("daily-hour-start".into(), Value::Text("9:00".into()))]);
    let edits = [Edit::Add {
        key: key.clone(),
        fields,
    }];
    for tmsh in [false, true] {
        for on_demand in [[false; 2], [false, true], [true; 2]] {
            let bench = Bench::new(tmsh, on_demand);
            let view = (bench.appliance)
                .load(&Call::new(), std::slice::from_ref(&key))
                .unwrap();
            let blockers = bench.appliance.preview(&view, &edits).blockers;
            let refused = blockers
                .first()
                .is_some_and(|b| b.code == "bigip.firewall.schedule");
            assert_eq!(refused, on_demand[0], "tmsh {tmsh}, {blockers:?}");
        }
    }
}

#[test]
fn a_list_needs_no_apply_only_on_a_device_without_the_firewall() {
    let key = ObjectRef::new("net/port-list", "/P/web");
    let add = [Edit::Add {
        key: key.clone(),
        fields: BTreeMap::from([("description".into(), "web".into())]),
    }];
    for tmsh in [false, true] {
        let bench = Bench::new(tmsh, [true; 2]);
        let preview = || {
            let view = bench
                .appliance
                .load(&Call::new(), std::slice::from_ref(&key))
                .unwrap();
            bench.appliance.preview(&view, &add)
        };
        assert_eq!(preview().units_for_execution().len(), 2, "tmsh: {tmsh}");

        bench.device.state().firewall.module = Module::Missing;
        let without = preview();
        // No lab record permits this create yet. The cycle does not refuse it.
        let mut codes = without.blockers.iter().map(|b| b.code.as_str());
        assert!(
            codes.all(|code| code == "bigip.qualify.capability"),
            "tmsh: {tmsh}"
        );
        assert_eq!(without.units_for_execution().len(), 1, "tmsh: {tmsh}");
    }
}

#[test]
fn an_account_that_cannot_see_the_compiler_is_refused() {
    let key = ObjectRef::new("net/port-list", "/P/web");
    let bench = Bench::new(true, [true; 2]);
    bench.device.state().firewall.module = Module::Hidden;
    let view = bench
        .appliance
        .load(&Call::new(), std::slice::from_ref(&key))
        .unwrap();
    let add = [Edit::Add {
        key,
        fields: BTreeMap::new(),
    }];
    let preview = bench.appliance.preview(&view, &add);
    assert_eq!(preview.blockers[0].code, "bigip.cycle.unknown");
}
