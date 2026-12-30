// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Exact connection evidence through the C ABI.

use std::{
    collections::BTreeSet,
    ffi::{CString, c_char},
    net::SocketAddr,
    time::Duration,
};

use bigip_control::{
    Class, DeviceIdentity, Problem,
    files::Digest,
    model::{Address, Endpoint},
    stats::tmsh::{
        TcpConnection, TcpListenerOwnership, TcpListenerScope, TcpMatch, TcpOwnerScope, TcpSample,
        TcpTuple, TmshSamples,
    },
    tls::serving::{ListenerProbe, observe_listener},
};

use crate::ffi::{Bytes, Out, array};

use super::{
    call::{CallHandle, with_call_budget},
    connection::{ConnectionHandle, ProvidersHandle, connection},
    error::{ErrorOut, Outcome, borrowed, invalid, status, text},
    tls::Timestamp,
    tls_handshake::{Handshake, inputs, sni_mode},
    tls_inspection::{InspectionSummary, SocketEndpoint},
    value::text_in,
};

#[repr(C)]
struct EndpointView {
    address: *const c_char,
    route_domain: u32,
    port: u16,
    has_route_domain: bool,
}

impl EndpointView {
    /// # Safety
    /// The caller keeps the address readable.
    unsafe fn input(&self) -> Outcome<Endpoint> {
        // SAFETY: the C caller keeps this address readable.
        let ip = unsafe { text_in(self.address, "TCP address") }?
            .parse()
            .map_err(|_| invalid("expected a literal IPv4 or IPv6 address"))?;
        Ok(Endpoint {
            address: Address {
                ip,
                route_domain: self.has_route_domain.then_some(self.route_domain),
            },
            port: self.port,
        })
    }
}

struct EndpointHandle {
    address: CString,
    endpoint: Endpoint,
}

impl From<Endpoint> for EndpointHandle {
    fn from(endpoint: Endpoint) -> Self {
        Self {
            address: text(&endpoint.address.ip.to_string()),
            endpoint,
        }
    }
}

impl EndpointHandle {
    fn view(handle: Option<&Self>) -> EndpointView {
        EndpointView {
            address: borrowed(handle.map(|value| &value.address)),
            port: handle.map_or(0, |value| value.endpoint.port),
            route_domain: handle
                .and_then(|value| value.endpoint.address.route_domain)
                .unwrap_or(0),
            has_route_domain: handle
                .is_some_and(|value| value.endpoint.address.route_domain.is_some()),
        }
    }
}

#[repr(C)]
pub struct TupleView {
    client: EndpointView,
    listener: EndpointView,
}

struct TupleHandle {
    client: EndpointHandle,
    listener: EndpointHandle,
}

impl From<TcpTuple> for TupleHandle {
    fn from(tuple: TcpTuple) -> Self {
        Self {
            client: tuple.client.into(),
            listener: tuple.listener.into(),
        }
    }
}

impl TupleHandle {
    fn view(&self) -> TupleView {
        TupleView {
            client: EndpointHandle::view(Some(&self.client)),
            listener: EndpointHandle::view(Some(&self.listener)),
        }
    }
}

#[repr(C)]
pub struct IdentityView {
    member: *const c_char,
    version: *const c_char,
    build: *const c_char,
}

impl IdentityView {
    /// # Safety
    /// The caller keeps all three identity strings readable.
    unsafe fn input(&self) -> Outcome<DeviceIdentity> {
        // SAFETY: the C caller keeps the physical identity strings readable.
        unsafe {
            Ok(DeviceIdentity {
                member: text_in(self.member, "member identity")?.into(),
                version: text_in(self.version, "TMOS version")?.into(),
                build: text_in(self.build, "TMOS build")?.into(),
            })
        }
    }
}

struct IdentityHandle {
    member: CString,
    version: CString,
    build: CString,
}

