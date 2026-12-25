// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The vertical slice: the sync and async forms, an estate stage and
//! a revert, over the fixture device.

#![expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]

use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use bigip_control::blocking::{self, Estate, Providers, Rule, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Error, pool};
use bigip_transport_fixture::{Device, Shown};

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WEB2: &str = "/P/web2:8443";

fn fixture() -> Device {
    Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)])
}

struct Thread(std::thread::Thread);

impl Wake for Thread {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Thread(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::park();
    }
}

#[test]
fn the_sync_form_commits_and_the_revert_restores_the_value() -> Result<(), Error> {
    let device = fixture();
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )?;
    let call = Call::new();
    let mut tx = adaptor.device("east-a")?.transaction(Some("change-1"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
    assert_eq!(device.ratio(POOL, WEB2), Some(1));
    assert_eq!(
        adaptor.run(outcome.run().id())?.status()?.state,
        "committed"
    );

    let reverted = outcome.revert(&call)?;
    assert!(reverted.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(2));
    Ok(())
}

#[test]
fn a_profile_with_an_account_reads_its_roles_and_refuses_what_they_do_not_permit()
-> Result<(), Error> {
    let device = fixture();
    let partition = POOL
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    device.add_user("tenant-op", "tmsh", partition, "operator");
    device.add_user("tenant-mgr", "none", partition, "manager");
    let adaptor = blocking::Adaptor::open(
        [
            (
                "as-operator",
                RestDriver::new(Connection::exchange(device.clone()).with_account("tenant-op")),
            ),
            (
                "as-manager",
                RestDriver::new(Connection::exchange(device.clone()).with_account("tenant-mgr")),
            ),
        ],
        Providers::in_memory(),
    )?;
    let call = Call::new();
    let mut tx = adaptor.device("as-operator")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    let refused = tx.commit(&call).err().map(|e| e.problem().code.clone());
    assert_eq!(refused.as_deref(), Some("bigip.access.not-in-role"));
    assert_eq!(device.ratio(POOL, WEB1), Some(2));
    let reads = |user: &str| {
        let path = format!("/mgmt/tm/auth/user/{user}");
        device
            .state()
            .log
            .iter()
            .filter(|(_, p)| *p == path)
            .count()
    };
    assert_eq!(reads("tenant-op"), 1);
    let mut tx = adaptor.device("as-manager")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    assert!(tx.commit(&call)?.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
    // The appliance keeps the access of its session.
    let mut tx = adaptor.device("as-manager")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(6);
    });
    assert!(tx.commit(&call)?.is_committed());
    assert_eq!(reads("tenant-mgr"), 1);
    Ok(())
}

#[test]
fn an_edit_that_is_already_there_is_satisfied_and_has_no_revert() -> Result<(), Error> {
    let device = fixture();
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )?;
    let call = Call::new();
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(2);
    });
    let outcome = tx.commit(&call)?;
    assert!(!outcome.is_committed());
    let error = outcome.revert(&call).err().map(|e| e.problem().class);
    assert_eq!(error, Some(Class::Invalid));
    Ok(())
}

#[test]
fn the_async_form_gives_the_same_preview_and_outcome() -> Result<(), Error> {
    let sync_device = fixture();
    let sync = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(sync_device.clone())),
        )],
        Providers::in_memory(),
    )?;
    let call = Call::new();
    let mut tx = sync.device("east-a")?.transaction(Some("same"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    tx.load(&call)?;
    let expected = tx.preview().to_json();

    let device = fixture();
    block_on(async {
        let adaptor = bigip_control::Adaptor::open(
            vec![(
                "east-a".into(),
                RestDriver::new(Connection::exchange(device.clone())).into(),
            )],
            Providers::in_memory(),
        )
        .await?;
        let tx = adaptor.device("east-a")?.transaction(Some("same"));
        tx.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(7);
        });
        tx.load(&call).await?;
        assert_eq!(tx.preview().map(|p| p.to_json()), Some(expected));
        let run = tx.submit(&call).await?;
        assert_eq!(run.status().await?.state, "admitted");
        let outcome = run.outcome(&call).await?;
        assert!(outcome.is_committed());
        assert_eq!(
            adaptor.run(run.id()).await?.status().await?.state,
            "committed"
        );
        Ok::<(), Error>(())
    })?;
    assert_eq!(device.ratio(POOL, WEB1), Some(7));
    Ok(())
}

fn ratio_at_most(limit: i64) -> Rule {
    Arc::new(move |_, preview| {
        let too_high = preview.differences.iter().any(|d| {
            d.path.0.last().map(AsRef::as_ref) == Some("ratio")
                && matches!(d.proposed, bigip_control::Proposed::Value(bigip_control::Value::Integer(n)) if n > limit)
        });
        if too_high {
            Err(format!("a ratio is above {limit}"))
        } else {
            Ok(())
        }
    })
}

#[test]
fn an_estate_stage_runs_the_same_edit_on_each_device_with_the_same_preview() -> Result<(), Error> {
    let (a, b) = (fixture(), fixture());
    let adaptor = blocking::Adaptor::open(
        [
            ("east-a", RestDriver::new(Connection::exchange(a.clone()))),
            ("east-b", RestDriver::new(Connection::exchange(b.clone()))),
        ],
        Providers::in_memory(),
    )?;
    let call = Call::new();
    let stage = Stage {
        name: "canary".into(),
        devices: vec!["east-a".into(), "east-b".into()],
    };
    let estate = Estate::new(
        adaptor.clone(),
        vec![("ratio-limit".into(), ratio_at_most(10))],
    );

    let mut direct = adaptor.device("east-a")?.transaction(None);
    direct.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    direct.load(&call)?;
    let direct = direct.preview().to_json();

    let mut tx = estate.transaction("release-7", &stage);
    tx.edit_each(|_, t| {
        t.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(5);
        });
    })?;
    let previews = tx.preview(&call)?;
    assert_eq!(previews.len(), 2);
    for (_, preview) in &previews {
        assert_eq!(preview.to_json(), direct);
    }
    let outcomes = tx.commit(&call)?;
    assert!(outcomes.iter().all(|(_, o)| o.is_committed()));
    assert_eq!(
        (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
        (Some(5), Some(5))
    );
    Ok(())
}

