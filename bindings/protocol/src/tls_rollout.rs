// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! JSON projection of the SDK's portable fleet TLS verifier.

use bigip_conf_tree::value::ObjectPath;
use bigip_control::{
    files::Digest,
    tls::rollout::{
        ConfiguredInventory, ConfiguredSelection, HandshakeProof, LeafIdentity, RequiredSelection,
        Rollout, RolloutVerification, ScopeHold, SelectionStatus, Selector, ServingPath,
        verify_rollout,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Code, Failure};

#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Text(String);

impl TryFrom<String> for Text {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.contains('\0') {
            Err("TLS rollout text cannot contain a NUL")
        } else {
            Ok(Self(value))
        }
    }
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
struct HexDigest(Digest);

impl TryFrom<String> for HexDigest {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Digest::from_hex(&value)
            .map(Self)
            .map_err(|_| "expected a SHA-256 digest")
    }
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Seconds(u64);

impl TryFrom<String> for Seconds {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.bytes().all(|byte| byte.is_ascii_digit()) {
            value
                .parse()
                .map(Self)
                .map_err(|_| "expected unsigned 64-bit Unix seconds")
        } else {
            Err("expected unsigned 64-bit Unix seconds")
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum SelectorKind {
    Sni,
    DefaultProfile,
    Irule,
    LtmPolicy,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Path {
    member: Text,
    listener: Text,
    selector: SelectorKind,
    selector_object: Option<Text>,
    server_name: Option<Text>,
}

impl TryFrom<Path> for ServingPath {
    type Error = Failure;

    fn try_from(value: Path) -> Result<Self, Self::Error> {
        let qualified = |value: Text| {
            ObjectPath::parse_qualified(&value.0)
                .map_err(|error| Failure::invalid(error.to_string()))
        };
        let selector = match (value.selector, value.selector_object) {
            (SelectorKind::Sni, None) => Selector::Sni,
            (SelectorKind::DefaultProfile, None) => Selector::DefaultProfile,
            (SelectorKind::Irule, Some(name)) => Selector::IRule(qualified(name)?),
            (SelectorKind::LtmPolicy, Some(name)) => Selector::LtmPolicy(qualified(name)?),
            _ => return Err(Failure::invalid("invalid TLS selector kind or object")),
        };
        Ok(Self {
            member: value.member.0,
            listener: qualified(value.listener)?,
            selector,
            server_name: value.server_name.map(|name| name.0),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Leaf {
    serial: Text,
    sha256: HexDigest,
}

impl From<Leaf> for LeafIdentity {
    fn from(value: Leaf) -> Self {
        Self {
            serial: value.serial.0,
            sha256: value.sha256.0,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Required {
    path: Path,
    selector_digest: HexDigest,
    verification_name: Text,
    trust_revision: HexDigest,
}

impl TryFrom<Required> for RequiredSelection {
    type Error = Failure;

    fn try_from(value: Required) -> Result<Self, Self::Error> {
        Ok(Self {
            path: value.path.try_into()?,
            selector_digest: value.selector_digest.0,
            verification_name: value.verification_name.0,
            trust_revision: value.trust_revision.0,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    generation: Text,
    scope_revision: HexDigest,
    expected_leaf: Leaf,
    evidence_not_before: Seconds,
    leaf_expires_at: Seconds,
    max_evidence_age: Seconds,
    required: Vec<Required>,
}

impl TryFrom<Request> for Rollout {
    type Error = Failure;

    fn try_from(value: Request) -> Result<Self, Self::Error> {
        Ok(Self {
            generation: value.generation.0,
            scope_revision: value.scope_revision.0,
            expected_leaf: value.expected_leaf.into(),
            evidence_not_before: value.evidence_not_before.0,
            leaf_expires_at: value.leaf_expires_at.0,
            max_evidence_age: value.max_evidence_age.0,
            required: value
                .required
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Configured {
    path: Path,
    observed_at: Seconds,
    selector_digest: Option<HexDigest>,
    leaf: Option<Leaf>,
}

impl TryFrom<Configured> for ConfiguredSelection {
    type Error = Failure;

    fn try_from(value: Configured) -> Result<Self, Self::Error> {
        Ok(Self {
            path: value.path.try_into()?,
            observed_at: value.observed_at.0,
            selector_digest: value.selector_digest.map(|digest| digest.0),
            leaf: value.leaf.map(Into::into),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Inventory {
    scope_revision: HexDigest,
    complete: bool,
    selections: Vec<Configured>,
}

impl TryFrom<Inventory> for ConfiguredInventory {
    type Error = Failure;

    fn try_from(value: Inventory) -> Result<Self, Self::Error> {
        Ok(Self {
            scope_revision: value.scope_revision.0,
            complete: value.complete,
            selections: value
                .selections
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Handshake {
    generation: Text,
    scope_revision: HexDigest,
    path: Path,
    serving_member: Option<Text>,
    observed_at: Seconds,
    #[serde(rename = "freshHandshake")]
    fresh: bool,
    leaf: Option<Leaf>,
    selector_digest: Option<HexDigest>,
    chain_verified: bool,
    trust_revision: Option<HexDigest>,
    verified_name: Option<Text>,
}

impl TryFrom<Handshake> for HandshakeProof {
    type Error = Failure;

    fn try_from(value: Handshake) -> Result<Self, Self::Error> {
        Ok(Self {
            generation: value.generation.0,
            scope_revision: value.scope_revision.0,
            path: value.path.try_into()?,
            serving_member: value.serving_member.map(|member| member.0),
            observed_at: value.observed_at.0,
            fresh_handshake: value.fresh,
            leaf: value.leaf.map(Into::into),
            selector_digest: value.selector_digest.map(|digest| digest.0),
            chain_verified: value.chain_verified,
            trust_revision: value.trust_revision.map(|digest| digest.0),
            verified_name: value.verified_name.map(|name| name.0),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    request: Request,
    inventory: Inventory,
    proofs: Vec<Handshake>,
    now: Seconds,
}

fn path_out(path: &ServingPath) -> Value {
    let (selector, object) = match &path.selector {
        Selector::Sni => ("sni", None),
        Selector::DefaultProfile => ("default-profile", None),
        Selector::IRule(path) => ("irule", Some(path.to_string())),
        Selector::LtmPolicy(path) => ("ltm-policy", Some(path.to_string())),
    };
    json!({
        "member": path.member, "listener": path.listener.to_string(), "selector": selector,
        "selectorObject": object, "serverName": path.server_name,
    })
}

fn hold_out(hold: ScopeHold) -> Result<&'static str, Failure> {
    Ok(match hold {
        ScopeHold::EmptyScope => "empty-scope",
        ScopeHold::InvalidScope => "invalid-scope",
        ScopeHold::OutsideValidity => "outside-validity",
        ScopeHold::IncompleteInventory => "incomplete-inventory",
        ScopeHold::ScopeRevisionChanged => "scope-revision-changed",
        ScopeHold::UnexpectedSelection => "unexpected-selection",
        _ => {
            return Err(Failure::new(
                Code::InternalError,
                "unknown TLS rollout scope hold",
            ));
        }
    })
}

fn status_out(status: SelectionStatus) -> Result<&'static str, Failure> {
    Ok(match status {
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
        _ => {
            return Err(Failure::new(
                Code::InternalError,
                "unknown TLS rollout selection status",
            ));
        }
    })
}

fn report_out(report: &RolloutVerification) -> Result<Value, Failure> {
    let scope_holds = report
        .scope_holds
        .iter()
        .copied()
        .map(hold_out)
        .collect::<Result<Vec<_>, _>>()?;
    let selections = report
        .selections
        .iter()
        .map(|row| {
            let status = status_out(row.status)?;
            Ok(json!({"path": path_out(&row.path), "status": status}))
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    Ok(json!({
        "generation": report.generation,
        "reviewedScopeRevision": report.reviewed_scope_revision.as_str(),
        "observedScopeRevision": report.observed_scope_revision.as_str(),
        "evaluatedAt": report.evaluated_at.to_string(),
        "complete": report.complete(),
        "scopeHolds": scope_holds,
        "selections": selections,
    }))
}

pub(super) fn verify(value: Value) -> Result<Value, Failure> {
    let input: Input = serde_json::from_value(value)?;
    let proofs: Vec<HandshakeProof> = input
        .proofs
        .into_iter()
        .map(TryInto::try_into)
        .collect::<Result<_, _>>()?;
    let report = verify_rollout(
        &input.request.try_into()?,
        &input.inventory.try_into()?,
        &proofs,
        input.now.0,
    );
    report_out(&report)
}
