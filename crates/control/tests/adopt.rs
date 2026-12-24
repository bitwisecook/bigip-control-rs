// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Adoption, as naming.md "Adoption" says: a claim in the ledger of the
//! store, with the live revision, the actor and the approval, and no write
//! to the device. A claim blocks a change by another owner.

use bigip_control::blocking::{self, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Adoption, Call, Class, Error, pool};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";

fn fixture() -> Device {
    Device::with_pool(POOL, &[(WEB1, 2), ("/P/web2:8443", 1)])
}

fn open(device: &Device, providers: Providers) -> Result<blocking::Adaptor, Error> {
    blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        providers,
    )
}

fn adoption(owner: &str) -> Adoption {
    Adoption {
        owner: owner.into(),
        managed: vec!["load-balancing-mode".into(), "members".into()],
        actor: "ops@example.net".into(),
        approval: "CHG-1".into(),
    }
}

fn writes(device: &Device) -> usize {
    device
        .state()
        .log
        .iter()
        .filter(|(method, _)| method != "GET")
        .count()
}

fn ratio(
    device: &blocking::Device,
    owner: Option<&str>,
    ratio: i64,
) -> Result<blocking::Transaction, Error> {
    let mut tx = device.transaction(None);
    if let Some(owner) = owner {
        tx.set_owner(owner);
    }
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(ratio);
    });
    tx.load(&Call::new())?;
    Ok(tx)
}

#[test]
fn an_adoption_records_a_claim_and_writes_nothing() -> Result<(), Error> {
    let device = fixture();
    let journal = std::env::temp_dir().join(format!("bigip-adopt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&journal);
    let adaptor = open(&device, Providers::journal(&journal)?)?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    let review = east.load(&call, vec![pool(POOL)])?;
    let claims = east.adopt(&call, &[pool(POOL)], &adoption("shop"), Some(&review))?;
    assert_eq!(writes(&device), 0);
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].owner, "shop");
    assert_eq!(claims[0].actor, "ops@example.net");
    assert_eq!(claims[0].approval, "CHG-1");
    assert!(claims[0].revision.is_some());
    // A new adaptor on the same journal reads the claim.
    let again = open(&device, Providers::journal(&journal)?)?;
    let east = again.device("east-a")?;
    assert_eq!(east.claims(&[pool(POOL)])?, vec![Some(claims[0].clone())]);
    // The owner adopts again with other fields; nothing is written.
    let mut fewer = adoption("shop");
    fewer.managed = vec!["members".into()];
    let claims = east.adopt(&call, &[pool(POOL)], &fewer, None)?;
    assert_eq!(claims[0].managed, vec!["members".to_owned()]);
    assert_eq!(writes(&device), 0);
    let _ = std::fs::remove_dir_all(&journal);
    Ok(())
}

#[test]
fn a_claim_blocks_another_owner_and_a_transaction_without_one() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    east.adopt(&call, &[pool(POOL)], &adoption("shop"), None)?;

    for owner in [None, Some("billing")] {
        let mut tx = ratio(&east, owner, 5)?;
        let blockers = tx.preview().blockers;
        assert!(
            blockers.iter().any(|b| b.code == "bigip.ownership.other"),
            "{blockers:?}"
        );
        let error = tx.commit(&call).expect_err("another owner");
        assert_eq!(error.problem().code, "bigip.ownership.other");
        assert_eq!(error.problem().class, Class::Conflict);
    }
    assert_eq!(writes(&device), 0);

    // The owner changes it.
    let mut tx = ratio(&east, Some("shop"), 5)?;
    assert_eq!(tx.preview().blockers, vec![]);
    assert!(tx.commit(&call)?.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
    Ok(())
}

#[test]
fn a_claim_after_the_preview_stops_the_commit() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    let mut tx = ratio(&east, None, 5)?;
    assert_eq!(tx.preview().blockers, vec![]);
    east.adopt(&call, &[pool(POOL)], &adoption("shop"), None)?;
    let error = tx.commit(&call).expect_err("claimed after the preview");
    assert_eq!(error.problem().code, "bigip.ownership.other");
    assert_eq!(writes(&device), 0);
    Ok(())
}

