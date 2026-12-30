// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reconcile configured and independently served certificate evidence for a fleet rollout.

use std::collections::{HashMap, HashSet};

use bigip_conf_tree::value::ObjectPath;

use crate::files::Digest;

/// How a listener selects a certificate. Dynamic selectors name the reviewed object.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Selector {
    /// The listener selects a profile using the requested SNI.
    Sni,
    /// The listener uses its default profile in the absence of SNI.
    DefaultProfile,
    /// A reviewed iRule selects the certificate.
    IRule(ObjectPath),
    /// A reviewed LTM policy selects the certificate.
    LtmPolicy(ObjectPath),
}

/// A certificate-selection path on one physical member.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ServingPath {
    /// The site-scoped physical member identity, independent of any shared VIP.
    pub member: String,
    pub listener: ObjectPath,
    pub selector: Selector,
    /// The exact SNI used to exercise this path, if any.
    pub server_name: Option<String>,
}

/// The leaf identity from an issued certificate, profile readback or handshake.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LeafIdentity {
    /// The normalised hexadecimal serial, without a prefix or redundant leading zeros.
    pub serial: String,
    pub sha256: Digest,
}

/// The reviewed selection and trust name for one serving path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequiredSelection {
    pub path: ServingPath,
    /// Digest of the reviewed selector and its selection inputs, independent of the leaf.
    pub selector_digest: Digest,
    /// The name the probe must verify, including when it sends no SNI.
    pub verification_name: String,
    /// Revision of the trust policy the probe must apply.
    pub trust_revision: Digest,
}

/// The scope and timing of one issued generation. Times are Unix seconds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rollout {
    pub generation: String,
    /// Revision of the reviewed selector inventory, independent of the leaf change.
    pub scope_revision: Digest,
    pub expected_leaf: LeafIdentity,
    /// The latest of the order observation, installs and leaf validity start.
    pub evidence_not_before: u64,
    pub leaf_expires_at: u64,
    pub max_evidence_age: u64,
    pub required: Vec<RequiredSelection>,
}

/// Independent device readback of the configuration for a serving path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfiguredSelection {
    pub path: ServingPath,
    pub observed_at: u64,
    pub selector_digest: Option<Digest>,
    pub leaf: Option<LeafIdentity>,
}

/// A fresh, scoped configuration inventory gathered after issuance and install.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfiguredInventory {
    pub scope_revision: Digest,
    pub complete: bool,
    pub selections: Vec<ConfiguredSelection>,
}

/// An independent observation from a connection over the named path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HandshakeProof {
    pub generation: String,
    pub scope_revision: Digest,
    pub path: ServingPath,
    /// Physical member independently attributed by the observer.
    pub serving_member: Option<String>,
    pub observed_at: u64,
    /// The probe observed a fresh handshake that supplied its peer certificate.
    pub fresh_handshake: bool,
    pub leaf: Option<LeafIdentity>,
    /// The observed revision of the selector and selection inputs exercised by the probe.
    pub selector_digest: Option<Digest>,
    pub chain_verified: bool,
    /// Revision of the trust policy actually used by the probe.
    pub trust_revision: Option<Digest>,
    /// The reference name actually verified by the probe.
    pub verified_name: Option<String>,
}

/// A fleet-level reason to withhold completion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ScopeHold {
    EmptyScope,
    InvalidScope,
    OutsideValidity,
    IncompleteInventory,
    ScopeRevisionChanged,
    UnexpectedSelection,
}

/// The result for a single required selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum SelectionStatus {
    AbsentConfiguration,
    AmbiguousConfiguration,
    StaleConfiguration,
    UnverifiedSelector,
    ChangedSelector,
    UnknownConfiguredLeaf,
    WrongConfiguredLeaf,
    MissingHandshake,
    UnboundHandshake,
    StaleHandshake,
    AmbiguousHandshake,
    HandshakeNotFresh,
    UnverifiedMember,
    UnverifiedTrust,
    UnknownServedLeaf,
    WrongServedLeaf,
    Verified,
}

/// The verification outcome for one path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelectionVerification {
    pub path: ServingPath,
    pub status: SelectionStatus,
}

/// Results in the order of the reviewed scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolloutVerification {
    pub generation: String,
    pub reviewed_scope_revision: Digest,
    pub observed_scope_revision: Digest,
    /// The evaluation time, in Unix seconds.
    pub evaluated_at: u64,
    pub scope_holds: Vec<ScopeHold>,
    pub selections: Vec<SelectionVerification>,
}

impl RolloutVerification {
    /// Every required path is verified and the exact fleet scope remains covered.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.scope_holds.is_empty()
            && !self.selections.is_empty()
            && self
                .selections
                .iter()
                .all(|selection| selection.status == SelectionStatus::Verified)
    }
}

