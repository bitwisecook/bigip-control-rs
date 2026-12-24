// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The pure preview: the planner and the codecs, with no I/O.

use bigip_call::{Class, Problem};
use bigip_object::ObjectRef;
use bigip_planner::{Change, Classification, Difference, Plan, Proposed, Requirement};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

use crate::port::{Unit, value_json};

/// One unit as the preview shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitPreview {
    /// The conflict footprint: the object that the device stores.
    pub footprint: String,
    /// Each physical write of the codec, wider than the edit where the codec
    /// writes a whole object.
    pub writes: Vec<String>,
    /// The guarantee.
    pub guarantee: String,
    /// The opaque route.
    pub route: String,
    /// The native form, for display only. A program never matches on it.
    pub native: String,
}

/// A preview. It does not change after it is made.
/// One group of an ordered plan: the units of one driver, which commit in
/// one native transaction before the next group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The driver, such as `rest` or `tmsh`.
    pub driver: String,
    /// The objects of the group, in order.
    pub keys: Vec<ObjectRef>,
}

/// Ownership changes authorised by a native workload plan.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case", tag = "action")]
pub enum CreationClaims {
    /// Reserve and claim names created by the run.
    Create,
    /// Release only claims of objects that this run deletes for the named run's inverse.
    Release {
        /// The run that created the claims.
        run: String,
    },
}

/// An entry that a change makes in an object that stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEntry<'a> {
    /// The entry.
    pub key: &'a ObjectRef,
    /// Its fields.
    pub fields: &'a std::collections::BTreeMap<Box<str>, bigip_object::Value>,
    /// The owner that claims it, if the transaction has one.
    pub owner: Option<&'a str>,
    /// The change that takes it away.
    pub inverse: &'a Change,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    /// The differences.
    pub differences: Vec<Difference>,
    /// The units.
    pub units: Vec<UnitPreview>,
    /// Inputs that `tx.load()` must read.
    pub requirements: Vec<Requirement>,
    /// Reasons that the change cannot go on.
    pub blockers: Vec<Problem>,
    /// The steps that have no inverse, each with its reason.
    pub irreversible: Vec<Problem>,
    /// Each owner that traffic uses and whose change goes into effect in
    /// place, before the switch: the guarantee is weaker, and a stop after
    /// its store cannot remove the change.
    pub in_place: Vec<Problem>,
    /// What the plan cannot check and the program should. A warning blocks
    /// nothing.
    pub warnings: Vec<Problem>,
    /// The groups of an ordered plan, when no single native transaction carries
    /// the switch: each group commits in its own native transaction, with its
    /// readback, so the guarantee is weaker than one switch. Empty when one
    /// transaction carries it.
    pub groups: Vec<Group>,
    /// Digest of the edits and owner from a typed onboarding or workload plan.
    pub typed_intent: Option<String>,
    /// A native workload's policy for claims on creation or rollback.
    pub creation_claims: Option<CreationClaims>,
    /// The owner of the transaction.
    pub owner: Option<String>,
    /// The entries next to the listed members or records, which the plan
    /// leaves alone.
    pub preserved: Vec<bigip_object::ObjectRef>,
    /// The internal units, for qualification and execution.
    pub(crate) raw: Vec<Unit>,
}

impl Preview {
    /// Makes the preview of a plan and its units.
    #[must_use]
    pub fn new(plan: Plan, units: Vec<Unit>) -> Self {
        let shown = units
            .iter()
            .map(|unit| UnitPreview {
                footprint: unit.key.to_string(),
                writes: unit.writes(),
                guarantee: unit.guarantee.as_str().into(),
                route: unit.route.clone(),
                native: (!unit.device_wide())
                    .then(|| format!("create fence {}", unit.fence))
                    .into_iter()
                    .chain(unit.steps.iter().map(crate::port::Step::native))
                    .chain((!unit.device_wide()).then(|| "commit".to_owned()))
                    .chain(unit.each().flat_map(crate::copy::switch_effects))
                    .collect::<Vec<_>>()
                    .join("; "),
            })
            .collect();
        Self {
            preserved: plan.preserved,
            differences: plan.differences,
            units: shown,
            requirements: plan.requirements,
            blockers: plan.blockers,
            irreversible: plan.irreversible,
            in_place: Vec::new(),
            warnings: units
                .iter()
                .flat_map(Unit::each)
                .filter_map(protected_inputs)
                .collect(),
            groups: Vec::new(),
            typed_intent: None,
            creation_claims: None,
            owner: None,
            raw: units,
        }
    }

