// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_model::{
    lifecycle::{ObjectId, Observation},
    observe::{ObservationSource, ReadFailure},
};
use serde::Serialize;

use super::{Plan, PlanError, PreviewStep};

/// A failed observation attached to a planned object.
#[derive(Debug, Serialize)]
pub struct ReadDiagnostic {
    pub id: ObjectId,
    pub message: String,
    pub class: Option<String>,
    pub delivery: Option<String>,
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

/// Proposed changes and the read failures encountered while preparing them.
#[derive(Debug, Serialize)]
pub struct ReaderPreview {
    pub steps: Vec<PreviewStep>,
    pub diagnostics: Vec<ReadDiagnostic>,
}

impl Plan {
    /// Preview using open readers keyed by configuration authority.
    ///
    /// An omitted reader or an individual read failure leaves the observation unknown.
    ///
    /// # Errors
    /// Rejects a reader whose authority is outside this plan.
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
