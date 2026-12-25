// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The baseline-facing read interface for Declarative Onboarding.

use bigip_call::{Call, Problem};
use serde_json::Value as Json;

pub use bigip_planner::baseline::onboarding::{
    Entry, Footprint, History, InspectionFailure, Preview, SideEffect,
};

pub use super::TaskId;

/// The outcome reported by the task service. An unfamiliar or contradictory
/// reply gives no evidence of success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    /// Work is still running.
    Running,
    /// The engine reports that the task completed successfully.
    Succeeded,
    /// The engine reports that the task failed.
    Failed,
    /// The engine's result could not be classified.
    Unknown,
}

/// Task evidence without the declaration or the native diagnostic text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// The ID verified against the requested task.
    pub id: TaskId,
    /// The engine's result.
    pub state: TaskState,
    /// The result code in the JSON body, which can differ from the HTTP status.
    pub result_code: Option<u16>,
    /// A failed task whose message says that DO put back the configuration of
    /// before. DO itself says that such a rollback can be incomplete.
    pub rolled_back: bool,
    /// The message ID of BIG-IP in the errors of the task, such as `01070623`.
    pub message_id: Option<String>,
}

/// The installed DO extension and supported schema range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    /// The installed extension version.
    pub version: String,
    /// The most recent supported declaration schema.
    pub schema_current: String,
    /// The oldest supported declaration schema.
    pub schema_minimum: String,
}

/// Reads DO evidence from the live device.
pub trait OnboardingSource: Send + Sync {
    /// Reads the installed version and supported declaration schemas.
    ///
    /// # Errors
    /// The problem of the driver or an invalid reply.
    fn extension(&self, call: &Call) -> Result<Extension, Problem>;

    /// Compares ownership scope using the last declaration and live inspection.
    ///
    /// # Errors
    /// The problem of the driver or an invalid declaration or reply.
    fn preview(&self, call: &Call, desired: &Json) -> Result<Preview, Problem>;

    /// Reads one task from the authority that received it.
    ///
    /// # Errors
    /// The problem of the driver or a mismatched task reply.
    fn task(&self, call: &Call, id: &TaskId) -> Result<Task, Problem>;
}

/// Builds the transaction edits for DO. The document reference must be
/// immutable at its version. The reviewed declaration contributes its
/// schema and scope. The resolver supplies the actual values at submission.
///
/// # Errors
/// An invalid local document or an unversioned document reference.
pub fn deployment_edits(
    reviewed: &Json,
    token: bigip_call::secret::SecretToken,
) -> Result<[bigip_planner::Edit; 2], Problem> {
    crate::codec::onboarding::deployment_edits(reviewed, token)
}

/// Refuses a document that is not a local DO declaration, or that has a known
/// property with a value of a wrong type.
///
/// # Errors
/// The document is not valid. No value is in the error.
pub fn check_document(document: &Json) -> Result<(), Problem> {
    crate::codec::onboarding::check_document(document)
}
