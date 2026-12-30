// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! iRule timing, connection samples and the LTM log from one verified REST appliance.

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
    CONNECTION_STATS_KIND, Connection as NativeConnection, ConnectionLeg, Counter, TimingSample,
    decode_connection_rows, decode_timing,
};
use bigip_transport::{HttpExchange, HttpRequest};
use serde::Serialize;

mod async_connection;
mod async_persistence;
mod connection_filter;
pub use async_connection::lookup_connections_over;
pub use async_persistence::persistence_count_over;
pub use connection_filter::{
    ConnectionEnd, ConnectionLookup, ConnectionLookupSample, EndpointMatch,
};

const CONNECTION_STATS: &str = "/mgmt/tm/sys/connection";
const RULE_STATS: &str = "/mgmt/tm/ltm/rule/{resource-id}/stats";
const LOG_KIND: &str = "tm:sys:log:logstats";
/// The start of the text of a 400 for a range without a record.
const NO_RECORD: &str = "No log message found";
/// The start of the line that the device sends in place of a long log. A line
/// of the log starts with its time.
const TOO_MANY_LINES: &str = "Maximum line count (";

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

    /// Reads one bounded RRD history window through the logged-in REST utility.
    /// The physical member and running build are checked before and after the read.
    ///
    /// # Errors
    /// The utility is unavailable to the login, the response is invalid, or the
    /// device identity changed.
    pub fn rrd_history(
        &self,
        call: &Call,
        query: super::rrd::Query,
    ) -> Result<super::rrd::Sample, Problem> {
        let call = &call.fresh();
        let read_started_at = bigip_call::clock::wall_time();
        let subject = "RRD history";
        self.driver
            .verify_appliance(call, &self.identity, subject)?;
        let shell = bigip_transport_shell_over_rest::ShellOverRest::new(RestDriver::new(
            self.driver.exchange(),
        ));
        let history = super::rrd::fetch(call, &shell, query)?;
        self.driver
            .verify_appliance(call, &self.identity, subject)?;
        Ok(super::rrd::Sample {
            device: self.identity.clone(),
            read_started_at,
            history,
        })
    }

    /// Reads timing counters for one qualified iRule.
    /// # Errors
    /// A role or transport error, an invalid reply, or a change of identity.
    pub fn rule_timing(&self, call: &Call, rule: &Rule) -> Result<TimingSample, Problem> {
        let path = rule.endpoint.as_str();
        let timing = self.read(call, path, |body, warning| {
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
        let port = query.listener_port;
        let options = format!("cs-server-port,{port},all-properties");
        let (connections, warning) =
            self.read_connection_rows(call, &options, None, |row| row.listener.port == Some(port))?;
        Ok(ConnectionSample {
            device: self.identity.clone(),
            table: ConnectionTable {
                query,
                connections,
                warning,
            },
        })
    }

    /// Asks the device for a conjunction of endpoint filters on the two legs.
    /// Keeps the device identity, caller's selector, host time and any device
    /// warning. Rows that do not prove the selector invalidate the response.
    /// # Errors
    /// Invalid filters, a role or transport error, an out-of-scope reply, a
    /// response exceeding the row budget, or a change of identity.
    pub fn lookup_connections(
        &self,
        call: &Call,
        query: ConnectionLookup,
    ) -> Result<ConnectionLookupSample, Problem> {
        query.validate()?;
        let read_started_at = bigip_call::clock::wall_time();
        let options = query.options();
        let (connections, warning) =
            self.read_connection_rows(call, &options, Some(query.max_rows()), |row| {
                query.matches(row)
            })?;
        Ok(ConnectionLookupSample {
            device: self.identity.clone(),
            query,
            read_started_at,
            connections,
            warning,
        })
    }

    fn read_connection_rows(
        &self,
        call: &Call,
        options: &str,
        limit: Option<NonZeroUsize>,
        matches: impl Fn(&Connection) -> bool,
    ) -> Result<(Vec<Connection>, Option<String>), Problem> {
        let path = connection_path(options);
        self.read(call, &path, |body, warning| {
            let link = body.get("selfLink")?.as_str()?;
            connection_rows(
                body,
                &self.driver.exchange().page_path(link)?,
                options,
                limit,
                matches,
            )
            .map(|rows| rows.map(|rows| (rows, warning)))
        })?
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
        let path = format!("/mgmt/tm/sys/log/ltm/stats?options=range,{since}");
        let log = self.read(call, &path, |body, _| {
            if body.get("kind")?.as_str()? != LOG_KIND {
                return None;
            }
            let text = body.pointer("/apiRawValues/apiAnonymous")?;
            text.as_str().map(str::to_owned)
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
        decode: impl FnOnce(&serde_json::Value, Option<String>) -> Option<T>,
    ) -> Result<T, Problem> {
        self.driver.verify_appliance(call, &self.identity, path)?;
        let request = HttpRequest::new("GET", path).header("Accept", "application/json");
        let reply = self.driver.send_raw(call, &request, steps::READ.class)?;
        let warning = reply
            .headers
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("x-f5-api-status"))
            .map(|(_, warning)| warning);
        let value = (reply.status == 200)
            .then(|| serde_json::from_slice(&reply.body).ok())
            .flatten()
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

fn connection_path(options: &str) -> String {
    // A literal percent in an address is the route-domain delimiter, not a URI escape.
    format!("{CONNECTION_STATS}?options={}", options.replace('%', "%25"))
}

fn connection_rows(
    body: &serde_json::Value,
    target: &str,
    options: &str,
    limit: Option<NonZeroUsize>,
    matches: impl Fn(&Connection) -> bool,
) -> Option<Result<Vec<Connection>, Problem>> {
    if !connection_scope(target, options) || !connection_envelope(body) {
        return None;
    }
    let Some(entries) = body.get("entries") else {
        return Some(Ok(Vec::new()));
    };
    let count = entries.as_object()?.len();
    if let Some(limit) = limit.filter(|limit| count > limit.get()) {
        return Some(Err(Problem::new(
            Class::Invalid,
            "bigip.connection.row-limit",
            format!("the device returned {count} connections, exceeding the row budget of {limit}"),
        )
        .delivered(Delivery::Answered)));
    }
    let rows = decode_connection_rows(body)?
        .into_iter()
        .map(connection)
        .collect::<Option<Vec<_>>>()?;
    rows.iter().all(matches).then_some(Ok(rows))
}

/// Verifies the echoed filter on the already origin-checked link. BIG-IP
/// uses comma- or space-separated options and can append a REST protocol version.
fn connection_scope(target: &str, options: &str) -> bool {
    let Some((CONNECTION_STATS, query)) = target.split_once('?') else {
        return false;
    };
    let mut matched = false;
    let mut version_seen = false;
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        match name.as_ref() {
            "options"
                if !matched && (value == options || value.split(' ').eq(options.split(','))) =>
            {
                matched = true;
            }
            "ver"
                if !version_seen
                    && value.split('.').all(|part| {
                        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
                    }) =>
            {
                version_seen = true;
            }
            _ => return false,
        }
    }
    matched
}

/// Recognises the connection reply envelope. An empty table can omit
/// `entries` and include the title, as observed in LAB-73. Unknown or paginated framing cannot
/// establish what the requested table contains.
fn connection_envelope(body: &serde_json::Value) -> bool {
    let Some(fields) = body.as_object() else {
        return false;
    };
    body.get("kind").and_then(serde_json::Value::as_str) == Some(CONNECTION_STATS_KIND)
        && fields.iter().all(|(key, value)| match key.as_str() {
            "kind" | "selfLink" | "entries" => true,
            "apiRawValues" => *value == serde_json::json!({"apiAnonymous": "Sys::Connections\n"}),
            _ => false,
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionQuery {
    /// The port to which the external client connected.
    pub listener_port: u16,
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

fn connection(row: NativeConnection) -> Option<Connection> {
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
}

/// Distinguishes an omitted endpoint from malformed evidence. In particular,
/// do not turn an out-of-range explicit route domain into an unqualified IP.
fn endpoint(address: Option<&str>, port: Option<u16>) -> Result<Option<Endpoint>, ValueError> {
    let Some(text) = address else {
        return Ok(None);
    };
    let address = IPAddress::parse(text)?;
    if text.contains('%') && address.route_domain.is_none() {
        return Err(ValueError(
            "the connection route domain is out of range".into(),
        ));
    }
    Ok(Some(Endpoint { address, port }))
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
