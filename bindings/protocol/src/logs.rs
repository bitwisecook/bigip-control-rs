// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shared wire rows for native and browser log evidence.

use bigip_control::logs::{
    ConfigAction, LogEvidence, LogGap, LogSignal, MonitorState, SessionState,
};
use serde::Serialize;

#[repr(u32)]
#[derive(Clone, Copy)]
enum Kind {
    Created = 1,
    Modified,
    Deleted,
    Renamed,
    MonitorUp,
    MonitorDown,
    MonitorChecking,
    MonitorUnknown,
    SessionEnabled,
    SessionDisabled,
    SessionUnknown,
    Interrupted,
    OversizeFrame,
}

/// The wire shape of a single hint or gap. The source and time belong to its batch.
#[derive(Debug, Serialize)]
pub struct LogRow {
    /// The stable signal number, matching the native log ABI.
    pub kind: u32,
    /// The native message code, where reported.
    pub code: Option<&'static str>,
    /// The qualified pool path, when proved.
    pub pool: Option<Box<str>>,
    /// The member identifier, when present.
    pub member: Option<String>,
}

impl From<LogEvidence> for LogRow {
    fn from(entry: LogEvidence) -> Self {
        let (kind, pool, member) = match entry.signal {
            LogSignal::Configuration { action, pool } => {
                let kind = match action {
                    ConfigAction::Create => Kind::Created,
                    ConfigAction::Modify => Kind::Modified,
                    ConfigAction::Delete => Kind::Deleted,
                    ConfigAction::Rename => Kind::Renamed,
                };
                (kind, pool, None)
            }
            LogSignal::Monitor {
                pool,
                member,
                state,
            } => {
                let kind = match state {
                    MonitorState::Up => Kind::MonitorUp,
                    MonitorState::Down => Kind::MonitorDown,
                    MonitorState::Checking => Kind::MonitorChecking,
                    MonitorState::Unknown => Kind::MonitorUnknown,
                };
                (kind, Some(pool), Some(member))
            }
            LogSignal::Session {
                pool,
                member,
                state,
            } => {
                let kind = match state {
                    SessionState::Enabled => Kind::SessionEnabled,
                    SessionState::Disabled => Kind::SessionDisabled,
                    SessionState::Unknown => Kind::SessionUnknown,
                };
                (kind, Some(pool), Some(member))
            }
            LogSignal::Gap(gap) => {
                let kind = match gap {
                    LogGap::Interrupted => Kind::Interrupted,
                    LogGap::OversizeFrame => Kind::OversizeFrame,
                };
                (kind, None, None)
            }
        };
        Self {
            kind: kind as u32,
            code: entry.code,
            pool: pool.and_then(|pool| pool.name),
            member,
        }
    }
}
