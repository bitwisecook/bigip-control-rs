// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reservations of an allocator outside the journal, with lost replies.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::PathBuf;

use bigip_call::{Call, Error};
use bigip_execution::allocation::{
    AllocationProvider, Allocations, Binding, Family, Fault, FixtureAllocator, Object, Proposal,
    Query, State, Status, id_for, reserved,
};
use bigip_execution::estate::{EstateRecord, EstateState, ReleasePolicy};
use bigip_execution::{FileStore, MemoryStore, Store};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("bigip-allocation-{name}-{}", std::process::id())))
    }

    fn journal(&self) -> FileStore {
        FileStore::open(&self.0).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn address(last: u8) -> IpAddr {
    IpAddr::from([192, 0, 2, last])
}

fn ipam() -> FixtureAllocator {
    FixtureAllocator::new("ipam", "1").pool(
        "internet",
        "edge",
        "public-web",
        [address(10), address(11)],
    )
}

fn later(seconds: u64) -> u64 {
    bigip_call::clock::since_epoch().as_secs() + seconds
}

fn proposal(id: &str, exact: Option<IpAddr>) -> Proposal {
    Proposal {
        id: id.into(),
        scope: "internet".into(),
        pool: "edge".into(),
        purpose: "public-web".into(),
        family: Family::V4,
        address: exact,
        units: 1,
        until: Some(later(600)),
    }
}

fn code(error: &Error) -> &str {
    &error.problem().code
}

#[test]
fn a_plan_uses_a_candidate_and_reserves_it_one_time() {
    let folder = Folder::new("plain");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let found = ipam
        .candidates(
            &call,
            &Query {
                scope: "internet".into(),
                purpose: "public-web".into(),
                family: Family::V4,
                labels: [("site".to_owned(), "east".to_owned())].into(),
                limit: 10,
            },
        )
        .unwrap();
    assert!(found.complete && ipam.requests().is_empty());
    let wanted = proposal("checkout/vip/v4", found.candidates[0].address);

    let allocations = Allocations::new(&journal, &ipam);
    let record = allocations
        .reserve(&call, "release-1", &wanted, &found.revision)
        .unwrap();
    assert_eq!(record.state, State::Held);
    assert_eq!(record.allocation.unwrap().address, Some(address(10)));

    // A new process has the same answer from the journal.
    let reopened = folder.journal();
    let again = Allocations::new(&reopened, &ipam)
        .reserve(&call, "release-1", &wanted, "later")
        .unwrap();
    assert_eq!(again.revision, found.revision);
    assert_eq!(ipam.requests().len(), 1);
    assert_eq!(
        reserved(&reopened, "internet").unwrap(),
        [address(10)].into()
    );

    let other = proposal("checkout/vip/v4", Some(address(11)));
    let reused = allocations
        .reserve(&call, "release-1", &other, "0")
        .unwrap_err();
    assert_eq!(code(&reused), "bigip.request.reused");
    let second = allocations
        .reserve(&call, "release-2", &other, "0")
        .unwrap_err();
    assert_eq!(code(&second), "bigip.allocation.held");
    assert_eq!(ipam.requests().len(), 1);
}

#[test]
fn the_loser_of_a_race_is_refused_and_gets_no_other_address() {
    let ipam = ipam();
    let race = |name: &'static str| {
        let ipam = &ipam;
        move || {
            let folder = Folder::new(name);
            let journal = folder.journal();
            Allocations::new(&journal, ipam).reserve(
                &Call::new(),
                name,
                &proposal(name, Some(address(10))),
                "0",
            )
        }
    };
    let results = std::thread::scope(|scope| {
        let handles = [scope.spawn(race("east")), scope.spawn(race("west"))];
        handles.map(|handle| handle.join().unwrap())
    });
    let (won, lost): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
    assert_eq!((won.len(), lost.len()), (1, 1));
    let refused = lost.into_iter().next().unwrap().unwrap_err();
    assert_eq!(code(&refused), "bigip.allocation.refused");
}

