// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_call::{Class, Problem, RetryClass};
use bigip_object::ObjectId;
use bigip_planner::lifecycle::Observation;
use serde::{Serialize, Serializer, ser::SerializeStruct};

use super::{ObservationSource, Plan, PlanError, PreviewStep};

/// A failed read of an object in the plan.
#[derive(Debug)]
pub struct ReadDiagnostic {
    pub id: ObjectId,
    pub problem: Problem,
}

impl Serialize for ReadDiagnostic {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut fields = serializer.serialize_struct("ReadDiagnostic", 5)?;
        fields.serialize_field("id", &self.id)?;
        fields.serialize_field("code", &self.problem.code)?;
        fields.serialize_field("message", &self.problem.message)?;
        fields.serialize_field("class", self.problem.class.as_str())?;
        fields.serialize_field("delivery", self.problem.delivery.as_str())?;
        fields.end()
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
                None => Err(Problem::new(
                    Class::Unsupported,
                    "bigip.read.failed",
                    "no driver for this authority",
                )
                .step(RetryClass::Read)),
            };
            let observation = match result {
                Ok(observation) => observation,
                Err(problem) => {
                    diagnostics.push(ReadDiagnostic {
                        id: id.clone(),
                        problem,
                    });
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
