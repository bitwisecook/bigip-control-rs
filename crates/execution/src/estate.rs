// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The record of an estate transaction (layers.md "Estate transactions"):
//! a virtual transaction on each participant, a durable decision, then the
//! switches in the order of the release. The decision record is the commit
//! point of the estate. Before it, a failure aborts every participant;
//! after it, the release policy decides.

use serde::{Deserialize, Serialize};

/// What the coordinator does when a participant refuses after the
/// decision.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ReleasePolicy {
    /// Switch back each participant that committed. The default.
    #[default]
    Revert,
    /// Keep the switched participants, and report the others for a
    /// decision.
    Hold,
    /// Prepare the refused participant again, and switch it.
    Retry,
}

impl ReleasePolicy {
    /// The name in records and bindings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Revert => "revert",
            Self::Hold => "hold",
            Self::Retry => "retry",
        }
    }

    /// The policy of a name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "revert" => Some(Self::Revert),
            "hold" => Some(Self::Hold),
            "retry" => Some(Self::Retry),
            _ => None,
        }
    }
}

/// Where one participant stands.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// Its prepare runs.
    Preparing,
    /// Every step before its switch committed, and it holds its locks.
    Prepared,
    /// It stopped before its switch, and removed what it staged.
    Aborted,
    /// Its switch committed.
    Switched,
    /// Its switch did not commit.
    Refused,
    /// Its switch was possibly applied; a recovery resolves it.
    InDoubt,
    /// Its switch committed, and a switch back reverted it.
    Reverted,
}

impl Phase {
    /// The name in records and bindings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Prepared => "prepared",
            Self::Aborted => "aborted",
            Self::Switched => "switched",
            Self::Refused => "refused",
            Self::InDoubt => "in-doubt",
            Self::Reverted => "reverted",
        }
    }
}

/// One participant: a device and its virtual transaction.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Participant {
    /// The authority of the device.
    pub authority: String,
    /// The request ID of its transaction.
    pub request_id: String,
    /// The run of its transaction, once admitted.
    pub run: Option<String>,
    /// Where it stands.
    pub phase: Phase,
    /// The runs that prepared it again, for the policy `retry`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retries: Vec<String>,
    /// The run of its switch back, for the policy `revert`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revert: Option<String>,
    /// The serving path whose traffic this participant moves, for the
    /// switch on the DNS device that is the traffic commit point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traffic: Option<String>,
}

impl Participant {
    /// The name of the participant: the authority of a device, or
    /// `traffic:<path>` for the traffic switch of a serving path.
    #[must_use]
    pub fn label(&self) -> String {
        self.traffic
            .as_ref()
            .map_or_else(|| self.authority.clone(), |path| format!("traffic:{path}"))
    }
}

/// Where the estate transaction stands.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EstateState {
    /// The participants prepare.
    Preparing,
    /// Every participant prepared, and no decision is recorded.
    Prepared,
    /// The decision `commit` is recorded; the switches run.
    Decided,
    /// Every participant switched.
    Committed,
    /// No participant switched: the run stopped before the decision.
    Aborted,
    /// A participant refused after the decision, and the policy acted.
    Partial,
}

impl EstateState {
    /// True for a state that does not change again.
    #[must_use]
    pub const fn is_final(self) -> bool {
        matches!(self, Self::Committed | Self::Aborted | Self::Partial)
    }

    /// The name in records and bindings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Prepared => "prepared",
            Self::Decided => "decided",
            Self::Committed => "committed",
            Self::Aborted => "aborted",
            Self::Partial => "partial",
        }
    }
}

/// One estate transaction, as the journal keeps it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EstateRecord {
    /// The ID.
    pub id: String,
    /// The release.
    pub release: String,
    /// The stage.
    pub stage: String,
    /// The epoch of the coordinator. A coordinator that takes the run
    /// again makes it higher.
    pub epoch: u64,
    /// The release policy.
    pub policy: ReleasePolicy,
    /// The participants, in the order of the release.
    pub participants: Vec<Participant>,
    /// Seconds since 1970 of the decision `commit`: the commit point.
    pub decision: Option<u64>,
    /// The state.
    pub state: EstateState,
    /// The first failure: the authority, the code and the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_failure: Option<(String, String, String)>,
}

impl EstateRecord {
    /// A new record, with every participant preparing.
    #[must_use]
    pub fn new(
        release: &str,
        stage: &str,
        policy: ReleasePolicy,
        participants: &[(String, String)],
    ) -> Self {
        Self {
            id: format!(
                "estate-{}",
                &crate::run_id(&format!("{release}/{stage}"))[4..]
            ),
            release: release.into(),
            stage: stage.into(),
            epoch: 1,
            policy,
            participants: participants
                .iter()
                .map(|(authority, request_id)| Participant {
                    authority: authority.clone(),
                    request_id: request_id.clone(),
                    run: None,
                    phase: Phase::Preparing,
                    retries: vec![],
                    revert: None,
                    traffic: None,
                })
                .collect(),
            decision: None,
            state: EstateState::Preparing,
            first_failure: None,
        }
    }

    /// Records the first failure, and keeps an earlier one.
    pub fn failed(&mut self, authority: &str, code: &str, message: &str) {
        if self.first_failure.is_none() {
            self.first_failure = Some((authority.into(), code.into(), message.into()));
        }
    }
}
