// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;

use bigip_control::application::association::{self, Index, Lookup, Observation, Resolver};
use bigip_control::{Call, Class, ObjectId, Problem};
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;

fn thrown(problem: Problem) -> JsValue {
    JsValue::from_str(&bigip_control::record::record(&problem.into()).to_string())
}

#[derive(Debug)]
struct Scope(BTreeSet<String>);

impl Scope {
    fn parse(json: &str) -> Result<Self, JsValue> {
        let authorities: Vec<String> = decode(json)?;
        let mut scope = BTreeSet::new();
        if authorities.is_empty()
            || !authorities.into_iter().all(|authority| {
                !authority.trim().is_empty() && !authority.contains('\0') && scope.insert(authority)
            })
        {
            return Err(thrown(invalid("expected distinct estate authorities")));
        }
        Ok(Self(scope))
    }

    fn object(&self, id: &ObjectId) -> Result<(), JsValue> {
        if !self.0.contains(&id.authority) {
            return Err(thrown(
                Problem::new(
                    Class::NotFound,
                    "bigip.adaptor.authority",
                    "unknown estate authority",
                )
                .target(&id.authority),
            ));
        }
        let mut part = Some(&id.object);
        while let Some(object) = part {
            if object
                .name
                .as_deref()
                .is_some_and(|name| name.contains('\0'))
            {
                return Err(thrown(invalid("object names must not contain NUL bytes")));
            }
            part = object.parent.as_deref();
        }
        Ok(())
    }

    fn checked_selector(&self, json: &str) -> Result<Lookup, JsValue> {
        let selector = decode(json)?;
        if let Lookup::Object(id) = &selector {
            self.object(id)?;
        }
        Ok(selector)
    }

    fn checked_sources(&self, json: &str) -> Result<Vec<Observation>, JsValue> {
        let sources: Vec<Observation> = decode(json)?;
        for row in sources.iter().flat_map(|source| &source.associations) {
            self.object(&row.object)?;
        }
        Ok(sources)
    }
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.observation.invalid", message)
}

fn decode<T: DeserializeOwned>(json: &str) -> Result<T, JsValue> {
    serde_json::from_str(json).map_err(|error| thrown(invalid(error.to_string())))
}

struct ExactAnswer(Vec<Observation>);

impl Resolver for ExactAnswer {
    fn observe(&self, _: &Call, _: &Lookup) -> Result<Vec<Observation>, Problem> {
        Ok(self.0.clone())
    }
}

fn report(resolver: &dyn Resolver, selector: Lookup) -> Result<String, JsValue> {
    let answer = association::lookup(&Call::new(), resolver, selector).map_err(thrown)?;
    serde_json::to_string(&answer).map_err(|error| thrown(invalid(error.to_string())))
}

/// Verifies caller-supplied evidence for a single exact lookup.
///
/// # Errors
/// Returns a problem for invalid or out-of-scope evidence.
#[wasm_bindgen(js_name = verifyWorkloadAssociations)]
pub fn verify_workload_associations(
    authorities: &str,
    selector: &str,
    sources: &str,
) -> Result<String, JsValue> {
    let scope = Scope::parse(authorities)?;
    let selector = scope.checked_selector(selector)?;
    report(&ExactAnswer(scope.checked_sources(sources)?), selector)
}

/// An offline snapshot indexed by workload and authority-qualified object.
#[derive(Debug)]
#[wasm_bindgen]
pub struct NativeAssociationIndex {
    scope: Scope,
    index: Index,
}

#[wasm_bindgen]
impl NativeAssociationIndex {
    /// Copies and indexes the complete caller-provided snapshot.
    ///
    /// # Errors
    /// Returns a problem for invalid or out-of-scope evidence.
    #[wasm_bindgen(constructor)]
    pub fn new(authorities: &str, sources: &str) -> Result<NativeAssociationIndex, JsValue> {
        let scope = Scope::parse(authorities)?;
        let index = Index::new(&Call::new(), scope.checked_sources(sources)?).map_err(thrown)?;
        Ok(Self { scope, index })
    }

    /// Returns verified evidence for one endpoint.
    ///
    /// # Errors
    /// Returns a problem for an invalid or out-of-scope selector.
    pub fn lookup(&self, selector: &str) -> Result<String, JsValue> {
        report(&self.index, self.scope.checked_selector(selector)?)
    }
}
