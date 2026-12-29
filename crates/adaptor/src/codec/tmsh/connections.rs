// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Exact, member-pinned client-side TCP connection observations.

use std::{collections::BTreeSet, net::SocketAddr, time::SystemTime};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem, clock};
use bigip_object::{Address, Endpoint};
use bigip_transport::TmshCarrier;

use super::TmshCodec;
use crate::{Source, baseline::ha};

const MAX_REPLY_BYTES: usize = 64 * 1024;

/// Both endpoints of the client-side TCP leg.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpTuple {
    /// The peer that connects to the appliance.
    pub client: Endpoint,
    /// The listener the client connects to.
    pub listener: Endpoint,
}

impl TcpTuple {
    /// Projects the two socket addresses into an explicit BIG-IP route domain.
    ///
    /// # Errors
    /// An unspecified address, zero port or host IPv6 interface scope is not a
    /// complete device-side endpoint.
    pub fn from_sockets(
        client: SocketAddr,
        listener: SocketAddr,
        route_domain: u32,
    ) -> Result<Self, Problem> {
        fn endpoint(socket: SocketAddr, route_domain: u32) -> Result<Endpoint, Problem> {
            if matches!(socket, SocketAddr::V6(address) if address.scope_id() != 0) {
                return Err(invalid_tuple());
            }
            Ok(Endpoint {
                address: Address {
                    ip: socket.ip(),
                    route_domain: Some(route_domain),
                },
                port: socket.port(),
            })
        }
        let tuple = Self {
            client: endpoint(client, route_domain)?,
            listener: endpoint(listener, route_domain)?,
        };
        tuple.validate()?;
        Ok(tuple)
    }

    fn validate(self) -> Result<(), Problem> {
        if [self.client, self.listener]
            .into_iter()
            .all(|endpoint| concrete(endpoint) && endpoint.address.route_domain.is_some())
        {
            Ok(())
        } else {
            Err(invalid_tuple())
        }
    }

    fn command(self) -> String {
        format!(
            "show sys connection cs-client-addr {} cs-client-port {} cs-server-addr {} cs-server-port {} protocol tcp",
            self.client.address, self.client.port, self.listener.address, self.listener.port,
        )
    }
}

/// One matching row. The server-side endpoints are independent because a
/// connection can exist before a server-side leg is established.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TcpConnection {
    /// The client-side endpoints as reported by BIG-IP.
    pub client_side: TcpTuple,
    /// The source after translation, when present.
    pub translated_source: Option<Endpoint>,
    /// The selected backend endpoint, when present.
    pub origin: Option<Endpoint>,
}

/// Coverage of a complete reply for one exact TCP tuple.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TcpMatch {
    /// A complete reply explicitly returned zero rows for the query.
    Absent,
    /// One row matched the exact client-side tuple.
    Unique(TcpConnection),
    /// More than one row matched. No row is selected.
    Ambiguous {
        /// The number of rows reported for the tuple.
        count: usize,
    },
}

/// A scoped read from the same physical member before and after the query.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TcpSample {
    /// Verified physical member and running build.
    pub device: DeviceIdentity,
    /// The requested client-side tuple.
    pub query: TcpTuple,
    /// Time immediately before sending the connection-table read.
    pub observed_at: SystemTime,
    /// The complete matching outcome.
    pub result: TcpMatch,
}

/// Reviewed floating traffic group, local CM device and complete peer set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TcpOwnerScope {
    /// Full path of the group obtained from the reviewed listener binding.
    pub group: String,
    /// Full CM device path expected for the pinned physical member.
    pub local: String,
    /// Full CM device paths expected in the group's status, including local.
    pub members: BTreeSet<String>,
}

/// Exact TCP connection reads over a native tmsh carrier.
#[derive(Debug)]
pub struct TmshSamples<C> {
    codec: TmshCodec<C>,
    expected: DeviceIdentity,
}

