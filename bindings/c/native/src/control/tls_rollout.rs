// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed fleet TLS rollout verification through the C ABI.

use std::ffi::{CString, c_char};

use bigip_conf_tree::value::ObjectPath;
use bigip_control::{
    files::Digest,
    tls::rollout::{
        ConfiguredInventory, ConfiguredSelection, HandshakeProof, LeafIdentity, RequiredSelection,
        Rollout, RolloutVerification, ScopeHold, SelectionStatus, Selector, ServingPath,
        verify_rollout,
    },
};

use crate::ffi::{Out, array};

use super::{
    error::{ErrorOut, Outcome, borrowed, invalid, status, text},
    value::{optional, text_in},
};

const SNI: u32 = 1;
const DEFAULT_PROFILE: u32 = 2;
const IRULE: u32 = 3;
const LTM_POLICY: u32 = 4;

#[repr(C)]
pub struct PathRecord {
    member: *const c_char,
    listener: *const c_char,
    selector: u32,
    selector_object: *const c_char,
    server_name: *const c_char,
}

impl PathRecord {
    pub(super) unsafe fn read(&self) -> Outcome<ServingPath> {
        // SAFETY: the caller keeps the record's strings readable for verification.
        unsafe {
            let selector = match self.selector {
                SNI if self.selector_object.is_null() => Selector::Sni,
                DEFAULT_PROFILE if self.selector_object.is_null() => Selector::DefaultProfile,
                IRULE => Selector::IRule(path_in(text_in(self.selector_object, "iRule path")?)?),
                LTM_POLICY => {
                    Selector::LtmPolicy(path_in(text_in(self.selector_object, "policy path")?)?)
                }
                _ => return Err(invalid("invalid TLS selector kind or object")),
            };
            Ok(ServingPath {
                member: text_in(self.member, "physical member")?.to_owned(),
                listener: path_in(text_in(self.listener, "listener path")?)?,
                selector,
                server_name: optional(self.server_name, "server name")?.map(str::to_owned),
            })
        }
    }
}

fn path_in(value: &str) -> Outcome<ObjectPath> {
    ObjectPath::parse_qualified(value).map_err(|error| invalid(error.to_string()))
}

pub(super) fn digest_in(value: &str, field: &str) -> Outcome<Digest> {
    Digest::from_hex(value).map_err(|_| invalid(format!("{field} must be a SHA-256 digest")))
}

#[repr(C)]
pub struct LeafRecord {
    pub(super) serial: *const c_char,
    pub(super) sha256: *const c_char,
}

impl LeafRecord {
    unsafe fn read(&self) -> Outcome<LeafIdentity> {
        // SAFETY: the caller supplies readable leaf fields.
        unsafe {
            Ok(LeafIdentity {
                serial: text_in(self.serial, "certificate serial")?.to_owned(),
                sha256: digest_in(
                    text_in(self.sha256, "leaf fingerprint")?,
                    "leaf fingerprint",
                )?,
            })
        }
    }
}

#[repr(C)]
pub struct RequiredRecord {
    path: PathRecord,
    selector_digest: *const c_char,
    verification_name: *const c_char,
    trust_revision: *const c_char,
}

impl RequiredRecord {
    unsafe fn read(&self) -> Outcome<RequiredSelection> {
        // SAFETY: the caller supplies a readable record.
        unsafe {
            Ok(RequiredSelection {
                path: self.path.read()?,
                selector_digest: digest_in(
                    text_in(self.selector_digest, "selector digest")?,
                    "selector digest",
                )?,
                verification_name: text_in(self.verification_name, "verification name")?.to_owned(),
                trust_revision: digest_in(
                    text_in(self.trust_revision, "trust revision")?,
                    "trust revision",
                )?,
            })
        }
    }
}

#[repr(C)]
pub struct Request {
    generation: *const c_char,
    scope_revision: *const c_char,
    expected_leaf: LeafRecord,
    evidence_not_before: u64,
    leaf_expires_at: u64,
    max_evidence_age: u64,
    required: *const RequiredRecord,
    required_count: usize,
}

impl Request {
    pub(super) unsafe fn read(&self) -> Outcome<Rollout> {
        // SAFETY: the caller supplies the array, nested records and strings.
        unsafe {
            let required = array(
                self.required,
                self.required_count,
                "invalid required selections",
            )
            .map_err(|error| invalid(error.to_string()))?;
            Ok(Rollout {
                generation: text_in(self.generation, "generation")?.to_owned(),
                scope_revision: digest_in(
                    text_in(self.scope_revision, "reviewed scope revision")?,
                    "reviewed scope revision",
                )?,
                expected_leaf: self.expected_leaf.read()?,
                evidence_not_before: self.evidence_not_before,
                leaf_expires_at: self.leaf_expires_at,
                max_evidence_age: self.max_evidence_age,
                required: required
                    .iter()
                    .map(|row| row.read())
                    .collect::<Outcome<_>>()?,
            })
        }
    }
}

