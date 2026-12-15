// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde::Serialize;

use crate::{
    archive::ArchiveDriver,
    lifecycle::{ObjectId, Observation},
    managed::{ReadDriver, ReadError},
};

#[cfg(not(target_family = "wasm"))]
use crate::managed::ReadSession;

use super::{Plan, PlanError, PreviewStep};

/// An opened, read-only source for one configuration authority.
pub enum AuthorityReader<'a> {
    /// An identified REST, tmsh or archive-backed session.
    #[cfg(not(target_family = "wasm"))]
    Session(&'a ReadSession),
    /// An indexed snapshot.
    Archive(&'a ArchiveDriver),
}

/// A failed observation attached to a planned object.
#[derive(Debug, Serialize)]
pub struct ReadDiagnostic {
    pub id: ObjectId,
    pub message: String,
    pub class: Option<String>,
    pub delivery: Option<String>,
}

impl ReadDiagnostic {
    #[cfg(not(target_family = "wasm"))]
    fn new(id: ObjectId, error: &ReadError) -> Self {
        Self {
            id,
            message: error.to_string(),
            class: error.class().map(|class| format!("{class:?}")),
            delivery: error.delivery().map(|delivery| format!("{delivery:?}")),
        }
    }

    /// WebAssembly reads archives only, so no REST class or delivery applies.
    #[cfg(target_family = "wasm")]
    fn new(id: ObjectId, error: &ReadError) -> Self {
        Self {
            id,
            message: error.to_string(),
            class: None,
            delivery: None,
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
        readers: &BTreeMap<&str, AuthorityReader<'_>>,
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
                #[cfg(not(target_family = "wasm"))]
                Some(AuthorityReader::Session(session)) => {
                    session.observe(Some(writer), id, projection)
                }
                Some(AuthorityReader::Archive(archive)) => {
                    ReadDriver::observe(*archive, writer, id, projection)
                }
                None => Err(ReadError::Driver("no driver for this authority".into())),
            };
            let observation = match result {
                Ok(observation) => observation,
                Err(error) => {
                    diagnostics.push(ReadDiagnostic::new(id.clone(), &error));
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
