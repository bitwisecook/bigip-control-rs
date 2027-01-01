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
