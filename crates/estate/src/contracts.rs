// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Versioned contracts for estate questions and effects.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

/// The four ways an estate extension supplies a result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Shape {
    Read,
    Hold,
    Change,
    Rule,
}

/// One operation in a registered lifecycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Method {
    Read,
    Ensure,
    Inspect,
    Renew,
    Commit,
    Release,
    Retire,
    Apply,
    Evaluate,
}

impl Shape {
    fn supports(self, method: Method) -> bool {
        matches!(
            (self, method),
            (Self::Read, Method::Read)
                | (
                    Self::Hold,
                    Method::Ensure
                        | Method::Inspect
                        | Method::Renew
                        | Method::Commit
                        | Method::Release
                        | Method::Retire
                )
                | (Self::Change, Method::Apply | Method::Inspect)
                | (Self::Rule, Method::Evaluate)
        )
    }

    fn required(self) -> &'static [Method] {
        match self {
            Self::Read => &[Method::Read],
            Self::Hold => &[Method::Ensure, Method::Inspect],
            Self::Change => &[Method::Apply, Method::Inspect],
            Self::Rule => &[Method::Evaluate],
        }
    }
}

/// Declared intent for a requirement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disposition {
    Read,
    Pinned,
    Ensure,
}

/// An exact contract and its local operation.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct OperationKey {
    pub contract: String,
    pub operation: String,
}

/// A named field in a strictly typed record.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Field {
    pub kind: ValueType,
    pub required: bool,
}

/// Types shared by construction inputs and provider descriptors.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum ValueType {
    Boolean,
    Text,
    Unsigned {
        min: u64,
        max: u64,
    },
    Choice(BTreeSet<String>),
    Sequence {
        element: Box<Self>,
        min: usize,
        max: usize,
    },
    Record(BTreeMap<String, Field>),
}

/// A field-level type error. The path is relative to the argument or answer.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("{path}: {reason}")]
pub struct TypeError {
    pub path: String,
    pub reason: &'static str,
}

impl ValueType {
    /// Check a supplied value without converting it or supplying a default.
    ///
    /// # Errors
    ///
    /// Reports missing or extra record fields, range violations and type
    /// mismatches at their source paths.
    pub fn check(&self, value: &Value) -> Result<(), TypeError> {
        self.check_at(value, "")
    }

    fn check_at(&self, value: &Value, path: &str) -> Result<(), TypeError> {
        let fault = |reason| TypeError {
            path: path.into(),
            reason,
        };
        match self {
            Self::Boolean if value.is_boolean() => Ok(()),
            Self::Text if value.as_str().is_some_and(|text| !text.is_empty()) => Ok(()),
            Self::Unsigned { min, max }
                if value.as_u64().is_some_and(|n| (*min..=*max).contains(&n)) =>
            {
                Ok(())
            }
            Self::Choice(choices) if value.as_str().is_some_and(|text| choices.contains(text)) => {
                Ok(())
            }
            Self::Sequence { element, min, max } => {
                let items = value
                    .as_array()
                    .ok_or_else(|| fault("expected a sequence"))?;
                if !(*min..=*max).contains(&items.len()) {
                    return Err(fault("sequence violates cardinality"));
                }
                for (index, item) in items.iter().enumerate() {
                    element.check_at(item, &child(path, &index.to_string()))?;
                }
                Ok(())
            }
            Self::Record(fields) => {
                let object = value
                    .as_object()
                    .ok_or_else(|| fault("expected a record"))?;
                for (name, value) in object {
                    let path = child(path, name);
                    let field = fields.get(name).ok_or_else(|| TypeError {
                        path: path.clone(),
                        reason: "unknown field",
                    })?;
                    field.kind.check_at(value, &path)?;
                }
                for (name, field) in fields {
                    if field.required && !object.contains_key(name) {
                        return Err(TypeError {
                            path: child(path, name),
                            reason: "required field is missing",
                        });
                    }
                }
                Ok(())
            }
            Self::Boolean => Err(fault("expected a boolean")),
            Self::Text => Err(fault("expected a nonempty string")),
            Self::Unsigned { .. } => Err(fault("expected an unsigned integer in range")),
            Self::Choice(_) => Err(fault("value is outside the declared choice set")),
        }
    }
}

/// A typed operation independent of its provider binding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Operation {
    pub method: Method,
    pub request: ValueType,
    pub response: ValueType,
}

/// One versioned provider contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Contract {
    pub shape: Shape,
    pub operations: BTreeMap<String, Operation>,
}

/// Selected route and actual operation support for one provider registration.
/// The owner supplies this record through the host boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Binding {
    pub pin: String,
    pub source: String,
    pub purpose: String,
    pub scope: BTreeMap<String, String>,
    pub operations: BTreeSet<OperationKey>,
}

