// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transfer typed fleet TLS rollout evidence to the native verifier.

use std::io;

use bigip_conf_tree::value::ObjectPath;
use bigip_control::{
    Class, Error, Problem,
    files::Digest,
    tls::{
        rollout::{
            ConfiguredInventory, ConfiguredSelection, HandshakeProof, LeafIdentity,
            RequiredSelection, Rollout, RolloutVerification, ScopeHold, SelectionStatus, Selector,
            ServingPath, verify_rollout,
        },
        serving::{self, Attribution},
    },
    transport::https::{CaCertificates, handshake::InspectionError},
};
use pyo3::{prelude::*, types::PyBytes};

use crate::{error::core, tls_handshake::endpoint_and_timeout, tls_inspection};

type Outcome<T> = Result<T, Error>;

fn invalid(message: impl Into<String>) -> Error {
    Problem::new(Class::Invalid, "bigip.python.tls-rollout.argument", message).into()
}

fn path_in(value: &str) -> Outcome<ObjectPath> {
    ObjectPath::parse_qualified(value).map_err(|e| invalid(e.to_string()))
}

fn digest_in(value: &str, field: &str) -> Outcome<Digest> {
    Digest::from_hex(value).map_err(|_| invalid(format!("{field} must be a SHA-256 digest")))
}

fn optional_digest(value: Option<&str>, field: &str) -> Outcome<Option<Digest>> {
    value.map(|value| digest_in(value, field)).transpose()
}

#[derive(FromPyObject)]
struct PathInput {
    member: String,
    listener: String,
    selector: String,
    selector_object: Option<String>,
    server_name: Option<String>,
}

impl PathInput {
    fn into_core(self) -> Outcome<ServingPath> {
        let selector = match (self.selector.as_str(), self.selector_object.as_deref()) {
            ("sni", None) => Selector::Sni,
            ("default-profile", None) => Selector::DefaultProfile,
            ("irule", Some(path)) => Selector::IRule(path_in(path)?),
            ("ltm-policy", Some(path)) => Selector::LtmPolicy(path_in(path)?),
            _ => return Err(invalid("invalid TLS selector kind or object")),
        };
        Ok(ServingPath {
            member: self.member,
            listener: path_in(&self.listener)?,
            selector,
            server_name: self.server_name,
        })
    }
}

#[derive(FromPyObject)]
struct LeafInput {
    serial: String,
    sha256: String,
}

impl LeafInput {
    fn into_core(self) -> Outcome<LeafIdentity> {
        Ok(LeafIdentity {
            serial: self.serial,
            sha256: digest_in(&self.sha256, "leaf fingerprint")?,
        })
    }
}

#[derive(FromPyObject)]
struct RequiredInput {
    path: PathInput,
    selector_digest: String,
    verification_name: String,
    trust_revision: String,
}

impl RequiredInput {
    fn into_core(self) -> Outcome<RequiredSelection> {
        Ok(RequiredSelection {
            path: self.path.into_core()?,
            selector_digest: digest_in(&self.selector_digest, "selector digest")?,
            verification_name: self.verification_name,
            trust_revision: digest_in(&self.trust_revision, "trust revision")?,
        })
    }
}

#[derive(FromPyObject)]
struct RolloutInput {
    generation: String,
    scope_revision: String,
    expected_leaf: LeafInput,
    evidence_not_before: u64,
    leaf_expires_at: u64,
    max_evidence_age: u64,
    required: Vec<RequiredInput>,
}

impl RolloutInput {
    fn into_core(self) -> Outcome<Rollout> {
        Ok(Rollout {
            generation: self.generation,
            scope_revision: digest_in(&self.scope_revision, "reviewed scope revision")?,
            expected_leaf: self.expected_leaf.into_core()?,
            evidence_not_before: self.evidence_not_before,
            leaf_expires_at: self.leaf_expires_at,
            max_evidence_age: self.max_evidence_age,
            required: self
                .required
                .into_iter()
                .map(RequiredInput::into_core)
                .collect::<Outcome<_>>()?,
        })
    }
}

#[derive(FromPyObject)]
struct ConfiguredInput {
    path: PathInput,
    observed_at: u64,
    selector_digest: Option<String>,
    leaf: Option<LeafInput>,
}

impl ConfiguredInput {
    fn into_core(self) -> Outcome<ConfiguredSelection> {
        Ok(ConfiguredSelection {
            path: self.path.into_core()?,
            observed_at: self.observed_at,
            selector_digest: optional_digest(self.selector_digest.as_deref(), "selector digest")?,
            leaf: self.leaf.map(LeafInput::into_core).transpose()?,
        })
    }
}

