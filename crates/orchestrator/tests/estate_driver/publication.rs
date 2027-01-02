// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::inventory::Time;
use bigip_orchestrator::estate::{
    history::{
        certificates::{
            AcmeEffect, AcmeStep, Approval, Challenge, Event, EventKind, Request, Revocation,
            Status, StatusProof, Version,
        },
        rotation::{Channel, ConsumerPin, Decision, Promotion},
    },
    publication::{
        Change, Delta, Grant, Key, Kind, Proposal, PublicationError, Readback, Record, qualify,
        rfc2136,
    },
};

use super::{
    BTreeMap, Committed, FakeStore, Fault, History, HistoryError, accept_owner, digest, proof_for,
    release_projection,
};

fn challenge_key() -> Key {
    Key {
        zone: "example.com.".into(),
        view: "public".into(),
        name: "_acme-challenge.shop.example.com.".into(),
        kind: Kind::Txt,
    }
}

fn publication_read(key: Key) -> Readback {
    Readback {
        key,
        route: digest("primary-dns"),
        scope_epoch: 17,
        delegation: digest("zone-delegation"),
        revision: "7".into(),
        complete: true,
        authoritative: true,
        valid_until: Time(20),
        ttl: None,
        values: BTreeMap::new(),
    }
}

fn grant(key: Key) -> Grant {
    Grant {
        principal: "commerce".into(),
        route: digest("primary-dns"),
        owner: digest("shop-owner"),
        keys: [key].into(),
        allow_rrset: true,
        allow_challenge: true,
        until: Time(20),
    }
}

#[test]
fn authoritative_dns_change_keeps_its_view_and_preserves_simultaneous_challenges() {
    let key = challenge_key();
    let scope = grant(key.clone());
    let mut previous = publication_read(key.clone());
    let foreign = Record::Txt(digest("concurrent-order-handle"));
    let foreign_owner = digest("other-cert-owner");
    previous.values.insert(foreign.clone(), foreign_owner);
    previous.ttl = Some(60);
    let value = digest("our-challenge-handle");
    let Proposal::Change(add) = qualify(
        "commerce",
        &scope,
        &previous,
        Delta::AddChallenge { value, ttl: 60 },
        Time(12),
    )
    .unwrap() else {
        panic!("expected a scoped conditional update");
    };
    add.precondition(&previous, Time(12)).unwrap();
    let mut changed = Readback {
        revision: "8".into(),
        ..previous.clone()
    };
    changed.values.insert(Record::Txt(value), scope.owner);
    assert!(matches!(
        add.precondition(&changed, Time(12)),
        Err(PublicationError::Conflict)
    ));
    add.verify(&changed, Time(12)).unwrap();
    let lost_concurrent = Readback {
        values: [(Record::Txt(value), scope.owner)].into(),
        ..changed.clone()
    };
    assert!(matches!(
        add.verify(&lost_concurrent, Time(12)),
        Err(PublicationError::Unproved)
    ));
    let Proposal::Change(remove) = qualify(
        "commerce",
        &scope,
        &changed,
        Delta::RemoveChallenge { value },
        Time(12),
    )
    .unwrap() else {
        panic!("expected owned cleanup");
    };
    let after = Readback {
        revision: "9".into(),
        ..previous
    };
    remove.verify(&after, Time(12)).unwrap();
    assert_eq!(after.values.get(&foreign), Some(&foreign_owner));
    let wrong_view = Readback {
        key: Key {
            view: "private-east".into(),
            ..key.clone()
        },
        ..after.clone()
    };
    assert!(matches!(
        remove.verify(&wrong_view, Time(12)),
        Err(PublicationError::Unproved)
    ));
    let incomplete = Readback {
        complete: false,
        ..after
    };
    assert!(matches!(
        qualify(
            "commerce",
            &scope,
            &incomplete,
            Delta::RemoveChallenge { value },
            Time(12)
        ),
        Err(PublicationError::Unknown)
    ));
}

