// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read-only diagnostics for a plan of the Declarative API.

use std::fmt;

use bigip_application::declared::{ApplicationPath, Declaration, Member, Resource};
use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem, secret};
use bigip_transport::HttpExchange;
use serde::Serialize;
use serde_json::{Map, json};

use super::{Action, Comparison, DeclaredCodec, KIND, ObservedApplication, Plan, invalid_reply};

/// Why a plan cannot run now.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Blocker {
    /// No test has proved a write of this driver on this device and build.
    Unqualified,
    /// The plan creates an application that exists.
    Exists,
    /// The plan changes or deletes an application that does not exist.
    Absent,
    /// The device would make the partition, and keep it after a deletion.
    MissingPartition { partition: String },
    /// The application does not have a resource of the previous declaration.
    MissingResource { resource: Member },
    /// The resource uses a secret, and this driver cannot get its value.
    Secret { resource: Member },
    /// The caller did not confirm that it is the only writer of the application.
    OtherWriters,
}

impl fmt::Display for Blocker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unqualified => {
                formatter.write_str("no declarative write is qualified for this device and build")
            }
            Self::Exists => formatter.write_str("the application exists"),
            Self::Absent => formatter.write_str("the application does not exist"),
            Self::MissingPartition { partition } => {
                write!(formatter, "the partition {partition} does not exist")
            }
            Self::MissingResource { resource } => {
                write!(formatter, "the application does not have {resource}")
            }
            Self::Secret { resource } => {
                write!(formatter, "the driver cannot get the secret of {resource}")
            }
            Self::OtherWriters => formatter.write_str(
                "the caller did not confirm that it is the only writer of the application",
            ),
        }
    }
}

/// A plan and the state of the device before it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Check {
    pub device: DeviceIdentity,
    pub blockers: Vec<Blocker>,
    /// The previous declaration and the current application. It is empty if the
    /// plan has no previous declaration or the application does not exist.
    pub comparison: Option<Comparison>,
}

impl Check {
    /// Returns true if nothing prevents the plan.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.blockers.is_empty()
    }
}

impl Check {
    /// Projects the observed baseline and write qualification onto the plan.
    /// Protected inputs require a resolver and are blockers in this check.
    #[must_use]
    pub fn from_observation(
        device: DeviceIdentity,
        plan: &Plan,
        present: bool,
        partition_exists: bool,
        comparison: Option<Comparison>,
        qualified: bool,
    ) -> Self {
        let changes = plan.action() != Action::Unchanged;
        let creates = plan.action() == Action::Create;
        let mut blockers = Vec::new();
        if changes && !qualified {
            blockers.push(Blocker::Unqualified);
        }
        if creates && present {
            blockers.push(Blocker::Exists);
        }
        if !creates && !present {
            blockers.push(Blocker::Absent);
        }
        if !partition_exists {
            blockers.push(Blocker::MissingPartition {
                partition: plan.application().partition().into(),
            });
        }
        blockers.extend(
            comparison
                .iter()
                .flat_map(|found| found.missing.iter().cloned())
                .map(|resource| Blocker::MissingResource { resource }),
        );
        if changes {
            blockers.extend(
                plan.desired()
                    .into_iter()
                    .flat_map(Declaration::resources)
                    .filter(|resource| {
                        secret::tokens(&json!(resource)).map_or(true, |tokens| !tokens.is_empty())
                    })
                    .map(|resource| Blocker::Secret {
                        resource: resource.member(),
                    }),
            );
        }
        Self {
            device,
            blockers,
            comparison,
        }
    }
}

impl<E: HttpExchange> DeclaredCodec<E> {
    /// Compares the previous declaration with the device and reports the plan's blockers.
    /// Checks the member and build around the observation. This sends only reads.
    /// A later submission still requires transaction qualification.
    ///
    /// # Errors
    /// The problem of an invalid response, a failed read or changed appliance identity.
    pub fn check(&self, call: &Call, plan: &Plan) -> Result<Check, Problem> {
        let observed = self.observe_plan(call, plan)?;
        let qualified = qualified(&observed.device, plan.action());
        Ok(observed.check(plan, qualified))
    }