#[derive(FromPyObject)]
struct InventoryInput {
    scope_revision: String,
    complete: bool,
    selections: Vec<ConfiguredInput>,
}

impl InventoryInput {
    fn into_core(self) -> Outcome<ConfiguredInventory> {
        Ok(ConfiguredInventory {
            scope_revision: digest_in(&self.scope_revision, "observed scope revision")?,
            complete: self.complete,
            selections: self
                .selections
                .into_iter()
                .map(ConfiguredInput::into_core)
                .collect::<Outcome<_>>()?,
        })
    }
}

#[derive(FromPyObject)]
struct HandshakeInput {
    generation: String,
    scope_revision: String,
    path: PathInput,
    observed_at: u64,
    fresh_handshake: bool,
    chain_verified: bool,
    leaf: Option<LeafInput>,
    selector_digest: Option<String>,
    serving_member: Option<String>,
    trust_revision: Option<String>,
    verified_name: Option<String>,
}

impl HandshakeInput {
    fn into_core(self) -> Outcome<HandshakeProof> {
        Ok(HandshakeProof {
            generation: self.generation,
            scope_revision: digest_in(&self.scope_revision, "handshake scope revision")?,
            path: self.path.into_core()?,
            serving_member: self.serving_member,
            observed_at: self.observed_at,
            fresh_handshake: self.fresh_handshake,
            leaf: self.leaf.map(LeafInput::into_core).transpose()?,
            selector_digest: optional_digest(self.selector_digest.as_deref(), "selector digest")?,
            chain_verified: self.chain_verified,
            trust_revision: optional_digest(self.trust_revision.as_deref(), "trust revision")?,
            verified_name: self.verified_name,
        })
    }
}

type PathRecord = (String, String, &'static str, Option<String>, Option<String>);
type SelectionRecord = (PathRecord, &'static str);
type ReportRecord = (
    String,
    String,
    String,
    u64,
    bool,
    Vec<&'static str>,
    Vec<SelectionRecord>,
);

fn path_out(path: ServingPath) -> PathRecord {
    let (selector, object) = match path.selector {
        Selector::Sni => ("sni", None),
        Selector::DefaultProfile => ("default-profile", None),
        Selector::IRule(object) => ("irule", Some(object.to_string())),
        Selector::LtmPolicy(object) => ("ltm-policy", Some(object.to_string())),
    };
    (
        path.member,
        path.listener.to_string(),
        selector,
        object,
        path.server_name,
    )
}

fn scope_hold(hold: ScopeHold) -> &'static str {
    match hold {
        ScopeHold::EmptyScope => "empty-scope",
        ScopeHold::InvalidScope => "invalid-scope",
        ScopeHold::OutsideValidity => "outside-validity",
        ScopeHold::IncompleteInventory => "incomplete-inventory",
        ScopeHold::ScopeRevisionChanged => "scope-revision-changed",
        ScopeHold::UnexpectedSelection => "unexpected-selection",
        _ => "unknown",
    }
}

fn selection_status(status: SelectionStatus) -> &'static str {
    match status {
        SelectionStatus::AbsentConfiguration => "absent-configuration",
        SelectionStatus::AmbiguousConfiguration => "ambiguous-configuration",
        SelectionStatus::StaleConfiguration => "stale-configuration",
        SelectionStatus::UnverifiedSelector => "unverified-selector",
        SelectionStatus::ChangedSelector => "changed-selector",
        SelectionStatus::UnknownConfiguredLeaf => "unknown-configured-leaf",
        SelectionStatus::WrongConfiguredLeaf => "wrong-configured-leaf",
        SelectionStatus::MissingHandshake => "missing-handshake",
        SelectionStatus::UnboundHandshake => "unbound-handshake",
        SelectionStatus::StaleHandshake => "stale-handshake",
        SelectionStatus::AmbiguousHandshake => "ambiguous-handshake",
        SelectionStatus::HandshakeNotFresh => "handshake-not-fresh",
        SelectionStatus::UnverifiedMember => "unverified-member",
        SelectionStatus::UnverifiedTrust => "unverified-trust",
        SelectionStatus::UnknownServedLeaf => "unknown-served-leaf",
        SelectionStatus::WrongServedLeaf => "wrong-served-leaf",
        SelectionStatus::Verified => "verified",
        _ => "unknown",
    }
}

