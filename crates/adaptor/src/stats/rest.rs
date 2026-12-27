// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! iRule timing, connection samples and the LTM log from one verified REST appliance.

pub mod object;

pub mod pool;

use std::{
    net::IpAddr,
    num::NonZeroUsize,
    str::FromStr,
    time::{SystemTime, UNIX_EPOCH},
};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Native, Problem};
use bigip_conf_tree::value::{IPAddress, ValueError};
use bigip_driver_rest::{
    RestDriver,
    routes::{EndpointPath, bind_catalogued},
    steps,
};
use bigip_profiler::{
    CONNECTION_STATS_KIND, ConnectionLeg, ConnectionSnapshot, Counter, TimingSample,
    decode_connections, decode_timing,
};
use bigip_transport::{HttpExchange, HttpRequest};
use serde::Serialize;

const RULE_STATS: &str = "/mgmt/tm/ltm/rule/{resource-id}/stats";
const CONNECTION_STATS: &str = "/mgmt/tm/sys/connection";
const LTM_LOG: &str = "/mgmt/tm/sys/log/ltm/stats";
const LOG_KIND: &str = "tm:sys:log:logstats";
/// The start of the text of a 400 for a range without a record.
const NO_RECORD: &str = "No log message found";
/// The start of the line that the device sends in place of a long log. A line
/// of the log starts with its time.
const TOO_MANY_LINES: &str = "Maximum line count (";

struct DecodeLimit {
    bytes: NonZeroUsize,
    code: &'static str,
}

/// A qualified iRule and its bound statistics route.
#[derive(Clone, Debug)]
pub struct Rule {
    name: String,
    endpoint: EndpointPath,
}

impl FromStr for Rule {
    type Err = Problem;

    fn from_str(name: &str) -> Result<Self, Problem> {
        let invalid = || {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                format!("{name:?} is not a full object path"),
            )
            .delivered(Delivery::NotSent)
        };
        if !name
            .strip_prefix('/')
            .is_some_and(|path| path.contains('/'))
            || name.contains('~')
        {
            return Err(invalid());
        }
        let endpoint = bind_catalogued(RULE_STATS, &[name]).map_err(|_| invalid())?;
        Ok(Self {
            name: name.into(),
            endpoint,
        })
    }
}

/// A REST sampler pinned to the member and running build it opened on.
pub struct RestSamples<E> {
    driver: RestDriver<E>,
    identity: DeviceIdentity,
}

impl<E> std::fmt::Debug for RestSamples<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RestSamples")
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

impl<E: HttpExchange> RestSamples<E> {
    /// Opens a sampler and records the local member and exact running build.
    /// # Errors
    /// The connection must identify exactly one local device and its build.
    pub fn connect(call: &Call, exchange: E) -> Result<Self, Problem> {
        let driver = RestDriver::new(exchange);
        let identity = driver.appliance_identity(call)?;
        Ok(Self { driver, identity })
    }

    /// Shares the exchange and identity recorded by a caller's existing session.
    #[must_use]
    pub fn pinned(exchange: E, identity: DeviceIdentity) -> Self {
        Self {
            driver: RestDriver::new(exchange),
            identity,
        }
    }

    /// Reads timing counters for one qualified iRule.
    /// # Errors
    /// A role or transport error, an invalid reply, or a change of identity.
    pub fn rule_timing(&self, call: &Call, rule: &Rule) -> Result<TimingSample, Problem> {
        let path = rule.endpoint.as_str();
        let timing = self.read(call, path, None, |body, warning| {
            let link = body.get("selfLink")?.as_str()?;
            let target = self.driver.exchange().page_path(link)?;
            if target.split('?').next() != Some(path) {
                return None;
            }
            decode_timing(body, &rule.name, warning)
        })?;
        Ok(TimingSample {
            device: self.identity.clone(),
            timing,
        })
    }

    /// Reads the two legs of each connection to the listener port.
    /// # Errors
    /// A role or transport error, an invalid reply, or a change of identity.
    pub fn connections(
        &self,
        call: &Call,
        query: ConnectionQuery,
    ) -> Result<ConnectionSample, Problem> {
        let path = connection_path(query);
        self.read_connections(call, query, &path, None)
    }