#[test]
fn a_lost_reply_is_resolved_by_the_same_operation() {
    let folder = Folder::new("lost-reply");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let wanted = proposal("checkout/vip/v4", None);

    // The provider reserved, but it does not answer the inspection either.
    ipam.fail(Fault::LostReply);
    ipam.silent(true);
    let doubt = allocations
        .reserve(&call, "release-1", &wanted, "0")
        .unwrap_err();
    assert!(matches!(doubt, Error::InDoubt(_)));
    let id = id_for("release-1");
    assert_eq!(
        journal.get_allocation(&id).unwrap().unwrap().state,
        State::Requested
    );
    assert_eq!(
        allocations.recover(&call).unwrap()[0].state,
        State::Requested
    );

    // A new worker finds the first reservation and sends nothing.
    ipam.silent(false);
    let reopened = folder.journal();
    let found = Allocations::new(&reopened, &ipam).recover(&call).unwrap();
    assert_eq!(found[0].state, State::Held);
    let record = allocations
        .reserve(&call, "release-1", &wanted, "0")
        .unwrap();
    assert_eq!(record.allocation.unwrap().address, Some(address(10)));
    assert_eq!(ipam.requests(), [format!("reserve {id}")]);
}

#[test]
fn a_request_without_a_proved_outcome_is_sent_again_only_if_that_is_safe() {
    let call = Call::new();
    let wanted = proposal("checkout/vip/v4", Some(address(10)));
    for (repeats, ipam) in [(false, ipam()), (true, ipam().repeatable())] {
        let folder = Folder::new(&format!("lost-request-{repeats}"));
        let journal = folder.journal();
        let allocations = Allocations::new(&journal, &ipam);
        ipam.fail(Fault::LostRequest);
        let first = allocations.reserve(&call, "release-1", &wanted, "0");
        assert!(matches!(first, Err(Error::InDoubt(_))));
        // The address stays protected.
        assert_eq!(
            reserved(&journal, "internet").unwrap(),
            [address(10)].into()
        );

        let second = allocations.reserve(&call, "release-1", &wanted, "0");
        if repeats {
            assert_eq!(second.unwrap().state, State::Held);
        } else {
            assert!(matches!(second, Err(Error::InDoubt(_))));
            assert_eq!(ipam.requests(), Vec::<String>::new());
        }
    }
}

#[test]
fn a_request_that_was_not_sent_can_be_sent_again() {
    let folder = Folder::new("not-sent");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let wanted = proposal("checkout/vip/v4", None);
    ipam.fail(Fault::NotSent);
    let error = allocations
        .reserve(&call, "release-1", &wanted, "0")
        .unwrap_err();
    assert!(!matches!(error, Error::InDoubt(_)));
    assert!(reserved(&journal, "internet").unwrap().is_empty());
    let record = allocations
        .reserve(&call, "release-1", &wanted, "1")
        .unwrap();
    assert_eq!((record.state, record.revision.as_str()), (State::Held, "1"));
}

#[test]
fn an_expired_or_changed_reservation_stops_the_dependent_step() {
    let folder = Folder::new("lost");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let one = allocations
        .reserve(&call, "one", &proposal("one", None), "0")
        .unwrap();
    let two = allocations
        .reserve(&call, "two", &proposal("two", None), "0")
        .unwrap();
    allocations.check(&call, &one.id).unwrap();

    ipam.silent(true);
    let error = allocations.check(&call, &one.id).unwrap_err();
    assert_eq!(error.problem().class, bigip_call::Class::Unavailable);
    ipam.silent(false);

    ipam.alter(&two.id, |held| held.address = Some(address(99)));
    let changed = allocations.check(&call, &two.id).unwrap_err();
    assert_eq!(code(&changed), "bigip.allocation.changed");
    assert_eq!(
        reserved(&journal, "internet").unwrap(),
        [address(10), address(11), address(99)].into()
    );

    ipam.advance(601);
    let lost = allocations.check(&call, &one.id).unwrap_err();
    assert_eq!(code(&lost), "bigip.allocation.lost");
    let record = journal.get_allocation(&one.id).unwrap().unwrap();
    assert_eq!(record.state, State::Expired);
}

