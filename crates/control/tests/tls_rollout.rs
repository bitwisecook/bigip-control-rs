// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_conf_tree::value::ObjectPath;
use bigip_control::files::Digest;
use bigip_control::tls::rollout::{
    ConfiguredInventory, ConfiguredSelection, HandshakeProof, LeafIdentity, RequiredSelection,
    Rollout, ScopeHold, SelectionStatus, Selector, ServingPath, verify_rollout,
};
use serde::Deserialize;

const RECORDS: [&str; 2] = [
    include_str!("../../../fixtures/tls/fleet-renewal-evidence.json"),
    include_str!("../../../fixtures/tls/fleet-default-sni-evidence.json"),
];
const NAME: &str = "checkout.fixture.example";

#[derive(Deserialize)]
struct Evidence {
    replacement_serial: String,
    one_recovered_order: bool,
    initial_selectors: Vec<RecordedPath>,
    independent_chain_and_hostname_checks: usize,
    held: Stage,
    verified: Stage,
}

#[derive(Deserialize)]
struct Stage {
    complete: bool,
    coverage: Coverage,
    proofs: Vec<RecordedProof>,
}

#[derive(Deserialize)]
struct Coverage {
    inventory_revision: String,
    missing: Vec<RecordedPath>,
    mismatched: Vec<RecordedPath>,
}

#[derive(Deserialize)]
struct RecordedPath {
    device_id: String,
    virtual_server: String,
    selector: String,
}

impl RecordedPath {
    fn path(&self) -> ServingPath {
        let selector = match self.selector.as_str() {
            "sni" => Selector::Sni,
            "no-sni" => Selector::DefaultProfile,
            "irule" => Selector::IRule(ObjectPath::parse_qualified("/Common/fixture").unwrap()),
            other => panic!("unexpected evidence selector {other}"),
        };
        ServingPath {
            member: self.device_id.clone(),
            listener: ObjectPath::parse_qualified(&self.virtual_server).unwrap(),
            server_name: (selector != Selector::DefaultProfile).then(|| NAME.into()),
            selector,
        }
    }
}

#[derive(Deserialize)]
struct RecordedProof {
    selector: RecordedPath,
    configured_serial: String,
    served_serial: String,
    observed_at: u64,
}

fn leaf(serial: &str) -> LeafIdentity {
    // The published record carries serials. Digest and trust-name inputs here are fixture values.
    LeafIdentity {
        serial: serial.into(),
        sha256: Digest::of(serial.as_bytes()),
    }
}

fn rollout(evidence: &Evidence) -> Rollout {
    Rollout {
        generation: evidence.replacement_serial.clone(),
        scope_revision: scope(&evidence.held),
        expected_leaf: leaf(&evidence.replacement_serial),
        evidence_not_before: evidence
            .held
            .proofs
            .iter()
            .map(|row| row.observed_at)
            .min()
            .unwrap(),
        leaf_expires_at: evidence
            .verified
            .proofs
            .iter()
            .map(|row| row.observed_at)
            .max()
            .unwrap()
            + 1,
        max_evidence_age: 120,
        required: evidence
            .initial_selectors
            .iter()
            .map(|target| {
                let path = target.path();
                RequiredSelection {
                    path,
                    selector_digest: Digest::of(target.selector.as_bytes()),
                    verification_name: NAME.into(),
                    trust_revision: Digest::of(b"fixture trust policy"),
                }
            })
            .collect(),
    }
}

fn scope(stage: &Stage) -> Digest {
    Digest::from_hex(
        stage
            .coverage
            .inventory_revision
            .strip_prefix("scope-v1:")
            .unwrap(),
    )
    .unwrap()
}

fn stage_input(
    rollout: &Rollout,
    stage: &Stage,
) -> (ConfiguredInventory, Vec<HandshakeProof>, u64) {
    let now = stage
        .proofs
        .iter()
        .map(|row| row.observed_at)
        .max()
        .unwrap();
    let inventory = ConfiguredInventory {
        scope_revision: scope(stage),
        complete: true,
        selections: stage
            .proofs
            .iter()
            .map(|row| {
                let path = row.selector.path();
                ConfiguredSelection {
                    selector_digest: Some(Digest::of(row.selector.selector.as_bytes())),
                    path,
                    leaf: Some(leaf(&row.configured_serial)),
                    observed_at: row.observed_at,
                }
            })
            .collect(),
    };
    let proofs = stage
        .proofs
        .iter()
        .map(|row| HandshakeProof {
            generation: rollout.generation.clone(),
            scope_revision: scope(stage),
            path: row.selector.path(),
            serving_member: Some(row.selector.device_id.clone()),
            observed_at: row.observed_at,
            fresh_handshake: true,
            leaf: Some(leaf(&row.served_serial)),
            chain_verified: true,
            trust_revision: Some(Digest::of(b"fixture trust policy")),
            selector_digest: Some(Digest::of(row.selector.selector.as_bytes())),
            verified_name: Some(NAME.into()),
        })
        .collect();
    (inventory, proofs, now)
}