#[test]
fn an_estate_rule_stops_the_stage_before_anything_is_sent() -> Result<(), Error> {
    let (a, b) = (fixture(), fixture());
    let adaptor = blocking::Adaptor::open(
        [
            ("east-a", RestDriver::new(Connection::exchange(a.clone()))),
            ("east-b", RestDriver::new(Connection::exchange(b.clone()))),
        ],
        Providers::in_memory(),
    )?;
    let call = Call::new();
    let stage = Stage {
        name: "canary".into(),
        devices: vec!["east-a".into(), "east-b".into()],
    };
    let estate = Estate::new(adaptor, vec![("ratio-limit".into(), ratio_at_most(10))]);
    let mut tx = estate.transaction("release-8", &stage);
    tx.edit_each(|_, t| {
        t.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(50);
        });
    })?;
    let error = tx
        .commit(&call)
        .err()
        .map(|e| (e.problem().class, e.problem().code.clone()));
    assert_eq!(
        error,
        Some((Class::Invalid, "bigip.estate.violations".into()))
    );
    assert_eq!((a.state().commits, b.state().commits), (0, 0));
    Ok(())
}

#[test]
fn a_participant_that_cannot_prepare_aborts_every_participant() -> Result<(), Error> {
    let (a, b) = (fixture(), Device::with_pool(POOL, &[(WEB2, 1)]));
    let adaptor = two(&a, &b)?;
    let call = Call::new();
    let estate = Estate::new(adaptor, vec![]);
    let mut tx = estate.transaction("release-9", &both());
    set_ratio(&mut tx, 4)?;
    let error = tx.commit(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.preview.absent");
    // No participant switched: a prepared, then aborted.
    assert_eq!((a.ratio(POOL, WEB1), b.state().commits), (Some(2), 0));
    let status = &estate.recover(&call)?;
    assert!(status.is_empty(), "the run is final: {status:?}");
    Ok(())
}

fn two(a: &Device, b: &Device) -> Result<blocking::Adaptor, Error> {
    blocking::Adaptor::open(
        [
            ("east-a", RestDriver::new(Connection::exchange(a.clone()))),
            ("east-b", RestDriver::new(Connection::exchange(b.clone()))),
        ],
        Providers::in_memory(),
    )
}

fn both() -> Stage {
    Stage {
        name: "all".into(),
        devices: vec!["east-a".into(), "east-b".into()],
    }
}

fn set_ratio(tx: &mut blocking::EstateTransaction, ratio: i64) -> Result<(), Error> {
    tx.edit_each(|_, t| {
        t.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(ratio);
        });
    })
}

/// Makes the device refuse each switch: each REST transaction fails to
/// commit, before the request goes out.
fn refuse_switches(device: &Device) {
    for _ in 0..8 {
        device.fault("PATCH", "/mgmt/tm/transaction/", false);
    }
}

#[test]
fn a_refusal_after_the_decision_switches_back_the_participants_that_switched() -> Result<(), Error>
{
    let (a, b) = (fixture(), fixture());
    let adaptor = two(&a, &b)?;
    let call = Call::new();
    let estate = Estate::new(adaptor, vec![]);
    let mut tx = estate.transaction("release-10", &both());
    set_ratio(&mut tx, 4)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    refuse_switches(&b);
    let Err(Error::Partial(partial)) = prepared.commit(&call) else {
        panic!("expected a partial outcome");
    };
    b.clear_faults();
    assert_eq!(partial.problem.code, "bigip.estate.partial");
    assert!(partial.outcomes[0].1.is_none(), "the switch back of a");
    assert!(partial.outcomes[1].1.is_some());
    // The default policy is revert: a switched, then switched back.
    assert_eq!(
        (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
        (Some(2), Some(2))
    );
    let status = estate.status(&id)?;
    assert_eq!(status.state, blocking::EstateState::Partial);
    assert!(status.decided);
    assert_eq!(
        status.participants,
        [
            ("east-a".into(), blocking::Phase::Reverted),
            ("east-b".into(), blocking::Phase::Refused)
        ]
    );
    assert_eq!(status.first_failure.as_ref().map(|f| &*f.0), Some("east-b"));
    Ok(())
}

#[test]
fn the_policy_hold_keeps_the_participants_that_switched() -> Result<(), Error> {
    let (a, b) = (fixture(), fixture());
    let adaptor = two(&a, &b)?;
    let call = Call::new();
    let estate = Estate::new(adaptor, vec![]);
    let mut tx = estate.transaction("release-11", &both());
    tx.policy(blocking::ReleasePolicy::Hold);
    set_ratio(&mut tx, 4)?;
    let prepared = tx.prepare(&call)?;
    refuse_switches(&b);
    assert!(matches!(prepared.commit(&call), Err(Error::Partial(_))));
    b.clear_faults();
    assert_eq!(
        (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
        (Some(4), Some(2))
    );
    Ok(())
}

#[test]
fn the_policy_retry_prepares_the_refused_participant_again() -> Result<(), Error> {
    let (a, b) = (fixture(), fixture());
    let adaptor = two(&a, &b)?;
    let call = Call::new();
    let estate = Estate::new(adaptor, vec![]);
    let mut tx = estate.transaction("release-12", &both());
    tx.policy(blocking::ReleasePolicy::Retry);
    set_ratio(&mut tx, 4)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    // One refusal: the switch of b fails before it goes out. The default
    // policy of second tries does not send a commit again.
    b.fault("PATCH", "/mgmt/tm/transaction/", false);
    let outcomes = prepared.commit(&call)?;
    assert_eq!(outcomes.len(), 2);
    assert_eq!(
        (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
        (Some(4), Some(4))
    );
    let status = estate.status(&id)?;
    assert_eq!(status.state, blocking::EstateState::Committed);
    // The first switch of b was refused, and the retry switched it.
    assert_eq!(status.first_failure.as_ref().map(|f| &*f.0), Some("east-b"));
    Ok(())
}

#[test]
fn a_coordinator_that_stops_before_the_decision_leaves_a_run_that_recovery_aborts()
-> Result<(), Error> {
    let (a, b) = (fixture(), fixture());
    let adaptor = two(&a, &b)?;
    let call = Call::new();
    let estate = Estate::new(adaptor, vec![]);
    let mut tx = estate.transaction("release-13", &both());
    set_ratio(&mut tx, 4)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    // The coordinator stops: no decision.
    drop(prepared);
    let recovered = estate.recover(&call)?;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].state, blocking::EstateState::Aborted);
    assert_eq!(
        recovered[0].epoch, 2,
        "the recovery takes the run with a higher epoch"
    );
    assert_eq!(
        (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
        (Some(2), Some(2))
    );
    assert_eq!(estate.status(&id)?.state, blocking::EstateState::Aborted);
    Ok(())
}

#[test]
fn a_coordinator_that_stops_after_the_decision_leaves_a_run_that_recovery_completes()
-> Result<(), Error> {
    let (a, b) = (fixture(), fixture());
    let adaptor = two(&a, &b)?;
    let call = Call::new();
    let estate = Estate::new(adaptor, vec![]);
    let mut tx = estate.transaction("release-14", &both());
    set_ratio(&mut tx, 4)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    // The reply of the switch of a is lost after the device ran it: the
    // coordinator stops in doubt, after the decision.
    a.fault("PATCH", "/mgmt/tm/transaction/", true);
    let error = prepared.commit(&call).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)), "{error:?}");
    assert_eq!(b.ratio(POOL, WEB1), Some(2), "b did not switch yet");
    let status = estate.status(&id)?;
    assert_eq!(status.state, blocking::EstateState::Decided);
    let recovered = estate.recover(&call)?;
    assert_eq!(recovered[0].state, blocking::EstateState::Committed);
    assert_eq!(
        (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
        (Some(4), Some(4))
    );
    Ok(())
}

