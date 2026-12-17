// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_model::{
    lifecycle::{ObjectId, Observation},
    observe::{Class, Delivery, ObservationSource, ReadFailure},
};
use serde::Serialize;

use super::{Plan, PlanError, PreviewStep};

/// A failed read of an object in the plan.
#[derive(Debug, Serialize)]
pub struct ReadDiagnostic {
    pub id: ObjectId,
    pub message: String,
    pub class: Option<Class>,
    pub delivery: Option<Delivery>,
}

impl ReadDiagnostic {
    fn new(id: ObjectId, failure: ReadFailure) -> Self {
        Self {
            id,
            message: failure.message,
            class: failure.class,
            delivery: failure.delivery,
        }
    }
}

/// The planned changes, and the reads that failed.
#[derive(Debug, Serialize)]
pub struct ReaderPreview {
    pub steps: Vec<PreviewStep>,
    pub diagnostics: Vec<ReadDiagnostic>,
}

impl Plan {
    /// Reads each object through the reader of its authority, then previews the
    /// plan.
    ///
    /// If an authority has no reader or a read fails, the observation is
    /// `Unknown`.
    ///
    /// # Errors
    /// Returns an error if a reader is for an authority that is not in the
    /// plan.
    pub fn preview_readers(
        &self,
        readers: &BTreeMap<&str, &dyn ObservationSource>,
    ) -> Result<ReaderPreview, PlanError> {
        if let Some(authority) = readers
            .keys()
            .find(|key| !self.manifest.authorities.contains_key(**key))
        {
            return Err(PlanError::Invalid(format!("unknown authority {authority}")));
        }
        let mut observed = BTreeMap::new();
        let mut diagnostics = Vec::new();
        for step in self.steps() {
            let id = &step.object.id;
            let writer = &self.manifest.authorities[&id.authority].writer;
            let projection = &step.object.desired;
            let result = match readers.get(id.authority.as_str()) {
                Some(reader) => reader.observe(writer, id, projection),
                None => Err(ReadFailure::new("no driver for this authority")),
            };
            let observation = match result {
                Ok(observation) => observation,
                Err(error) => {
                    diagnostics.push(ReadDiagnostic::new(id.clone(), error));
                    Observation::Unknown
                }
            };
            observed.insert(id.clone(), observation);
        }
        Ok(ReaderPreview {
            steps: self.preview(&observed),
            diagnostics,
        })
    }
}