impl<C: TmshCarrier> TmshSamples<C> {
    /// Pins reads to a previously enrolled physical member and running build.
    #[must_use]
    pub fn pinned(carrier: C, expected: DeviceIdentity) -> Self {
        Self {
            codec: TmshCodec::new(carrier),
            expected,
        }
    }

    /// Reads one exact client-side TCP tuple while the caller owns its socket.
    ///
    /// Uses an appliance-side filter and verifies every returned row and the
    /// record count. A mirrored row can appear on a peer, so the caller still
    /// checks traffic-group ownership before and after the observation.
    ///
    /// # Errors
    /// Rejects wildcard queries, changes in member or build, and unknown,
    /// incomplete or out-of-scope replies. Carrier errors are propagated.
    pub fn exact_tcp_connection(&self, call: &Call, query: TcpTuple) -> Result<TcpSample, Problem> {
        query.validate()?;
        self.verify_member(&self.codec.local_device(call)?)?;
        let sample = self.read_exact(call, query)?;
        self.verify_member(&self.codec.local_device(call)?)?;
        call.check()?;
        Ok(sample)
    }

    /// Brackets an exact tuple read with fresh physical identity and group ownership.
    ///
    /// The caller supplies the reviewed listener-to-group binding and complete
    /// peer inventory. This method checks the floating group on the pinned
    /// member. Local-only listeners require a separate listener binding proof.
    ///
    /// # Errors
    /// Refuses unprotected replies, invalid scope, peer-set changes, uncertain
    /// ownership, identity changes and incomplete or out-of-scope tuple data.
    pub fn owned_tcp_connection(
        &self,
        call: &Call,
        query: TcpTuple,
        scope: &TcpOwnerScope,
    ) -> Result<TcpSample, Problem> {
        query.validate()?;
        if !ha::full_name(&scope.group)
            || scope.group == ha::LOCAL_ONLY
            || !scope.members.contains(&scope.local)
            || !scope.members.iter().all(|name| ha::full_name(name))
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "expected a floating traffic group and full CM paths for its reviewed members",
            )
            .delivered(Delivery::NotSent));
        }
        // Check the management carrier before even asking for physical identity.
        if !self.codec.driver.carrier().protects_replies() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.connection.carrier",
                "ownership attribution requires protected device replies",
            )
            .delivered(Delivery::NotSent));
        }
        self.verify_named_member(call, &scope.local)?;
        self.verify_owner(call, scope)?;
        let sample = self.read_exact(call, query)?;
        self.verify_owner(call, scope)?;
        self.verify_named_member(call, &scope.local)?;
        call.check()?;
        Ok(sample)
    }

    fn verify_owner(&self, call: &Call, scope: &TcpOwnerScope) -> Result<(), Problem> {
        let status = self.codec.traffic_group(call, &scope.group)?;
        if status.is_some_and(|status| {
            status.members.keys().eq(scope.members.iter())
                && status.active() == Some(scope.local.as_str())
        }) {
            return Ok(());
        }
        Err(Problem::new(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            "the traffic group's reviewed members do not confirm unique local ownership",
        )
        .delivered(Delivery::Answered))
    }

    fn verify_named_member(&self, call: &Call, local: &str) -> Result<(), Problem> {
        let (name, device) = self.codec.named_local_device(call)?;
        if name != local {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.device.identity-changed",
                "the physical self-device record identifies a different CM device path",
            )
            .delivered(Delivery::Answered));
        }
        self.verify_member(&device)
    }

    fn read_exact(&self, call: &Call, query: TcpTuple) -> Result<TcpSample, Problem> {
        let observed_at = clock::wall_time();
        let reply = self
            .codec
            .command(call, &query.command(), crate::steps::TMSH_READ.class)?;
        let result = parse_reply(&reply, query).ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.stats.connection-reply",
                "the connection reply is incomplete, exceeds the limit, or disagrees with the exact query",
            )
            .delivered(Delivery::Answered)
        })?;
        Ok(TcpSample {
            device: self.expected.clone(),
            query,
            observed_at,
            result,
        })
    }

    fn verify_member(&self, actual: &DeviceIdentity) -> Result<(), Problem> {
        if actual != &self.expected {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.device.identity-changed",
                "the connection query has a different physical member or running build",
            )
            .delivered(Delivery::Answered));
        }
        Ok(())
    }
}

