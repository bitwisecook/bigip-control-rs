// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::{Arc, Mutex};

use bigip_control::{
    Call,
    allocation::{
        Fault, FixtureAllocator, Status as ProviderStatus, ensure_estate_slot, inspect_estate_slot,
    },
    clock,
    estate::{
        definitions::Digest,
        history::{Accept, Committed, ConditionalStore, History, StorageError, reservation},
    },
};

#[derive(Clone, Default)]
struct FixtureStore(Arc<Mutex<Option<Vec<u8>>>>);

impl ConditionalStore for FixtureStore {
    fn read(&mut self) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn compare_and_commit(
        &mut self,
        prior: Option<&[u8]>,
        image: &[u8],
    ) -> Result<bool, StorageError> {
        let mut current = self.0.lock().unwrap();
        if current.as_deref() != prior {
            return Ok(false);
        }
        *current = Some(image.to_vec());
        Ok(true)
    }
}

fn digest(value: &str) -> Digest {
    Digest::of("estate.test.allocation", &value).unwrap()
}

fn run(history: &mut History<FixtureStore>, name: &str) -> Digest {
    let v = history.version().unwrap();
    let Committed::Applied { subject, .. } = history
        .accept(
            v,
            &Accept {
                deployment: digest(name),
                request: digest("request"),
                expected_head: None,
                revision: "desired@7".into(),
                desired: digest("shop"),
            },
        )
        .unwrap()
    else {
        panic!("expected fresh run");
    };
    subject
}

fn proposal(run: Digest, name: &str, now: u64) -> reservation::Proposal {
    let space = reservation::AddressSpace {
        routed_space: "public-east".into(),
        route_domain: 0,
    };
    let address = "192.0.2.240".parse().unwrap();
    reservation::Proposal {
        run,
        slot: reservation::Slot {
            subject: digest(name),
            purpose: "public-web".into(),
            sharing_scope: "east-pair".into(),
            space: space.clone(),
            family: reservation::Family::V4,
        },
        provider: reservation::Provider {
            instance: "ipam".into(),
            revision: "1".into(),
            scope: "public-east".into(),
            pool: "edge".into(),
            inspection: digest("fixture-inspection"),
        },
        supply: reservation::Supply {
            space,
            revision: "0".into(),
            complete: true,
            occupied: [].into(),
            free: [address].into(),
            observed: now,
            valid_until: now + 30,
        },
        address,
        hold_until: Some(now + 600),
    }
}

#[test]
fn lost_reservation_reply_uses_the_original_inspector_with_no_second_send() {
    let now = clock::since_epoch().as_secs();
    let store = FixtureStore::default();
    let mut history = History::open("east-addresses".into(), store.clone()).unwrap();
    let run = run(&mut history, "shop");
    let proposal = proposal(run, "shop", now);
    let ipam = FixtureAllocator::new("ipam", "1").pool(
        "public-east",
        "edge",
        "public-web",
        [proposal.address],
    );
    let call = Call::new();
    ipam.fail(Fault::LostReply);
    assert!(
        ensure_estate_slot(
            &call,
            &mut history,
            &ipam,
            &proposal,
            proposal.digest().unwrap(),
            now
        )
        .is_err()
    );
    let pending = history.reservation(run, &proposal.slot).unwrap().unwrap();
    assert_eq!(pending.status, reservation::Status::Pending);
    let one_send = vec![format!("reserve {}", pending.operation)];
    assert_eq!(ipam.requests(), one_send);

    let mut history = History::open("east-addresses".into(), store).unwrap();
    let replacement = FixtureAllocator::new("ipam", "2");
    assert!(
        inspect_estate_slot(&call, &mut history, &replacement, run, &proposal.slot, now).is_err()
    );
    assert_eq!(replacement.requests(), Vec::<String>::new());
    let mut no_free_capacity = proposal.clone();
    no_free_capacity.supply.free.clear();
    assert_eq!(
        ensure_estate_slot(
            &call,
            &mut history,
            &replacement,
            &no_free_capacity,
            digest("unused"),
            now
        )
        .unwrap(),
        pending
    );

    ipam.alter(&pending.operation.to_string(), |value| {
        value.status = ProviderStatus::Committed;
        value.until = None;
    });
    let inspected =
        inspect_estate_slot(&call, &mut history, &ipam, run, &proposal.slot, now).unwrap();
    let reservation::Status::Bound(right) = &inspected.status else {
        panic!("expected durable address right");
    };
    assert_eq!(right.lifetime, reservation::Lifetime::Permanent);
    assert_eq!(inspected.operation, pending.operation);
    assert_eq!(ipam.requests(), one_send);
    assert_eq!(
        history
            .reservation_by_record(run, &proposal.provider, &right.provider_record)
            .unwrap(),
        Some(inspected)
    );
}

