// SPDX-License-Identifier: MIT

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    num::NonZeroUsize,
    time::UNIX_EPOCH,
};

use bigip_control::{
    Error as CoreError, Problem,
    profile::Counter,
    stats::rest::{
        Connection, ConnectionEnd, ConnectionLookup, ConnectionLookupSample, ConnectionSample,
        Endpoint, EndpointMatch, LegCounters,
    },
};

use bigip_control_protocol::driver::rest::{lookup_connections, sample_connections};

use bigip_control_protocol::adaptor::session::Session as Reader;

use crate::{
    control::{
        CallHandle, DriverHandle, ErrorOut, ProvidersHandle,
        raw::{On, RawResult, argument},
    },
    endpoint::ip_octets,
    ffi::{Bytes, Out, array, write_view},
    profile::{OptionalCounter, ReadDevice},
};

#[repr(C)]
pub struct ConnectionInfo {
    device: ReadDevice,
    listener_port: u16,
    count: usize,
    warning: Bytes,
    has_warning: bool,
}

#[derive(Default)]
#[repr(C)]
struct Socket {
    ip_bytes: [u8; 16],
    route_domain: u32,
    port: u16,
    family: u8,
    has_route_domain: bool,
    has_port: bool,
}

impl From<&Endpoint> for Socket {
    fn from(socket: &Endpoint) -> Self {
        let (family, ip_bytes) = ip_octets(socket.address.addr);
        Self {
            ip_bytes,
            family,
            route_domain: socket.address.route_domain.unwrap_or_default(),
            has_route_domain: socket.address.route_domain.is_some(),
            port: socket.port.unwrap_or_default(),
            has_port: socket.port.is_some(),
        }
    }
}

#[repr(C)]
struct Counters {
    bytes_received: OptionalCounter,
    bytes_sent: OptionalCounter,
    packets_received: OptionalCounter,
    packets_sent: OptionalCounter,
}

impl From<&LegCounters> for Counters {
    fn from(leg: &LegCounters) -> Self {
        Self {
            bytes_received: leg.bytes_received.into(),
            bytes_sent: leg.bytes_sent.into(),
            packets_received: leg.packets_received.into(),
            packets_sent: leg.packets_sent.into(),
        }
    }
}

#[repr(C)]
pub struct ConnectionRow {
    client: Socket,
    listener: Socket,
    appliance: Socket,
    origin: Socket,
    client_leg: Counters,
    origin_leg: Counters,
    ip_protocol: OptionalCounter,
    idle_seconds: OptionalCounter,
    tmm: OptionalCounter,
    slot: Bytes,
    has_slot: bool,
}

impl From<&Connection> for ConnectionRow {
    fn from(row: &Connection) -> Self {
        Self {
            client: (&row.client).into(),
            listener: (&row.listener).into(),
            appliance: row.appliance.as_ref().map_or_default(Socket::from),
            origin: row.origin.as_ref().map_or_default(Socket::from),
            client_leg: (&row.client_leg).into(),
            origin_leg: (&row.origin_leg).into(),
            ip_protocol: row
                .ip_protocol
                .map(|value| Counter(u64::from(value)))
                .into(),
            idle_seconds: row.idle_seconds.into(),
            tmm: row.tmm.into(),
            slot: row.slot.as_deref().into(),
            has_slot: row.slot.is_some(),
        }
    }
}

impl From<&ConnectionSample> for ConnectionInfo {
    fn from(sample: &ConnectionSample) -> Self {
        let warning = sample.table.warning.as_deref();
        Self {
            device: (&sample.device).into(),
            listener_port: sample.table.query.listener_port,
            count: sample.table.connections.len(),
            warning: warning.into(),
            has_warning: warning.is_some(),
        }
    }
}

/// Reads the connections to a listener port through a REST driver.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_sample_connections(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    listener_port: u16,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<ConnectionSample>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        Ok(move |session: &Reader| Ok(sample_connections(session, listener_port)?))
    })
}

