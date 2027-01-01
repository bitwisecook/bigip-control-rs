// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Exact, member-pinned client-side TCP connection observations.

use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::SystemTime,
};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem, clock};
use bigip_conf_tree::{
    objects::quote,
    tmsh::show::{Section, field_fmt},
    value::{Folder, ObjectPath},
};
use bigip_object::{Address, Endpoint, name::split_port};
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

    /// Checks that both endpoints identify an exact TCP socket and route domain.
    ///
    /// # Errors
    /// Rejects wildcard addresses, unspecified route domains and zero ports.
    pub fn validate(self) -> Result<(), Problem> {
        if [self.client, self.listener]
            .into_iter()
            .all(|endpoint| concrete(endpoint) && endpoint.address.route_domain.is_some())
        {
            Ok(())
        } else {
            Err(invalid_tuple())
        }
    }

    /// Checks both reported client-side endpoints. TMOS can omit route domain zero.
    #[must_use]
    pub fn matches_row(self, row: Self) -> bool {
        same_endpoint(self.client, row.client) && same_endpoint(self.listener, row.listener)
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

impl TcpOwnerScope {
    /// Checks the floating group and the complete named peer set.
    ///
    /// # Errors
    /// Rejects unqualified names, the local-only group and a missing local member.
    pub fn validate(&self) -> Result<(), Problem> {
        if ha::full_name(&self.group)
            && self.group != ha::LOCAL_ONLY
            && self.members.contains(&self.local)
            && self.members.iter().all(|name| ha::full_name(name))
        {
            return Ok(());
        }
        Err(invalid_listener(
            "expected a floating traffic group and full CM paths for its reviewed members",
        ))
    }
}

/// Ownership expected for a reviewed virtual address.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TcpListenerOwnership {
    /// The virtual address belongs to `/Common/traffic-group-local-only`.
    LocalOnly,
    /// The virtual address belongs to a floating group with known peers.
    Floating(TcpOwnerScope),
}

/// Exact virtual server and virtual address expected for a TCP listener.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TcpListenerScope {
    /// Fully qualified native LTM virtual server name.
    pub virtual_server: String,
    /// Fully qualified native LTM virtual address name.
    pub virtual_address: String,
    /// Expected traffic-group configuration and ownership.
    pub ownership: TcpListenerOwnership,
}

impl TcpListenerScope {
    /// Checks the reviewed listener paths and ownership scope.
    ///
    /// # Errors
    /// Rejects unqualified paths and invalid floating-group scopes.
    pub fn validate(&self) -> Result<(), Problem> {
        self.binding_paths().map(|_| ())
    }