#[test]
fn a_reopened_coordinator_uses_the_journaled_retry_intent() -> Result<(), Error> {
    use bigip_execution::{FileStore, Store};

    let (a, b) = (fixture(), fixture());
    let journal = std::env::temp_dir().join(format!("bigip-estate-retry-{}", std::process::id()));
    let open = || {
        blocking::Adaptor::open(
            [
                ("east-a", RestDriver::new(Connection::exchange(a.clone()))),
                ("east-b", RestDriver::new(Connection::exchange(b.clone()))),
            ],
            Providers::journal(&journal)?,
        )
        .map(|adaptor| Estate::new(adaptor, vec![]))
    };
    let run = || -> Result<(), Error> {
        let call = Call::new();
        let estate = open()?;
        let mut tx = estate.transaction("retry-after-restart", &both());
        tx.policy(blocking::ReleasePolicy::Retry);
        set_ratio(&mut tx, 4)?;
        let prepared = tx.prepare(&call)?;
        let id = prepared.id().to_owned();

        // Stop the old coordinator after the decision and before b's switch.
        a.fault("PATCH", "/mgmt/tm/transaction/", true);
        assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
        assert_eq!(b.ratio(POOL, WEB1), Some(2));
        drop(tx);
        drop(estate);

        // The reopened coordinator sees a refused first switch on b.
        b.fault("PATCH", "/mgmt/tm/transaction/", false);
        let reopened = open()?;
        assert_eq!(
            reopened.recover(&call)?[0].state,
            blocking::EstateState::Committed
        );
        assert_eq!(b.ratio(POOL, WEB1), Some(4));
        let store = FileStore::open(&journal)?;
        let record = store.get_estate(&id)?.unwrap();
        let retries = &record.participants[1].retries;
        assert_eq!(retries.len(), 1);
        assert_eq!(
            store.get(&retries[0])?.unwrap().state,
            bigip_execution::RunState::Committed
        );
        assert_eq!(reopened.recover(&call)?.len(), 0);
        Ok(())
    };
    let result = run();
    let _ = std::fs::remove_dir_all(&journal);
    result
}

struct CheckEstateAdmission {
    device: Device,
    journal: std::path::PathBuf,
    authority: String,
    preparing_writes: Arc<std::sync::atomic::AtomicUsize>,
}