    /// Searches this member by client-side listener port. REST applies the
    /// port selector. The SDK checks the returned body against the local
    /// limits and refuses an oversized reply without returning partial rows.
    ///
    /// # Errors
    /// Port zero and device-side row limits send no request. A local limit
    /// violation, mismatched reply, role or transport error, or a change of
    /// identity returns a problem. There is no unfiltered fallback.
    pub fn search_connections(
        &self,
        call: &Call,
        query: ConnectionQuery,
        limit: ConnectionReadLimit,
    ) -> Result<ConnectionSearchResult, Problem> {
        let ConnectionReadLimit::Local(limits) = limit else {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.connection.device-limit",
                "the REST connection table has no verified device-side row limit",
            )
            .delivered(Delivery::NotSent));
        };
        if query.listener_port == 0 {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.connection.listener-port",
                "a filtered connection search requires a nonzero listener port",
            ));
        }
        let path = connection_path(query);
        let sample = self.read_connections(call, query, &path, Some(limits))?;
        Ok(ConnectionSearchResult {
            sample,
            rest_path: path,
            coverage: ConnectionCoverage::NativeReply,
        })
    }

    fn read_connections(
        &self,
        call: &Call,
        query: ConnectionQuery,
        path: &str,
        limits: Option<ConnectionLocalLimits>,
    ) -> Result<ConnectionSample, Problem> {
        let table = self.read(
            call,
            path,
            limits.map(|limits| DecodeLimit {
                bytes: limits.max_decode_bytes,
                code: "bigip.connection.local-limit",
            }),
            |body, warning| {
                if body.get("kind")?.as_str()? != CONNECTION_STATS_KIND {
                    return None;
                }
                if limits.is_some()
                    && !body
                        .get("selfLink")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|link| self.matches_read_link(link, path, true))
                {
                    return None;
                }
                if no_connections(body) {
                    return Some(Ok(ConnectionTable {
                        query,
                        connections: Vec::new(),
                        warning,
                    }));
                }
                if let Some(limits) = limits {
                    let row_count = body.get("entries")?.as_object()?.len();
                    if row_count > limits.max_rows.get() {
                        return Some(Err(connection_limit("rows", limits.max_rows)));
                    }
                }
                connection_table(
                    query,
                    decode_connections(body, query.listener_port, warning)?,
                )
                .map(Ok)
            },
        )??;
        Ok(ConnectionSample {
            device: self.identity.clone(),
            table,
        })
    }

    fn matches_read_link(&self, link: &str, request: &str, require_options: bool) -> bool {
        let Some(link) = self.driver.exchange().page_path(link) else {
            return false;
        };
        let (resource, parameters) = link.split_once('?').unwrap_or((&link, ""));
        let Some((expected_resource, expected_options)) = request.split_once("?options=") else {
            return false;
        };
        let mut options = form_urlencoded::parse(parameters.as_bytes())
            .filter_map(|(key, value)| (key == "options").then_some(value));
        resource == expected_resource
            && options
                .next()
                .map_or(!require_options, |value| value == expected_options)
            && options.next().is_none()
    }

    /// Reads the LTM log from a time to now, newest record first, as the
    /// device sends it. A range without a record gives an empty text. The time
    /// goes to the device in whole seconds, rounded down.
    /// # Errors
    /// `invalid`, code `bigip.log.too-many-lines`, when the device does not send
    /// the log because it has too many lines since that time: 10,000 on 21.1.0.4.
    /// Start later. A time before 1970, a role or transport error, an invalid reply, or a
    /// change of identity.
    pub fn ltm_log(&self, call: &Call, since: SystemTime) -> Result<String, Problem> {
        let since = utc(since).ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                "the start of the log range is before 1970 or after 9999",
            )
            .delivered(Delivery::NotSent)
        })?;
        let path = format!("{LTM_LOG}?options=range,{since}");
        let log = self.read(call, &path, None, |body, _| {
            log_text(body).map(str::to_owned)
        });
        match log {
            Err(problem) if no_record(&problem) => {
                self.driver.verify_appliance(call, &self.identity, &path)?;
                Ok(String::new())
            }
            Ok(log) if log.lines().any(|line| line.starts_with(TOO_MANY_LINES)) => {
                Err(Problem::new(
                    Class::Invalid,
                    "bigip.log.too-many-lines",
                    format!("the log has too many lines since {since}; start later"),
                )
                .delivered(Delivery::Answered)
                .native(Native {
                    text: Some(log),
                    ..Native::default()
                }))
            }
            log => log,
        }
    }

    fn read<T>(
        &self,
        call: &Call,
        path: &str,
        limit: Option<DecodeLimit>,
        decode: impl FnOnce(&serde_json::Value, Option<String>) -> Option<T>,
    ) -> Result<T, Problem> {
        self.driver.verify_appliance(call, &self.identity, path)?;
        let request = HttpRequest::new("GET", path).header("Accept", "application/json");
        let reply = self.driver.send_raw(call, &request, steps::READ.class)?;
        if let Some(limit) = limit
            && reply.body.len() > limit.bytes.get()
        {
            return Err(Problem::new(
                Class::Invalid,
                limit.code,
                format!(
                    "the REST reply exceeds the local limit of {} decode bytes",
                    limit.bytes
                ),
            )
            .delivered(Delivery::Answered));
        }
        let warning = reply
            .headers
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("x-f5-api-status"))
            .map(|(_, warning)| warning);
        let value = serde_json::from_slice(&reply.body)
            .ok()
            .and_then(|body| decode(&body, warning))
            .ok_or_else(|| {
                Problem::new(
                    Class::Integrity,
                    "bigip.rest.reply",
                    format!("unexpected statistics reply for {path}"),
                )
                .delivered(Delivery::Answered)
            })?;
        self.driver.verify_appliance(call, &self.identity, path)?;
        Ok(value)
    }
}