#[test]
fn rfc2136_prerequisite_covers_all_challenges_and_deletes_one_value() {
    let key = challenge_key();
    let scope = grant(key.clone());
    let ours = digest("our-challenge-handle");
    let other = digest("concurrent-order-handle");
    let mut read = publication_read(key);
    read.ttl = Some(60);
    read.values = [
        (Record::Txt(ours), scope.owner),
        (Record::Txt(other), digest("other-cert-owner")),
    ]
    .into();
    let Proposal::Change(remove) = qualify(
        "commerce",
        &scope,
        &read,
        Delta::RemoveChallenge { value: ours },
        Time(12),
    )
    .unwrap() else {
        panic!("expected owned cleanup");
    };
    let mut resolved = Vec::new();
    let message = rfc2136::update(17, &remove, &read, Time(12), |handle| {
        resolved.push(handle);
        Ok(vec![
            if handle == ours { b"ours" } else { b"peer" }.to_vec(),
        ])
    })
    .unwrap();
    assert_eq!(resolved.len(), 2);
    assert_eq!(&message[..12], &[0, 17, 40, 0, 0, 1, 0, 2, 0, 1, 0, 0]);
    assert!(
        message
            .windows(15)
            .any(|record| { record == b"\0\x10\0\x01\0\0\0\0\0\x05\x04peer" })
    );
    assert!(message.ends_with(b"\0\x10\0\xfe\0\0\0\0\0\x05\x04ours"));
    assert!(matches!(
        rfc2136::update(17, &remove, &read, Time(12), |_| Ok(vec![
            b"alias".to_vec()
        ])),
        Err(PublicationError::Conflict)
    ));
}

#[test]
fn a_dns_update_can_write_its_bound_receipt_in_the_same_conditional_message() {
    let key = Key {
        zone: "example.com.".into(),
        view: "public".into(),
        name: "shop.example.com.".into(),
        kind: Kind::A,
    };
    let before = publication_read(key.clone());
    let mut desired = Delta::Replace {
        values: [Record::A("192.0.2.33".parse().unwrap())].into(),
        ttl: 30,
    };
    let Proposal::Change(change) =
        qualify("commerce", &grant(key), &before, desired.clone(), Time(12)).unwrap()
    else {
        panic!("expected a reviewed record creation");
    };
    let approved_scope = "_receipts.example.com.";
    let attempt = digest("original-authoritative-attempt");
    let witness = rfc2136::Witness::new(&change, attempt, approved_scope, None, 60).unwrap();
    let later = rfc2136::Witness::new(
        &change,
        digest("later-attempt"),
        approved_scope,
        Some(witness.expected()),
        60,
    )
    .unwrap();
    assert_eq!(witness.name(), later.name());
    assert_ne!(witness.expected(), later.expected());
    assert!(matches!(
        rfc2136::Witness::new(&change, attempt, "outside.invalid.", None, 60),
        Err(PublicationError::Scope)
    ));
    assert!(matches!(
        rfc2136::Witness::new(
            &change,
            attempt,
            approved_scope,
            Some(witness.expected()),
            60
        ),
        Err(PublicationError::Conflict)
    ));

    let message = rfc2136::update_witnessed(17, &change, &before, Time(12), &witness, |_| {
        panic!("the receipt needs no private TXT value")
    })
    .unwrap();
    assert_eq!(&message[..12], &[0, 17, 40, 0, 0, 1, 0, 2, 0, 2, 0, 0]);
    assert!(message.windows(4).any(|bytes| bytes == [192, 0, 2, 33]));
    let mut expected = b"\0\x10\0\x01\0\0\0\x3c\0\x41\x40".to_vec();
    expected.extend(witness.expected().to_string().bytes());
    assert!(message.ends_with(&expected));

    let renewal = rfc2136::update_witnessed(17, &change, &before, Time(12), &later, |_| {
        panic!("the receipt needs no private TXT value")
    })
    .unwrap();
    assert_eq!(&renewal[..12], &[0, 17, 40, 0, 0, 1, 0, 2, 0, 3, 0, 0]);
    let mut guarded_prior = b"\0\x10\0\x01\0\0\0\0\0\x41\x40".to_vec();
    guarded_prior.extend(witness.expected().to_string().bytes());
    assert!(
        renewal
            .windows(guarded_prior.len())
            .any(|field| field == guarded_prior)
    );

    let Delta::Replace { ttl, .. } = &mut desired else {
        unreachable!()
    };
    *ttl += 1;
    let altered = Change {
        delta: desired,
        ..*change
    };
    assert!(matches!(
        rfc2136::update_witnessed(17, &altered, &before, Time(12), &witness, |_| panic!(
            "changed material must be refused"
        )),
        Err(PublicationError::Scope)
    ));
}

