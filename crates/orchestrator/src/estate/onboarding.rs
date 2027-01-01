// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Assignment-scoped BIG-IP onboarding requirements and effect boundaries.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{
    definitions::{Digest, Document, DocumentRole},
    inventory::Time,
    placement::qualification::{AuthorityStamp, MemberIdentity, Qualified},
};
use serde::Serialize;
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Mode {
    Verify,
    Converge,
    Bootstrap,
    Replace,
}

/// The independently observed ownership of a selected onboarding authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Management {
    Managed,
    External,
}

/// Baseline checks whose outputs can be used by a workload. A check of a
/// member-local property never stands in for another peer.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Check {
    Identity,
    Software,
    Licence,
    Services,
    Time,
    ManagementAccess,
    Attachment(String),
    Routes,
    Translations,
    Delivery,
    PeerDelivery,
    LandingArea,
    Saved,
}

/// Where a check or change takes effect. Every peer appears by physical ID and
/// incarnation even when the friendly management name stays the same.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Scope {
    Device {
        authority: String,
        generation: u64,
        member: MemberIdentity,
    },
    Group {
        authority: String,
        generation: u64,
        writer: String,
        writer_epoch: u64,
        members: BTreeSet<MemberIdentity>,
    },
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Requirement {
    pub scope: Scope,
    pub check: Check,
}

/// Independently resolved role inputs for a selected authority. The assignment
/// either names exact sets or delegates resolution of these sets to the role.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Selected {
    pub management: Management,
    pub attachments: BTreeSet<String>,
    pub capabilities: BTreeSet<String>,
    /// Members this assignment is authorised to bootstrap or replace.
    pub new_members: BTreeSet<MemberIdentity>,
}

/// Operational evidence required for first contact or replacement. The trusted
/// route is obtained externally to the member being configured.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FirstContact {
    pub target: MemberIdentity,
    pub generation: u64,
    pub route: Digest,
    pub trust: Digest,
    pub valid_until: Time,
    pub replaced: Option<IsolatedMember>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IsolatedMember {
    pub previous: MemberIdentity,
    pub previous_generation: u64,
    pub isolation: Digest,
}

/// Exact observations are attributed before comparing. An absent value still
/// needs complete coverage and has no implicit reset semantics.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Observed {
    Present(Digest),
    Absent,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Reading {
    pub requirement: Requirement,
    pub material: Observed,
    pub evidence: Digest,
    pub complete: bool,
    pub valid_until: Time,
}

/// One explicitly owned change whose selected native operation was previously
/// qualified for the build. Its expected result is compared to the same
/// requirement. A change to a fixed address or unmanaged field has no entry.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ManagedChange {
    pub requirement: Requirement,
    pub before: Observed,
    pub after: Digest,
    pub operation: Digest,
    pub ownership: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    Ready,
    Observe(Vec<Requirement>),
    Drift(Vec<Requirement>),
    Change(Box<ManagedChange>),
}

#[derive(Debug, Error)]
pub enum OnboardingError {
    #[error("the onboarding assignment and selected authorities do not match")]
    Selection,
    #[error("the onboarding assignment has unsupported baseline requirements")]
    Definition,
    #[error("the selected physical member lacks approved first contact or isolation")]
    Access,
    #[error("a baseline change is outside the authorised onboarding scope")]
    Ownership,
    #[error("conflicting observations for a baseline requirement")]
    Conflict,
}

/// Exact read/write planning scope for a platform-owned baseline root.
#[derive(Debug)]
pub struct Plan {
    mode: Mode,
    requirements: BTreeSet<Requirement>,
    writable: BTreeSet<Requirement>,
    first_contact: BTreeSet<Scope>,
    digest: Digest,
}