    fn binding_paths(&self) -> Result<(ObjectPath, Folder), Problem> {
        let address = virtual_address_folder(&self.virtual_address)
            .ok_or_else(|| invalid_listener("expected a full virtual address path"))?;
        let server = ObjectPath::parse_qualified(&self.virtual_server)
            .map_err(|_| invalid_listener("expected a full virtual server path"))?;
        if let TcpListenerOwnership::Floating(owner) = &self.ownership {
            owner.validate()?;
        }
        Ok((server, address))
    }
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
        scope.validate()?;
        self.require_protected_carrier()?;
        self.verify_named_member(call, &scope.local)?;
        self.verify_owner(call, scope)?;
        let sample = self.read_exact(call, query)?;
        self.verify_owner(call, scope)?;
        self.verify_named_member(call, &scope.local)?;
        call.check()?;
        Ok(sample)
    }

    /// Reads an exact TCP tuple bracketed by the reviewed listener binding.
    ///
    /// Each bracket binds the literal endpoint to the named TCP virtual and
    /// host virtual address on the same protected, physically pinned member.
    /// A floating address additionally requires unique local group ownership.
    /// The caller still verifies which virtual and certificate selector served
    /// the connection when several virtuals can match the endpoint.
    ///
    /// # Errors
    /// Refuses unqualified names, incomplete or changed bindings, non-host or
    /// spanning addresses, unknown route domains, and unproved ownership.
    pub fn listener_tcp_connection(
        &self,
        call: &Call,
        query: TcpTuple,
        scope: &TcpListenerScope,
    ) -> Result<TcpSample, Problem> {
        query.validate()?;
        let (server, address) = scope.binding_paths()?;
        let (group, floating) = match &scope.ownership {
            TcpListenerOwnership::LocalOnly => (ha::LOCAL_ONLY, None),
            TcpListenerOwnership::Floating(owner) => (owner.group.as_str(), Some(owner)),
        };
        self.require_protected_carrier()?;

        let verify_identity = || match floating {
            Some(owner) => self.verify_named_member(call, &owner.local),
            None => self.verify_member(&self.codec.local_device(call)?),
        };
        let verify_binding = || {
            self.verify_listener(call, query.listener, scope, group, &server, &address)?;
            if let Some(owner) = floating {
                self.verify_owner(call, owner)?;
            }
            Ok::<(), Problem>(())
        };
        verify_identity()?;
        verify_binding()?;
        let sample = self.read_exact(call, query)?;
        verify_binding()?;
        verify_identity()?;
        call.check()?;
        Ok(sample)
    }

    fn require_protected_carrier(&self) -> Result<(), Problem> {
        // Check the management carrier before even asking for physical identity.
        if !self.codec.driver.carrier().protects_replies() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.connection.carrier",
                "ownership attribution requires protected device replies",
            )
            .delivered(Delivery::NotSent));
        }
        Ok(())
    }

    fn verify_listener(
        &self,
        call: &Call,
        endpoint: Endpoint,
        scope: &TcpListenerScope,
        group: &str,
        server_path: &ObjectPath,
        address_folder: &Folder,
    ) -> Result<(), Problem> {
        let server = self.listener_section(
            call,
            "ltm virtual",
            &scope.virtual_server,
            "destination ip-protocol mask",
        )?;
        let (destination, port) = unique_field(&server, "destination")
            .and_then(split_port)
            .ok_or_else(listener_mismatch)?;
        if !exact_path(destination, &scope.virtual_address)
            || port.parse::<u16>().ok() != Some(endpoint.port)
            || unique_field(&server, "ip-protocol") != Some("tcp")
            || !host_mask(&server, endpoint.address.ip)
        {
            return Err(listener_mismatch());
        }

        let address = self.listener_section(
            call,
            "ltm virtual-address",
            &scope.virtual_address,
            "address mask spanning traffic-group",
        )?;
        let observed: Address = unique_field(&address, "address")
            .and_then(|value| value.parse().ok())
            .ok_or_else(listener_mismatch)?;
        if observed.ip != endpoint.address.ip
            || !host_mask(&address, observed.ip)
            || unique_field(&address, "spanning") != Some("disabled")
            || !unique_field(&address, "traffic-group").is_some_and(|path| exact_path(path, group))
        {
            return Err(listener_mismatch());
        }

        let domain = match observed.route_domain {
            Some(domain) => domain,
            None => self.partition_domain(call, address_folder.partition.short_name())?,
        };
        if Some(domain) != endpoint.address.route_domain {
            return Err(listener_mismatch());
        }
        let destination_leaf = destination
            .rsplit('/')
            .next()
            .ok_or_else(listener_mismatch)?;
        if let Ok(destination_address) = destination_leaf.parse::<Address>() {
            let destination_domain = match destination_address.route_domain {
                Some(domain) => domain,
                None if observed.route_domain.is_none()
                    && *server_path.partition() == address_folder.partition =>
                {
                    domain
                }
                None => self.partition_domain(call, server_path.partition().short_name())?,
            };
            if destination_address.ip != observed.ip || destination_domain != domain {
                return Err(listener_mismatch());
            }
        }
        Ok(())
    }

    fn partition_domain(&self, call: &Call, partition: &str) -> Result<u32, Problem> {
        let section =
            self.listener_section(call, "auth partition", partition, "default-route-domain")?;
        unique_field(&section, "default-route-domain")
            .and_then(|value| value.parse().ok())
            .ok_or_else(listener_mismatch)
    }

    fn listener_section(
        &self,
        call: &Call,
        kind: &str,
        name: &str,
        fields: &str,
    ) -> Result<Section, Problem> {
        let reply = self.codec.command(
            call,
            &format!("cd / ; list {kind} {} {fields}", quote(name)),
            crate::steps::TMSH_READ.class,
        )?;
        if reply.len() > MAX_REPLY_BYTES {
            return Err(listener_mismatch());
        }
        let mut report = field_fmt(&reply);
        if !report.complete || report.sections.len() != 1 {
            return Err(listener_mismatch());
        }
        let section = report.sections.pop().ok_or_else(listener_mismatch)?;
        if !section
            .named(kind)
            .is_some_and(|path| exact_path(path, name))
        {
            return Err(listener_mismatch());
        }
        Ok(section)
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

fn virtual_address_folder(path: &str) -> Option<Folder> {
    if let Ok(name) = ObjectPath::parse_qualified(path) {
        return Some(name.folder);
    }
    // A virtual-address object's leaf may be a literal IPv6 address or
    // include an explicit route domain, unlike an ordinary object name.
    let (parent, leaf) = path.rsplit_once('/')?;
    let folder = Folder::parse(parent).ok()?;
    let address: Address = leaf.parse().ok()?;
    if address.ip.is_unspecified()
        || folder.to_string() != parent
        || parent.split('/').any(|name| matches!(name, "." | ".."))
    {
        return None;
    }
    Some(folder)
}

fn exact_path(reported: &str, expected: &str) -> bool {
    reported.strip_prefix('/').unwrap_or(reported) == expected.strip_prefix('/').unwrap_or(expected)
}

fn unique_field<'a>(section: &'a Section, key: &str) -> Option<&'a str> {
    let mut fields = section.fields.iter().filter(|field| field.path == key);
    let value = fields.next()?.value.trim();
    (!value.is_empty() && fields.next().is_none()).then_some(value)
}

fn host_mask(section: &Section, ip: IpAddr) -> bool {
    let full = match ip {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::BROADCAST),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::from(u128::MAX)),
    };
    unique_field(section, "mask").and_then(|value| value.parse().ok()) == Some(full)
}

fn invalid_listener(message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.key.invalid", message).delivered(Delivery::NotSent)
}

fn listener_mismatch() -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.incomplete-baseline",
        "the reviewed TCP virtual and host virtual address do not confirm the requested listener",
    )
    .delivered(Delivery::Answered)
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
    if !query.matches_row(TcpTuple { client, listener }) {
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