/// Releases a connection sample. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_sample_free(_: Option<Box<ConnectionSample>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_sample_info(
    sample: Option<&ConnectionSample>,
    output: Out<'_, ConnectionInfo>,
) -> bool {
    write_view(output, sample.map(ConnectionInfo::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_sample_row(
    sample: Option<&ConnectionSample>,
    index: usize,
    output: Out<'_, ConnectionRow>,
) -> bool {
    let row = sample.and_then(|sample| sample.table.connections.get(index));
    write_view(output, row.map(ConnectionRow::from))
}

#[repr(C)]
pub struct ConnectionFilter {
    end: u32,
    endpoint: Socket,
}

impl ConnectionFilter {
    fn decode(&self) -> RawResult<(ConnectionEnd, EndpointMatch)> {
        let end = match self.end {
            0 => ConnectionEnd::Client,
            1 => ConnectionEnd::Listener,
            2 => ConnectionEnd::TranslatedSource,
            3 => ConnectionEnd::Origin,
            _ => return Err(argument("unknown connection endpoint role")),
        };
        let endpoint = &self.endpoint;
        let ip = match endpoint.family {
            0 if !endpoint.has_route_domain => None,
            4 => Some(IpAddr::V4(Ipv4Addr::new(
                endpoint.ip_bytes[0],
                endpoint.ip_bytes[1],
                endpoint.ip_bytes[2],
                endpoint.ip_bytes[3],
            ))),
            6 => Some(IpAddr::V6(Ipv6Addr::from(endpoint.ip_bytes))),
            _ => {
                return Err(argument(
                    "invalid connection filter address family or route domain",
                ));
            }
        };
        let route_domain = endpoint.has_route_domain.then_some(endpoint.route_domain);
        let filter = match (ip, endpoint.has_port.then_some(endpoint.port)) {
            (Some(ip), Some(port)) => EndpointMatch::Socket {
                ip,
                route_domain,
                port,
            },
            (Some(ip), None) => EndpointMatch::Address { ip, route_domain },
            (None, Some(port)) => EndpointMatch::Port { port },
            (None, None) => return Err(argument("a connection filter needs an address or port")),
        };
        Ok((end, filter))
    }

    fn from_match(end: ConnectionEnd, filter: EndpointMatch) -> Self {
        let end = match end {
            ConnectionEnd::Client => 0,
            ConnectionEnd::Listener => 1,
            ConnectionEnd::TranslatedSource => 2,
            ConnectionEnd::Origin => 3,
        };
        let (ip, route_domain, port) = match filter {
            EndpointMatch::Address { ip, route_domain } => (Some(ip), route_domain, None),
            EndpointMatch::Port { port } => (None, None, Some(port)),
            EndpointMatch::Socket {
                ip,
                route_domain,
                port,
            } => (Some(ip), route_domain, Some(port)),
        };
        let (family, ip_bytes) = ip.map_or((0, [0; 16]), ip_octets);
        Self {
            end,
            endpoint: Socket {
                ip_bytes,
                route_domain: route_domain.unwrap_or_default(),
                port: port.unwrap_or_default(),
                family,
                has_route_domain: route_domain.is_some(),
                has_port: port.is_some(),
            },
        }
    }
}

#[repr(C)]
pub struct ConnectionLookupRequest {
    filters: *const ConnectionFilter,
    filter_count: usize,
    max_rows: usize,
}

impl ConnectionLookupRequest {
    /// # Safety
    /// The request's filter buffer stays readable during decoding.
    unsafe fn decode(&self) -> RawResult<ConnectionLookup> {
        if !(1..=4).contains(&self.filter_count) {
            return Err(argument("a connection lookup requires one to four filters"));
        }
        let max_rows = NonZeroUsize::new(self.max_rows)
            .ok_or_else(|| argument("a connection lookup needs a positive row budget"))?;
        // SAFETY: the caller keeps the counted filter array readable.
        let filters = unsafe {
            array(
                self.filters,
                self.filter_count,
                "invalid connection filters",
            )
        }
        .map_err(argument)?;
        let mut filters = filters.iter();
        let first = filters
            .next()
            .ok_or_else(|| argument("missing connection filter"))?;
        let (end, filter) = first.decode()?;
        let mut lookup = ConnectionLookup::new(end, filter, max_rows);
        for filter in filters {
            let (end, filter) = filter.decode()?;
            if lookup.endpoints().contains_key(&end) {
                return Err(argument(
                    "a connection lookup cannot repeat an endpoint role",
                ));
            }
            lookup = lookup.with_endpoint(end, filter);
        }
        lookup.validate().map_err(argument)?;
        Ok(lookup)
    }
}

#[repr(C)]
pub struct ConnectionLookupInfo {
    device: ReadDevice,
    filter_count: usize,
    max_rows: usize,
    count: usize,
    read_started_seconds: u64,
    read_started_nanoseconds: u32,
    has_read_started_at: bool,
    warning: Bytes,
    has_warning: bool,
}

impl From<&ConnectionLookupSample> for ConnectionLookupInfo {
    fn from(sample: &ConnectionLookupSample) -> Self {
        let time = sample.read_started_at.duration_since(UNIX_EPOCH).ok();
        let duration = time.unwrap_or_default();
        let warning = sample.warning.as_deref();
        Self {
            device: (&sample.device).into(),
            filter_count: sample.query.endpoints().len(),
            max_rows: sample.query.max_rows().get(),
            count: sample.connections.len(),
            read_started_seconds: duration.as_secs(),
            read_started_nanoseconds: duration.subsec_nanos(),
            has_read_started_at: time.is_some(),
            warning: warning.into(),
            has_warning: warning.is_some(),
        }
    }
}

/// Reads a bounded connection table using typed endpoint selectors.
/// # Safety
/// The request's filter buffer stays readable during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_lookup_connections(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    request: Option<&ConnectionLookupRequest>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<ConnectionLookupSample>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        let request = request.ok_or_else(|| argument("missing connection lookup"))?;
        // SAFETY: the caller keeps the counted filter array readable.
        let query = unsafe { request.decode() }?;
        Ok(move |session: &Reader| {
            lookup_connections(session, query)
                .map_err(|error| CoreError::from(Problem::from(error)).into())
        })
    })
}

/// Releases the lookup sample. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_lookup_sample_free(_: Option<Box<ConnectionLookupSample>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_lookup_sample_info(
    sample: Option<&ConnectionLookupSample>,
    output: Out<'_, ConnectionLookupInfo>,
) -> bool {
    write_view(output, sample.map(ConnectionLookupInfo::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_lookup_sample_filter(
    sample: Option<&ConnectionLookupSample>,
    index: usize,
    output: Out<'_, ConnectionFilter>,
) -> bool {
    let filter = sample.and_then(|sample| sample.query.endpoints().iter().nth(index));
    write_view(
        output,
        filter.map(|(&end, &filter)| ConnectionFilter::from_match(end, filter)),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_lookup_sample_row(
    sample: Option<&ConnectionLookupSample>,
    index: usize,
    output: Out<'_, ConnectionRow>,
) -> bool {
    let row = sample.and_then(|sample| sample.connections.get(index));
    write_view(output, row.map(ConnectionRow::from))
}
