// SPDX-License-Identifier: MIT

use bigip_control::{
    profile::Counter,
    stats::rest::{Connection, ConnectionSample, Endpoint, LegCounters},
};

use bigip_control_protocol::driver::rest::sample_connections;

use bigip_control_protocol::adaptor::session::Session as Reader;

use crate::{
    control::{CallHandle, DriverHandle, ErrorOut, ProvidersHandle, raw::On},
    endpoint::ip_octets,
    ffi::{Bytes, Out, OwnedText, write_view},
    profile::{OptionalCounter, ReadDevice, ReadStatus, read_reply},
    session::Session,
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

#[unsafe(no_mangle)]
pub extern "C" fn bigip_session_sample_connections(
    session: Option<&Session>,
    listener_port: u16,
    status: Out<'_, ReadStatus>,
    error: Out<'_, OwnedText>,
) -> Option<Box<ConnectionSample>> {
    read_reply(
        session,
        status,
        error,
        "connection sample read failed",
        |reader| Ok(sample_connections(reader, listener_port)?),
    )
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
