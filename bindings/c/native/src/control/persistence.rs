// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed and JSON ABI entry points for the same protected, scoped read.

use std::{
    ffi::c_char,
    net::IpAddr,
    num::NonZeroU16,
    time::{Duration, UNIX_EPOCH},
};

use bigip_control::{
    Class, Problem,
    stats::persistence::{PersistenceAddress, PersistenceCount, PersistenceQuery},
};

use crate::{
    ffi::{Out, write_view},
    profile::ReadDevice,
};

use super::{
    call::{CallHandle, wait},
    device::DeviceHandle,
    error::{ErrorOut, Outcome, invalid, json_out, status},
    value::text_in,
};

#[repr(C)]
pub struct Query {
    pool: *const c_char,
    by: u32,
    route_domain: u32,
    ip_bytes: [u8; 16],
    port: u16,
    family: u8,
    has_route_domain: bool,
}

impl Query {
    /// # Safety
    /// The caller guarantees that a supplied pool is a readable C string.
    unsafe fn read(&self) -> Outcome<PersistenceQuery> {
        let address = PersistenceAddress {
            ip: match self.family {
                4 => IpAddr::from([
                    self.ip_bytes[0],
                    self.ip_bytes[1],
                    self.ip_bytes[2],
                    self.ip_bytes[3],
                ]),
                6 => IpAddr::from(self.ip_bytes),
                _ => return Err(invalid("a persistence query needs an IPv4 or IPv6 address")),
            },
            route_domain: self.has_route_domain.then_some(self.route_domain),
        };
        match self.by {
            1 if self.pool.is_null() && self.port == 0 => Ok(PersistenceQuery::Client { address }),
            2 if self.pool.is_null() && self.port == 0 => Ok(PersistenceQuery::Node { address }),
            3 => {
                let port = NonZeroU16::new(self.port)
                    .ok_or_else(|| invalid("a persistence pool member needs a nonzero port"))?;
                // SAFETY: the caller promises readable text.
                let pool = unsafe { text_in(self.pool, "persistence pool") }?;
                Ok(PersistenceQuery::PoolMember {
                    pool: pool.to_owned(),
                    address,
                    port,
                })
            }
            _ => Err(invalid("invalid persistence scope")),
        }
    }
}

pub struct Count {
    report: PersistenceCount,
    since_epoch: Duration,
}

#[repr(C)]
pub struct Info {
    device: ReadDevice,
    read_started_seconds: u64,
    read_started_nanoseconds: u32,
    records: u64,
}

fn read(
    device: Option<&DeviceHandle>,
    query: PersistenceQuery,
    call: Option<&CallHandle>,
) -> Outcome<PersistenceCount> {
    let device = device
        .ok_or_else(|| invalid("missing device"))?
        .device
        .clone();
    wait(
        call,
        || None,
        move |call| device.persistence_count(call, &query),
    )
}

/// Reads a scoped native persistence count as JSON.
/// # Safety
/// The query is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_persistence_count(
    device: Option<&DeviceHandle>,
    query: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises readable text.
    let query = unsafe { text_in(query, "persistence query") };
    json_out(out, error, || {
        let query =
            serde_json::from_str(query?).map_err(|_| invalid("invalid persistence query"))?;
        serde_json::to_value(read(device, query, call)?)
            .map_err(|_| invalid("cannot represent the persistence response"))
    })
}

/// Reads the same scoped observation as an owned typed handle.
/// # Safety
/// The query and its non-null pool text must stay readable during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_read_persistence_count(
    device: Option<&DeviceHandle>,
    query: Option<&Query>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<Count>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let query = query.ok_or_else(|| invalid("missing persistence query"))?;
        // SAFETY: the caller promises readable pool text.
        let report = read(device, unsafe { query.read() }?, call)?;
        let since_epoch = report
            .read_started_at
            .duration_since(UNIX_EPOCH)
            .map_err(|_| {
                Problem::new(
                    Class::Internal,
                    "bigip.c.persistence.time",
                    "the persistence read time predates the Unix epoch",
                )
            })?;
        Ok(Count {
            report,
            since_epoch,
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_persistence_count_free(_: Option<Box<Count>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_persistence_count_info(count: Option<&Count>, out: Out<'_, Info>) -> bool {
    write_view(
        out,
        count.map(|count| Info {
            device: (&count.report.device).into(),
            read_started_seconds: count.since_epoch.as_secs(),
            read_started_nanoseconds: count.since_epoch.subsec_nanos(),
            records: count.report.records,
        }),
    )
}