#[test]
fn two_approved_slots_cannot_send_for_the_same_last_physical_address() {
    let now = clock::since_epoch().as_secs();
    let store = FixtureStore::default();
    let mut history = History::open("east-addresses".into(), store.clone()).unwrap();
    let first_run = run(&mut history, "shop");
    let second_run = run(&mut history, "help");
    let first = proposal(first_run, "shop", now);
    let second = proposal(second_run, "help", now);
    let ipam = FixtureAllocator::new("ipam", "1").pool(
        "public-east",
        "edge",
        "public-web",
        [first.address],
    );
    let call = Call::new();
    let winner = ensure_estate_slot(
        &call,
        &mut history,
        &ipam,
        &first,
        first.digest().unwrap(),
        now,
    )
    .unwrap();
    let mut other_worker = History::open("east-addresses".into(), store).unwrap();
    assert!(
        ensure_estate_slot(
            &call,
            &mut other_worker,
            &ipam,
            &second,
            second.digest().unwrap(),
            now
        )
        .is_err()
    );
    assert_eq!(
        other_worker.reservation(second_run, &second.slot).unwrap(),
        None
    );
    assert_eq!(
        ipam.requests(),
        vec![format!("reserve {}", winner.operation)]
    );
}

#[test]
fn compensation_requires_proof_and_rejects_protected_consumers() {
    let now = clock::since_epoch().as_secs();
    let mut history = History::open("east-addresses".into(), FixtureStore::default()).unwrap();
    let run = run(&mut history, "shop");
    let proposal = proposal(run, "shop", now);
    let ipam = FixtureAllocator::new("ipam", "1").pool(
        "public-east",
        "edge",
        "public-web",
        [proposal.address],
    );
    let record = ensure_estate_slot(
        &Call::new(),
        &mut history,
        &ipam,
        &proposal,
        proposal.digest().unwrap(),
        now,
    )
    .unwrap();
    let reservation::Status::Bound(binding) = &record.status else {
        panic!("expected bound record");
    };
    let proof = reservation::Compensation {
        run,
        slot: proposal.slot.clone(),
        inspection: proposal.provider.inspection,
        epoch: binding.epoch,
        evidence: digest("fresh-absence-proof"),
        observed: now,
        expires: now + 30,
        complete: false,
        in_use: false,
    };
    let before = history.version().unwrap();
    assert!(
        history
            .begin_compensation(
                before,
                digest("partial-compensation"),
                &proof,
                proof.digest().unwrap(),
                now
            )
            .is_err()
    );
    let full = reservation::Compensation {
        complete: true,
        ..proof
    };
    history
        .protect_reservation(before, digest("shop-attaching"), run, &proposal.slot)
        .unwrap();
    assert!(
        history
            .begin_compensation(
                before + 1,
                digest("protected-compensation"),
                &full,
                full.digest().unwrap(),
                now
            )
            .is_err()
    );
    assert_eq!(
        history.reservation(run, &proposal.slot).unwrap(),
        Some(record.clone())
    );
    assert_eq!(
        ipam.requests(),
        vec![format!("reserve {}", record.operation)]
    );
}

#[cfg(unix)]
#[test]
fn local_range_reopens_a_durable_hold_when_no_candidate_is_left() {
    use std::os::unix::fs::DirBuilderExt as _;

    use bigip_control::allocation::{
        AllocationProvider, Family, LocalRange, LocalRangeConfig, Proposal, Query, Status,
    };

    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let directory = std::env::temp_dir().join(format!("estate-local-range-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&directory)
        .unwrap();
    let cleanup = Cleanup(directory);
    let usable = "203.0.113.40".parse().unwrap();
    let excluded = "203.0.113.41".parse().unwrap();
    let config = || LocalRangeConfig {
        name: "lab-local".into(),
        scope: "east".into(),
        pool: "outside".into(),
        purposes: ["public-web".into()].into(),
        addresses: [usable, excluded].into(),
        excluded: [excluded].into(),
        release_evidence_seconds: 45,
    };
    let open = || LocalRange::open(&cleanup.0, &[7; 32], config()).unwrap();
    let query = Query {
        scope: "east".into(),
        purpose: "public-web".into(),
        family: Family::V4,
        labels: std::collections::BTreeMap::new(),
        limit: 4,
    };
    let proposal = Proposal {
        id: "shop/public".into(),
        scope: "east".into(),
        pool: "outside".into(),
        purpose: "public-web".into(),
        family: Family::V4,
        address: Some(usable),
        units: 1,
        until: None,
    };
    let call = Call::new();
    let range = open();
    let before = range.candidates(&call, &query).unwrap();
    assert!(before.complete);
    assert_eq!(before.candidates.len(), 1);
    assert_eq!(before.candidates[0].address, Some(usable));
    let reserved = range
        .reserve(&call, &proposal, &before.revision, "original-reservation")
        .unwrap();
    assert_eq!(reserved.status, Status::Committed);
    drop(range);
    let range = open();
    let now = range.candidates(&call, &query).unwrap();
    assert_eq!(
        now.candidates,
        [] as [bigip_control::allocation::Candidate; 0]
    );
    assert_eq!(
        range.inspect(&call, "original-reservation").unwrap(),
        reserved
    );
    assert_eq!(
        range
            .reserve(&call, &proposal, &before.revision, "original-reservation")
            .unwrap(),
        reserved
    );
    assert!(
        range
            .reserve(&call, &proposal, &now.revision, "different-reservation")
            .is_err()
    );
}