/// Check the current scoped configuration and individual handshake proofs.
///
/// Only receipts for the approved generation and inventory revision can count.
/// When more than one eligible proof remains for a path, require an unambiguous
/// new observation. The caller owns receipt storage and the original order.
#[must_use]
pub fn verify_rollout(
    rollout: &Rollout,
    inventory: &ConfiguredInventory,
    proofs: &[HandshakeProof],
    now: u64,
) -> RolloutVerification {
    let mut scope_holds = Vec::new();
    if rollout.required.is_empty() {
        scope_holds.push(ScopeHold::EmptyScope);
    }
    let required_paths: HashSet<_> = rollout.required.iter().map(|r| &r.path).collect();
    if required_paths.len() != rollout.required.len()
        || rollout.generation.trim().is_empty()
        || rollout.expected_leaf.serial.is_empty()
        || !rollout
            .expected_leaf
            .serial
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
        || rollout.required.iter().any(|required| {
            let path = &required.path;
            path.member.trim().is_empty()
                || required.verification_name.trim().is_empty()
                || match path.selector {
                    Selector::Sni => path.server_name.as_deref().is_none_or(str::is_empty),
                    Selector::DefaultProfile => path.server_name.is_some(),
                    _ => path.server_name.as_deref().is_some_and(str::is_empty),
                }
        })
    {
        scope_holds.push(ScopeHold::InvalidScope);
    }
    if now < rollout.evidence_not_before || now >= rollout.leaf_expires_at {
        scope_holds.push(ScopeHold::OutsideValidity);
    }
    if !inventory.complete {
        scope_holds.push(ScopeHold::IncompleteInventory);
    }
    if inventory.scope_revision != rollout.scope_revision {
        scope_holds.push(ScopeHold::ScopeRevisionChanged);
    }
    let mut configured = HashMap::<_, Vec<_>>::new();
    for row in &inventory.selections {
        configured.entry(&row.path).or_default().push(row);
    }
    if configured.keys().any(|path| !required_paths.contains(path)) {
        scope_holds.push(ScopeHold::UnexpectedSelection);
    }
    let mut handshakes = HashMap::<_, Vec<_>>::new();
    for proof in proofs {
        handshakes.entry(&proof.path).or_default().push(proof);
    }
    let start = rollout
        .evidence_not_before
        .max(now.saturating_sub(rollout.max_evidence_age));
    let selections = rollout
        .required
        .iter()
        .map(|required| {
            let path = &required.path;
            let config = configured.get(path).map_or(&[][..], Vec::as_slice);
            let proofs = handshakes.get(path).map_or(&[][..], Vec::as_slice);
            let status = match config {
                [] => SelectionStatus::AbsentConfiguration,
                [row] if !(start..=now).contains(&row.observed_at) => {
                    SelectionStatus::StaleConfiguration
                }
                [row] if row.selector_digest.is_none() => SelectionStatus::UnverifiedSelector,
                [row] if row.selector_digest.as_ref() != Some(&required.selector_digest) => {
                    SelectionStatus::ChangedSelector
                }
                [row] if row.leaf.is_none() => SelectionStatus::UnknownConfiguredLeaf,
                [row] if row.leaf.as_ref() != Some(&rollout.expected_leaf) => {
                    SelectionStatus::WrongConfiguredLeaf
                }
                [_] => verify_handshake(rollout, required, proofs, start..=now),
                _ => SelectionStatus::AmbiguousConfiguration,
            };
            SelectionVerification {
                path: path.clone(),
                status,
            }
        })
        .collect();
    RolloutVerification {
        generation: rollout.generation.clone(),
        reviewed_scope_revision: rollout.scope_revision.clone(),
        observed_scope_revision: inventory.scope_revision.clone(),
        evaluated_at: now,
        scope_holds,
        selections,
    }
}

fn verify_handshake(
    rollout: &Rollout,
    required: &RequiredSelection,
    proofs: &[&HandshakeProof],
    window: std::ops::RangeInclusive<u64>,
) -> SelectionStatus {
    if proofs.is_empty() {
        return SelectionStatus::MissingHandshake;
    }
    let mut bound = proofs
        .iter()
        .copied()
        .filter(|proof| {
            proof.generation == rollout.generation && proof.scope_revision == rollout.scope_revision
        })
        .peekable();
    if bound.peek().is_none() {
        return SelectionStatus::UnboundHandshake;
    }
    let mut current = bound.filter(|proof| window.contains(&proof.observed_at));
    let Some(proof) = current.next() else {
        return SelectionStatus::StaleHandshake;
    };
    if current.next().is_some() {
        return SelectionStatus::AmbiguousHandshake;
    }
    if !proof.fresh_handshake {
        return SelectionStatus::HandshakeNotFresh;
    }
    if proof.serving_member.as_ref() != Some(&proof.path.member) {
        return SelectionStatus::UnverifiedMember;
    }
    if proof.selector_digest.is_none() {
        return SelectionStatus::UnverifiedSelector;
    }
    if proof.selector_digest.as_ref() != Some(&required.selector_digest) {
        return SelectionStatus::ChangedSelector;
    }
    if !proof.chain_verified
        || proof.trust_revision.as_ref() != Some(&required.trust_revision)
        || proof.verified_name.as_ref() != Some(&required.verification_name)
    {
        return SelectionStatus::UnverifiedTrust;
    }
    match &proof.leaf {
        Some(leaf) if leaf == &rollout.expected_leaf => SelectionStatus::Verified,
        Some(_) => SelectionStatus::WrongServedLeaf,
        None => SelectionStatus::UnknownServedLeaf,
    }
}