fn log_text(body: &serde_json::Value) -> Option<&str> {
    if body.get("kind")?.as_str()? != LOG_KIND {
        return None;
    }
    body.pointer("/apiRawValues/apiAnonymous")?.as_str()
}

fn connection_path(query: ConnectionQuery) -> String {
    format!(
        "{CONNECTION_STATS}?options=cs-server-port,{},all-properties",
        query.listener_port
    )
}

fn connection_limit(unit: &str, limit: NonZeroUsize) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.connection.local-limit",
        format!("the REST reply exceeds the local limit of {limit} {unit}"),
    )
    .delivered(Delivery::Answered)
}

fn no_record(problem: &Problem) -> bool {
    let text = problem.native.text.as_deref();
    problem.native.status == Some(400) && text.is_some_and(|text| text.starts_with(NO_RECORD))
}

/// The time in UTC, such as `2026-12-24T15:04:05Z`.
pub(crate) fn utc(time: SystemTime) -> Option<String> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // The calendar repeats each 400 years. Here a year starts in March, so
    // that the leap day is its last day.
    let day = days + 719_468;
    let (era, day) = (day / 146_097, day % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = era * 400 + year + next;
    let (hour, minute, second) = (rest / 3_600, rest / 60 % 60, rest % 60);
    (year <= 9_999)
        .then(|| format!("{year:04}-{month:02}-{date:02}T{hour:02}:{minute:02}:{second:02}Z"))
}