    pub(super) fn observe_plan(
        &self,
        call: &Call,
        plan: &Plan,
    ) -> Result<PlanObservation, Problem> {
        let application = plan.application();
        let name = application.to_string();
        let creates = plan.action() == Action::Create;
        let (device, (present, comparison, partition_exists)) =
            self.requests
                .on_same_appliance(call, self.expected.as_ref(), &name, || {
                    let previous = plan.previous();
                    let observed = self.observed_members(call, application, previous)?;
                    let comparison = previous
                        .zip(observed.as_ref())
                        .map(|(declared, observed)| {
                            Self::confirm_with(observed, declared, |member, path| {
                                self.requests.member(call, application, member, path)
                            })
                        })
                        .transpose()?;
                    let partition_exists = !creates
                        || self
                            .requests
                            .partition_exists(call, application.partition())?;
                    Ok((observed.is_some(), comparison, partition_exists))
                })?;
        Ok(PlanObservation {
            device,
            present,
            comparison,
            partition_exists,
        })
    }

    fn observed_members(
        &self,
        call: &Call,
        application: &ApplicationPath,
        previous: Option<&Declaration>,
    ) -> Result<Option<ObservedApplication>, Problem> {
        let name = application.to_string();
        let members = previous.map_or(&[][..], Declaration::resources);
        let mut observed = match self.observed_document(call, application) {
            Ok(Some(observed)) => observed,
            Ok(None) => return Ok(None),
            Err(error) => {
                let can_read_members = error.delivery == Delivery::Answered
                    && !matches!(error.class, Class::Denied | Class::Unauthenticated)
                    && !members.is_empty();
                if !can_read_members || !self.requests.applications(call)?.contains(&name) {
                    return Err(error);
                }
                ObservedApplication {
                    application: application.clone(),
                    resources: Vec::new(),
                    settings: Map::new(),
                    incomplete: true,
                }
            }
        };
        for member in members.iter().map(Resource::member) {
            if observed.position(&member).is_none()
                && let Some(resource) = self.requests.member(
                    call,
                    application,
                    &member,
                    &format!("{application}/{}", member.name),
                )?
            {
                observed.resources.push(resource);
            }
        }
        Ok(Some(observed))
    }

    pub(super) fn observed_document(
        &self,
        call: &Call,
        application: &ApplicationPath,
    ) -> Result<Option<ObservedApplication>, Problem> {
        let name = application.to_string();
        if let Some(reply) = self.requests.read(call, &name)? {
            return ObservedApplication::from_response(application, &reply)
                .map(Some)
                .ok_or_else(|| invalid_reply(format!("{application} has an unexpected form")));
        }
        self.confirm_absence(call, &name)?;
        Ok(None)
    }
}

pub(super) struct PlanObservation {
    device: DeviceIdentity,
    present: bool,
    comparison: Option<Comparison>,
    partition_exists: bool,
}

impl PlanObservation {
    pub fn check(self, plan: &Plan, qualified: bool) -> Check {
        Check::from_observation(
            self.device,
            plan,
            self.present,
            self.partition_exists,
            self.comparison,
            qualified,
        )
    }
}

fn qualified(device: &DeviceIdentity, action: Action) -> bool {
    let operation = match action {
        Action::Create => "create",
        Action::Replace => "set-field",
        Action::Delete => "delete",
        Action::Unchanged => return true,
    };
    crate::catalogue().capabilities().iter().any(|entry| {
        entry
            .member
            .as_deref()
            .is_none_or(|member| member == device.member)
            && *entry.version == *device.version
            && entry.build.as_deref() == Some(device.build.as_str())
            && *entry.kind == *KIND
            && *entry.operation == *operation
    })
}
