// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Evidence from provisioned BIG-IP audit and LTM log streams.

use std::{fmt, sync::Arc, time::SystemTime};

use bigip_call::DeviceIdentity;
use bigip_object::ObjectRef;

use bigip_log_evidence::{Decoder, LogSignal as DecodedSignal, Record};

pub use bigip_log_evidence::{
    ConfigAction, LogGap, LogSource, MAX_FRAME_BYTES, MonitorState, SessionState,
};

/// Scope supplied by the host that opened the log stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogOrigin {
    /// The host's management authority for the device.
    pub authority: String,
    /// The physical member and software verified by the host.
    pub device: DeviceIdentity,
    /// The selected source on that member.
    pub source: LogSource,
}

/// The part of a log entry that is safe to retain as a hint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LogSignal {
    /// Successful configuration activity. One operation can emit several hints.
    Configuration {
        /// The observed operation.
        action: ConfigAction,
        /// The exact pool key when the audit record identifies one.
        pool: Option<ObjectRef>,
    },
    /// A pool member monitor changed state.
    Monitor {
        /// The pool named by the log.
        pool: ObjectRef,
        /// The native pool member identifier.
        member: String,
        /// The monitor's reported state.
        state: MonitorState,
    },
    /// A pool member's session changed state.
    Session {
        /// The pool named by the log.
        pool: ObjectRef,
        /// The native pool member identifier.
        member: String,
        /// The session's reported state.
        state: SessionState,
    },
    /// The reader cannot account for every record in this interval.
    Gap(LogGap),
}

/// One timestamped hint or gap. Payload hostnames cannot change its origin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogEvidence {
    /// Identity of the provisioned stream.
    pub origin: Arc<LogOrigin>,
    /// Host receipt time. The native timestamp omits the year and timezone.
    pub received_at: SystemTime,
    /// The eight-digit native code for a recognized entry.
    pub code: Option<&'static str>,
    /// What to reconcile with a subsequent authoritative read.
    pub signal: LogSignal,
}

/// Bounded incremental reader for newline-framed native BIG-IP logs.
///
/// Feed bytes from one provisioned source at a time. The caller owns transport,
/// cancellation, and reconnect policy. Call [`Self::interrupted`] when the
/// source loses continuity, and resume with the first byte of a fresh record.
/// Unrecognized lines are skipped. A hint can prompt a reread or mark cached
/// evidence stale. It cannot establish the state of an object.
pub struct LogReader {
    origin: Arc<LogOrigin>,
    decoder: Decoder,
}

impl fmt::Debug for LogReader {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("LogReader")
            .field("origin", &self.origin)
            .field("decoder", &self.decoder)
            .finish()
    }
}

impl LogReader {
    /// Starts reading at a record boundary for the given verified source.
    #[must_use]
    pub fn new(origin: LogOrigin) -> Self {
        let decoder = Decoder::new(origin.source);
        Self {
            origin: Arc::new(origin),
            decoder,
        }
    }

    /// Supplies a chunk and delivers hints as complete records arrive.
    ///
    /// The callback owns its evidence. The reader keeps at most one bounded
    /// incomplete frame. Payload bytes are never included in the evidence.
    pub fn push(
        &mut self,
        received_at: SystemTime,
        bytes: &[u8],
        mut emit: impl FnMut(LogEvidence),
    ) {
        self.decoder.push(bytes, |record| {
            emit(evidence(&self.origin, received_at, record));
        });
    }

    /// Reports lost continuity and discards any incomplete record.
    #[must_use]
    pub fn interrupted(&mut self, received_at: SystemTime) -> LogEvidence {
        evidence(&self.origin, received_at, self.decoder.interrupted())
    }
}

fn pool_key(path: Box<str>) -> ObjectRef {
    ObjectRef {
        kind: crate::POOL.into(),
        name: Some(path),
        parent: None,
    }
}

fn evidence(origin: &Arc<LogOrigin>, received_at: SystemTime, record: Record) -> LogEvidence {
    let signal = match record.signal {
        DecodedSignal::Configuration { action, pool } => LogSignal::Configuration {
            action,
            pool: pool.map(pool_key),
        },
        DecodedSignal::Monitor {
            pool,
            member,
            state,
        } => LogSignal::Monitor {
            pool: pool_key(pool),
            member,
            state,
        },
        DecodedSignal::Session {
            pool,
            member,
            state,
        } => LogSignal::Session {
            pool: pool_key(pool),
            member,
            state,
        },
        DecodedSignal::Gap(gap) => LogSignal::Gap(gap),
    };
    LogEvidence {
        origin: origin.clone(),
        received_at,
        code: record.code,
        signal,
    }
}
