// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Incremental decoding of provisioned, newline-framed BIG-IP log data.
//!
//! The host supplies the verified stream scope, receipt times, and transport.

use std::fmt;

/// The largest accepted native log line, excluding the terminating newline.
pub const MAX_FRAME_BYTES: usize = 16 * 1024;

/// Which device log a host is following.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogSource {
    /// The native audit log.
    Audit,
    /// The native LTM log.
    Ltm,
}

/// A successful configuration operation reported in the audit log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigAction {
    /// An object was created.
    Create,
    /// An object was modified.
    Modify,
    /// An object was deleted.
    Delete,
    /// An object was renamed. Both names may need to be rediscovered.
    Rename,
}

/// The health state reported by a pool member's monitor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MonitorState {
    /// The monitor reports up.
    Up,
    /// The monitor reports down.
    Down,
    /// The monitor is checking.
    Checking,
    /// The monitor reported an unrecognized state.
    Unknown,
}

/// The administrative session state reported for a pool member.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionState {
    /// The session is enabled.
    Enabled,
    /// The session is disabled.
    Disabled,
    /// The session reported an unrecognized state.
    Unknown,
}

/// A discontinuity that calls for reconciliation with a fresh observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogGap {
    /// The host reported that continuity was lost, for example on reconnect.
    Interrupted,
    /// A frame exceeded the byte limit and was discarded.
    OversizeFrame,
}

/// The part of a log entry that is safe to retain as a hint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LogSignal {
    /// Successful configuration activity. One operation can emit several hints.
    Configuration {
        /// The observed operation.
        action: ConfigAction,
        /// The exact qualified pool path when the audit record identifies one.
        pool: Option<Box<str>>,
    },
    /// A pool member monitor changed state.
    Monitor {
        /// The pool named by the log.
        pool: Box<str>,
        /// The native pool member identifier.
        member: String,
        /// The monitor's reported state.
        state: MonitorState,
    },
    /// A pool member's session changed state.
    Session {
        /// The pool named by the log.
        pool: Box<str>,
        /// The native pool member identifier.
        member: String,
        /// The session's reported state.
        state: SessionState,
    },
    /// The reader cannot account for every record in this interval.
    Gap(LogGap),
}

/// A decoded record or continuity gap.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    /// The native message code for a recognized record.
    pub code: Option<&'static str>,
    /// What to reconcile with a subsequent authoritative read.
    pub signal: LogSignal,
}

/// Decodes one provisioned native file at a time.
///
/// Unrecognized records are skipped. The host owns transport and reconnect
/// policy and calls [`Self::interrupted`] when continuity is lost.
pub struct Decoder {
    source: LogSource,
    frame: Vec<u8>,
    discarding: bool,
}

impl fmt::Debug for Decoder {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Decoder")
            .field("source", &self.source)
            .field("buffered_bytes", &self.frame.len())
            .field("discarding", &self.discarding)
            .finish()
    }
}

impl Decoder {
    /// Starts reading at a record boundary for the provisioned native file.
    #[must_use]
    pub const fn new(source: LogSource) -> Self {
        Self {
            source,
            frame: Vec::new(),
            discarding: false,
        }
    }

    /// Delivers owned hints for complete records and a gap for each oversized frame.
    ///
    /// The decoder keeps at most one bounded incomplete frame.
    pub fn push(&mut self, bytes: &[u8], mut emit: impl FnMut(Record)) {
        for segment in bytes.split_inclusive(|byte| *byte == b'\n') {
            let (complete, content) = segment
                .strip_suffix(b"\n")
                .map_or((false, segment), |content| (true, content));
            if !self.discarding {
                if content.len() > MAX_FRAME_BYTES - self.frame.len() {
                    self.frame.clear();
                    self.discarding = true;
                    emit(gap(LogGap::OversizeFrame));
                } else {
                    self.frame.extend_from_slice(content);
                }
            }
            if complete {
                if let Some((code, signal)) = decode(self.source, &self.frame) {
                    emit(Record {
                        code: Some(code),
                        signal,
                    });
                }
                self.frame.clear();
                self.discarding = false;
            }
        }
    }

    /// Drops an incomplete record and signals that the host must reconcile.
    #[must_use]
    pub fn interrupted(&mut self) -> Record {
        self.frame.clear();
        self.discarding = false;
        gap(LogGap::Interrupted)
    }
}

fn gap(kind: LogGap) -> Record {
    Record {
        code: None,
        signal: LogSignal::Gap(kind),
    }
}

