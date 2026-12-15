// SPDX-License-Identifier: MIT

use std::{
    ffi::c_char,
    panic::{AssertUnwindSafe, catch_unwind},
};

use tcl_bigip_rest::{
    managed::{Connection, ConnectionQuery, ConnectionSample, Endpoint, LegCounters, ReadError},
    profile::Counter,
};

use crate::{
    Bytes, ip_octets,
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
            slot: row.slot.as_deref().unwrap_or_default().as_bytes().into(),
            has_slot: row.slot.is_some(),
        }
    }
}

/// # Safety
/// Session is null or live. Non-null outputs are writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_sample_connections(
    session: *const Session,
    listener_port: u16,
    status: *mut ReadStatus,
    error: *mut *mut c_char,
) -> *mut ConnectionSample {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { session.as_ref() }
            .ok_or_else(|| ReadError::Driver("missing read session".into()))?;
        session
            .reader
            .connection_sample(ConnectionQuery { listener_port })
    }));
    unsafe { read_reply(result, "connection sample read failed", status, error) }
}

/// # Safety
/// A non-null sample must be an owned live result of a connection read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_sample_free(sample: *const ConnectionSample) {
    if !sample.is_null() {
        drop(unsafe { Box::from_raw(sample.cast_mut()) });
    }
}

/// # Safety
/// A non-null sample must be live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_sample_info(
    sample: *const ConnectionSample,
    output: *mut ConnectionInfo,
) -> bool {
    let Some(sample) = (unsafe { sample.as_ref() }) else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe {
        output.write(ConnectionInfo {
            device: (&sample.device).into(),
            listener_port: sample.table.query.listener_port,
            count: sample.table.connections.len(),
            warning: sample
                .table
                .warning
                .as_deref()
                .unwrap_or_default()
                .as_bytes()
                .into(),
            has_warning: sample.table.warning.is_some(),
        });
    }
    true
}

/// # Safety
/// A non-null sample must be live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_sample_row(
    sample: *const ConnectionSample,
    index: usize,
    output: *mut ConnectionRow,
) -> bool {
    let Some(row) =
        unsafe { sample.as_ref() }.and_then(|sample| sample.table.connections.get(index))
    else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe { output.write(row.into()) };
    true
}
