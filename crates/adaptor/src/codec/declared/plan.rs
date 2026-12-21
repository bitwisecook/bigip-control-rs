// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde::Serialize;
use serde_json::{Map, Value};

use bigip_application::declared::{ApplicationPath, Declaration, Member, Resource};

/// Two declarations that do not make a plan.
///
/// The JSON form has the variant as its `reason`, and the fields of the variant.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, thiserror::Error)]
#[serde(tag = "reason", rename_all = "snake_case")]
#[non_exhaustive]
pub enum PlanError {
    #[error("a plan needs a previous or a desired declaration")]
    NoDeclaration,
    #[error("a plan is for one application, not {previous} and {desired}")]
    Applications {
        previous: ApplicationPath,
        desired: ApplicationPath,
    },
    /// The device refuses such a replacement and can leave objects behind.
    #[error(
        "the settings of {application} are different; delete the application and create it again"
    )]
    Settings { application: ApplicationPath },
    /// An application without resources has no effect. A replacement can still
    /// empty an application.
    #[error("the new application {application} needs at least one resource")]
    NoResources { application: ApplicationPath },
}

/// The request that a plan makes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Create,
    Replace,
    Delete,
    /// The declarations are the same, so the plan sends no request. A device
    /// can refuse a replacement that changes nothing.
    Unchanged,
}

/// What a plan does to one resource.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceAction {
    Add,
    Update,
    Remove,
    Keep,
}

/// One resource of a plan.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Change {
    #[serde(flatten)]
    pub resource: Member,
    pub action: ResourceAction,
    /// The properties that are different. It is empty unless the action is
    /// `Update`.
    pub properties: Vec<String>,
}

/// The difference between two declarations of one application.
///
/// A plan compares only the declarations. It does not prove that the device
/// will accept the desired one.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Plan {
    application: ApplicationPath,
    action: Action,
    changes: Vec<Change>,
    previous: Option<Declaration>,
    desired: Option<Declaration>,
}

impl Plan {
    /// Plans a creation (no previous declaration), a replacement, or a deletion
    /// (no desired declaration).
    ///
    /// `previous` must be the declaration that made the application.
    ///
    /// # Errors
    /// Returns an error if there is no declaration, if the two have different
    /// applications or settings, or if a new application has no resource.
    pub fn new(
        previous: Option<Declaration>,
        desired: Option<Declaration>,
    ) -> Result<Self, PlanError> {
        let application = match (&previous, &desired) {
            (None, None) => return Err(PlanError::NoDeclaration),
            (Some(before), Some(after)) if before.application() != after.application() => {
                return Err(PlanError::Applications {
                    previous: before.application().clone(),
                    desired: after.application().clone(),
                });
            }
            (Some(before), Some(after)) if before.settings() != after.settings() => {
                return Err(PlanError::Settings {
                    application: after.application().clone(),
                });
            }
            (None, Some(new)) if new.resources().is_empty() => {
                return Err(PlanError::NoResources {
                    application: new.application().clone(),
                });
            }
            (Some(declaration), _) | (None, Some(declaration)) => declaration.application().clone(),
        };
        let changes = changes(previous.as_ref(), desired.as_ref());
        let action = match (&previous, &desired) {
            (None, _) => Action::Create,
            (_, None) => Action::Delete,
            _ if changes
                .iter()
                .all(|change| change.action == ResourceAction::Keep) =>
            {
                Action::Unchanged
            }
            _ => Action::Replace,
        };
        Ok(Self {
            application,
            action,
            changes,
            previous,
            desired,
        })
    }

    /// Returns the plan that goes back to the previous declaration.
    ///
    /// # Errors
    /// Returns an error if this plan deletes an application without resources,
    /// because the device cannot create it again.
    pub fn inverse(&self) -> Result<Self, PlanError> {
        Self::new(self.desired.clone(), self.previous.clone())
    }

    #[must_use]
    pub fn application(&self) -> &ApplicationPath {
        &self.application
    }

    #[must_use]
    pub fn action(&self) -> Action {
        self.action
    }

    /// Returns the desired resources in their order, and then the resources
    /// that the plan removes.
    #[must_use]
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    #[must_use]
    pub fn previous(&self) -> Option<&Declaration> {
        self.previous.as_ref()
    }

    #[must_use]
    pub fn desired(&self) -> Option<&Declaration> {
        self.desired.as_ref()
    }
}

fn changes(previous: Option<&Declaration>, desired: Option<&Declaration>) -> Vec<Change> {
    let find = |declaration: Option<&Declaration>, resource: &Resource| {
        declaration.is_some_and(|other| other.resource(&resource.member()).is_some())
    };
    let kept = desired.into_iter().flat_map(Declaration::resources);
    let removed = previous
        .into_iter()
        .flat_map(Declaration::resources)
        .filter(|resource| !find(desired, resource));
    kept.map(|resource| {
        let member = resource.member();
        let Some(before) = previous.and_then(|declaration| declaration.resource(&member)) else {
            return Change {
                resource: member,
                action: ResourceAction::Add,
                properties: Vec::new(),
            };
        };
        let properties = changed_properties(before, resource);
        Change {
            resource: member,
            action: if properties.is_empty() {
                ResourceAction::Keep
            } else {
                ResourceAction::Update
            },
            properties,
        }
    })
    .chain(removed.map(|resource| Change {
        resource: resource.member(),
        action: ResourceAction::Remove,
        properties: Vec::new(),
    }))
    .collect()
}

fn changed_properties(before: &Resource, after: &Resource) -> Vec<String> {
    let mut names = changed_fields(before.properties(), after.properties());
    names.extend(changed_fields(before.settings(), after.settings()));
    names.sort_unstable();
    names
}

fn changed_fields(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<String> {
    let added = after
        .iter()
        .filter(|(name, value)| before.get(*name) != Some(value));
    let removed = before.iter().filter(|(name, _)| !after.contains_key(*name));
    added.chain(removed).map(|(name, _)| name.clone()).collect()
}
