// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Messages about applications of the Declarative API.

use bigip_adaptor::codec::declared::{Comparison, ObservedApplication, Plan, PlanError};
use bigip_control::application::declared::{
    ApplicationPath, Declaration, DeclarationError, Resource,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{Failure, refused_input};

#[cfg(not(target_family = "wasm"))]
mod device;
#[cfg(not(target_family = "wasm"))]
mod inventory;
#[cfg(not(target_family = "wasm"))]
pub(crate) use device::{application, applications, check, rehearse};
#[cfg(not(target_family = "wasm"))]
pub use device::{check_message, failure_detail};
#[cfg(not(target_family = "wasm"))]
pub use inventory::DeclaredInventory;

/// A declaration before the library examines it. [`Declaration`] also reads this
/// form, but then an error has only text.
#[derive(Deserialize)]
struct DeclarationInput {
    name: String,
    partition: String,
    resources: Vec<ResourceInput>,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

#[derive(Deserialize)]
struct ResourceInput {
    kind: String,
    properties: Value,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

impl DeclarationInput {
    fn declaration(self) -> Result<Declaration, DeclarationError> {
        let resources = self
            .resources
            .into_iter()
            .map(|resource| {
                Resource::new(&resource.kind, resource.properties)?.with_settings(resource.settings)
            })
            .collect::<Result<_, _>>()?;
        let application = ApplicationPath::new(&self.partition, &self.name)?;
        Declaration::new(application, resources)?.with_settings(self.settings)
    }
}

fn declaration(input: Option<DeclarationInput>) -> Result<Option<Declaration>, DeclarationError> {
    input.map(DeclarationInput::declaration).transpose()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanInput {
    previous: Option<DeclarationInput>,
    desired: Option<DeclarationInput>,
}

impl PlanInput {
    fn plan(self) -> Result<Plan, Failure> {
        Ok(Plan::new(
            declaration(self.previous)?,
            declaration(self.desired)?,
        )?)
    }
}

/// Plans a change from the input of the `declared_plan` operation, which has a
/// `previous` and a `desired` declaration.
///
/// # Errors
/// Returns an error if a declaration is not valid, or if the two do not make a
/// plan.
pub fn plan(input: Value) -> Result<Plan, Failure> {
    serde_json::from_value::<PlanInput>(input)?.plan()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompareInput {
    declaration: DeclarationInput,
    response: Value,
}

/// An application from a saved response, and its difference from a declaration.
#[derive(Debug, Serialize)]
pub struct Compared {
    pub application: ObservedApplication,
    pub comparison: Comparison,
}

/// Compares a declaration with a response that you saved from the device.
///
/// # Errors
/// Returns an error if the declaration is not valid, or if the response is not
/// for its application.
pub fn compare(input: Value) -> Result<Compared, Failure> {
    let CompareInput {
        declaration,
        response,
    } = serde_json::from_value(input)?;
    let declaration = declaration.declaration()?;
    let path = declaration.application();
    let application = ObservedApplication::from_response(path, &response)
        .ok_or_else(|| Failure::invalid(format!("the response is not for {path}")))?;
    Ok(Compared {
        comparison: application.compare(&declaration),
        application,
    })
}

impl From<DeclarationError> for Failure {
    fn from(error: DeclarationError) -> Self {
        let detail = json!(error);
        refused_input(error).with_detail(detail)
    }
}

impl From<PlanError> for Failure {
    fn from(error: PlanError) -> Self {
        let detail = json!(error);
        refused_input(error).with_detail(detail)
    }
}