#[test]
fn a_renewal_moves_the_expiry_after_a_lost_reply() {
    let folder = Folder::new("renew");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let record = allocations
        .reserve(&call, "one", &proposal("one", None), "0")
        .unwrap();
    let id = &record.id;

    ipam.fail(Fault::LostReply);
    let renewed = allocations.renew(&call, id, later(1200)).unwrap();
    let first = renewed.allocation.unwrap();
    assert_eq!((first.epoch, first.status), (2, Status::Tentative));

    // The request is lost, so the reservation keeps its expiry and stays usable.
    let until = later(1800);
    ipam.fail(Fault::LostRequest);
    let doubt = allocations.renew(&call, id, until).unwrap_err();
    assert!(matches!(doubt, Error::InDoubt(_)));
    assert_eq!(
        allocations.check(&call, id).unwrap().allocation,
        Some(first)
    );
    let other = allocations.renew(&call, id, until + 60).unwrap_err();
    assert!(matches!(other, Error::InDoubt(_)));
    let renewed = allocations.renew(&call, id, until).unwrap();
    assert_eq!(renewed.pending, None);
    assert_eq!(renewed.allocation.unwrap().until, Some(until));

    ipam.advance(601);
    allocations.check(&call, id).unwrap();
}

#[test]
fn a_different_provider_or_version_cannot_use_the_reservation() {
    let folder = Folder::new("provider");
    let (journal, first, call) = (folder.journal(), ipam(), Call::new());
    let wanted = proposal("checkout/vip/v4", None);
    let record = Allocations::new(&journal, &first)
        .reserve(&call, "release-1", &wanted, "0")
        .unwrap();

    let newer = FixtureAllocator::new("ipam", "2");
    let second = Allocations::new(&journal, &newer);
    for error in [
        second.check(&call, &record.id).unwrap_err(),
        second
            .reserve(&call, "release-1", &wanted, "0")
            .unwrap_err(),
    ] {
        assert_eq!(code(&error), "bigip.allocation.provider");
    }
    let other = FixtureAllocator::new("spreadsheet", "1");
    let error = Allocations::new(&journal, &other)
        .reserve(&call, "release-2", &proposal("billing/vip/v4", None), "0")
        .unwrap_err();
    assert_eq!(code(&error), "bigip.allocation.provider");
    assert!(newer.requests().is_empty() && other.requests().is_empty());
}

#[test]
fn a_reservation_needs_a_durable_journal() {
    let ipam = ipam();
    let error = Allocations::new(&MemoryStore::default(), &ipam)
        .reserve(&Call::new(), "one", &proposal("one", None), "0")
        .unwrap_err();
    assert_eq!(code(&error), "bigip.preview.requirements");
    assert_eq!(ipam.requests(), Vec::<String>::new());
}

fn object(authority: &str) -> Object {
    Object {
        authority: authority.into(),
        kind: "ltm/virtual".into(),
        name: "/P/web".into(),
    }
}

fn binding(keep_until: Option<u64>) -> Binding {
    Binding {
        objects: [object("east"), object("west")].into(),
        keep_until,
    }
}

/// A stage that used the reservation, in this state.
fn stage(journal: &FileStore, id: &str, binding: &Binding, state: EstateState, decided: bool) {
    let mut record = EstateRecord::new("release", "edge", ReleasePolicy::Revert, &[]);
    record.allocations = [(id.to_owned(), binding.clone())].into();
    record.state = state;
    record.decision = decided.then_some(1);
    journal.put_estate(&record).unwrap();
}

#[test]
fn a_committed_allocation_has_no_expiry_and_one_binding() {
    let folder = Folder::new("commit");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let id = allocations
        .reserve(&call, "one", &proposal("one", None), "0")
        .unwrap()
        .id;
    let users = binding(None);

    // The reply is lost, then the provider does not answer the inspection.
    ipam.fail(Fault::LostReply);
    ipam.silent(true);
    let doubt = allocations.commit(&call, &id, &users).unwrap_err();
    assert!(matches!(doubt, Error::InDoubt(_)));
    ipam.silent(false);
    let found = allocations.recover(&call).unwrap();
    assert!(found[0].is_committed());
    assert_eq!(found[0].binding, Some(users.clone()));
    allocations.commit(&call, &id, &users).unwrap();
    assert_eq!(ipam.requests().len(), 2);

    ipam.advance(10_000);
    allocations.check(&call, &id).unwrap();
    let other = Binding {
        objects: [object("north")].into(),
        keep_until: None,
    };
    let error = allocations.commit(&call, &id, &other).unwrap_err();
    assert_eq!(code(&error), "bigip.allocation.held");
}