impl bigip_control::transport::HttpExchange for CheckEstateAdmission {
    fn exchange(
        &self,
        call: &Call,
        request: &bigip_control::transport::HttpRequest,
    ) -> Result<bigip_control::transport::HttpReply, bigip_control::Problem> {
        use bigip_execution::{FileStore, Store};
        if request.method != "GET" && request.path.starts_with("/mgmt/tm/") {
            let store = FileStore::open(&self.journal)?;
            let records = store.estates()?;
            let [record] = records.as_slice() else {
                panic!("a participant must have an estate record before the first write");
            };
            if record.state == blocking::EstateState::Preparing {
                let participant = record
                    .participants
                    .iter()
                    .find(|participant| participant.authority == self.authority)
                    .unwrap();
                let id = participant
                    .run
                    .as_deref()
                    .expect("the journal must link the participant");
                assert!(
                    store.get(id)?.is_some(),
                    "the participant run must already exist"
                );
                self.preparing_writes
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        self.device.exchange(call, request)
    }
}

#[test]
fn an_async_estate_recovers_a_lost_switch_reply_after_reopening_the_journal() -> Result<(), Error> {
    let (a, b) = (fixture(), fixture());
    let journal = std::env::temp_dir().join(format!("bigip-async-estate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&journal);
    let preparing_writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let result = block_on(async {
        let open = || {
            bigip_control::Adaptor::open(
                [("east-a", &a), ("east-b", &b)]
                    .into_iter()
                    .map(|(authority, device)| {
                        (
                            authority.to_owned(),
                            RestDriver::new(Connection::exchange(CheckEstateAdmission {
                                device: device.clone(),
                                journal: journal.clone(),
                                authority: authority.to_owned(),
                                preparing_writes: Arc::clone(&preparing_writes),
                            }))
                            .into(),
                        )
                    })
                    .collect(),
                Providers::journal(&journal).unwrap(),
            )
        };
        let call = Call::new();
        let estate = bigip_control::Estate::new(open().await?, vec![]);
        let mut tx = estate.transaction("async-recovery", &both());
        tx.edit_each(|_, tx| {
            tx.edit(&pool(POOL), |p| {
                p.member(WEB1).set_ratio(4);
            });
        })?;
        assert_eq!(tx.release_policy()?, blocking::ReleasePolicy::Revert);
        assert_eq!(
            tx.guarantee()?,
            blocking::EstateGuarantee::MixedVersions {
                order: both().devices
            }
        );
        let preview = tx.preview(&call).await?;
        assert_eq!(
            preview
                .iter()
                .map(|(label, _)| label.as_str())
                .collect::<Vec<_>>(),
            ["east-a", "east-b"]
        );
        assert!(preview.iter().all(|(_, preview)| preview.is_ready()));
        let prepared = tx.prepare(&call).await?;
        assert!(preparing_writes.load(std::sync::atomic::Ordering::Relaxed) >= 2);
        let id = prepared.id().to_owned();
        assert!(!prepared.status().decided);
        assert_eq!(
            (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
            (Some(2), Some(2))
        );

        a.fault("PATCH", "/mgmt/tm/transaction/", true);
        assert!(matches!(
            prepared.commit(&call).await,
            Err(Error::InDoubt(_))
        ));
        assert_eq!(
            estate.status(&id).await?.state,
            blocking::EstateState::Decided
        );
        assert_eq!(
            (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
            (Some(4), Some(2))
        );
        let commits = a.state().commits;
        drop((tx, estate));

        let estate = bigip_control::Estate::new(open().await?, vec![]);
        let recovered = estate.recover(&call).await?;
        assert_eq!(recovered.len(), 1);
        let status = estate.status(&id).await?;
        assert_eq!(status, recovered[0]);
        assert_eq!(status.epoch, 2);
        assert_eq!(status.state, blocking::EstateState::Committed);
        assert_eq!(
            status.participants,
            [
                ("east-a".into(), blocking::Phase::Switched),
                ("east-b".into(), blocking::Phase::Switched),
            ]
        );
        assert_eq!(
            a.state().commits,
            commits,
            "recovery must not resend the switch"
        );
        assert_eq!(
            (a.ratio(POOL, WEB1), b.ratio(POOL, WEB1)),
            (Some(4), Some(4))
        );
        assert_eq!(estate.recover(&call).await?, []);
        Ok(())
    });
    std::fs::remove_dir_all(journal).unwrap();
    result
}

/// A source of the customer that gives the pool from the fixture.
struct Inventory(Device);

impl bigip_control::ObservationSource for Inventory {
    fn name(&self) -> &'static str {
        "inventory"
    }

    fn observe(
        &self,
        _: &Call,
        keys: &[bigip_control::ObjectRef],
    ) -> Result<Vec<bigip_control::Observation>, bigip_control::Problem> {
        use bigip_control::{FieldState, Observation, Provenance, Value};
        let state = self.0.state();
        Ok(keys
            .iter()
            .map(|key| {
                let found = key.name.as_deref().and_then(|name| state.pools.get(name));
                let revision = found.map(|p| {
                    p.members
                        .values()
                        .map(|m| m.generation)
                        .fold(p.generation, u64::max)
                });
                let provenance = Provenance {
                    source: "inventory".into(),
                    revision,
                    complete: true,
                };
                // The inventory keeps every field of the catalogue, as the
                // device has it.
                let text = |text: &str| FieldState::explicit(Value::Text(text.into()));
                let mut pool = Observation::present("east-a", key.clone(), provenance.clone());
                // The member list is a fact: the names of the members.
                let names = found.map(|p| &p.members).into_iter().flatten();
                let names = names.map(|(name, _)| Value::Text(name.as_str().into()));
                pool.fields.extend([
                    ("allow-nat".into(), text("yes")),
                    ("allow-snat".into(), text("yes")),
                    ("autoscale-group-id".into(), FieldState::Unset),
                    ("gateway-failsafe-device".into(), FieldState::Unset),
                    ("ignore-persisted-weight".into(), text("disabled")),
                    ("ip-tos-to-client".into(), text("pass-through")),
                    ("ip-tos-to-server".into(), text("pass-through")),
                    ("link-qos-to-client".into(), text("pass-through")),
                    ("link-qos-to-server".into(), text("pass-through")),
                    ("min-active-members".into(), FieldState::explicit(0)),
                    ("min-up-members".into(), FieldState::explicit(0)),
                    ("min-up-members-action".into(), text("failover")),
                    ("min-up-members-checking".into(), text("disabled")),
                    ("queue-depth-limit".into(), FieldState::explicit(0)),
                    ("queue-on-connection-limit".into(), text("disabled")),
                    ("queue-time-limit".into(), FieldState::explicit(0)),
                    ("reselect-tries".into(), FieldState::explicit(0)),
                    ("service-down-action".into(), text("none")),
                    ("slow-ramp-time".into(), FieldState::explicit(10)),
                    ("description".into(), FieldState::Unset),
                    ("load-balancing-mode".into(), text("round-robin")),
                    (
                        "members".into(),
                        FieldState::explicit(Value::List(names.collect())),
                    ),
                    ("monitor".into(), FieldState::Unset),
                ]);
                for (name, member) in found.map(|p| &p.members).into_iter().flatten() {
                    let mut part = Observation::present(
                        "east-a",
                        key.clone().part("ltm/pool/members", name),
                        provenance.clone(),
                    );
                    let (node, _) = name.rsplit_once(':').unwrap_or_default();
                    let address = node.rsplit('/').next().unwrap_or_default();
                    part.fields.extend([
                        ("connection-limit".into(), FieldState::explicit(0)),
                        ("rate-limit".into(), text("disabled")),
                        ("address".into(), FieldState::Opaque(address.into())),
                        ("delay-timeout".into(), FieldState::Unset),
                        ("description".into(), FieldState::Unset),
                        ("fqdn".into(), text("none")),
                        ("fqdn-autopopulate".into(), text("disabled")),
                        ("monitor".into(), text("default")),
                        ("node".into(), text(node)),
                        ("priority-group".into(), FieldState::explicit(0)),
                        ("ratio".into(), FieldState::explicit(member.ratio)),
                        ("session".into(), text(&member.session)),
                    ]);
                    pool.parts.insert(name.as_str().into(), part);
                }
                if found.is_none() {
                    pool.presence = bigip_control::Presence::Absent;
                }
                pool
            })
            .collect())
    }
}

#[test]
fn a_customer_source_gives_the_same_view_and_preview_and_the_write_goes_through_rest()
-> Result<(), Error> {
    let device = fixture();
    let call = Call::new();
    let built_in = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )?;
    let expected_view = built_in.device("east-a")?.load(&call, &[pool(POOL)])?;
    let mut tx = built_in.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    tx.load(&call)?;
    let expected_preview = tx.preview().to_json();

    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )?;
    adaptor.add_source(
        "east-a",
        blocking::Entry::Observations(Arc::new(Inventory(device.clone()))),
        blocking::Place::Any,
    );
    let view = adaptor.device("east-a")?.load(&call, &[pool(POOL)])?;
    assert!(
        view.same_facts(&expected_view),
        "{view:#?}\n{expected_view:#?}"
    );
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    tx.load(&call)?;
    assert_eq!(tx.preview().to_json(), expected_preview);
    assert!(tx.commit(&call)?.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
    assert!(
        device
            .state()
            .log
            .iter()
            .any(|(method, path)| method == "PATCH" && path.contains("transaction"))
    );
    Ok(())
}

#[test]
fn an_async_estate_prepares_and_stops_with_a_caller_thread_source() -> Result<(), Error> {
    struct CallerInventory {
        thread: std::thread::ThreadId,
        inventory: Inventory,
    }

    impl bigip_control::ObservationSource for CallerInventory {
        fn name(&self) -> &'static str {
            "caller inventory"
        }

        fn observe(
            &self,
            call: &Call,
            keys: &[bigip_control::ObjectRef],
        ) -> Result<Vec<bigip_control::Observation>, bigip_control::Problem> {
            assert_eq!(std::thread::current().id(), self.thread);
            self.inventory.observe(call, keys)
        }
    }

    block_on(async {
        let a = fixture();
        let adaptor = bigip_control::Adaptor::open(
            vec![(
                "east-a".into(),
                RestDriver::new(Connection::exchange(a.clone())).into(),
            )],
            Providers::in_memory(),
        )
        .await?;
        adaptor.add_source(
            "east-a",
            blocking::Entry::Observations(Arc::new(CallerInventory {
                inventory: Inventory(a.clone()),
                thread: std::thread::current().id(),
            })),
            blocking::Place::Caller,
        );
        let estate = bigip_control::Estate::new(adaptor, vec![]);
        let stage = Stage {
            name: "local".into(),
            devices: vec!["east-a".into()],
        };
        let mut tx = estate.transaction("async-stop", &stage);
        tx.policy(blocking::ReleasePolicy::Hold)?;
        tx.edit_each(|_, tx| {
            tx.edit(&pool(POOL), |p| {
                p.member(WEB1).set_ratio(6);
            });
        })?;
        let prepared = tx.prepare(&Call::new()).await?;
        let id = prepared.id().to_owned();
        assert_eq!(prepared.status().state, blocking::EstateState::Prepared);
        let stopped = prepared.stop().await?;
        assert!(!stopped.decided);
        assert_eq!(stopped.state, blocking::EstateState::Aborted);
        assert_eq!(estate.status(&id).await?, stopped);
        assert_eq!(a.ratio(POOL, WEB1), Some(2));
        Ok(())
    })
}

#[test]
fn an_https_connection_keeps_credentials_out_of_the_authority() {
    let options = bigip_transport_https::Options::default();
    assert!(Connection::https("bigip.example:443", "admin", &options).is_ok());
    let error = Connection::https("admin:pw@bigip.example", "admin", &options).unwrap_err();
    assert_eq!(error.problem().class, Class::Invalid);
    assert_eq!(error.problem().code, "bigip.connection.authority");
}

#[test]
fn open_puts_the_credentials_provider_in_each_connection_without_one() -> Result<(), Error> {
    use bigip_control::credential::{CredentialProvider, Password};
    let options = bigip_transport_https::Options::default();
    let https = Connection::https("bigip.example:443", "admin", &options)?;
    let own: Arc<dyn CredentialProvider> =
        Arc::new(|_: &Call, _: &str, _: &str| Ok(Password::new("own")));
    let other = Connection::https("bigip.example:8443", "admin", &options)?.with_credentials(own);
    assert!(!https.credentials().is_filled());
    let provider: Arc<dyn CredentialProvider> =
        Arc::new(|_: &Call, _: &str, _: &str| Ok(Password::new("from-providers")));
    blocking::Adaptor::open(
        [
            ("east-a", RestDriver::new(https.clone())),
            ("east-b", RestDriver::new(other.clone())),
        ],
        Providers::in_memory().credentials(provider),
    )?;
    let call = Call::new();
    let password = https
        .credentials()
        .resolve(&call, "bigip.example:443", "admin")?;
    assert_eq!(password.reveal(), "from-providers");
    let password = other
        .credentials()
        .resolve(&call, "bigip.example:8443", "admin")?;
    assert_eq!(password.reveal(), "own");
    Ok(())
}

#[test]
fn a_connection_refuses_a_carrier_of_another_kind_before_a_send() {
    use bigip_control::transport::{TmshCarrier, TmshRequest};
    let bytes = Connection::bytes("archive.scf", vec![]);
    let request = TmshRequest {
        command: Some("list ltm pool".into()),
        input: None,
        secret: false,
    };
    let problem = bytes.run(&Call::new(), &request).unwrap_err();
    assert_eq!(
        (problem.class, problem.code.as_str(), problem.delivery),
        (
            Class::Unsupported,
            "bigip.connection.carrier",
            bigip_control::Delivery::NotSent
        )
    );
    let error =
        blocking::Adaptor::open([("east-a", RestDriver::new(bytes))], Providers::in_memory())
            .unwrap_err();
    assert_eq!(error.problem().code, "bigip.connection.carrier");
}

fn open(device: &Device) -> Result<blocking::Adaptor, Error> {
    blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )
}

#[test]
fn a_stored_preview_commits_in_another_adaptor() -> Result<(), Error> {
    let device = fixture();
    let call = Call::new();
    let mut tx = open(&device)?.device("east-a")?.transaction(Some("plan-1"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    tx.load(&call)?;
    let stored = tx.stored();
    assert_eq!(stored["digest"], serde_json::json!(tx.preview().digest()));

    // The stored form goes through text, as a plan file does.
    let stored: serde_json::Value = serde_json::from_str(&stored.to_string()).unwrap();
    let mut later = open(&device)?.device("east-a")?.restore(&stored)?;
    assert_eq!(later.request_id(), "plan-1");
    assert!(later.commit(&call)?.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(7));
    Ok(())
}

#[test]
fn a_stored_preview_of_a_changed_baseline_is_stale_and_gives_the_new_preview() -> Result<(), Error>
{
    let device = fixture();
    let call = Call::new();
    let mut tx = open(&device)?.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    tx.load(&call)?;
    let stored = tx.stored();
    let commits = device.state().commits;

    device.operator_edit(POOL, WEB2, Some(4), None);
    let mut later = open(&device)?.device("east-a")?.restore(&stored)?;
    let error = later.commit(&call).unwrap_err();
    assert!(matches!(error, Error::Stale(_)));
    assert_eq!(error.problem().code, "bigip.preview.changed");
    assert_eq!(device.state().commits, commits, "nothing was sent");
    assert_ne!(later.preview().digest(), stored["digest"].as_str().unwrap());

    // The program approves the new preview, and it commits.
    assert!(later.commit(&call)?.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(7));
    assert_eq!(device.ratio(POOL, WEB2), Some(4));
    Ok(())
}

#[test]
fn a_stored_preview_that_was_changed_or_is_for_another_device_is_refused() -> Result<(), Error> {
    let device = fixture();
    let mut tx = open(&device)?.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    tx.load(&Call::new())?;
    let mut stored = tx.stored();
    stored["preview"]["units"][0]["guarantee"] = serde_json::json!("best-effort");
    let restored = open(&device)?.device("east-a")?.restore(&stored);
    assert!(matches!(restored, Err(Error::Integrity(_))));

    let other = blocking::Adaptor::open(
        [(
            "east-b",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )?;
    let restored = other.device("east-b")?.restore(&tx.stored());
    assert!(matches!(restored, Err(Error::Invalid(_))));
    Ok(())
}

#[test]
fn a_change_of_two_objects_of_the_configuration_database_commits_in_one_switch() -> Result<(), Error>
{
    let device = fixture();
    let other = device.state().pools[POOL].clone();
    device.state().pools.insert("/P/second".into(), other);
    let call = Call::new();
    let mut tx = open(&device)?.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    tx.edit(&pool("/P/second"), |p| {
        p.member(WEB1).set_ratio(8);
    });
    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    assert_eq!(device.state().commits, 1, "one native transaction");
    assert_eq!(device.ratio(POOL, WEB1), Some(7));
    assert_eq!(device.ratio("/P/second", WEB1), Some(8));
    // The revert puts both back, again in one switch.
    assert!(outcome.revert(&call)?.is_committed());
    assert_eq!(device.state().commits, 2);
    assert_eq!(device.ratio(POOL, WEB1), Some(2));
    assert_eq!(device.ratio("/P/second", WEB1), Some(2));
    Ok(())
}

fn with_portal(device: &Device) -> bigip_control::ObjectRef {
    device.add_access_profile("/P/portal", 4);
    device.add_access_policy(
        "/P/portal",
        "/P/portal_ap",
        &[("/P/portal_ent", "Start"), ("/P/portal_end", "Allow")],
    );
    bigip_control::ObjectRef::new("apm/policy/policy-item", "/P/portal_ent")
}

fn ratio(device: &Device) -> i64 {
    device.state().pools[POOL].members[WEB1].ratio
}

fn lock_groups(device: &Device) -> usize {
    device
        .state()
        .data_groups
        .keys()
        .filter(|n| n.contains("bigip_lock_") || n.contains("bigip_held_"))
        .count()
}

#[test]
fn a_prepared_transaction_switches_on_commit() -> Result<(), Error> {
    let device = fixture();
    let item = with_portal(&device);
    let call = Call::new();
    let mut tx = open(&device)?.device("east-a")?.transaction(None);
    tx.set(
        &item,
        &["caption"],
        bigip_control::Value::Text("Begin".into()),
    );
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    let prepared = tx.prepare(&call)?;
    assert_eq!(prepared.preview().units.len(), 3);
    assert_eq!(ratio(&device), 2, "the switch waits for the program");
    assert_eq!(lock_groups(&device), 6);
    assert_eq!(prepared.run().status()?.state, "prepared");
    let outcome = prepared.commit(&call)?;
    assert!(outcome.is_committed());
    assert_eq!(ratio(&device), 7);
    assert_eq!(lock_groups(&device), 0);
    Ok(())
}

#[test]
fn a_stopped_prepared_transaction_leaves_traffic_alone() -> Result<(), Error> {
    let device = fixture();
    let item = with_portal(&device);
    let call = Call::new();
    let adaptor = block_on(bigip_control::Adaptor::open(
        vec![(
            "east-a".to_owned(),
            RestDriver::new(Connection::exchange(device.clone())).into(),
        )],
        Providers::in_memory(),
    ))?;
    let tx = adaptor.device("east-a")?.transaction(None);
    tx.set(
        &item,
        &["caption"],
        bigip_control::Value::Text("Begin".into()),
    );
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    let prepared = block_on(tx.prepare(&call))?;
    let status = block_on(prepared.stop())?;
    assert_eq!(status.state, "stopped");
    assert_eq!(ratio(&device), 2);
    assert_eq!(lock_groups(&device), 0);
    Ok(())
}

#[test]
fn threads_write_in_parallel_and_the_same_pool_waits_its_turn() -> Result<(), Error> {
    let device = fixture();
    for n in 0..4 {
        let copy = device.state().pools[POOL].clone();
        device.state().pools.insert(format!("/P/pool{n}"), copy);
    }
    let adaptor = open(&device)?;
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let adaptor = adaptor.clone();
            std::thread::spawn(move || -> Result<&'static str, Error> {
                // Two threads for each pool, with the same edit.
                let mut tx = adaptor.device("east-a")?.transaction(None);
                tx.edit(&pool(&format!("/P/pool{}", n % 4)), |p| {
                    p.member(WEB1).set_ratio(9);
                });
                Ok(match tx.commit(&Call::new()) {
                    Ok(outcome) if outcome.is_committed() => "committed",
                    Ok(_) => "satisfied",
                    // The other thread committed before this one qualified.
                    Err(Error::Stale(_)) => "stale",
                    Err(other) => return Err(other),
                })
            })
        })
        .collect();
    let outcomes: Vec<&str> = threads
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect::<Result<_, _>>()?;
    // One thread of each pool commits. The other waited for it and found the
    // value there, or qualified after it and found a changed baseline.
    assert_eq!(outcomes.iter().filter(|o| **o == "committed").count(), 4);
    for n in 0..4 {
        assert_eq!(device.ratio(&format!("/P/pool{n}"), WEB1), Some(9));
    }
    Ok(())
}

const PROBE: &str = "/P/probe";

/// A resolver with two dummy values, by the location of the token.
fn resolver() -> Arc<dyn bigip_control::secret::SecretResolver> {
    Arc::new(|lookup: &bigip_control::secret::SecretLookup| {
        Ok(match lookup.location.as_str() {
            "probe-v1" => Some("dummy-one".to_owned().into()),
            "probe-v2" => Some("dummy-two".to_owned().into()),
            _ => None,
        })
    })
}

fn monitor_device() -> Device {
    let device = fixture().verified();
    device.add_monitor(PROBE, 5);
    device
}

fn token(name: &str) -> bigip_control::secret::SecretToken {
    bigip_control::secret::SecretToken::new(name).expect("a valid token")
}

fn password(device: &Device) -> Option<String> {
    device.state().monitors[PROBE].password.clone()
}

#[test]
fn a_secret_goes_from_its_token_to_the_device_and_the_journal_records_it() -> Result<(), Error> {
    let device = monitor_device();
    let store = Arc::new(bigip_control::journal::MemoryStore::default());
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::store(store.clone()).secrets(resolver()),
    )?;
    let probe = bigip_control::ObjectRef::new("ltm/monitor/http", PROBE);
    let call = Call::new();

    let mut tx = adaptor.device("east-a")?.transaction(Some("secret-1"));
    tx.secret(&probe, &["password"], token("probe-v1"));
    // No record gives the secret that it replaces.
    tx.accept_irreversible();
    let first = tx.commit(&call)?;
    assert!(first.is_committed());
    assert_eq!(password(&device).as_deref(), Some("dummy-one"));
    // The value is in no stored form of the run.
    let runs = bigip_control::journal::Store::all(store.as_ref())?;
    let stored = serde_json::to_string(&runs).unwrap();
    assert!(!stored.contains("dummy-one"));
    assert!(stored.contains("probe-v1"));

    // The journal says that this token is there, so the plan writes nothing.
    let commits = device.state().commits;
    let mut again = adaptor.device("east-a")?.transaction(Some("secret-2"));
    again.secret(&probe, &["password"], token("probe-v1"));
    again.load(&call)?;
    let preview = again.preview().to_json().to_string();
    assert!(preview.contains("\"evidence\":\"recorded\""), "{preview}");
    assert!(!again.commit(&call)?.is_committed());
    assert_eq!(device.state().commits, commits);

    // The evidence in the run does not hide it from the same change, and
    // another version of the secret is another change.
    let mut same = adaptor.device("east-a")?.transaction(Some("secret-2"));
    same.secret(&probe, &["password"], token("probe-v1"));
    assert_eq!(
        same.find_run()?.as_ref().map(blocking::Run::id),
        again.run().map(blocking::Run::id)
    );
    let mut other = adaptor.device("east-a")?.transaction(Some("secret-2"));
    other.secret(&probe, &["password"], token("probe-v2"));
    let error = other.find_run().expect_err("another secret");
    assert_eq!(error.problem().code, "bigip.request.reused");

    // A new token over a current record can go back to that record.
    let mut next = adaptor.device("east-a")?.transaction(None);
    next.secret(&probe, &["password"], token("probe-v2"));
    let second = next.commit(&call)?;
    assert_eq!(password(&device).as_deref(), Some("dummy-two"));

    assert!(second.revert(&call)?.is_committed());
    assert_eq!(password(&device).as_deref(), Some("dummy-one"));

    // An operator changes the monitor: the record no longer proves what is
    // there, so the same token is written again.
    {
        let mut state = device.state();
        state.generation += 1;
        let generation = state.generation;
        let monitor = state.monitors.get_mut(PROBE).unwrap();
        monitor.interval = 9;
        monitor.generation = generation;
    }
    let mut after = adaptor.device("east-a")?.transaction(None);
    after.secret(&probe, &["password"], token("probe-v1"));
    after.accept_irreversible();
    after.load(&call)?;
    let preview = after.preview().to_json().to_string();
    assert!(preview.contains("\"evidence\":\"unknown\""), "{preview}");
    assert!(after.commit(&call)?.is_committed());

    // The first write had no record before it: nothing says what was there.
    let error = first.revert(&call).expect_err("an irreversible revert");
    assert_eq!(error.problem().code, "bigip.revert.irreversible");
    Ok(())
}

#[test]
fn the_journal_records_the_secret_of_an_entry() -> Result<(), Error> {
    use bigip_adaptor::port::Unit;
    use bigip_control::journal::Store as _;
    use bigip_planner::{Change, Operation};
    const PROFILE: &str = "ltm/profile/client-ssl";
    let device = fixture().verified();
    let fields = serde_json::json!({"certKeyChain": [
        {"name": "web", "cert": "/P/web.crt", "key": "/P/web.key"}]});
    device
        .state()
        .gtm
        .entry(PROFILE.into())
        .or_default()
        .insert(
            "/P/tls".into(),
            bigip_transport_fixture::gtm::object(PROFILE, "/P/tls", 100, &fields),
        );
    let store = Arc::new(bigip_control::journal::MemoryStore::default());
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::store(store.clone()).secrets(resolver()),
    )?;
    let profile = bigip_control::ObjectRef::new(PROFILE, "/P/tls");
    let path = ["cert-key-chain", "web", "passphrase"];
    let call = Call::new();
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.set(&profile, &["description"], "one".into());
    assert!(tx.commit(&call)?.is_committed());

    let entry = profile
        .clone()
        .part("ltm/profile/client-ssl/cert-key-chain", "web");
    // A program can name the field from the profile or from the entry.
    let evidence = |name: &str| -> Result<String, Error> {
        let mut found = Vec::new();
        for (key, path) in [(&profile, &path[..]), (&entry, &["passphrase"])] {
            let mut tx = adaptor.device("east-a")?.transaction(None);
            tx.secret(key, path, token(name));
            tx.load(&call)?;
            let preview = tx.preview().to_json().to_string();
            let words = ["recorded", "unknown"];
            let word = words.map(|w| (w, preview.contains(&format!("\"evidence\":\"{w}\""))));
            found.extend(
                word.iter()
                    .filter(|(_, is)| *is)
                    .map(|(w, _)| (*w).to_owned()),
            );
        }
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], found[1]);
        Ok(found.remove(0))
    };
    assert_eq!(evidence("probe-v1")?, "unknown");

    // No public record permits this secret, so the test adds it to the run.
    let mut run = store.all()?.remove(0);
    let attempt = &mut run.attempts[0];
    let mut unit = Unit::from_json(&attempt.unit)?;
    unit.operations.push(Operation {
        target: entry.clone(),
        field: Some("passphrase".into()),
        change: Change::Secret(token("probe-v1")),
        inverse: Change::Irreversible,
    });
    attempt.unit = unit.to_json();
    store.put(&run)?;
    assert_eq!(evidence("probe-v1")?, "recorded");
    assert_eq!(evidence("probe-v2")?, "unknown");
    Ok(())
}