#[test]
fn a_witnessed_dns_update_can_fence_the_authoritative_soa_serial() {
    let key = Key {
        zone: "example.com.".into(),
        view: "public".into(),
        name: "shop.example.com.".into(),
        kind: Kind::A,
    };
    let before = publication_read(key.clone());
    let desired = Delta::Replace {
        values: [Record::A("192.0.2.33".parse().unwrap())].into(),
        ttl: 30,
    };
    let Proposal::Change(change) =
        qualify("commerce", &grant(key), &before, desired, Time(12)).unwrap()
    else {
        panic!("expected a reviewed record creation");
    };
    let witness = rfc2136::Witness::new(
        &change,
        digest("attempt with zone revision"),
        "_receipts.example.com.",
        None,
        60,
    )
    .unwrap();
    let mut soa = rfc2136::ZoneRevision {
        primary: "dns.example.com.".into(),
        mailbox: "hostmaster.example.com.".into(),
        serial: 7,
        refresh: 60,
        retry: 30,
        expire: 900,
        minimum: 60,
    };
    let fenced =
        rfc2136::update_witnessed_at_zone(17, &change, &before, Time(12), &witness, &soa, |_| {
            panic!("the receipt needs no private TXT value")
        })
        .unwrap();
    assert_eq!(&fenced[..12], &[0, 17, 40, 0, 0, 1, 0, 3, 0, 2, 0, 0]);
    let serial = [
        7u32.to_be_bytes(),
        60u32.to_be_bytes(),
        30u32.to_be_bytes(),
        900u32.to_be_bytes(),
        60u32.to_be_bytes(),
    ]
    .concat();
    assert!(fenced.windows(serial.len()).any(|field| field == serial));
    soa.serial = 8;
    assert!(matches!(
        rfc2136::update_witnessed_at_zone(
            17,
            &change,
            &before,
            Time(12),
            &witness,
            &soa,
            |_| unreachable!()
        ),
        Err(PublicationError::Scope)
    ));
}

fn certificate_request(owner: bigip_estate::definitions::Digest) -> Request {
    Request {
        owner,
        assignment: digest("shop@7"),
        issuer: digest("approved-ca"),
        directory: digest("staging-directory"),
        account: digest("account"),
        custody: digest("custody"),
        names: ["shop.example.com.".into()].into(),
        generation: 1,
        key_version: digest("key-v1"),
        public_key: digest("public-key"),
        csr: digest("csr"),
    }
}

fn version_for(request: &Request) -> Version {
    Version {
        issuer: request.issuer,
        names: request.names.clone(),
        order: digest("original-order"),
        csr: request.csr,
        public_key: request.public_key,
        key_version: request.key_version,
        chain: digest("leaf-and-chain"),
        serial: "00a9".into(),
        valid_from: Time(10),
        valid_until: Time(70),
        proof: digest("issuer-validation"),
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the test checks one order history from an interrupted commit through revocation"
)]
fn interrupted_certificate_order_reopens_exactly_and_checks_custody_and_revocation() {
    let store = FakeStore::default();
    let mut history = History::open("fixture".into(), store.clone()).unwrap();
    let (owner, run) = accept_owner(&mut history, "certificate-owner");
    let request = certificate_request(owner);
    let approval = Approval {
        run,
        request: request.material().unwrap(),
        grant: digest("owner-grant"),
        valid_until: Time(20),
    };
    assert!(history.certificate_order(&request).unwrap().is_none());
    store.fail(Fault::AfterWrite);
    assert!(
        history
            .begin_certificate_order(1, digest("order-send"), &request, &approval, Time(12))
            .is_err()
    );
    drop(history);
    let mut reopened = History::open("fixture".into(), store).unwrap();
    let original = reopened.certificate_order(&request).unwrap().unwrap();
    assert_eq!(original.status, Status::Outstanding);
    assert!(matches!(
        reopened.begin_certificate_order(2, digest("new-order"), &request, &approval, Time(12)),
        Err(HistoryError::Conflict)
    ));
    assert!(matches!(
        reopened.begin_certificate_order(2, digest("order-send"), &request, &approval, Time(12)),
        Ok(Committed::Replay { .. })
    ));
    let observed = |outcome| Event {
        slot: original.slot,
        attempt: original.attempt,
        issuer: request.issuer,
        directory: request.directory,
        account: request.account,
        provider_order: digest("original-order"),
        outcome,
        proof: digest("observed-original"),
    };
    let challenge = Challenge {
        name: "shop.example.com.".into(),
        key: challenge_key(),
        route: digest("primary-dns"),
        token: digest("opaque-txt"),
        delegation: digest("zone-delegation"),
    };
    reopened
        .observe_certificate_order(
            2,
            &observed(EventKind::Challenge(challenge.clone())),
            Time(12),
        )
        .unwrap();
    let pending = reopened.certificate_order(&request).unwrap().unwrap();
    assert!(matches!(
        pending.challenge_delta(&challenge.name, 60, false),
        Ok((_, Delta::AddChallenge { .. }))
    ));
    assert!(pending.challenge_delta(&challenge.name, 0, true).is_err());
    let issued = version_for(&request);
    let wrong = Version {
        public_key: digest("different-public-key"),
        ..issued.clone()
    };
    assert!(matches!(
        reopened.observe_certificate_order(
            3,
            &observed(EventKind::Issued(Box::new(wrong))),
            Time(13)
        ),
        Err(HistoryError::Ineligible)
    ));
    reopened
        .observe_certificate_order(
            3,
            &observed(EventKind::Issued(Box::new(issued.clone()))),
            Time(13),
        )
        .unwrap();
    let status = |status, observed| StatusProof {
        issuer: request.issuer,
        serial: issued.serial.clone(),
        status,
        observed: Time(observed),
        valid_until: Time(30),
        evidence: digest("issuer-status"),
    };
    assert!(
        reopened
            .certificate_order(&request)
            .unwrap()
            .unwrap()
            .usable(Time(13))
            .is_none()
    );
    reopened
        .record_certificate_status(4, original.slot, &status(Revocation::Good, 13), Time(13))
        .unwrap();
    let valid = reopened.certificate_order(&request).unwrap().unwrap();
    assert_eq!(valid.usable(Time(13)), Some(&issued));
    assert!(valid.usable(Time(30)).is_none());
    assert!(matches!(
        valid.challenge_delta(&challenge.name, 0, true),
        Ok((_, Delta::RemoveChallenge { .. }))
    ));
    reopened
        .record_certificate_status(5, original.slot, &status(Revocation::Revoked, 14), Time(14))
        .unwrap();
    assert!(
        reopened
            .certificate_order(&request)
            .unwrap()
            .unwrap()
            .usable(Time(14))
            .is_none()
    );
    assert!(matches!(
        reopened.record_certificate_status(
            6,
            original.slot,
            &status(Revocation::Good, 15),
            Time(15)
        ),
        Err(HistoryError::Conflict)
    ));
}