#[repr(C)]
pub struct ConfiguredRecord {
    path: PathRecord,
    observed_at: u64,
    selector_digest: *const c_char,
    leaf: *const LeafRecord,
}

impl ConfiguredRecord {
    unsafe fn read(&self) -> Outcome<ConfiguredSelection> {
        // SAFETY: the caller supplies a readable record and any referenced leaf.
        unsafe {
            Ok(ConfiguredSelection {
                path: self.path.read()?,
                observed_at: self.observed_at,
                selector_digest: optional(self.selector_digest, "selector digest")?
                    .map(|value| digest_in(value, "selector digest"))
                    .transpose()?,
                leaf: self.leaf.as_ref().map(|leaf| leaf.read()).transpose()?,
            })
        }
    }
}

#[repr(C)]
pub struct Inventory {
    scope_revision: *const c_char,
    complete: bool,
    selections: *const ConfiguredRecord,
    selection_count: usize,
}

impl Inventory {
    unsafe fn read(&self) -> Outcome<ConfiguredInventory> {
        // SAFETY: the caller supplies the array, nested records and strings.
        unsafe {
            let selections = array(
                self.selections,
                self.selection_count,
                "invalid configured selections",
            )
            .map_err(|error| invalid(error.to_string()))?;
            Ok(ConfiguredInventory {
                scope_revision: digest_in(
                    text_in(self.scope_revision, "observed scope revision")?,
                    "observed scope revision",
                )?,
                complete: self.complete,
                selections: selections
                    .iter()
                    .map(|row| row.read())
                    .collect::<Outcome<_>>()?,
            })
        }
    }
}

#[repr(C)]
pub struct HandshakeRecord {
    pub(super) generation: *const c_char,
    pub(super) scope_revision: *const c_char,
    pub(super) path: PathRecord,
    pub(super) serving_member: *const c_char,
    pub(super) observed_at: u64,
    pub(super) fresh_handshake: bool,
    pub(super) leaf: *const LeafRecord,
    pub(super) selector_digest: *const c_char,
    pub(super) chain_verified: bool,
    pub(super) trust_revision: *const c_char,
    pub(super) verified_name: *const c_char,
}

impl HandshakeRecord {
    unsafe fn read(&self) -> Outcome<HandshakeProof> {
        // SAFETY: the caller supplies a readable record and any referenced leaf.
        unsafe {
            Ok(HandshakeProof {
                generation: text_in(self.generation, "handshake generation")?.to_owned(),
                scope_revision: digest_in(
                    text_in(self.scope_revision, "handshake scope revision")?,
                    "handshake scope revision",
                )?,
                path: self.path.read()?,
                serving_member: optional(self.serving_member, "serving member")?.map(str::to_owned),
                observed_at: self.observed_at,
                fresh_handshake: self.fresh_handshake,
                leaf: self.leaf.as_ref().map(|leaf| leaf.read()).transpose()?,
                selector_digest: optional(self.selector_digest, "selector digest")?
                    .map(|value| digest_in(value, "selector digest"))
                    .transpose()?,
                chain_verified: self.chain_verified,
                trust_revision: optional(self.trust_revision, "trust revision")?
                    .map(|value| digest_in(value, "trust revision"))
                    .transpose()?,
                verified_name: optional(self.verified_name, "verified name")?.map(str::to_owned),
            })
        }
    }
}

pub(super) struct OwnedPath {
    member: CString,
    listener: CString,
    selector: u32,
    selector_object: Option<CString>,
    server_name: Option<CString>,
}

impl From<ServingPath> for OwnedPath {
    fn from(path: ServingPath) -> Self {
        let (selector, selector_object) = match path.selector {
            Selector::Sni => (SNI, None),
            Selector::DefaultProfile => (DEFAULT_PROFILE, None),
            Selector::IRule(object) => (IRULE, Some(text(&object.to_string()))),
            Selector::LtmPolicy(object) => (LTM_POLICY, Some(text(&object.to_string()))),
        };
        Self {
            member: text(&path.member),
            listener: text(&path.listener.to_string()),
            selector,
            selector_object,
            server_name: path.server_name.as_deref().map(text),
        }
    }
}

impl OwnedPath {
    pub(super) fn record(&self) -> PathRecord {
        PathRecord {
            member: self.member.as_ptr(),
            listener: self.listener.as_ptr(),
            selector: self.selector,
            selector_object: borrowed(self.selector_object.as_ref()),
            server_name: borrowed(self.server_name.as_ref()),
        }
    }
}

struct Selection {
    path: OwnedPath,
    status: u32,
}

pub struct Report {
    generation: CString,
    reviewed_scope_revision: CString,
    observed_scope_revision: CString,
    evaluated_at: u64,
    complete: bool,
    holds: Vec<u32>,
    selections: Vec<Selection>,
}