#[test]
fn the_preview_of_a_new_secret_says_that_the_revert_needs_an_acceptance() -> Result<(), Error> {
    let device = fixture().verified();
    let adaptor = blocking::Adaptor::open(
        [("east-a", RestDriver::new(Connection::exchange(device)))],
        Providers::in_memory().secrets(resolver()),
    )?;
    let key = bigip_control::ObjectRef::new("ltm/auth/radius-server", "/P/aaa");
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.add(&key, [("server".to_owned(), "192.0.2.9".into())]);
    tx.secret(&key, &["secret"], token("probe-v1"));
    tx.load(&Call::new())?;
    let preview = tx.preview();
    let found = preview.warnings.iter();
    let found: Vec<_> = found
        .filter(|one| one.code == "bigip.qualify.irreversible")
        .collect();
    assert_eq!(found.len(), 1, "{preview:?}");
    assert!(found[0].message.contains("with its secret"));
    assert_eq!(preview.irreversible, []);
    Ok(())
}

#[test]
fn a_secret_is_not_sent_without_a_verified_transport_or_a_resolver() -> Result<(), Error> {
    let probe = bigip_control::ObjectRef::new("ltm/monitor/http", PROBE);
    let call = Call::new();
    for (device, providers, code) in [
        (
            fixture(),
            Providers::in_memory().secrets(resolver()),
            "bigip.secret.not-allowed",
        ),
        (
            monitor_device(),
            Providers::in_memory(),
            "bigip.secret.no-resolver",
        ),
        (
            monitor_device(),
            Providers::in_memory()
                .secrets(Arc::new(|_: &bigip_control::secret::SecretLookup| Ok(None))),
            "bigip.secret.not-found",
        ),
    ] {
        device.add_monitor(PROBE, 5);
        let adaptor = blocking::Adaptor::open(
            [(
                "east-a",
                RestDriver::new(Connection::exchange(device.clone())),
            )],
            providers,
        )?;
        let mut tx = adaptor.device("east-a")?.transaction(None);
        tx.secret(&probe, &["password"], token("probe-v1"));
        tx.accept_irreversible();
        let error = tx.commit(&call).expect_err("a refusal");
        assert_eq!(error.problem().code, code);
        assert_eq!(device.state().commits, 0);
        assert_eq!(password(&device), None);
        // Qualify refuses a route that cannot carry the secret before any
        // write is sent.
        if code != "bigip.secret.not-found" {
            let state = device.state();
            assert!(
                state.log.iter().all(|(method, _)| method == "GET"),
                "{:?}",
                state.log
            );
        }
    }
    Ok(())
}