/// Whether the reply has only its kind, its link and the title of an empty
/// table: BIG-IP leaves out `entries` when no connection matches (LAB-73).
fn no_connections(body: &serde_json::Value) -> bool {
    let Some(fields) = body.as_object() else {
        return false;
    };
    let link = fields.get("selfLink").and_then(|link| link.as_str());
    link.is_some_and(|link| link.contains(CONNECTION_STATS))
        && fields.iter().all(|(key, value)| match key.as_str() {
            "kind" | "selfLink" => true,
            "apiRawValues" => *value == serde_json::json!({"apiAnonymous": "Sys::Connections\n"}),
            _ => false,
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionQuery {
    /// The port to which the external client connected.
    pub listener_port: u16,
}

/// Where a connection search must enforce its resource limit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ConnectionReadLimit {
    /// Refuse a reply that exceeds the local decoder or row allowance.
    Local(ConnectionLocalLimits),
    /// Require the appliance itself to enforce the row limit.
    Device { max_rows: NonZeroUsize },
}

/// Local limits for one REST connection response.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConnectionLocalLimits {
    /// Maximum bytes passed to the JSON decoder after the transport reads the reply.
    pub max_decode_bytes: NonZeroUsize,
    /// Maximum entries accepted before typed row projection.
    pub max_rows: NonZeroUsize,
}

/// A checked search of one member's connection table.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionSearchResult {
    pub sample: ConnectionSample,
    /// The filtered REST request path.
    pub rest_path: String,
    /// The extent of the evidence in the sample.
    pub coverage: ConnectionCoverage,
}

/// Coverage of a connection search.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ConnectionCoverage {
    /// Rows in this filtered native reply. The reply does not establish
    /// table-wide completeness, coverage of other peers, or an atomic snapshot.
    NativeReply,
}

/// A connection table, with the appliance that answered before and after the
/// read.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionSample {
    pub device: DeviceIdentity,
    pub table: ConnectionTable,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionTable {
    pub query: ConnectionQuery,
    pub connections: Vec<Connection>,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Connection {
    pub client: Endpoint,
    pub listener: Endpoint,
    pub appliance: Option<Endpoint>,
    pub origin: Option<Endpoint>,
    pub client_leg: LegCounters,
    pub origin_leg: LegCounters,
    pub ip_protocol: Option<u8>,
    pub idle_seconds: Option<Counter>,
    pub slot: Option<String>,
    pub tmm: Option<Counter>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Endpoint {
    #[serde(flatten, with = "ConnectionAddress")]
    pub address: IPAddress,
    pub port: Option<u16>,
}

#[derive(Serialize)]
#[serde(remote = "IPAddress")]
struct ConnectionAddress {
    #[serde(rename = "ip")]
    addr: IpAddr,
    route_domain: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LegCounters {
    /// The bytes that the appliance received on this leg.
    pub bytes_received: Option<Counter>,
    pub bytes_sent: Option<Counter>,
    pub packets_received: Option<Counter>,
    pub packets_sent: Option<Counter>,
}

fn connection_table(
    query: ConnectionQuery,
    snapshot: ConnectionSnapshot,
) -> Option<ConnectionTable> {
    let connections = snapshot
        .connections
        .into_iter()
        .map(|row| {
            Some(Connection {
                client: endpoint(
                    row.client_side.client_address.as_deref(),
                    row.client_side.client_port,
                )
                .ok()??,
                listener: endpoint(
                    row.client_side.server_address.as_deref(),
                    row.client_side.server_port,
                )
                .ok()??,
                appliance: endpoint(
                    row.server_side.client_address.as_deref(),
                    row.server_side.client_port,
                )
                .ok()?,
                origin: endpoint(
                    row.server_side.server_address.as_deref(),
                    row.server_side.server_port,
                )
                .ok()?,
                ip_protocol: row
                    .protocol
                    .map(|value| u8::try_from(value.0))
                    .transpose()
                    .ok()?,
                client_leg: counters(&row.client_side),
                origin_leg: counters(&row.server_side),
                idle_seconds: row.idle_seconds,
                slot: row.slot,
                tmm: row.tmm,
            })
        })
        .collect::<Option<_>>()?;
    Some(ConnectionTable {
        query,
        connections,
        warning: snapshot.warning,
    })
}

fn endpoint(address: Option<&str>, port: Option<u16>) -> Result<Option<Endpoint>, ValueError> {
    address
        .map(|address| IPAddress::parse(address).map(|address| Endpoint { address, port }))
        .transpose()
}

fn counters(leg: &ConnectionLeg) -> LegCounters {
    LegCounters {
        bytes_received: leg.bytes_in,
        bytes_sent: leg.bytes_out,
        packets_received: leg.packets_in,
        packets_sent: leg.packets_out,
    }
}

#[cfg(test)]
mod tests;

pub mod logs;