fn status(
    report: &bigip_control::tls::rollout::RolloutVerification,
    path: &ServingPath,
) -> SelectionStatus {
    report
        .selections
        .iter()
        .find(|r| &r.path == path)
        .unwrap()
        .status
}

#[test]
fn offsite_serial_evidence_holds_then_verifies_the_same_scope() {
    for record in RECORDS {
        let evidence: Evidence = serde_json::from_str(record).unwrap();
        assert!(evidence.one_recovered_order);
        assert_eq!(
            evidence.independent_chain_and_hostname_checks,
            evidence.initial_selectors.len()
        );
        let rollout = rollout(&evidence);
        assert_eq!(scope(&evidence.held), scope(&evidence.verified));
        for stage in [&evidence.held, &evidence.verified] {
            let (inventory, proofs, now) = stage_input(&rollout, stage);
            let result = verify_rollout(&rollout, &inventory, &proofs, now);
            assert!(result.scope_holds.is_empty());
            assert_eq!(result.generation, rollout.generation);
            assert_eq!(result.reviewed_scope_revision, scope(stage));
            assert_eq!(result.observed_scope_revision, scope(stage));
            assert_eq!(result.evaluated_at, now);
            assert_eq!(result.complete(), stage.complete);
            assert_eq!(result.selections.len(), evidence.initial_selectors.len());
            assert!(stage.coverage.missing.is_empty());
            for selection in result.selections {
                let path = selection.path;
                let status = selection.status;
                let mismatch = stage
                    .coverage
                    .mismatched
                    .iter()
                    .any(|row| row.path() == path);
                assert_eq!(
                    status,
                    if mismatch {
                        assert_eq!(path.member, "lab2");
                        assert!(matches!(path.selector, Selector::IRule(_)));
                        SelectionStatus::WrongServedLeaf
                    } else {
                        SelectionStatus::Verified
                    }
                );
            }
        }
    }
}

#[test]
fn holds_ambiguous_stale_foreign_and_untrusted_handshakes() {
    let evidence: Evidence = serde_json::from_str(RECORDS[1]).unwrap();
    let rollout = rollout(&evidence);
    let (inventory, proofs, now) = stage_input(&rollout, &evidence.verified);
    let path = proofs[0].path.clone();
    let state = |proofs: &[HandshakeProof]| {
        status(&verify_rollout(&rollout, &inventory, proofs, now), &path)
    };
    assert_eq!(state(&proofs), SelectionStatus::Verified);
    assert_eq!(state(&proofs[1..]), SelectionStatus::MissingHandshake);
    let mut altered = proofs.clone();
    altered.push(proofs[0].clone());
    assert_eq!(state(&altered), SelectionStatus::AmbiguousHandshake);
    altered.last_mut().unwrap().generation = "old generation".into();
    assert_eq!(state(&altered), SelectionStatus::Verified);
    altered.pop();
    altered[0].generation = "old generation".into();
    assert_eq!(state(&altered), SelectionStatus::UnboundHandshake);
    altered[0].generation.clone_from(&rollout.generation);
    altered[0].scope_revision = Digest::of(b"foreign inventory");
    assert_eq!(state(&altered), SelectionStatus::UnboundHandshake);
    altered[0]
        .scope_revision
        .clone_from(&rollout.scope_revision);
    altered[0].observed_at = rollout.evidence_not_before - 1;
    assert_eq!(state(&altered), SelectionStatus::StaleHandshake);
    altered[0].observed_at = now + 1;
    assert_eq!(state(&altered), SelectionStatus::StaleHandshake);
    altered[0].observed_at = now;
    altered[0].fresh_handshake = false;
    assert_eq!(state(&altered), SelectionStatus::HandshakeNotFresh);
    altered[0].fresh_handshake = true;
    altered[0].serving_member = Some("different physical member".into());
    assert_eq!(state(&altered), SelectionStatus::UnverifiedMember);
    altered[0].serving_member = Some(path.member.clone());
    altered[0].selector_digest = Some(Digest::of(b"changed iRule at the probe"));
    assert_eq!(state(&altered), SelectionStatus::ChangedSelector);
    altered[0]
        .selector_digest
        .clone_from(&proofs[0].selector_digest);
    altered[0].verified_name = None;
    assert_eq!(state(&altered), SelectionStatus::UnverifiedTrust);
    altered[0].verified_name = Some(NAME.into());
    altered[0].chain_verified = false;
    assert_eq!(state(&altered), SelectionStatus::UnverifiedTrust);
    altered[0].chain_verified = true;
    altered[0].trust_revision = Some(Digest::of(b"different trust policy"));
    assert_eq!(state(&altered), SelectionStatus::UnverifiedTrust);
    altered[0]
        .trust_revision
        .clone_from(&proofs[0].trust_revision);
    altered[0].leaf.as_mut().unwrap().sha256 = Digest::of(b"other leaf, same serial");
    assert_eq!(state(&altered), SelectionStatus::WrongServedLeaf);
    altered[0].leaf = None;
    assert_eq!(state(&altered), SelectionStatus::UnknownServedLeaf);
}