/// The answer of 21.1.0.4 build 0.0.3 to a value that no codec checks: the
/// monitored service gets one more backslash before each of them.
#[test]
fn the_device_adds_a_backslash_to_a_quote_and_a_backslash_of_a_password() {
    let sent = r#"a"b\c"#;
    let kept = r#"a\"b\\c"#;
    let call = Call::new();

    let device = monitor_device();
    let driver = bigip_driver_rest::RestDriver::new(device.clone()).with_secrets(Arc::new(
        move |_: &bigip_control::secret::SecretLookup| Ok(Some(sent.to_owned().into())),
    ));
    let transaction = driver.begin(&call).unwrap();
    let path = "/mgmt/tm/ltm/monitor/http/~P~probe";
    let body = serde_json::json!({"password": {"secret": "probe-v1"}});
    driver
        .queue(&call, transaction, "PATCH", path, &body)
        .unwrap();
    driver.commit(&call, transaction).unwrap();
    assert_eq!(password(&device).as_deref(), Some(kept));

    let device = monitor_device();
    let driver = bigip_driver_tmsh::TmshDriver::new(device.clone());
    let value = bigip_conf_tree::tmsh::quote(sent);
    let line = format!("modify ltm monitor http {PROBE} {{ password {value} }}");
    driver.secret_transaction(&call, "/P", &[line]).unwrap();
    assert_eq!(password(&device).as_deref(), Some(kept));
}