fn invalid_tuple() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.transport.request",
        "the exact TCP tuple requires concrete addresses, explicit route domains and nonzero ports without host interface scopes",
    )
    .delivered(Delivery::NotSent)
}

fn concrete(endpoint: Endpoint) -> bool {
    endpoint.port != 0 && !endpoint.address.ip.is_unspecified()
}

fn same_endpoint(lhs: Endpoint, rhs: Endpoint) -> bool {
    lhs.port == rhs.port
        && lhs.address.ip == rhs.address.ip
        && lhs.address.route_domain.unwrap_or(0) == rhs.address.route_domain.unwrap_or(0)
}

fn parse_reply(reply: &str, query: TcpTuple) -> Option<TcpMatch> {
    if reply.len() > MAX_REPLY_BYTES {
        return None;
    }
    let mut lines = reply.lines().map(str::trim).filter(|line| !line.is_empty());
    if lines.next()? != "Sys::Connections" {
        return None;
    }
    let count = number(
        lines
            .next_back()?
            .strip_prefix("Total records returned: ")?,
    )?;
    let mut first = None;
    let mut seen = 0;
    for line in lines {
        let row = parse_row(line, query)?;
        seen += 1;
        if seen > count {
            return None;
        }
        if first.is_none() {
            first = Some(row);
        }
    }
    if seen != count {
        return None;
    }
    Some(match first {
        None => TcpMatch::Absent,
        Some(row) if count == 1 => TcpMatch::Unique(row),
        Some(_) => TcpMatch::Ambiguous { count },
    })
}

fn number(text: &str) -> Option<usize> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn row_endpoint(text: &str) -> Option<Endpoint> {
    // The configuration endpoint parser also accepts folder-qualified values.
    // A native connection-table column contains only an address and port.
    (!text.contains('/')).then_some(())?;
    text.parse().ok()
}

fn server_endpoint(text: &str) -> Result<Option<Endpoint>, ()> {
    let endpoint = row_endpoint(text).ok_or(())?;
    if concrete(endpoint) {
        Ok(Some(endpoint))
    } else if endpoint.port == 0 && endpoint.address.ip.is_unspecified() {
        Ok(None)
    } else {
        Err(())
    }
}

fn parse_row(line: &str, query: TcpTuple) -> Option<TcpConnection> {
    let mut columns = line.split_ascii_whitespace();
    let client = row_endpoint(columns.next()?)?;
    let listener = row_endpoint(columns.next()?)?;
    if !same_endpoint(client, query.client) || !same_endpoint(listener, query.listener) {
        return None;
    }
    let translated_source = server_endpoint(columns.next()?).ok()?;
    let origin = server_endpoint(columns.next()?).ok()?;
    if columns.next()? != "tcp" {
        return None;
    }
    number(columns.next()?)?;
    let tag = columns.next()?;
    let process = columns.next()?.strip_suffix(')')?;
    match tag {
        "(tmm:" => {
            number(process)?;
        }
        "(slot/tmm:" => {
            let (slot, tmm) = process.split_once('/')?;
            number(slot)?;
            number(tmm)?;
        }
        _ => return None,
    }
    // Current brief output includes a trailing metadata column. Match only
    // complete rows and ignore the metadata rather than infer a traffic role.
    let metadata = columns.next()?;
    if !metadata.bytes().all(|byte| byte.is_ascii_graphic())
        || columns.any(|column| !column.bytes().all(|byte| byte.is_ascii_graphic()))
    {
        return None;
    }
    Some(TcpConnection {
        client_side: TcpTuple { client, listener },
        translated_source,
        origin,
    })
}