#[test]
fn acme_validation_and_finalization_each_keep_one_permit_after_restart() {
    let store = FakeStore::default();
    let mut history = History::open("fixture".into(), store.clone()).unwrap();
    let (owner, run) = accept_owner(&mut history, "acme-owner");
    let request = certificate_request(owner);
    let approval = Approval {
        run,
        request: request.material().unwrap(),
        grant: digest("acme-grant"),
        valid_until: Time(20),
    };
    history
        .begin_certificate_order(1, digest("acme-order"), &request, &approval, Time(12))
        .unwrap();
    let order = history.certificate_order(&request).unwrap().unwrap();
    let provider_order = digest("acme-provider-order");
    let observed = |outcome| Event {
        slot: order.slot,
        attempt: order.attempt,
        issuer: request.issuer,
        directory: request.directory,
        account: request.account,
        provider_order,
        outcome,
        proof: digest("checked-acme-response"),
    };
    let absent = publication_read(challenge_key());
    let challenge = Challenge {
        name: "shop.example.com.".into(),
        key: absent.key.clone(),
        route: absent.route,
        token: digest("acme-dns-value"),
        delegation: absent.delegation,
    };
    history
        .observe_certificate_order(
            2,
            &observed(EventKind::Challenge(challenge.clone())),
            Time(12),
        )
        .unwrap();
    let notify = |readback| AcmeEffect {
        request: &request,
        approval: &approval,
        provider_order,
        endpoint: digest("challenge-url"),
        step: AcmeStep::Validate {
            name: &challenge.name,
            authoritative: readback,
        },
    };
    assert!(matches!(
        history.begin_acme_effect(3, &notify(&absent), Time(12)),
        Err(HistoryError::Ineligible)
    ));
    let present = Readback {
        ttl: Some(60),
        values: [(Record::Txt(challenge.token), owner)].into(),
        ..absent.clone()
    };
    let changed = Readback {
        delegation: digest("new-delegation"),
        ..present.clone()
    };
    assert!(matches!(
        history.begin_acme_effect(3, &notify(&changed), Time(12)),
        Err(HistoryError::Ineligible)
    ));
    let finalize = AcmeEffect {
        request: &request,
        approval: &approval,
        provider_order,
        endpoint: digest("finalize-url"),
        step: AcmeStep::Finalize,
    };
    assert!(matches!(
        history.begin_acme_effect(3, &finalize, Time(12)),
        Err(HistoryError::Ineligible)
    ));
    store.fail(Fault::AfterWrite);
    assert!(
        history
            .begin_acme_effect(3, &notify(&present), Time(12))
            .is_err()
    );
    drop(history);
    let mut resumed = History::open("fixture".into(), store.clone()).unwrap();
    verify_acme_validation_replay(&mut resumed, &notify(&present), &challenge.name);
    resumed
        .observe_certificate_order(4, &observed(EventKind::Ready), Time(13))
        .unwrap();
    verify_acme_finalization(store, resumed, &finalize);
}

