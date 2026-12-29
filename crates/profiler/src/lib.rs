// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Profiler observations, and calculations on them. This package does not
//! change a device.

mod attribution;
mod bytecode;
mod replay;

pub use attribution::{Attribution, BranchCount, SourceCount, attribute};
pub use bytecode::{BytecodeError, Disassembly, disassemble, disassemble_value};
pub use replay::{
    Frame, Occurrence, OpcodeOccurrence, RecordOrder, Replay, ReplayScope, StackCount, replay,
};

use std::{collections::BTreeSet, fmt, time::Duration};

use bigip_call::DeviceIdentity;
use serde::Serialize;
use serde_json::Value;

/// The `kind` of a response with iRule statistics.
pub const RULE_STATS_KIND: &str = "tm:ltm:rule:rulestats";
/// The `kind` of a response with the connection table.
pub const CONNECTION_STATS_KIND: &str = "tm:sys:connection:connectionstats";

/// A counter. JSON contains it as a decimal string, because some JSON readers
/// round large numbers.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Counter(pub u64);

impl From<u64> for Counter {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl fmt::Display for Counter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Serialize for Counter {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EventTiming {
    pub event: String,
    pub priority: Option<Counter>,
    pub executions: Option<Counter>,
    pub failures: Option<Counter>,
    pub aborts: Option<Counter>,
    pub min_cycles: Option<Counter>,
    pub avg_cycles: Option<Counter>,
    pub max_cycles: Option<Counter>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RuleTiming {
    pub path: String,
    pub generation: Option<Counter>,
    pub events: Vec<EventTiming>,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TimingSample {
    pub device: DeviceIdentity,
    pub timing: RuleTiming,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExecutionDelta {
    pub event: String,
    pub priority: Option<Counter>,
    pub executions: Counter,
    pub elapsed_nanoseconds: Counter,
}

impl TimingSample {
    /// Returns the executions of each event between two samples, and the
    /// elapsed time.
    ///
    /// The result has no row for an event if its counter went down. It is empty
    /// if the device or the revision changed, because the counters are then not
    /// comparable.
    #[must_use]
    pub fn execution_deltas(&self, before: &Self, elapsed: Duration) -> Vec<ExecutionDelta> {
        let Ok(elapsed_ns) = u64::try_from(elapsed.as_nanos()) else {
            return Vec::new();
        };
        if elapsed_ns == 0
            || self.device != before.device
            || self.timing.path != before.timing.path
            || self.timing.generation.is_none()
            || self.timing.generation != before.timing.generation
        {
            return Vec::new();
        }
        self.timing
            .events
            .iter()
            .filter_map(|row| {
                let priority = row.priority?;
                let old = before
                    .timing
                    .events
                    .iter()
                    .find(|old| old.event == row.event && old.priority == Some(priority))?;
                let delta = row.executions?.0.checked_sub(old.executions?.0)?;
                Some(ExecutionDelta {
                    event: row.event.clone(),
                    priority: row.priority,
                    executions: Counter(delta),
                    elapsed_nanoseconds: Counter(elapsed_ns),
                })
            })
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionSnapshot {
    pub client_server_port: u16,
    pub connections: Vec<Connection>,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Connection {
    pub client_side: ConnectionLeg,
    pub server_side: ConnectionLeg,
    pub protocol: Option<Counter>,
    pub idle_seconds: Option<Counter>,
    pub slot: Option<String>,
    pub tmm: Option<Counter>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionLeg {
    pub client_address: Option<String>,
    pub client_port: Option<u16>,
    pub server_address: Option<String>,
    pub server_port: Option<u16>,
    pub bytes_in: Option<Counter>,
    pub bytes_out: Option<Counter>,
    pub packets_in: Option<Counter>,
    pub packets_out: Option<Counter>,
}

/// The reason that a saved timing response is not valid.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TimingDecodeError {
    #[error("invalid rule timing JSON")]
    Json(#[from] serde_json::Error),
    #[error("unexpected rule timing response for {0}")]
    Shape(String),
}

/// Reads the timing in the JSON body of a saved response with iRule statistics.
///
/// Each row is for one event and one priority. The units of the counters are
/// cycles or events.
///
/// # Errors
/// Returns an error if the JSON is not valid, the statistics are for a
/// different object, or two rows have the same event and priority.
pub fn parse_rule_timing(rule: &str, document: &str) -> Result<RuleTiming, TimingDecodeError> {
    let body = serde_json::from_str(document)?;
    decode_timing(&body, rule, None).ok_or_else(|| TimingDecodeError::Shape(rule.into()))
}

/// Reads the timing rows of one iRule from a response.
///
/// Returns `None` if the response is for a different rule or kind, or if two
/// rows have the same event and priority.
#[must_use]
pub fn decode_timing(body: &Value, rule: &str, warning: Option<String>) -> Option<RuleTiming> {
    if body.get("kind")?.as_str()? != RULE_STATS_KIND {
        return None;
    }
    let mut keys = BTreeSet::new();
    let mut events = Vec::new();
    for row in body.get("entries")?.as_object()?.values() {
        let stats = row.get("nestedStats")?;
        if stats.get("kind")?.as_str()? != RULE_STATS_KIND {
            return None;
        }
        let fields = stats.get("entries")?;
        if description(fields, "tmName")? != rule {
            return None;
        }
        let event = description(fields, "eventType")?;
        if event.is_empty() {
            return None;
        }
        let priority = counter(fields, "priority");
        if !keys.insert((event, priority)) {
            return None;
        }
        events.push(EventTiming {
            event: event.into(),
            priority,
            executions: counter(fields, "totalExecutions"),
            failures: counter(fields, "failures"),
            aborts: counter(fields, "aborts"),
            min_cycles: counter(fields, "minCycles"),
            avg_cycles: counter(fields, "avgCycles"),
            max_cycles: counter(fields, "maxCycles"),
        });
    }
    events.sort_by(|a, b| (&a.event, a.priority).cmp(&(&b.event, b.priority)));
    Some(RuleTiming {
        path: rule.into(),
        generation: body.get("generation").and_then(Value::as_u64).map(Counter),
        events,
        warning,
    })
}

/// Reads the connections to one listener port from a response.
///
/// Returns `None` if a row has a different port, or has no client or listener
/// address.
#[must_use]
pub fn decode_connections(
    body: &Value,
    port: u16,
    warning: Option<String>,
) -> Option<ConnectionSnapshot> {
    let connections = decode_connection_rows(body)?;
    if connections
        .iter()
        .any(|row| row.client_side.server_port != Some(port))
    {
        return None;
    }
    Some(ConnectionSnapshot {
        client_server_port: port,
        connections,
        warning,
    })
}

/// Decodes the connection legs before the caller verifies the query's scope.
/// Returns `None` if a row has invalid framing or no client or listener address.
#[must_use]
pub fn decode_connection_rows(body: &Value) -> Option<Vec<Connection>> {
    body.get("entries")?
        .as_object()?
        .values()
        .map(|row| {
            let fields = row.pointer("/nestedStats/entries")?;
            fields.as_object()?;
            let client_side = leg(fields, "cs");
            if client_side.client_address.is_none() || client_side.server_address.is_none() {
                return None;
            }
            Some(Connection {
                client_side,
                server_side: leg(fields, "ss"),
                protocol: counter(fields, "protocol"),
                idle_seconds: counter(fields, "idleTime"),
                slot: description(fields, "slot").map(str::to_owned),
                tmm: counter(fields, "tmm"),
            })
        })
        .collect()
}

fn leg(fields: &Value, prefix: &str) -> ConnectionLeg {
    let addr = |suffix| description(fields, &format!("{prefix}{suffix}")).map(str::to_owned);
    let read = |suffix| counter(fields, &format!("{prefix}{suffix}"));
    let port = |suffix| read(suffix).and_then(|value| u16::try_from(value.0).ok());
    ConnectionLeg {
        client_address: addr("ClientAddr"),
        client_port: port("ClientPort"),
        server_address: addr("ServerAddr"),
        server_port: port("ServerPort"),
        bytes_in: read("BytesIn"),
        bytes_out: read("BytesOut"),
        packets_in: read("PacketsIn"),
        packets_out: read("PacketsOut"),
    }
}

fn description<'a>(fields: &'a Value, key: &str) -> Option<&'a str> {
    fields.get(key)?.get("description")?.as_str()
}

fn counter(fields: &Value, key: &str) -> Option<Counter> {
    fields.get(key)?.get("value")?.as_u64().map(Counter)
}
