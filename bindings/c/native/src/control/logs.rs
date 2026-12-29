// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Native log evidence without a transport or subprocess.

use std::{
    ffi::{CString, c_char},
    sync::Arc,
    time::{Duration, SystemTime},
};

use bigip_control::{
    DeviceIdentity,
    logs::{
        ConfigAction, LogEvidence, LogGap, LogOrigin, LogReader, LogSignal, LogSource,
        MAX_FRAME_BYTES, MonitorState, SessionState,
    },
};

use crate::ffi::{Out, array};

use super::{
    ErrorOut,
    error::{Outcome, borrowed, invalid, status, text},
    value::text_in,
};

#[repr(C)]
pub struct CLogOrigin {
    source: u32,
    authority: *const c_char,
    member: *const c_char,
    version: *const c_char,
    build: *const c_char,
}

struct Origin {
    source: u32,
    authority: CString,
    member: CString,
    version: CString,
    build: CString,
}

impl Origin {
    fn view(&self) -> CLogOrigin {
        CLogOrigin {
            source: self.source,
            authority: self.authority.as_ptr(),
            member: self.member.as_ptr(),
            version: self.version.as_ptr(),
            build: self.build.as_ptr(),
        }
    }
}

pub struct Reader {
    reader: LogReader,
    origin: Arc<Origin>,
}

pub struct Batch {
    origin: Arc<Origin>,
    received_at_ms: u64,
    rows: Vec<Row>,
}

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

struct Row {
    kind: Kind,
    code: Option<CString>,
    pool: Option<CString>,
    member: Option<CString>,
}

impl From<LogEvidence> for Row {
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
            kind,
            code: entry.code.map(text),
            pool: pool
                .as_ref()
                .and_then(|pool| pool.name.as_deref())
                .map(text),
            member: member.as_deref().map(text),
        }
    }
}

#[repr(C)]
pub struct CLogEvidence {
    kind: u32,
    code: *const c_char,
    pool: *const c_char,
    member: *const c_char,
}

fn time(received_at_ms: u64) -> Outcome<SystemTime> {
    SystemTime::UNIX_EPOCH
        .checked_add(Duration::from_millis(received_at_ms))
        .ok_or_else(|| invalid("log receipt time is outside the platform range"))
}

/// Creates a reader and copies the origin strings.
///
/// # Safety
/// The origin strings must be readable, terminated UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_log_reader_new(
    input: Option<&CLogOrigin>,
    out: Out<'_, Option<Box<Reader>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let input = input.ok_or_else(|| invalid("missing log origin"))?;
        let source = match input.source {
            1 => LogSource::Audit,
            2 => LogSource::Ltm,
            _ => return Err(invalid("unknown log source")),
        };
        // SAFETY: the caller supplies readable terminated strings.
        let (authority, member, version, build) = unsafe {
            (
                text_in(input.authority, "log authority")?,
                text_in(input.member, "log member")?,
                text_in(input.version, "log version")?,
                text_in(input.build, "log build")?,
            )
        };
        if [authority, member, version, build]
            .iter()
            .any(|value| value.is_empty())
        {
            return Err(invalid("log origin fields must not be empty"));
        }
        let reader = LogReader::new(LogOrigin {
            authority: authority.into(),
            device: DeviceIdentity {
                member: member.into(),
                version: version.into(),
                build: build.into(),
            },
            source,
        });
        Ok(Reader {
            reader,
            origin: Arc::new(Origin {
                source: input.source,
                authority: text(authority),
                member: text(member),
                version: text(version),
                build: text(build),
            }),
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_log_reader_free(_: Option<Box<Reader>>) {}

/// Supplies a bounded chunk.
///
/// # Safety
/// The byte pointer must be readable for the supplied length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_log_reader_push(
    reader: Option<&mut Reader>,
    bytes: *const u8,
    length: usize,
    received_at_ms: u64,
    out: Out<'_, Option<Box<Batch>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let reader = reader.ok_or_else(|| invalid("missing log reader"))?;
        if length > MAX_FRAME_BYTES {
            return Err(invalid("log chunk exceeds 16 KiB"));
        }
        let received_at = time(received_at_ms)?;
        // SAFETY: the caller supplies a readable counted buffer.
        let bytes = unsafe { array(bytes, length, "invalid log bytes") }
            .map_err(|error| invalid(error.to_string()))?;
        let mut rows = Vec::new();
        reader
            .reader
            .push(received_at, bytes, |event| rows.push(event.into()));
        Ok(Batch {
            origin: reader.origin.clone(),
            received_at_ms,
            rows,
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_log_reader_interrupted(
    reader: Option<&mut Reader>,
    received_at_ms: u64,
    out: Out<'_, Option<Box<Batch>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let reader = reader.ok_or_else(|| invalid("missing log reader"))?;
        let received_at = time(received_at_ms)?;
        Ok(Batch {
            origin: reader.origin.clone(),
            received_at_ms,
            rows: vec![reader.reader.interrupted(received_at).into()],
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_log_batch_free(_: Option<Box<Batch>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_log_batch_origin(batch: Option<&Batch>, out: Out<'_, CLogOrigin>) -> bool {
    if let (Some(batch), Some(out)) = (batch, out) {
        out.write(batch.origin.view());
        true
    } else {
        false
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_log_batch_received_at_ms(batch: Option<&Batch>) -> u64 {
    batch.map_or(0, |batch| batch.received_at_ms)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_log_batch_count(batch: Option<&Batch>) -> usize {
    batch.map_or(0, |batch| batch.rows.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_log_batch_at(
    batch: Option<&Batch>,
    index: usize,
    out: Out<'_, CLogEvidence>,
) -> bool {
    if let (Some(row), Some(out)) = (batch.and_then(|batch| batch.rows.get(index)), out) {
        out.write(CLogEvidence {
            kind: row.kind as u32,
            code: borrowed(row.code.as_ref()),
            pool: borrowed(row.pool.as_ref()),
            member: borrowed(row.member.as_ref()),
        });
        true
    } else {
        false
    }
}