#[test]
fn another_owner_cannot_adopt_or_relinquish() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    east.adopt(&call, &[pool(POOL)], &adoption("shop"), None)?;
    let taken = east
        .adopt(&call, &[pool(POOL)], &adoption("billing"), None)
        .expect_err("owned by shop");
    assert_eq!(taken.problem().code, "bigip.ownership.other");
    let taken = east
        .relinquish(&[pool(POOL)], &adoption("billing"))
        .expect_err("owned by shop");
    assert_eq!(taken.problem().code, "bigip.ownership.other");
    // The owner relinquishes; the object stays, and anyone can change it.
    let gone = east.relinquish(&[pool(POOL)], &adoption("shop"))?;
    assert_eq!(gone.len(), 1);
    assert_eq!(east.claims(&[pool(POOL)])?, vec![None]);
    let none = east
        .relinquish(&[pool(POOL)], &adoption("shop"))
        .expect_err("no claim");
    assert_eq!(none.problem().code, "bigip.ownership.none");
    assert_eq!(ratio(&east, None, 5)?.preview().blockers, vec![]);
    assert_eq!(writes(&device), 0);
    Ok(())
}

#[test]
fn an_adoption_needs_a_live_object_as_reviewed() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    let absent = east
        .adopt(&call, &[pool("/P/none")], &adoption("shop"), None)
        .expect_err("absent");
    assert_eq!(absent.problem().code, "bigip.adopt.absent");
    let review = east.load(&call, vec![pool(POOL)])?;
    // Another program changes the pool after the review.
    ratio(&east, None, 7)?.commit(&call)?;
    let changed = east
        .adopt(&call, &[pool(POOL)], &adoption("shop"), Some(&review))
        .expect_err("changed");
    assert_eq!(changed.problem().code, "bigip.adopt.changed");
    let mut unknown = adoption("shop");
    unknown.managed = vec!["no-such-field".into()];
    let invalid = east
        .adopt(&call, &[pool(POOL)], &unknown, None)
        .expect_err("unknown field");
    assert_eq!(invalid.problem().code, "bigip.adopt.invalid");
    let mut anonymous = adoption("shop");
    anonymous.approval.clear();
    let invalid = east
        .adopt(&call, &[pool(POOL)], &anonymous, None)
        .expect_err("no approval");
    assert_eq!(invalid.problem().code, "bigip.adopt.invalid");
    assert_eq!(east.claims(&[pool(POOL)])?, vec![None]);
    Ok(())
}

/// The codes of the blockers of one edit by the owner, with their messages.
fn refused(
    device: &blocking::Device,
    change: impl FnOnce(&mut blocking::Transaction),
) -> Result<Vec<String>, Error> {
    let call = Call::new();
    let mut tx = device.transaction(None);
    tx.set_owner("shop");
    change(&mut tx);
    tx.load(&call)?;
    let blockers = tx.preview().blockers;
    if let Some(first) = blockers.first() {
        let error = tx.commit(&call).expect_err("a blocker stops the commit");
        assert_eq!(error.problem().code, first.code);
    }
    Ok(blockers
        .iter()
        .map(|b| format!("{} {}", b.code, b.message))
        .collect())
}