#[test]
fn a_secret_that_the_device_would_change_is_not_sent() -> Result<(), Error> {
    let probe = bigip_control::ObjectRef::new("ltm/monitor/http", PROBE);
    for value in [r#"dummy"one"#, r"dummy\one"] {
        let device = monitor_device();
        let adaptor = blocking::Adaptor::open(
            [(
                "east-a",
                RestDriver::new(Connection::exchange(device.clone())),
            )],
            Providers::in_memory().secrets(Arc::new(
                move |_: &bigip_control::secret::SecretLookup| Ok(Some(value.to_owned().into())),
            )),
        )?;
        let mut tx = adaptor.device("east-a")?.transaction(None);
        tx.secret(&probe, &["password"], token("probe-v1"));
        tx.accept_irreversible();
        let error = tx.commit(&Call::new()).expect_err("a refusal");
        let problem = error.problem();
        assert_eq!(problem.code, "bigip.secret.invalid-value");
        assert_eq!(problem.class, Class::Invalid);
        assert_eq!(problem.delivery, bigip_control::Delivery::NotSent);
        assert!(problem.message.contains("double quote or a backslash"));
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains(value) && !shown.contains(&value.escape_debug().to_string()));
        assert_eq!(password(&device), None);
        let state = device.state();
        assert_eq!(state.commits, 0);
        assert!(!format!("{:?}", state.log).contains("dummy"));
    }
    Ok(())
}