fn decode(source: LogSource, frame: &[u8]) -> Option<(&'static str, LogSignal)> {
    let line = std::str::from_utf8(frame).ok()?.trim_end_matches('\r');
    if line.contains(char::is_control) {
        return None;
    }
    let (header, message) = line.split_once(": ")?;
    let app = header.split_ascii_whitespace().next_back()?;
    let app = match app.split_once('[') {
        Some((app, pid)) if pid.strip_suffix(']')?.parse::<u32>().is_ok() => app,
        Some(_) => return None,
        None => app,
    };
    let (code, tail) = message.split_once(':')?;
    let (severity, message) = tail.split_once(": ")?;
    if !matches!(severity.as_bytes(), [b'0'..=b'7']) {
        return None;
    }
    match (source, app, code) {
        (LogSource::Audit, "mcpd", "01070417") => Some(("01070417", mcp_change(message)?)),
        (LogSource::Audit, "tmsh", "01420002") => Some(("01420002", tmsh_change(message)?)),
        (LogSource::Ltm, "mcpd", "01070638") => Some(("01070638", monitor(message)?)),
        (LogSource::Ltm, "mcpd", "01070727") => Some(("01070727", monitor(message)?)),
        (LogSource::Ltm, "mcpd", "01070639") => Some(("01070639", session(message)?)),
        _ => None,
    }
}

fn action(verb: &str) -> Option<ConfigAction> {
    match verb {
        "create" => Some(ConfigAction::Create),
        "modify" => Some(ConfigAction::Modify),
        "delete" | "obj_delete" => Some(ConfigAction::Delete),
        "rename" | "mv" => Some(ConfigAction::Rename),
        _ => None,
    }
}

fn mcp_change(message: &str) -> Option<LogSignal> {
    let body = message
        .strip_prefix("AUDIT - ")?
        .strip_suffix(" [Status=Command OK]")?;
    let (_, operation) = body.split_once(" - transaction #")?;
    let (_, operation) = operation.split_once(" - object ")?;
    let (number, operation) = operation.split_once(" - ")?;
    number.parse::<u32>().ok()?;
    let mut words = operation.split_ascii_whitespace();
    let action = action(words.next()?)?;
    let pool = if action != ConfigAction::Rename
        && matches!(
            (words.next(), words.next(), words.next(), words.next()),
            (Some("{"), Some("pool"), Some("{"), Some("pool_name"))
        ) {
        words.next().and_then(pool_key)
    } else {
        None
    };
    Some(LogSignal::Configuration { action, pool })
}

fn tmsh_change(message: &str) -> Option<LogSignal> {
    let body = message.strip_prefix("AUDIT - pid=")?;
    let (status, command) = body.split_once(" cmd_data=")?;
    status.strip_suffix(" status=[Command OK]")?;
    let mut words = command.split_ascii_whitespace();
    let action = action(words.next()?)?;
    let pool = if action != ConfigAction::Rename
        && words.next() == Some("ltm")
        && words.next() == Some("pool")
    {
        words.next().and_then(pool_key)
    } else {
        None
    };
    Some(LogSignal::Configuration { action, pool })
}

fn parts<'a>(message: &'a str, marker: &str) -> Option<(Box<str>, &'a str, &'a str)> {
    let (pool, remainder) = message.strip_prefix("Pool ")?.split_once(" member ")?;
    let (member, state) = remainder.split_once(marker)?;
    if member.is_empty() || member.len() > 256 || !member.bytes().all(identifier_byte) {
        return None;
    }
    let state = state.split_ascii_whitespace().next()?.trim_end_matches('.');
    Some((pool_key(pool)?, member, state))
}

fn monitor(message: &str) -> Option<LogSignal> {
    let (pool, member, state) = parts(message, " monitor status ")?;
    let state = match state {
        "up" => MonitorState::Up,
        "down" => MonitorState::Down,
        "checking" => MonitorState::Checking,
        _ => MonitorState::Unknown,
    };
    Some(LogSignal::Monitor {
        pool,
        member: member.into(),
        state,
    })
}

fn session(message: &str) -> Option<LogSignal> {
    let (pool, member, state) = parts(message, " session status ")?;
    let state = match state {
        "enabled" | "user-enabled" => SessionState::Enabled,
        "disabled" | "user-disabled" => SessionState::Disabled,
        _ => SessionState::Unknown,
    };
    Some(LogSignal::Session {
        pool,
        member: member.into(),
        state,
    })
}

fn identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._:/%[]~".contains(&byte)
}

fn pool_key(path: &str) -> Option<Box<str>> {
    let path = path
        .strip_prefix('"')
        .and_then(|path| path.strip_suffix('"'))
        .unwrap_or(path);
    let qualified = path.strip_prefix('/')?;
    qualified.split_once('/')?;
    if path.len() > 256
        || !path.bytes().all(identifier_byte)
        || qualified
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return None;
    }
    Some(path.into())
}