impl From<DeviceIdentity> for IdentityHandle {
    fn from(identity: DeviceIdentity) -> Self {
        Self {
            member: text(&identity.member),
            version: text(&identity.version),
            build: text(&identity.build),
        }
    }
}

impl IdentityHandle {
    fn view(&self) -> IdentityView {
        IdentityView {
            member: self.member.as_ptr(),
            version: self.version.as_ptr(),
            build: self.build.as_ptr(),
        }
    }
}

#[repr(C)]
struct OwnerInput {
    group: *const c_char,
    local: *const c_char,
    members: *const *const c_char,
    member_count: usize,
}

#[repr(C)]
pub struct ScopeInput<'a> {
    kind: u32,
    owner: Option<&'a OwnerInput>,
    virtual_server: *const c_char,
    virtual_address: *const c_char,
}

enum Scope {
    Exact,
    Owner(TcpOwnerScope),
    Listener(TcpListenerScope),
}

impl ScopeInput<'_> {
    /// # Safety
    /// All pointers used by the selected C scope must remain readable.
    unsafe fn input(&self) -> Outcome<Scope> {
        let has_listener = !self.virtual_server.is_null() && !self.virtual_address.is_null();
        let no_listener = self.virtual_server.is_null() && self.virtual_address.is_null();
        match self.kind {
            1 if no_listener && self.owner.is_none() => Ok(Scope::Exact),
            2 if no_listener => {
                // SAFETY: the caller keeps the owner and member strings readable.
                unsafe { owner_input(self.owner) }.map(Scope::Owner)
            }
            3 if has_listener && self.owner.is_none() => {
                // SAFETY: the caller keeps both full paths readable.
                unsafe { self.listener(TcpListenerOwnership::LocalOnly) }.map(Scope::Listener)
            }
            4 if has_listener => {
                // SAFETY: the caller keeps the selected scope and its strings readable.
                unsafe { self.listener(TcpListenerOwnership::Floating(owner_input(self.owner)?)) }
                    .map(Scope::Listener)
            }
            _ => Err(invalid(
                "the TCP evidence scope has missing or incompatible fields",
            )),
        }
    }

    /// # Safety
    /// Both configured object paths must be readable C strings.
    unsafe fn listener(&self, ownership: TcpListenerOwnership) -> Outcome<TcpListenerScope> {
        // SAFETY: the caller keeps the selected scope's strings readable.
        let (virtual_server, virtual_address) = unsafe {
            (
                text_in(self.virtual_server, "virtual server")?.into(),
                text_in(self.virtual_address, "virtual address")?.into(),
            )
        };
        Ok(TcpListenerScope {
            virtual_server,
            virtual_address,
            ownership,
        })
    }
}

/// # Safety
/// The owner strings and counted array of member strings must be readable.
unsafe fn owner_input(input: Option<&OwnerInput>) -> Outcome<TcpOwnerScope> {
    let owner = input.ok_or_else(|| invalid("missing floating ownership scope"))?;
    // SAFETY: the caller keeps the counted pointer array readable.
    let names = unsafe { array(owner.members, owner.member_count, "invalid member array") }
        .map_err(|error| invalid(error.to_string()))?;
    let members = names
        .iter()
        .map(|&name| {
            // SAFETY: the caller keeps each name readable.
            unsafe { text_in(name, "member") }.map(String::from)
        })
        .collect::<Outcome<BTreeSet<_>>>()?;
    if names.len() != members.len() {
        return Err(invalid("the reviewed member set contains a duplicate"));
    }
    // SAFETY: the caller keeps both strings readable.
    let (group, local) = unsafe {
        (
            text_in(owner.group, "traffic group")?.into(),
            text_in(owner.local, "local member")?.into(),
        )
    };
    Ok(TcpOwnerScope {
        group,
        local,
        members,
    })
}

struct RowHandle {
    client_side: TupleHandle,
    translated_source: Option<EndpointHandle>,
    origin: Option<EndpointHandle>,
}

