// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The WAF bulk task and the access apply as commit paths: one commit, and a
//! known outcome after a lost reply, without a second send.

use std::sync::Mutex;

use bigip_adaptor::audit::Verdict;
use bigip_adaptor::codec::rest::{RestCodec, access_apply_unit, waf_bulk_unit};
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Step, Transactions};
use bigip_call::{Call, Delivery, Problem};
use bigip_object::ObjectRef;
use bigip_transport_fixture::Device;
use serde_json::json;

const POLICY: &str = "K9hhsee8";
const PROFILE: &str = "/P/portal";

#[derive(Default)]
struct Journal(Mutex<Vec<Receipt>>);

impl Recorder for Journal {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.0.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}

impl Journal {
    fn last(&self) -> Option<Receipt> {
        self.0.lock().unwrap().last().cloned()
    }
}

fn url(name: &str) -> Step {
    Step::Rest {
        method: "POST".into(),
        path: format!("/mgmt/tm/asm/policies/{POLICY}/urls"),
        body: json!({"name": name, "protocol": "http"}),
    }
}

fn policy() -> ObjectRef {
    ObjectRef::new("asm/policy", "/P/p12c")
}

fn posts(device: &Device, path: &str) -> usize {
    device
        .state()
        .log
        .iter()
        .filter(|(m, p)| m != "GET" && p.starts_with(path))
        .count()
}

#[test]
fn a_bulk_task_commits_every_request_and_its_release_deletes_it() {
    let device = Device::default();
    device.add_waf_policy(POLICY);
    let codec = RestCodec::new(device.clone());
    let call = Call::new();
    let unit = waf_bulk_unit(policy(), vec![url("/a"), url("/b")]);
    let journal = Journal::default();
    let outcome = codec.submit(&call, &unit, "run", "run.1", &journal);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    assert_eq!(device.waf_urls(POLICY).len(), 2);
    let Some(Receipt::WafBulk { task, sent: true }) = journal.last() else {
        panic!("the receipt names the task");
    };
    let first = device.state().bulk_tasks[&task]["commands"][0]["uri"].clone();
    assert!(
        first.as_str().unwrap().contains("bigip_attempt=run.1"),
        "the first command carries the mark of the attempt"
    );
    codec.release(&call, &unit).unwrap();
    assert!(device.state().bulk_tasks.is_empty());
}

#[test]
fn a_bulk_task_with_one_bad_request_is_refused_whole() {
    let device = Device::default();
    device.add_waf_policy(POLICY);
    let codec = RestCodec::new(device.clone());
    let call = Call::new();
    let unit = waf_bulk_unit(policy(), vec![url("/a"), url("/a")]);
    let outcome = codec.submit(&call, &unit, "run", "run.1", &Journal::default());
    let Outcome::Refused { problem, .. } = outcome else {
        panic!("refused: {outcome:?}");
    };
    assert_eq!(problem.code, "bigip.waf.bulk-failed");
    assert!(device.waf_urls(POLICY).is_empty(), "nothing applied");
}

#[test]
fn a_bulk_task_with_a_lost_reply_needs_one_matching_attempt_and_unit_mark() {
    let device = Device::default();
    device.add_waf_policy(POLICY);
    let codec = RestCodec::new(device.clone());
    let call = Call::new();
    let unit = waf_bulk_unit(policy(), vec![url("/a")]);
    let journal = Journal::default();
    device.fault("POST", "/mgmt/tm/asm/tasks/bulk", true);
    let outcome = codec.submit(&call, &unit, "run", "run.1", &journal);
    let Outcome::InDoubt { receipt, .. } = outcome else {
        panic!("in doubt: {outcome:?}");
    };
    // The reply with the task ID was lost: the receipt has no ID.
    assert_eq!(
        receipt,
        Some(Receipt::WafBulk {
            task: String::new(),
            sent: true
        })
    );
    let stored = journal.last();
    assert_eq!(stored, receipt);
    let mut duplicate = {
        let state = device.state();
        assert_eq!(state.bulk_tasks.len(), 1);
        state.bulk_tasks.values().next().unwrap().clone()
    };
    let command = duplicate["commands"][0]["uri"].as_str().unwrap();
    assert!(command.contains("bigip_attempt=run.1"));
    assert!(command.contains(&format!("bigip_unit={}", unit.fence)));
    duplicate["id"] = json!("duplicate");
    device
        .state()
        .bulk_tasks
        .insert("duplicate".into(), duplicate);

    let sent = posts(&device, "/mgmt/tm/asm/tasks/bulk");
    let reopened = RestCodec::new(device.clone());
    let ambiguous = reopened.resolve(&call, &unit, "run", "run.1", stored.as_ref());
    let Outcome::InDoubt { cause, receipt, .. } = ambiguous else {
        panic!("expected ambiguity to leave the run in doubt: {ambiguous:?}");
    };
    assert_eq!(cause.code, "bigip.waf.bulk-unknown");
    assert_eq!(cause.delivery, Delivery::MaybeDelivered);
    assert!(cause.message.contains("multiple bulk tasks"));
    assert_eq!(receipt, stored);
    assert_eq!(posts(&device, "/mgmt/tm/asm/tasks/bulk"), sent);

    device.state().bulk_tasks.remove("duplicate").unwrap();
    let resolved = reopened.resolve(&call, &unit, "run", "run.1", stored.as_ref());
    assert!(
        matches!(&resolved, Outcome::Committed { attempt, .. } if attempt == "run.1"),
        "{resolved:?}"
    );
    let other_unit = waf_bulk_unit(policy(), vec![url("/other")]);
    let other = reopened.resolve(&call, &other_unit, "run", "run.1", stored.as_ref());
    assert!(matches!(other, Outcome::InDoubt { .. }), "{other:?}");
    // Another attempt has no task with its mark: it also stays in doubt.
    let other = reopened.resolve(&call, &unit, "run", "run.2", stored.as_ref());
    assert!(matches!(other, Outcome::InDoubt { .. }), "{other:?}");
    assert_eq!(
        posts(&device, "/mgmt/tm/asm/tasks/bulk"),
        sent,
        "resolve sends nothing"
    );
    let unsent = codec.resolve(
        &call,
        &unit,
        "run",
        "run.3",
        Some(&Receipt::WafBulk {
            task: String::new(),
            sent: false,
        }),
    );
    assert!(matches!(
        unsent,
        Outcome::NotCommitted {
            proof: Proof::NotSent,
            ..
        }
    ));
}