impl From<RolloutVerification> for Report {
    fn from(report: RolloutVerification) -> Self {
        Self {
            complete: report.complete(),
            generation: text(&report.generation),
            reviewed_scope_revision: text(report.reviewed_scope_revision.as_str()),
            observed_scope_revision: text(report.observed_scope_revision.as_str()),
            evaluated_at: report.evaluated_at,
            holds: report.scope_holds.into_iter().map(hold_code).collect(),
            selections: report
                .selections
                .into_iter()
                .map(|row| Selection {
                    path: row.path.into(),
                    status: selection_code(row.status),
                })
                .collect(),
        }
    }
}

fn hold_code(hold: ScopeHold) -> u32 {
    match hold {
        ScopeHold::EmptyScope => 1,
        ScopeHold::InvalidScope => 2,
        ScopeHold::OutsideValidity => 3,
        ScopeHold::IncompleteInventory => 4,
        ScopeHold::ScopeRevisionChanged => 5,
        ScopeHold::UnexpectedSelection => 6,
        _ => 0,
    }
}

fn selection_code(status: SelectionStatus) -> u32 {
    match status {
        SelectionStatus::AbsentConfiguration => 1,
        SelectionStatus::AmbiguousConfiguration => 2,
        SelectionStatus::StaleConfiguration => 3,
        SelectionStatus::UnverifiedSelector => 4,
        SelectionStatus::ChangedSelector => 5,
        SelectionStatus::UnknownConfiguredLeaf => 6,
        SelectionStatus::WrongConfiguredLeaf => 7,
        SelectionStatus::MissingHandshake => 8,
        SelectionStatus::UnboundHandshake => 9,
        SelectionStatus::StaleHandshake => 10,
        SelectionStatus::AmbiguousHandshake => 11,
        SelectionStatus::HandshakeNotFresh => 12,
        SelectionStatus::UnverifiedMember => 13,
        SelectionStatus::UnverifiedTrust => 14,
        SelectionStatus::UnknownServedLeaf => 15,
        SelectionStatus::WrongServedLeaf => 16,
        SelectionStatus::Verified => 17,
        _ => 0,
    }
}

/// # Safety
/// All non-null input arrays and their nested values stay readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_verify_rollout(
    request: Option<&Request>,
    inventory: Option<&Inventory>,
    proofs: *const HandshakeRecord,
    proof_count: usize,
    now: u64,
    out: Out<'_, Option<Box<Report>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let request = request.ok_or_else(|| invalid("missing TLS rollout request"))?;
        let inventory = inventory.ok_or_else(|| invalid("missing TLS configuration inventory"))?;
        // SAFETY: the caller supplies readable records, arrays and their nested inputs.
        let (request, inventory, proofs) = unsafe {
            let proofs = array(proofs, proof_count, "invalid TLS handshake proofs")
                .map_err(|error| invalid(error.to_string()))?;
            (
                request.read()?,
                inventory.read()?,
                proofs
                    .iter()
                    .map(|row| row.read())
                    .collect::<Outcome<Vec<_>>>()?,
            )
        };
        Ok(verify_rollout(&request, &inventory, &proofs, now).into())
    })
}

#[repr(C)]
pub struct Summary {
    generation: *const c_char,
    reviewed_scope_revision: *const c_char,
    observed_scope_revision: *const c_char,
    evaluated_at: u64,
    complete: bool,
}

#[repr(C)]
pub struct SelectionRecord {
    path: PathRecord,
    status: u32,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_rollout_free(_: Option<Box<Report>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_rollout_get_summary(
    report: Option<&Report>,
    out: Out<'_, Summary>,
) -> bool {
    let (Some(report), Some(out)) = (report, out) else {
        return false;
    };
    out.write(Summary {
        generation: report.generation.as_ptr(),
        reviewed_scope_revision: report.reviewed_scope_revision.as_ptr(),
        observed_scope_revision: report.observed_scope_revision.as_ptr(),
        evaluated_at: report.evaluated_at,
        complete: report.complete,
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_rollout_hold_count(report: Option<&Report>) -> usize {
    report.map_or(0, |report| report.holds.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_rollout_hold_at(report: Option<&Report>, index: usize) -> u32 {
    report
        .and_then(|report| report.holds.get(index))
        .copied()
        .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_rollout_selection_count(report: Option<&Report>) -> usize {
    report.map_or(0, |report| report.selections.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_rollout_selection_at(
    report: Option<&Report>,
    index: usize,
    out: Out<'_, SelectionRecord>,
) -> bool {
    let (Some(row), Some(out)) = (report.and_then(|report| report.selections.get(index)), out)
    else {
        return false;
    };
    out.write(SelectionRecord {
        path: row.path.record(),
        status: row.status,
    });
    true
}
