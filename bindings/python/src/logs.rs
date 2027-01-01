// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! In-process decoding for the Python log evidence interface.

use std::time::{Duration, SystemTime};

use bigip_control::{
    DeviceIdentity,
    logs::{
        ConfigAction, LogEvidence, LogGap, LogOrigin, LogReader, LogSignal, LogSource,
        MAX_FRAME_BYTES, MonitorState, SessionState,
    },
};
use pyo3::{exceptions::PyValueError, prelude::*};

use crate::key::PyKey;

#[pyclass(module = "bigip_control._native", name = "_LogReader")]
pub(crate) struct PyLogReader(LogReader);

type Row = (
    &'static str,
    Option<&'static str>,
    Option<PyKey>,
    Option<String>,
);

fn row(entry: LogEvidence) -> Row {
    let (kind, pool, member) = match entry.signal {
        LogSignal::Configuration { action, pool } => {
            let kind = match action {
                ConfigAction::Create => "created",
                ConfigAction::Modify => "modified",
                ConfigAction::Delete => "deleted",
                ConfigAction::Rename => "renamed",
            };
            (kind, pool, None)
        }
        LogSignal::Monitor {
            pool,
            member,
            state,
        } => {
            let kind = match state {
                MonitorState::Up => "monitor-up",
                MonitorState::Down => "monitor-down",
                MonitorState::Checking => "monitor-checking",
                MonitorState::Unknown => "monitor-unknown",
            };
            (kind, Some(pool), Some(member))
        }
        LogSignal::Session {
            pool,
            member,
            state,
        } => {
            let kind = match state {
                SessionState::Enabled => "session-enabled",
                SessionState::Disabled => "session-disabled",
                SessionState::Unknown => "session-unknown",
            };
            (kind, Some(pool), Some(member))
        }
        LogSignal::Gap(gap) => {
            let kind = match gap {
                LogGap::Interrupted => "interrupted",
                LogGap::OversizeFrame => "oversize-frame",
            };
            (kind, None, None)
        }
    };
    (kind, entry.code, pool.map(PyKey), member)
}

fn time(received_at_us: u64) -> PyResult<SystemTime> {
    SystemTime::UNIX_EPOCH
        .checked_add(Duration::from_micros(received_at_us))
        .ok_or_else(|| PyValueError::new_err("log receipt time is outside the platform range"))
}

#[pymethods]
impl PyLogReader {
    #[new]
    fn new(
        source: &str,
        authority: String,
        member: String,
        version: String,
        build: String,
    ) -> PyResult<Self> {
        let source = match source {
            "audit" => LogSource::Audit,
            "ltm" => LogSource::Ltm,
            _ => return Err(PyValueError::new_err("unknown log source")),
        };
        if [&authority, &member, &version, &build]
            .iter()
            .any(|value| value.is_empty() || value.contains('\0'))
        {
            return Err(PyValueError::new_err(
                "log origin fields require nonempty text without NUL",
            ));
        }
        Ok(Self(LogReader::new(LogOrigin {
            source,
            authority,
            device: DeviceIdentity {
                member,
                version,
                build,
            },
        })))
    }

    fn push(&mut self, data: &[u8], received_at_us: u64) -> PyResult<Vec<Row>> {
        if data.len() > MAX_FRAME_BYTES {
            return Err(PyValueError::new_err("log chunk exceeds 16 KiB"));
        }
        let mut rows = Vec::new();
        self.0
            .push(time(received_at_us)?, data, |event| rows.push(row(event)));
        Ok(rows)
    }

    fn interrupted(&mut self, received_at_us: u64) -> PyResult<Row> {
        Ok(row(self.0.interrupted(time(received_at_us)?)))
    }
}