    /// Records that the change of `owner` goes into effect in place, and
    /// shows it on the unit that puts it into effect.
    pub(crate) fn add_in_place(&mut self, owner: &ObjectRef) {
        let message = format!(
            "{owner} changes in place: traffic uses the change when its apply ends, before the switch, and a stop after its store cannot remove it"
        );
        let target = owner.to_string();
        if let Some(position) = self.raw.iter().rposition(|unit| {
            unit.each().any(|one| {
                one.key == *owner
                    || one
                        .needs
                        .iter()
                        .any(|need| need.operation == "apply" && need.kind == owner.kind.path())
            })
        }) && let Some(shown) = self.units.get_mut(position)
        {
            shown
                .native
                .push_str("; effect: in place, before the switch");
        }
        self.in_place.push(
            Problem::new(Class::Invalid, "bigip.activation.in-place", message).target(target),
        );
    }

    /// A preview of stored units, for a fresh qualification.
    #[must_use]
    pub fn from_units(units: Vec<Unit>) -> Self {
        Self::new(Plan::default(), units)
    }

    /// The internal units.
    #[must_use]
    pub fn units_for_execution(&self) -> &[Unit] {
        &self.raw
    }

    /// The semantic operations of the inverse, in reverse order of the preview.
    /// An irreversible operation is still shown and cannot be submitted as an inverse.
    #[must_use]
    pub fn inverse(&self) -> Vec<bigip_planner::Operation> {
        let units: Vec<_> = self.raw.iter().flat_map(Unit::each).collect();
        units.into_iter().rev().flat_map(Unit::inverse).collect()
    }