#[test]
fn holds_configuration_drift_and_uncertain_scope() {
    let evidence: Evidence = serde_json::from_str(RECORDS[1]).unwrap();
    let rollout = rollout(&evidence);
    let (mut inventory, proofs, now) = stage_input(&rollout, &evidence.verified);
    let path = inventory.selections[0].path.clone();
    let baseline = inventory.selections[0].clone();
    let check = |inventory: &ConfiguredInventory| verify_rollout(&rollout, inventory, &proofs, now);
    inventory.selections[0].selector_digest = Some(Digest::of(b"changed iRule"));
    assert_eq!(
        status(&check(&inventory), &path),
        SelectionStatus::ChangedSelector
    );
    inventory.selections[0].selector_digest = None;
    assert_eq!(
        status(&check(&inventory), &path),
        SelectionStatus::UnverifiedSelector
    );
    inventory.selections[0] = baseline.clone();
    inventory.selections[0].observed_at = rollout.evidence_not_before - 1;
    assert_eq!(
        status(&check(&inventory), &path),
        SelectionStatus::StaleConfiguration
    );
    inventory.selections[0] = baseline.clone();
    inventory.selections[0].leaf = None;
    assert_eq!(
        status(&check(&inventory), &path),
        SelectionStatus::UnknownConfiguredLeaf
    );
    inventory.selections[0].leaf = Some(leaf("old"));
    assert_eq!(
        status(&check(&inventory), &path),
        SelectionStatus::WrongConfiguredLeaf
    );
    inventory.selections[0] = baseline.clone();
    inventory.selections.push(baseline.clone());
    assert_eq!(
        status(&check(&inventory), &path),
        SelectionStatus::AmbiguousConfiguration
    );
    inventory.selections.pop();
    inventory.selections.remove(0);
    assert_eq!(
        status(&check(&inventory), &path),
        SelectionStatus::AbsentConfiguration
    );
    inventory.selections.push(baseline.clone());
    let mut extra = baseline;
    extra.path.member = "other".into();
    inventory.selections.push(extra);
    assert!(
        check(&inventory)
            .scope_holds
            .contains(&ScopeHold::UnexpectedSelection)
    );
    inventory.selections.pop();
    inventory.complete = false;
    inventory.scope_revision = Digest::of(b"revised scope");
    let report = check(&inventory);
    assert!(!report.complete());
    assert_eq!(
        report.scope_holds,
        [
            ScopeHold::IncompleteInventory,
            ScopeHold::ScopeRevisionChanged
        ]
    );
    assert!(
        verify_rollout(&rollout, &inventory, &proofs, rollout.leaf_expires_at)
            .scope_holds
            .contains(&ScopeHold::OutsideValidity)
    );
}

#[test]
fn rejects_empty_duplicate_or_contradictory_approved_paths() {
    let evidence: Evidence = serde_json::from_str(RECORDS[1]).unwrap();
    let mut rollout = rollout(&evidence);
    let (inventory, proofs, now) = stage_input(&rollout, &evidence.verified);
    let default = rollout
        .required
        .iter()
        .find(|r| r.path.selector == Selector::DefaultProfile)
        .unwrap();
    let without_default: Vec<_> = proofs
        .iter()
        .filter(|proof| proof.path != default.path)
        .cloned()
        .collect();
    let report = verify_rollout(&rollout, &inventory, &without_default, now);
    assert!(!report.complete());
    assert_eq!(
        status(&report, &default.path),
        SelectionStatus::MissingHandshake
    );
    rollout.required.push(rollout.required[0].clone());
    assert!(
        verify_rollout(&rollout, &inventory, &proofs, now)
            .scope_holds
            .contains(&ScopeHold::InvalidScope)
    );
    rollout.required.pop();
    let default = rollout
        .required
        .iter_mut()
        .find(|r| r.path.selector == Selector::DefaultProfile)
        .unwrap();
    default.path.server_name = Some(NAME.into());
    assert!(
        verify_rollout(&rollout, &inventory, &proofs, now)
            .scope_holds
            .contains(&ScopeHold::InvalidScope)
    );
    rollout.required.clear();
    assert!(
        verify_rollout(&rollout, &inventory, &proofs, now)
            .scope_holds
            .contains(&ScopeHold::EmptyScope)
    );
}