fn secret_adaptor(device: &Device) -> Result<blocking::Adaptor, Error> {
    blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory().secrets(resolver()),
    )
}

#[test]
fn a_secret_that_the_device_keeps_as_clear_text_is_an_integrity_error() -> Result<(), Error> {
    let device = monitor_device();
    device.state().shown = Shown::Clear;
    let probe = bigip_control::ObjectRef::new("ltm/monitor/http", PROBE);
    let mut tx = secret_adaptor(&device)?.device("east-a")?.transaction(None);
    tx.secret(&probe, &["password"], token("probe-v1"));
    tx.accept_irreversible();
    let error = tx.commit(&Call::new()).expect_err("not encrypted");
    assert_eq!(error.problem().class, Class::Integrity);
    assert_eq!(error.problem().code, "bigip.secret.not-encrypted");
    assert!(error.problem().message.contains("/P/probe.password"));
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("dummy-one"), "{shown}");
    Ok(())
}

#[test]
fn a_device_error_that_repeats_the_secret_loses_the_text_of_the_device() -> Result<(), Error> {
    let device = monitor_device();
    device.state().refuse_passwords = true;
    let probe = bigip_control::ObjectRef::new("ltm/monitor/http", PROBE);
    let mut tx = secret_adaptor(&device)?.device("east-a")?.transaction(None);
    tx.secret(&probe, &["password"], token("probe-v1"));
    tx.accept_irreversible();
    let error = tx.commit(&Call::new()).expect_err("refused");
    let shown = format!("{error} {error:?} {:?}", error.problem());
    assert!(!shown.contains("dummy-one"), "{shown}");
    // The code keeps the status.
    assert_eq!(error.problem().code, "bigip.rest.400");
    Ok(())
}

/// The fixture, with a pause before each write.
struct Slow(Device);

impl bigip_control::transport::HttpExchange for Slow {
    fn exchange(
        &self,
        call: &Call,
        request: &bigip_control::transport::HttpRequest,
    ) -> Result<bigip_control::transport::HttpReply, bigip_control::Problem> {
        if request.method != "GET" {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        self.0.exchange(call, request)
    }
}

#[test]
fn two_waiters_of_one_run_get_one_outcome_and_one_write() -> Result<(), Error> {
    let device = fixture();
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(Slow(device.clone()))),
        )],
        Providers::in_memory(),
    )?;
    let mut tx = adaptor.device("east-a")?.transaction(Some("two-waiters"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    let run = tx.submit(&Call::new())?;
    let waiters: Vec<_> = (0..2)
        .map(|_| {
            let run = run.clone();
            std::thread::spawn(move || run.outcome(&Call::new()))
        })
        .collect();
    let outcomes = waiters
        .into_iter()
        .map(|w| w.join().expect("the waiter ends"))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(outcomes.iter().all(blocking::CommitOutcome::is_committed));
    assert_eq!(outcomes[0].attempt(), outcomes[1].attempt());
    assert_eq!(device.state().commits, 1);
    assert_eq!(run.status()?.state, "committed");
    Ok(())
}