#[test]
fn an_owner_changes_only_the_fields_that_it_adopted() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    let mut members = adoption("shop");
    members.managed = vec!["members".into()];
    east.adopt(&call, &[pool(POOL)], &members, None)?;

    let member = pool(POOL).part("ltm/pool/members", "/P/web2:8443");
    let describe = |tx: &mut blocking::Transaction| {
        tx.set(&pool(POOL), &["description"], "ours".into());
    };
    let found = refused(&east, |tx| {
        describe(tx);
        tx.set(&pool(POOL), &["load-balancing-mode"], "ratio-member".into());
        tx.set(&pool(POOL), &["members", WEB1, "ratio"], 5.into());
    })?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("bigip.ownership.unmanaged")
            && found[0].contains("does not include description, load-balancing-mode;"),
        "{found:?}"
    );
    let found = refused(&east, |tx| {
        tx.delete(&pool(POOL));
    })?;
    assert!(
        found[0].contains("a delete of the full object"),
        "{found:?}"
    );
    assert_eq!(writes(&device), 0);

    // An entry is in the field that has it.
    let none: Vec<String> = vec![];
    assert_eq!(refused(&east, |tx| tx.delete(&member))?, none);
    let mut other = adoption("shop");
    other.managed = vec!["description".into()];
    let mut ready = ratio(&east, Some("shop"), 5)?;
    assert_eq!(ready.preview().blockers, vec![]);
    east.relinquish(&[pool(POOL)], &members)?;
    east.adopt(&call, &[pool(POOL)], &other, None)?;
    let error = ready.commit(&call).expect_err("narrowed after the preview");
    assert_eq!(error.problem().code, "bigip.ownership.unmanaged");
    assert_eq!(writes(&device), 0);
    let found = refused(&east, |tx| tx.delete(&member))?;
    assert!(found[0].contains("does not include members;"), "{found:?}");
    assert_eq!(refused(&east, describe)?, none);

    // Another program deleted the object. The owner makes it again with the
    // fields that it adopted, and with no other.
    device.state().pools.clear();
    let make = |fields: &[(&str, bigip_object::Value)]| {
        let fields = fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()));
        refused(&east, |tx| tx.add(&pool(POOL), fields))
    };
    let ours = ("description", "ours".into());
    assert_eq!(make(std::slice::from_ref(&ours))?, none);
    let found = make(&[ours, ("load-balancing-mode", "ratio-member".into())])?;
    assert!(
        found[0].contains("does not include load-balancing-mode;")
            && found[0].contains("relinquish it if the object is gone"),
        "{found:?}"
    );
    Ok(())
}

#[test]
fn an_owner_adds_a_field_after_a_review_of_its_value() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    let key = [pool(POOL)];
    let list = |fields: &[&str]| {
        let mut adoption = adoption("shop");
        adoption.managed = fields.iter().map(|&field| field.into()).collect();
        adoption
    };
    east.adopt(&call, &key, &list(&["members"]), None)?;

    // More fields, and the full object, need the review.
    for wider in [list(&["members", "load-balancing-mode"]), list(&[])] {
        let error = east
            .adopt(&call, &key, &wider, None)
            .expect_err("no review");
        assert_eq!(error.problem().code, "bigip.adopt.invalid");
    }
    let review = east.load(&call, key.to_vec())?;
    let mut tx = ratio(&east, Some("shop"), 7)?;
    tx.commit(&call)?;
    let error = east
        .adopt(
            &call,
            &key,
            &list(&["members", "load-balancing-mode"]),
            Some(&review),
        )
        .expect_err("changed after the review");
    assert_eq!(error.problem().code, "bigip.adopt.changed");
    let before = writes(&device);

    let review = east.load(&call, key.to_vec())?;
    let claims = east.adopt(
        &call,
        &key,
        &list(&["members", "load-balancing-mode"]),
        Some(&review),
    )?;
    assert_eq!(claims[0].managed, ["members", "load-balancing-mode"]);
    assert_eq!(writes(&device), before);
    let mut tx = east.transaction(None);
    tx.set_owner("shop");
    tx.set(&key[0], &["load-balancing-mode"], "ratio-member".into());
    assert!(tx.commit(&call)?.is_committed());

    // The full object includes a delete.
    let review = east.load(&call, key.to_vec())?;
    east.adopt(&call, &key, &list(&[]), Some(&review))?;
    let mut tx = east.transaction(None);
    tx.set_owner("shop");
    tx.delete(&key[0]);
    tx.load(&call)?;
    assert_eq!(tx.preview().blockers, vec![]);
    Ok(())
}

/// Adopts the pool with the list of [`adoption`], then another program deletes
/// the pool.
fn adopted_and_lost(device: &Device, adaptor: &blocking::Adaptor, name: &str) -> Result<(), Error> {
    let authority = adaptor.device(name)?;
    authority.adopt(&Call::new(), &[pool(POOL)], &adoption("shop"), None)?;
    device.state().pools.clear();
    Ok(())
}

fn make(tx: &mut blocking::Transaction) {
    let mode = ("load-balancing-mode".to_owned(), "ratio-member".into());
    tx.add(&pool(POOL), [mode]);
}