impl From<TcpConnection> for RowHandle {
    fn from(row: TcpConnection) -> Self {
        Self {
            client_side: row.client_side.into(),
            translated_source: row.translated_source.map(Into::into),
            origin: row.origin.map(Into::into),
        }
    }
}

pub struct SampleHandle {
    device: IdentityHandle,
    query: TupleHandle,
    observed_at: Timestamp,
    count: usize,
    row: Option<RowHandle>,
}

impl SampleHandle {
    fn from_sample(sample: TcpSample) -> Outcome<Self> {
        let observed_at = Timestamp::from_time(sample.observed_at).ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.inventory.projection",
                "TCP sample time is out of range",
            )
        })?;
        let (count, row) = match sample.result {
            TcpMatch::Absent => (0, None),
            TcpMatch::Unique(row) => (1, Some(row.into())),
            TcpMatch::Ambiguous { count } => (count, None),
        };
        Ok(Self {
            device: sample.device.into(),
            query: sample.query.into(),
            observed_at,
            count,
            row,
        })
    }
}

#[repr(C)]
pub struct Summary {
    device: IdentityView,
    query: TupleView,
    observed_at: Timestamp,
    matched: u32,
    count: usize,
}

#[repr(C)]
pub struct Row {
    client_side: TupleView,
    translated_source: EndpointView,
    origin: EndpointView,
}