/// A question whose operation, scope and input have passed the same checks any
/// supplied answer or stock reader is subject to.
pub struct ReadQuestion<'a> {
    operation: OperationKey,
    binding: &'a Binding,
    query: &'a Value,
    answer: &'a ValueType,
    disposition: Disposition,
}

impl std::fmt::Debug for ReadQuestion<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("ReadQuestion")
            .field("operation", &self.operation)
            .field("binding", &self.binding.pin)
            .finish_non_exhaustive()
    }
}

impl ReadQuestion<'_> {
    #[must_use]
    pub const fn operation(&self) -> &OperationKey {
        &self.operation
    }

    #[must_use]
    pub const fn binding(&self) -> &Binding {
        self.binding
    }

    #[must_use]
    pub const fn disposition(&self) -> Disposition {
        self.disposition
    }

    #[must_use]
    pub const fn query(&self) -> &Value {
        self.query
    }

    /// Check the domain payload independently of observation evidence.
    ///
    /// # Errors
    ///
    /// Reports a payload that does not match the registered response type.
    pub fn check_answer(&self, answer: &Value) -> Result<(), TypeError> {
        self.answer.check(answer)
    }
}

/// Portable operation metadata. This directory owns no callbacks or effect
/// permissions and cannot acquire a reservation or execute a conditional write.
#[derive(Debug, Default)]
pub struct Registry(BTreeMap<String, Contract>);

#[derive(Debug, Eq, Error, PartialEq)]
pub enum ContractError {
    #[error("invalid provider contract lifecycle")]
    InvalidLifecycle,
    #[error("contract already registered with different contents")]
    ChangedContract,
    #[error("operation unavailable under the selected contract")]
    UnknownOperation,
    #[error("the operation is not a read permitted by this expression")]
    ReadRequiresMutation,
    #[error("operation outside the selected purpose, route or scope")]
    OutsideBinding,
    #[error(transparent)]
    Type(#[from] TypeError),
}

/// An exact operation selected for a typed read expression.
#[derive(Debug)]
pub struct ReadRequest<'a> {
    pub operation: OperationKey,
    pub disposition: Disposition,
    pub purpose: &'a str,
    pub scope: &'a BTreeMap<String, String>,
    pub query: &'a Value,
}

impl Registry {
    /// Register immutable descriptor metadata and its supported lifecycle.
    ///
    /// # Errors
    ///
    /// Rejects inconsistent, incomplete or changed contract definitions.
    pub fn register(&mut self, name: &str, contract: Contract) -> Result<(), ContractError> {
        if !name
            .rsplit_once('@')
            .is_some_and(|(family, version)| !family.is_empty() && !version.is_empty())
            || contract.operations.iter().any(|(name, operation)| {
                name.is_empty() || !contract.shape.supports(operation.method)
            })
            || contract.shape.required().iter().any(|method| {
                !contract
                    .operations
                    .values()
                    .any(|operation| operation.method == *method)
            })
        {
            return Err(ContractError::InvalidLifecycle);
        }
        match self.0.entry(name.into()) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(contract);
            }
            std::collections::btree_map::Entry::Occupied(slot) if slot.get() != &contract => {
                return Err(ContractError::ChangedContract);
            }
            std::collections::btree_map::Entry::Occupied(_) => {}
        }
        Ok(())
    }

    /// Create a typed question. The caller chooses a binding after applying its
    /// authenticated purpose and route grants.
    ///
    /// # Errors
    ///
    /// Fails before any callback for unknown operations, mutations, instances
    /// outside the query scope or incompatible requests.
    pub fn read<'a>(
        &'a self,
        request: ReadRequest<'a>,
        binding: &'a Binding,
    ) -> Result<ReadQuestion<'a>, ContractError> {
        let operation = self
            .0
            .get(&request.operation.contract)
            .and_then(|contract| contract.operations.get(&request.operation.operation))
            .ok_or(ContractError::UnknownOperation)?;
        if operation.method != Method::Read {
            return Err(ContractError::ReadRequiresMutation);
        }
        if binding.purpose != request.purpose
            || binding.pin.is_empty()
            || binding.source.is_empty()
            || !binding.operations.contains(&request.operation)
            || binding.scope.is_empty()
            || !binding
                .scope
                .iter()
                .all(|(field, allowed)| request.scope.get(field) == Some(allowed))
        {
            return Err(ContractError::OutsideBinding);
        }
        operation.request.check(request.query)?;
        Ok(ReadQuestion {
            operation: request.operation,
            binding,
            query: request.query,
            answer: &operation.response,
            disposition: request.disposition,
        })
    }
}

pub(crate) fn child(parent: &str, key: &str) -> String {
    format!("{parent}/{}", key.replace('~', "~0").replace('/', "~1"))
}