#[test]
fn a_revert_deletes_the_object_that_its_run_made_under_a_list() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    adopted_and_lost(&device, &adaptor, "east-a")?;
    let adopted = east.claims(&[pool(POOL)])?;

    let mut tx = east.transaction(None);
    tx.set_owner("shop");
    make(&mut tx);
    let made = tx.commit(&call)?;
    assert!(made.is_committed());

    // The list is still the limit of each other run.
    let found = refused(&east, |tx| tx.delete(&pool(POOL)))?;
    assert!(
        found[0].contains("a delete of the full object"),
        "{found:?}"
    );
    let found = refused(&east, |tx| {
        tx.set(&pool(POOL), &["description"], "ours".into());
    })?;
    assert!(found[0].starts_with("bigip.ownership.unmanaged"));

    // Also after a revert that another writer stopped.
    let change = |mode: &str| {
        let mut state = device.state();
        state.generation += 1;
        let generation = state.generation;
        let pool = state.pools.get_mut(POOL).unwrap();
        mode.clone_into(&mut pool.mode);
        pool.generation = generation;
    };
    change("least-connections-member");
    let stopped = made.revert(&call).unwrap_err();
    assert_eq!(stopped.problem().code, "bigip.preview.changed");
    change("ratio-member");
    let reverted = made.revert(&call)?;
    assert!(reverted.is_committed());
    assert!(!device.state().pools.contains_key(POOL));
    // The adoption is as it was before the run.
    assert_eq!(east.claims(&[pool(POOL)])?, adopted);

    // The revert of the revert makes the same object again.
    let again = reverted.revert(&call)?;
    assert!(again.is_committed());
    assert_eq!(device.state().pools[POOL].mode, "ratio-member");
    Ok(())
}

#[test]
fn a_new_adoption_keeps_the_object_from_the_revert_of_its_create() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device, Providers::in_memory())?;
    let east = adaptor.device("east-a")?;
    let call = Call::new();
    adopted_and_lost(&device, &adaptor, "east-a")?;
    let mut tx = east.transaction(None);
    tx.set_owner("shop");
    make(&mut tx);
    let made = tx.commit(&call)?;

    let mut list = adoption("shop");
    list.managed = vec!["load-balancing-mode".into()];
    east.adopt(&call, &[pool(POOL)], &list, None)?;
    let before = writes(&device);
    let error = made
        .revert(&call)
        .expect_err("the owner adopted it after the create");
    assert_eq!(error.problem().code, "bigip.ownership.unmanaged");
    assert_eq!(writes(&device), before);
    assert!(device.state().pools.contains_key(POOL));
    Ok(())
}

#[test]
fn a_compensation_deletes_the_object_that_its_run_made_under_a_list() -> Result<(), Error> {
    let devices = [fixture(), fixture()];
    let names = ["east-a", "west-a"];
    let drivers = names.iter().zip(&devices).map(|(name, device)| {
        let connection = Connection::exchange(device.clone());
        (*name, RestDriver::new(connection))
    });
    let adaptor = blocking::Adaptor::open(drivers, Providers::in_memory())?;
    for (name, device) in names.iter().zip(&devices) {
        adopted_and_lost(device, &adaptor, name)?;
    }
    let adopted = adaptor.device("east-a")?.claims(&[pool(POOL)])?;
    let estate = blocking::Estate::new(adaptor.clone(), vec![]);
    let stage = blocking::Stage {
        name: "both".into(),
        devices: names.map(Into::into).to_vec(),
    };
    let mut tx = estate.transaction("make", &stage);
    tx.policy(blocking::ReleasePolicy::Revert);
    tx.edit_each(|_, tx| {
        tx.set_owner("shop");
        make(tx);
    })?;
    let call = Call::new();
    let prepared = tx.prepare(&call)?;
    devices[1].fault("PATCH", "/mgmt/tm/transaction/", false);
    prepared.commit(&call).expect_err("the second device fails");
    for device in &devices {
        assert!(!device.state().pools.contains_key(POOL));
    }
    let deleted = devices[0]
        .state()
        .log
        .iter()
        .any(|(method, _)| method == "DELETE");
    assert!(deleted, "the first device made the pool, then deleted it");
    assert_eq!(adaptor.device("east-a")?.claims(&[pool(POOL)])?, adopted);
    Ok(())
}