/// # Safety
/// The C input pointers and each selected scope member must remain readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_read_tcp(
    handle: Option<&ConnectionHandle>,
    providers: Option<&ProvidersHandle>,
    expected: Option<&IdentityView>,
    query: Option<&TupleView>,
    scope: Option<&ScopeInput<'_>>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<SampleHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let has_output = out.is_some();
    status(out, error, || {
        if !has_output {
            return Err(invalid("missing TCP sample output slot"));
        }
        let expected = expected.ok_or_else(|| invalid("missing expected physical identity"))?;
        let query = query.ok_or_else(|| invalid("missing exact TCP tuple"))?;
        let scope = scope.ok_or_else(|| invalid("missing TCP evidence scope"))?;
        // SAFETY: C keeps all selected input strings readable.
        let (expected, query, scope) = unsafe {
            (
                expected.input()?,
                TcpTuple {
                    client: query.client.input()?,
                    listener: query.listener.input()?,
                },
                scope.input()?,
            )
        };
        let carrier = connection(handle)?;
        if let Some(providers) = providers {
            providers.0.configure_connection(&carrier);
        }
        let sampler = TmshSamples::pinned(carrier, expected);
        with_call_budget(call, "exact TCP connection", |budget| {
            let sample = match scope {
                Scope::Exact => sampler.exact_tcp_connection(budget, query)?,
                Scope::Owner(owner) => sampler.owned_tcp_connection(budget, query, &owner)?,
                Scope::Listener(listener) => {
                    sampler.listener_tcp_connection(budget, query, &listener)?
                }
            };
            SampleHandle::from_sample(sample)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tcp_sample_get_summary(
    sample: Option<&SampleHandle>,
    out: Out<'_, Summary>,
) -> bool {
    let (Some(sample), Some(out)) = (sample, out) else {
        return false;
    };
    out.write(Summary {
        device: sample.device.view(),
        query: sample.query.view(),
        observed_at: sample.observed_at,
        matched: match sample.count {
            0 => 1,
            1 => 2,
            _ => 3,
        },
        count: sample.count,
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tcp_sample_get_row(
    sample: Option<&SampleHandle>,
    out: Out<'_, Row>,
) -> bool {
    let (Some(row), Some(out)) = (sample.and_then(|sample| sample.row.as_ref()), out) else {
        return false;
    };
    out.write(Row {
        client_side: row.client_side.view(),
        translated_source: EndpointHandle::view(row.translated_source.as_ref()),
        origin: EndpointHandle::view(row.origin.as_ref()),
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tcp_sample_free(_: Option<Box<SampleHandle>>) {}

#[repr(C)]
pub struct ListenerProbeInput {
    endpoint: *const c_char,
    verification_name: *const c_char,
    sni: u32,
    route_domain: u32,
    ca_pem: Bytes,
    leaf_sha256: Bytes,
    timeout_ms: u64,
}

pub struct ListenerHandle {
    handshake: Handshake,
    local: SocketAddr,
    local_ip: CString,
    peer: SocketAddr,
    peer_ip: CString,
    tcp: SampleHandle,
}

#[repr(C)]
pub struct ListenerSummary<'a> {
    tls: InspectionSummary,
    tcp: &'a SampleHandle,
}

/// # Safety
/// Keep the selected probe, identity and scope strings and arrays readable for
/// this call, including both counted buffers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_observe_tls_listener(
    handle: Option<&ConnectionHandle>,
    providers: Option<&ProvidersHandle>,
    expected: Option<&IdentityView>,
    scope: Option<&ScopeInput<'_>>,
    probe: Option<&ListenerProbeInput>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<ListenerHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let has_output = out.is_some();
    status(out, error, || {
        if !has_output {
            return Err(invalid("missing TLS listener observation output slot"));
        }
        let expected = expected.ok_or_else(|| invalid("missing expected physical identity"))?;
        let scope = scope.ok_or_else(|| invalid("missing TCP listener scope"))?;
        let probe = probe.ok_or_else(|| invalid("missing TLS listener probe"))?;
        with_call_budget(call, "TLS listener observation", |budget| {
            // SAFETY: all selected strings and buffers remain readable during the call.
            let (expected, scope, (endpoint, verification_name, authorities), pin) = unsafe {
                (
                    expected.input()?,
                    scope.input()?,
                    inputs(probe.endpoint, probe.verification_name, &probe.ca_pem)?,
                    probe
                        .leaf_sha256
                        .readable()
                        .map_err(|error| invalid(error.to_string()))?,
                )
            };
            let Scope::Listener(listener) = scope else {
                return Err(invalid(
                    "TLS attribution requires an exact named listener scope",
                ));
            };
            let leaf_pin = if pin.is_empty() {
                None
            } else {
                Some(Digest::from_sha256(<[u8; 32]>::try_from(pin).map_err(
                    |_| invalid("expected an empty leaf pin or a 32-byte SHA-256 digest"),
                )?))
            };
            let carrier = connection(handle)?;
            if let Some(providers) = providers {
                providers.0.configure_connection(&carrier);
            }
            let result = observe_listener(
                budget,
                carrier,
                ListenerProbe {
                    endpoint,
                    verification_name,
                    sni: sni_mode(probe.sni)?,
                    authorities: &authorities,
                    timeout: Duration::from_millis(probe.timeout_ms),
                    leaf_pin: leaf_pin.as_ref(),
                    route_domain: probe.route_domain,
                    expected,
                    listener: &listener,
                },
            )?;
            Ok(ListenerHandle {
                handshake: Handshake::from_observation(result.handshake, probe.sni)?,
                local: result.local,
                local_ip: text(&result.local.ip().to_string()),
                peer: result.peer,
                peer_ip: text(&result.peer.ip().to_string()),
                tcp: SampleHandle::from_sample(result.sample)?,
            })
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_listener_sample_get_summary<'a>(
    sample: Option<&'a ListenerHandle>,
    out: Out<'_, ListenerSummary<'a>>,
) -> bool {
    let (Some(sample), Some(out)) = (sample, out) else {
        return false;
    };
    out.write(ListenerSummary {
        tls: InspectionSummary {
            local: SocketEndpoint::new(sample.local, &sample.local_ip),
            peer: SocketEndpoint::new(sample.peer, &sample.peer_ip),
            handshake: sample.handshake.summary(),
        },
        tcp: &sample.tcp,
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_listener_sample_free(_: Option<Box<ListenerHandle>>) {}