fn profile() -> ObjectRef {
    ObjectRef::new("apm/profile/access", PROFILE)
}

#[test]
fn an_access_apply_commits_with_its_fence_and_raises_the_generation() {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    let codec = RestCodec::new(device.clone());
    let call = Call::new();
    let unit = access_apply_unit(profile(), Some(4));
    let journal = Journal::default();
    let outcome = codec.submit(&call, &unit, "run", "run.1", &journal);
    let Outcome::Committed { readback, .. } = outcome else {
        panic!("committed: {outcome:?}");
    };
    assert_eq!(device.state().applies, 1);
    let audit = readback.audit.expect("the apply gives an audit");
    assert_eq!(audit.verdict, Verdict::Committed);
    assert_eq!(audit.fields[0].current, "5");
    assert!(matches!(
        journal.last(),
        Some(Receipt::Apply {
            active_before: Some(4),
            sent: true,
            ..
        })
    ));
}

#[test]
fn a_lost_apply_reply_resolves_by_its_fence_and_is_never_sent_again() {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    let codec = RestCodec::new(device.clone());
    let call = Call::new();
    let unit = access_apply_unit(profile(), Some(4));
    device.fault("PATCH", "/mgmt/tm/transaction/", true);
    let outcome = codec.submit(&call, &unit, "run", "run.1", &Journal::default());
    let Outcome::InDoubt { receipt, .. } = outcome else {
        panic!("in doubt: {outcome:?}");
    };
    assert!(matches!(receipt, Some(Receipt::Apply { sent: true, .. })));
    // Another writer applies too: the generation alone cannot tell.
    device.operator_apply(PROFILE);
    let commits = posts(&device, "/mgmt/tm/transaction/");
    let resolved = codec.resolve(&call, &unit, "run", "run.1", receipt.as_ref());
    assert!(
        matches!(&resolved, Outcome::Committed { attempt, .. } if attempt == "run.1"),
        "{resolved:?}"
    );
    assert_eq!(posts(&device, "/mgmt/tm/transaction/"), commits);
    assert_eq!(
        device.state().applies,
        2,
        "one apply of ours, one of the operator"
    );
}

#[test]
fn a_higher_generation_alone_does_not_resolve_an_apply() {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    let codec = RestCodec::new(device.clone());
    let call = Call::new();
    let unit = access_apply_unit(profile(), Some(4));
    device.operator_apply(PROFILE);
    // The transaction is gone, as after a restart of the REST service, and
    // no fence names the attempt.
    let receipt = Receipt::Apply {
        owner: profile(),
        task: Some("999".into()),
        active_before: Some(4),
        sent: true,
        at: None,
    };
    let resolved = codec.resolve(&call, &unit, "run", "run.1", Some(&receipt));
    assert!(matches!(resolved, Outcome::InDoubt { .. }), "{resolved:?}");
}

#[test]
fn two_applies_from_one_generation_give_one_apply() {
    let device = Device::default();
    device.add_access_profile(PROFILE, 4);
    let codec = RestCodec::new(device.clone());
    let call = Call::new();
    let unit = access_apply_unit(profile(), Some(4));
    let first = codec.submit(&call, &unit, "run-a", "run-a.1", &Journal::default());
    let second = codec.submit(&call, &unit, "run-b", "run-b.1", &Journal::default());
    assert!(matches!(first, Outcome::Committed { .. }), "{first:?}");
    assert!(
        matches!(&second, Outcome::LostRace { winner } if winner == "run-a.1"),
        "{second:?}"
    );
    assert_eq!(device.state().applies, 1);
}