    /// The entries that the change makes in objects that stay, such as the
    /// entry of a DNS server.
    #[must_use]
    pub fn new_entries(&self) -> Vec<NewEntry<'_>> {
        let operations = || {
            self.raw
                .iter()
                .flat_map(Unit::each)
                .flat_map(|unit| &unit.operations)
        };
        let made = |key: &ObjectRef| {
            operations().any(|op| op.target == *key && matches!(op.change, Change::Create(_)))
        };
        operations()
            .filter(|op| op.target.parent.is_some() && !made(bigip_planner::root(&op.target)))
            .filter_map(|op| match &op.change {
                Change::Create(fields) => Some(NewEntry {
                    key: &op.target,
                    fields,
                    owner: self.owner.as_deref(),
                    inverse: &op.inverse,
                }),
                _ => None,
            })
            .collect()
    }

    /// Admits an ordered plan: one driver, or groups that the program
    /// accepted.
    ///
    /// # Errors
    /// `invalid`, code `bigip.plan.ordered`, with each group and its driver.
    pub fn admit_ordered(&self, accepted: bool) -> Result<(), Problem> {
        if self.groups.is_empty() || accepted {
            return Ok(());
        }
        let groups = self
            .groups
            .iter()
            .map(|g| {
                let keys: Vec<String> = g.keys.iter().map(ToString::to_string).collect();
                format!("{}: {}", g.driver, keys.join(", "))
            })
            .collect::<Vec<_>>()
            .join("; then ");
        Err(Problem::new(
            Class::Invalid,
            "bigip.plan.ordered",
            format!(
                "no single native transaction carries the change, so it runs as ordered groups, each in its own native transaction ({groups}); accept the weaker guarantee with accept_ordered() before the commit"
            ),
        )
        .operation("adaptor.qualify"))
    }

    /// Admits the steps that have no inverse: none, or each one that the
    /// program accepted, unless the call forbids them.
    ///
    /// # Errors
    /// `invalid`, code `bigip.call.irreversible` when the call forbids such
    /// a step, or `bigip.qualify.irreversible` when the program did not
    /// accept it. The message gives the reason of each step.
    pub fn admit_irreversible(
        &self,
        accepted: bool,
        call: &bigip_call::Call,
    ) -> Result<(), Problem> {
        if self.irreversible.is_empty() {
            return Ok(());
        }
        let reasons = self
            .irreversible
            .iter()
            .map(|p| p.message.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        let (code, rule) = if call.forbids_irreversible() {
            (
                "bigip.call.irreversible",
                "the call forbids a step that cannot be undone",
            )
        } else if accepted {
            return Ok(());
        } else {
            (
                "bigip.qualify.irreversible",
                "the plan has a step that cannot be undone; accept it with accept_irreversible() before the commit",
            )
        };
        Err(Problem::new(
            bigip_call::Class::Invalid,
            code,
            format!("{rule}: {reasons}"),
        )
        .operation("adaptor.qualify"))
    }

    /// True when the preview has no blocker and no requirement.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.blockers.is_empty() && self.requirements.is_empty()
    }

    /// The stored form. It holds no secret and no endpoint.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut stored = json!({
            "differences": self.differences.iter().map(|d| { let mut stored = json!({
                "key": {"kind": d.key.kind.path(), "name": d.key.name.as_deref()},
                "path": d.path.0.iter().map(AsRef::as_ref).collect::<Vec<&str>>(),
                "before": d.before.value().map(value_json),
                "edit": proposed_json(&d.proposed),
                "classification": match d.classification {
                    Classification::ManagedChange => "managed_change",
                    Classification::NoChange => "no_change",
                    Classification::Pending => "pending",
                },
                "baseline": d.baseline,
            });
            if let Some(object) = &d.key.parent {
                stored["key"]["parent"] = crate::port::key_json(object);
            }
            stored }).collect::<Vec<_>>(),
            "units": self.raw.iter().map(Unit::to_json).collect::<Vec<_>>(),
            "blockers": self.blockers.iter().map(|b| b.code.clone()).collect::<Vec<_>>(),
            "irreversible": self.irreversible.iter().map(|p| json!({
                "code": p.code, "target": p.target, "reason": p.message,
            })).collect::<Vec<_>>(),
            "in_place": self.in_place.iter().map(|p| json!({
                "target": p.target, "reason": p.message,
            })).collect::<Vec<_>>(),
            "groups": self.groups.iter().map(|g| json!({
                "driver": g.driver,
                "keys": g.keys.iter().map(ToString::to_string).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        let entries: Vec<_> = self
            .new_entries()
            .iter()
            .map(|entry| {
                let fields: serde_json::Map<_, _> = entry
                    .fields
                    .iter()
                    .map(|(name, value)| (name.to_string(), value_json(value)))
                    .collect();
                json!({
                    "key": crate::port::key_json(entry.key), "fields": fields,
                    "owner": entry.owner, "inverse": crate::port::change_json(entry.inverse),
                })
            })
            .collect();
        if !entries.is_empty() {
            stored["entries"] = json!(entries);
        }
        if !self.preserved.is_empty() {
            let keys = self.preserved.iter().map(crate::port::key_json);
            stored["preserved"] = keys.collect();
        }
        if !self.warnings.is_empty() {
            let warnings = self
                .warnings
                .iter()
                .map(|p| json!({"code": p.code, "target": p.target, "reason": p.message}));
            stored["warnings"] = warnings.collect();
        }
        if !self.requirements.is_empty() {
            let keys = self
                .requirements
                .iter()
                .map(|Requirement::Read(key)| key.to_string());
            stored["requirements"] = keys.collect();
        }
        if let Some(claims) = &self.creation_claims {
            stored["creation_claims"] = json!(claims);
        }
        if let Some(intent) = &self.typed_intent {
            stored["typed_intent"] = json!(intent);
        }
        stored
    }

    /// The digest of the stored form.
    #[must_use]
    pub fn digest(&self) -> String {
        stored_digest(&self.to_json())
    }
}

/// A warning for the protected inputs of an iApp. The plan has only their token,
/// because a driver gets the value immediately before the write. The template
/// decides where a value goes, so the driver cannot refuse it either.
fn protected_inputs(unit: &Unit) -> Option<Problem> {
    let engine = match unit.key.kind.path().as_str() {
        bigip_planner::iapps::SERVICE => "iApp",
        bigip_planner::iapps_lx::KIND => "iApps LX",
        _ => return None,
    };
    unit.operations.iter().find_map(|op| match &op.change {
        Change::Secret(token) => Some(
            bigip_call::secret::problem(
                "invalid_value",
                format!(
                    "the plan cannot read the inputs in {token}. If a secret input has a double \
                     quote or a backslash, and the {engine} template puts it in a monitor, \
                     BIG-IP can store a different value and report no error"
                ),
            )
            .target(unit.key.to_string()),
        ),
        _ => None,
    })
}

/// The digest of a stored preview, as [`Preview::digest`] gives it for the
/// preview that made it.
#[must_use]
pub fn stored_digest(stored: &Json) -> String {
    hex::encode(Sha256::digest(stored.to_string()))
}

/// The stored form of what a difference proposes.
fn proposed_json(proposed: &Proposed) -> Json {
    match proposed {
        Proposed::Value(value) => json!({"op": "set", "value": value_json(value)}),
        Proposed::Null => json!({"op": "set", "value": null}),
        Proposed::Default => json!({"op": "clear"}),
        Proposed::Pending(source) => json!({"op": "set", "pending": source.as_ref()}),
        Proposed::Present => json!({"op": "add"}),
        Proposed::Absent => json!({"op": "delete"}),
        Proposed::Secret(token, evidence) => json!({
            "op": "secret",
            "token": token,
            "evidence": match evidence {
                bigip_planner::SecretEvidence::Recorded => "recorded",
                bigip_planner::SecretEvidence::Unknown => "unknown",
            },
        }),
    }
}

/// A type that only names the codec for its pure functions.
pub(crate) struct NoExchange;

impl bigip_transport::HttpExchange for NoExchange {
    fn exchange(
        &self,
        _: &bigip_call::Call,
        _: &bigip_transport::HttpRequest,
    ) -> Result<bigip_transport::HttpReply, Problem> {
        Err(bigip_transport::not_sent("no exchange"))
    }
}