fn report_out(report: RolloutVerification) -> ReportRecord {
    let complete = report.complete();
    (
        report.generation,
        report.reviewed_scope_revision.to_string(),
        report.observed_scope_revision.to_string(),
        report.evaluated_at,
        complete,
        report.scope_holds.into_iter().map(scope_hold).collect(),
        report
            .selections
            .into_iter()
            .map(|row| (path_out(row.path), selection_status(row.status)))
            .collect(),
    )
}

#[pyfunction]
fn verify_tls_rollout(
    py: Python<'_>,
    request: RolloutInput,
    inventory: InventoryInput,
    proofs: Vec<HandshakeInput>,
    now: u64,
) -> PyResult<ReportRecord> {
    core(
        py,
        py.detach(move || {
            let request = request.into_core()?;
            let inventory = inventory.into_core()?;
            let proofs = proofs
                .into_iter()
                .map(HandshakeInput::into_core)
                .collect::<Outcome<Vec<_>>>()?;
            Ok(report_out(verify_rollout(
                &request, &inventory, &proofs, now,
            )))
        }),
    )
}

type HandshakeRecord = (
    String,
    String,
    PathRecord,
    u64,
    bool,
    bool,
    Option<(String, String)>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

#[derive(FromPyObject)]
struct AttributionInput {
    member: Option<String>,
    selector_digest: Option<String>,
}

fn handshake_out(proof: HandshakeProof) -> HandshakeRecord {
    (
        proof.generation,
        proof.scope_revision.to_string(),
        path_out(proof.path),
        proof.observed_at,
        proof.fresh_handshake,
        proof.chain_verified,
        proof
            .leaf
            .map(|leaf| (leaf.serial, leaf.sha256.to_string())),
        proof.selector_digest.map(|digest| digest.to_string()),
        proof.serving_member,
        proof.trust_revision.map(|digest| digest.to_string()),
        proof.verified_name,
    )
}

#[pyfunction]
fn tls_serving_trust_revision(py: Python<'_>, ca_pem: &Bound<'_, PyBytes>) -> PyResult<String> {
    let pem = ca_pem.as_bytes();
    core(
        py,
        py.detach(|| {
            let roots = CaCertificates::from_pem(pem).map_err(|error| error.problem())?;
            Ok(serving::trust_revision(&roots).to_string())
        }),
    )
}

#[pyfunction]
fn observe_tls_serving(
    py: Python<'_>,
    request: RolloutInput,
    path: PathInput,
    endpoint: &str,
    ca_pem: &Bound<'_, PyBytes>,
    timeout_ms: i64,
    callback: &Bound<'_, PyAny>,
) -> PyResult<HandshakeRecord> {
    let (endpoint, timeout) = core(py, endpoint_and_timeout(endpoint, timeout_ms))?;
    let request = core(py, request.into_core())?;
    let path = core(py, path.into_core())?;
    let pem = ca_pem.as_bytes();
    let roots = core(
        py,
        py.detach(|| CaCertificates::from_pem(pem).map_err(|error| error.problem().into())),
    )?;
    let callback = callback.clone().unbind();
    let mut callback_error = None;
    let result = py.detach(|| {
        serving::observe(&request, &path, endpoint, &roots, timeout, |connection| {
            let value = tls_inspection::run(connection, &callback).and_then(|value| {
                Python::attach(|py| {
                    let input: AttributionInput = value.extract(py)?;
                    let selector_digest = core(
                        py,
                        optional_digest(
                            input.selector_digest.as_deref(),
                            "observed selector digest",
                        ),
                    )?;
                    Ok(Attribution {
                        member: input.member,
                        selector_digest,
                    })
                })
            });
            value.map_err(|error| {
                callback_error = Some(error);
                io::Error::other("Python TLS attribution callback failed")
            })
        })
    });
    if let Some(error) = callback_error {
        return Err(error);
    }
    match result {
        Ok(proof) => Ok(handshake_out(proof)),
        Err(InspectionError::Probe(error)) => core(py, Err(error.problem().into())),
        Err(InspectionError::Deadline) => core(py, Err(tls_inspection::deadline())),
        Err(InspectionError::Inspection(error)) if error.kind() == io::ErrorKind::InvalidInput => {
            core(py, Err(invalid(error.to_string())))
        }
        Err(error) => core(
            py,
            Err(Problem::new(
                Class::Integrity,
                "bigip.tls.probe-no-fresh-leaf",
                error.to_string(),
            )
            .into()),
        ),
    }
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(verify_tls_rollout, module)?)?;
    module.add_function(wrap_pyfunction!(tls_serving_trust_revision, module)?)?;
    module.add_function(wrap_pyfunction!(observe_tls_serving, module)?)
}