#[test]
fn a_reservation_that_expired_cannot_be_committed() {
    let folder = Folder::new("commit-expired");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let id = allocations
        .reserve(&call, "one", &proposal("one", None), "0")
        .unwrap()
        .id;
    ipam.advance(601);
    let error = allocations.commit(&call, &id, &binding(None)).unwrap_err();
    assert_eq!(code(&error), "bigip.allocation.lost");
}

#[test]
fn a_release_needs_a_drain_and_a_later_read_of_each_object() {
    let folder = Folder::new("release");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let id = allocations
        .reserve(&call, "one", &proposal("one", None), "0")
        .unwrap()
        .id;
    let users = binding(None);
    allocations.commit(&call, &id, &users).unwrap();
    let refused = |unused: &BTreeSet<Object>, why: &str| {
        let error = allocations.release(&call, &id, unused).unwrap_err();
        assert_eq!(code(&error), "bigip.allocation.in-use");
        let message = &error.problem().message;
        assert!(message.contains(why), "{message}");
    };

    refused(&users.objects, "drain");
    stage(&journal, &id, &users, EstateState::Decided, true);
    refused(&users.objects, "not complete");
    stage(&journal, &id, &users, EstateState::Committed, true);
    allocations
        .drained(&call, &id, &[object("east")].into())
        .unwrap();
    refused(&users.objects, "on west has no proof");
    let stranger = allocations
        .drained(&call, &id, &[object("north")].into())
        .unwrap_err();
    assert_eq!(code(&stranger), "bigip.allocation.in-use");
    allocations.drained(&call, &id, &users.objects).unwrap();
    refused(&[object("east")].into(), "on west can still have it");
    assert_eq!(ipam.requests().len(), 2);

    // A lost reply to the release is resolved by the same operation.
    ipam.fail(Fault::LostReply);
    ipam.silent(true);
    let doubt = allocations.release(&call, &id, &users.objects).unwrap_err();
    assert!(matches!(doubt, Error::InDoubt(_)));
    assert_eq!(
        code(&allocations.check(&call, &id).unwrap_err()),
        "bigip.allocation.lost"
    );
    assert_eq!(
        reserved(&journal, "internet").unwrap(),
        [address(10)].into()
    );
    ipam.silent(false);
    let released = allocations.release(&call, &id, &users.objects).unwrap();
    assert_eq!(released.state, State::Released);
    assert_eq!(ipam.requests().len(), 3);
    assert!(reserved(&journal, "internet").unwrap().is_empty());

    // The address is free for a new request.
    allocations
        .reserve(&call, "two", &proposal("one", Some(address(10))), "0")
        .unwrap();
}

#[test]
fn a_rollback_window_keeps_the_allocation_of_the_old_cohort() {
    let folder = Folder::new("window");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let id = allocations
        .reserve(&call, "one", &proposal("one", None), "0")
        .unwrap()
        .id;
    let users = binding(Some(later(600)));
    allocations.commit(&call, &id, &users).unwrap();
    allocations.drained(&call, &id, &users.objects).unwrap();
    stage(&journal, &id, &users, EstateState::Committed, true);
    let error = allocations.release(&call, &id, &users.objects).unwrap_err();
    assert_eq!(code(&error), "bigip.allocation.in-use");

    // A stage that stopped before its decision never served.
    stage(&journal, &id, &users, EstateState::Aborted, false);
    allocations.release(&call, &id, &users.objects).unwrap();
}

#[test]
fn a_reservation_that_nothing_used_can_be_released() {
    let folder = Folder::new("unused");
    let (journal, ipam, call) = (folder.journal(), ipam(), Call::new());
    let allocations = Allocations::new(&journal, &ipam);
    let id = allocations
        .reserve(&call, "one", &proposal("one", None), "0")
        .unwrap()
        .id;
    // Something else moved it, so the request can only give it back.
    ipam.alter(&id, |held| held.address = Some(address(99)));
    assert!(allocations.check(&call, &id).is_err());
    let released = allocations.release(&call, &id, &BTreeSet::new()).unwrap();
    assert_eq!(released.state, State::Released);
}