fn verify_acme_validation_replay(
    resumed: &mut History<FakeStore>,
    notification: &AcmeEffect<'_>,
    name: &str,
) {
    let retained = resumed
        .certificate_order(notification.request)
        .unwrap()
        .unwrap()
        .acme_attempt(Some(name))
        .unwrap();
    assert!(
        matches!(resumed.begin_acme_effect(4, notification, Time(12)), Ok(Committed::Replay { subject, .. }) if subject == retained)
    );
    let new_endpoint = AcmeEffect {
        endpoint: digest("substitute-endpoint"),
        ..*notification
    };
    assert!(matches!(
        resumed.begin_acme_effect(4, &new_endpoint, Time(12)),
        Err(HistoryError::Conflict)
    ));
}

fn verify_acme_finalization(
    store: FakeStore,
    mut resumed: History<FakeStore>,
    finalize: &AcmeEffect<'_>,
) {
    let extended = Approval {
        valid_until: Time(25),
        ..finalize.approval.clone()
    };
    let replacement = AcmeEffect {
        approval: &extended,
        step: AcmeStep::Finalize,
        ..*finalize
    };
    assert!(matches!(
        resumed.begin_acme_effect(5, &replacement, Time(13)),
        Err(HistoryError::Ineligible)
    ));
    let Committed::Applied { subject, .. } =
        resumed.begin_acme_effect(5, finalize, Time(13)).unwrap()
    else {
        panic!("the first finalize must have the single permit");
    };
    drop(resumed);
    let mut resumed = History::open("fixture".into(), store).unwrap();
    assert_eq!(
        resumed
            .certificate_order(finalize.request)
            .unwrap()
            .unwrap()
            .acme_attempt(None),
        Some(subject)
    );
    assert!(
        matches!(resumed.begin_acme_effect(6, finalize, Time(25)), Ok(Committed::Replay { subject: replay, .. }) if replay == subject)
    );
}

#[test]
fn tracked_rotation_proposes_a_successor_and_fixed_consumers_keep_the_old_projection() {
    let mut runner = History::open("fixture".into(), FakeStore::default()).unwrap();
    let (owner, owner_run) = accept_owner(&mut runner, "http-owner");
    let first = release_projection(owner, "profile", "http-1");
    let mut second = first.clone();
    second.native =
        bigip_object::ObjectId::new("east-edge", "asm/policy", "/Common/profile-second");
    second.material = digest("http-2");
    let channel = Channel {
        name: "default".into(),
        owner,
        definition: first.definition,
        export: first.export.clone(),
        authority: "east-edge".into(),
    };
    let projections = [first, second];
    let mut current = None;
    for (index, projection) in projections.iter().enumerate() {
        let version = runner.version().unwrap();
        runner
            .reuse_shared(
                version,
                super::transition(40 + index),
                projection,
                &proof_for(projection),
                100,
            )
            .unwrap();
        let version = runner.version().unwrap();
        let result = runner
            .promote_channel(
                version,
                super::transition(42 + index),
                &Promotion {
                    channel: channel.clone(),
                    owner_run,
                    expected_version: current,
                    projection: projection.identity().unwrap(),
                    changed_fields: ["header-policy".into()].into(),
                    approval: digest("reviewed-owner-release"),
                },
                Time(100),
            )
            .unwrap();
        let Committed::Applied { version, .. } = result else {
            panic!("fresh promotion");
        };
        current = Some(version);
    }
    let installed = projections[0].identity().unwrap();
    let proposed = projections[1].identity().unwrap();
    assert_eq!(
        runner
            .plan_rotation(&ConsumerPin::Fixed(installed), Time(100))
            .unwrap(),
        Decision::Fixed(installed)
    );
    let tracked = |fields: &[&str]| ConsumerPin::Tracked {
        channel: channel.clone(),
        installed,
        installed_channel_version: 3,
        allowed_fields: fields.iter().map(|field| (*field).into()).collect(),
        valid_until: Time(130),
    };
    assert_eq!(
        runner
            .plan_rotation(&tracked(&["header-policy"]), Time(100))
            .unwrap(),
        Decision::Successor {
            installed,
            proposed,
            channel_version: 5
        }
    );
    assert_eq!(
        runner.plan_rotation(&tracked(&[]), Time(100)).unwrap(),
        Decision::NeedsApproval(proposed)
    );
    assert!(runner.shared_release(installed).unwrap().is_some());
}