impl Plan {
    /// Expand the approved onboarding definition on the selected cohort.
    ///
    /// # Errors
    /// The assignment, definition, authority, parameters or role bindings do
    /// not agree. An unknown definition cannot be treated as an empty baseline.
    pub fn expand(
        definition: &Document,
        assignment: &Document,
        placement: &Qualified,
        selected: &BTreeMap<String, Selected>,
    ) -> Result<Self, OnboardingError> {
        let definition_id = definition.value();
        let assignment_pin = &assignment.value()["definition"];
        if definition.role() != DocumentRole::Definition
            || assignment.role() != DocumentRole::Assignment
            || definition_id["kind"] != "onboarding"
            || assignment_pin["kind"] != definition_id["kind"]
            || assignment_pin["id"] != definition_id["id"]
            || assignment_pin["revision"] != definition_id["revision"]
            || placement.proposal().assignment != assignment.digest()
            || selected.is_empty()
            || selected.keys().ne(placement.proposal().selected.keys())
        {
            return Err(OnboardingError::Selection);
        }
        let scope = &assignment.value()["subjectScope"];
        let includes = |field: &str, value: &str| {
            scope[field]
                .as_array()
                .is_some_and(|allowed| allowed.iter().any(|entry| entry == value))
        };
        if scope["units"] != "all-members"
            || placement
                .slots()
                .values()
                .any(|slot| !includes("sites", &slot.site) || !includes("roles", &slot.role))
        {
            return Err(OnboardingError::Selection);
        }
        let arguments = &assignment.value()["arguments"];
        let mode = match arguments["mode"].as_str() {
            Some("verify") => Mode::Verify,
            Some("converge") => Mode::Converge,
            Some("bootstrap") => Mode::Bootstrap,
            Some("replace") => Mode::Replace,
            _ => return Err(OnboardingError::Definition),
        };
        validate_definition(&definition_id["spec"])?;
        let mut requirements = BTreeSet::new();
        let mut writable = BTreeSet::new();
        let mut first_contact = BTreeSet::new();
        for (slot, target) in selected {
            validate_set(arguments, "attachments", &target.attachments)?;
            validate_set(arguments, "capabilities", &target.capabilities)?;
            let authority = &placement.proposal().selected[slot];
            let checks = expand_authority(authority, &target.attachments);
            let managed = mode != Mode::Verify && target.management == Management::Managed;
            let first_contact_mode = matches!(mode, Mode::Bootstrap | Mode::Replace);
            if !target.new_members.is_subset(&authority.physical)
                || ((!managed || !first_contact_mode) && !target.new_members.is_empty())
            {
                return Err(OnboardingError::Selection);
            }
            if managed {
                writable.extend(
                    checks
                        .iter()
                        .filter(|item| {
                            writable_check(&item.check)
                                && (!first_contact_mode
                                    || match &item.scope {
                                        Scope::Group { .. } => !target.new_members.is_empty(),
                                        Scope::Device { member, .. } => {
                                            target.new_members.contains(member)
                                        }
                                    })
                        })
                        .cloned(),
                );
            }
            if managed && first_contact_mode {
                first_contact.extend(checks.iter().filter(|item| {
                    item.check == Check::Identity && matches!(&item.scope, Scope::Device { member, .. } if target.new_members.contains(member))
                }).map(|item| item.scope.clone()));
            }
            requirements.extend(checks);
        }
        if matches!(mode, Mode::Bootstrap | Mode::Replace) && first_contact.is_empty() {
            return Err(OnboardingError::Selection);
        }
        let digest = Digest::of(
            "estate.onboarding",
            &(
                definition.digest(),
                assignment.digest(),
                placement.digest(),
                selected,
                &requirements,
            ),
        )
        .map_err(|_| OnboardingError::Definition)?;
        Ok(Self {
            mode,
            requirements,
            writable,
            first_contact,
            digest,
        })
    }

    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    #[must_use]
    pub const fn digest(&self) -> Digest {
        self.digest
    }

    #[must_use]
    pub const fn requirements(&self) -> &BTreeSet<Requirement> {
        &self.requirements
    }

    /// Select only exact, explicitly managed convergence changes. A loaded
    /// verify assignment can return drift or missing observations only.
    ///
    /// # Errors
    /// Partial bootstrap rights, evidence conflicts, unbound expected values
    /// or an out-of-scope change.
    pub fn compare(
        &self,
        expected: &BTreeMap<Requirement, Digest>,
        readings: &[Reading],
        changes: &[ManagedChange],
        contacts: &[FirstContact],
        now: Time,
    ) -> Result<Decision, OnboardingError> {
        if expected.keys().ne(self.requirements.iter()) {
            return Err(OnboardingError::Definition);
        }
        let observed = self.readings(readings, now)?;
        let missing: Vec<_> = self
            .requirements
            .iter()
            .filter(|key| !observed.contains_key(*key))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Ok(Decision::Observe(missing));
        }
        let different: Vec<_> = expected
            .iter()
            .filter(|(key, value)| observed[*key].material != Observed::Present(**value))
            .map(|(key, _)| key.clone())
            .collect();
        if different.is_empty() {
            return Ok(Decision::Ready);
        }
        if self.mode == Mode::Verify {
            return Ok(Decision::Drift(different));
        }
        self.check_contact(contacts, now)?;
        let mut reviewed = BTreeMap::new();
        for change in changes {
            if !self.writable.contains(&change.requirement)
                || expected.get(&change.requirement) != Some(&change.after)
                || reviewed.insert(&change.requirement, change).is_some()
            {
                return Err(OnboardingError::Ownership);
            }
        }
        let checks = different
            .iter()
            .map(|key| {
                reviewed
                    .get(key)
                    .filter(|change| observed[key].material == change.before)
                    .map(|change| (*change).clone())
            })
            .collect::<Option<Vec<_>>>();
        let next = checks.and_then(|checks| {
            checks
                .into_iter()
                .min_by_key(|change| stage_order(&change.requirement.check))
        });
        Ok(next.map_or(Decision::Drift(different), |change| {
            Decision::Change(Box::new(change))
        }))
    }

    fn readings<'a>(
        &self,
        readings: &'a [Reading],
        now: Time,
    ) -> Result<BTreeMap<Requirement, &'a Reading>, OnboardingError> {
        let mut observed = BTreeMap::new();
        for proof in readings {
            if !self.requirements.contains(&proof.requirement)
                || proof.valid_until <= now
                || !proof.complete
            {
                continue;
            }
            if observed
                .insert(proof.requirement.clone(), proof)
                .is_some_and(|prior| prior != proof)
            {
                return Err(OnboardingError::Conflict);
            }
        }
        Ok(observed)
    }

    fn check_contact(&self, contacts: &[FirstContact], now: Time) -> Result<(), OnboardingError> {
        let mut allowed = BTreeSet::new();
        for contact in contacts {
            let scope = self.first_contact.iter().find(|scope| {
                matches!(scope, Scope::Device { member, generation, .. } if member == &contact.target && *generation == contact.generation)
            }).ok_or(OnboardingError::Access)?;
            let replacement = contact.replaced.as_ref().is_some_and(|replaced| {
                replaced.previous.name == contact.target.name
                    && (replaced.previous.physical_id != contact.target.physical_id
                        || replaced.previous.incarnation != contact.target.incarnation)
                    && replaced.previous_generation < contact.generation
            });
            if contact.valid_until <= now
                || (self.mode == Mode::Replace && !replacement)
                || !allowed.insert(scope.clone())
            {
                return Err(OnboardingError::Access);
            }
        }
        if allowed != self.first_contact {
            return Err(OnboardingError::Access);
        }
        Ok(())
    }
}

fn validate_definition(spec: &serde_json::Value) -> Result<(), OnboardingError> {
    if spec["platform"]["family"] != "bigip"
        || spec["access"]["identity"] != "match-pinned-member"
        || spec["selection"] != "assignment-targets"
    {
        return Err(OnboardingError::Definition);
    }
    Ok(())
}

fn validate_set(
    arguments: &serde_json::Value,
    name: &str,
    values: &BTreeSet<String>,
) -> Result<(), OnboardingError> {
    if values.iter().any(String::is_empty) {
        return Err(OnboardingError::Selection);
    }
    let argument = &arguments[name];
    if argument.get("fromRole").and_then(serde_json::Value::as_str) == Some(name) {
        return Ok(());
    }
    let declared = argument.as_array().ok_or(OnboardingError::Definition)?;
    let explicit = declared
        .iter()
        .map(serde_json::Value::as_str)
        .collect::<Option<BTreeSet<_>>>()
        .ok_or(OnboardingError::Definition)?;
    if explicit.len() != declared.len()
        || explicit.into_iter().ne(values.iter().map(String::as_str))
    {
        return Err(OnboardingError::Selection);
    }
    Ok(())
}

fn expand_authority(
    authority: &AuthorityStamp,
    attachments: &BTreeSet<String>,
) -> BTreeSet<Requirement> {
    let grouped = authority.physical.len() > 1;
    let mut checks: BTreeSet<_> = authority
        .physical
        .iter()
        .flat_map(|member| {
            let scope = Scope::Device {
                authority: authority.authority.clone(),
                generation: authority.target_generation,
                member: member.clone(),
            };
            [
                Check::Identity,
                Check::Software,
                Check::Licence,
                Check::Services,
                Check::Time,
                Check::ManagementAccess,
                Check::Routes,
                Check::Translations,
                Check::Saved,
            ]
            .into_iter()
            .chain(attachments.iter().cloned().map(Check::Attachment))
            .chain((!grouped).then_some(Check::LandingArea))
            .chain(grouped.then_some(Check::PeerDelivery))
            .map(move |check| Requirement {
                scope: scope.clone(),
                check,
            })
        })
        .collect();
    if grouped {
        let scope = Scope::Group {
            authority: authority.authority.clone(),
            generation: authority.target_generation,
            writer: authority.layout.writer.clone(),
            writer_epoch: authority.writer_epoch,
            members: authority.physical.clone(),
        };
        checks.extend(
            [Check::Delivery, Check::LandingArea]
                .into_iter()
                .map(|check| Requirement {
                    scope: scope.clone(),
                    check,
                }),
        );
    }
    checks
}

fn writable_check(check: &Check) -> bool {
    matches!(
        check,
        Check::Services
            | Check::Time
            | Check::Attachment(_)
            | Check::Delivery
            | Check::LandingArea
            | Check::Saved
    )
}

fn stage_order(check: &Check) -> u8 {
    match check {
        Check::Services | Check::Time => 0,
        Check::Attachment(_) => 1,
        Check::Delivery => 2,
        Check::LandingArea => 3,
        Check::Saved => 4,
        _ => u8::MAX,
    }
}
