// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Scoped inspection of the same socket as a verified serving TLS handshake.

use std::{
    cell::RefCell,
    ffi::{c_char, c_void},
    io::{self, Read, Write},
    net::SocketAddr,
    ptr::{self, NonNull},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use bigip_control::{
    Class, Error, Problem,
    tls::serving::Attribution,
    transport::https::handshake::{self, InspectionError, LiveConnection},
};

use crate::ffi::{Bytes, Out};

use super::{
    error::{ErrorOut, Outcome, done, invalid, status, text},
    tls_handshake::{Handshake, HandshakeSummary, inputs, sni_code, sni_mode},
};

const MAX_IO: usize = 64 * 1024;
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

#[repr(C)]
pub(super) struct SocketEndpoint {
    ip: *const c_char,
    port: u16,
    scope_id: u32,
}

impl SocketEndpoint {
    pub(super) fn new(address: SocketAddr, ip: &std::ffi::CStr) -> Self {
        Self {
            ip: ip.as_ptr(),
            port: address.port(),
            scope_id: match address {
                SocketAddr::V4(_) => 0,
                SocketAddr::V6(address) => address.scope_id(),
            },
        }
    }
}

#[repr(C)]
pub struct InspectionSummary {
    pub(super) local: SocketEndpoint,
    pub(super) peer: SocketEndpoint,
    pub(super) handshake: HandshakeSummary,
}

pub(super) type Inspect = unsafe extern "C" fn(*mut c_void, u64, *const InspectionSummary) -> bool;

struct Active {
    token: u64,
    connection: NonNull<c_void>,
    attribution: AttributionSlot,
}

enum AttributionSlot {
    Disabled,
    Pending,
    Set(Attribution),
}

// A token never contains an address and is usable only on its callback thread.
// Keeping the previous slot supports nested inspections without exposing the
// outer connection while the inner callback is active.
thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

struct Restore(Option<Active>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.replace(self.0.take()));
    }
}

fn scoped(
    connection: &mut LiveConnection<'_>,
    collect_attribution: bool,
    inspect: impl FnOnce(u64) -> bool,
) -> Outcome<Attribution> {
    let token = NEXT_TOKEN
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_add(1)
        })
        .map_err(|_| invalid("no more TLS inspection tokens are available"))?;
    let previous = ACTIVE.with(|active| {
        active.replace(Some(Active {
            token,
            connection: NonNull::from(connection).cast(),
            attribution: if collect_attribution {
                AttributionSlot::Pending
            } else {
                AttributionSlot::Disabled
            },
        }))
    });
    let _restore = Restore(previous);
    if inspect(token) {
        ACTIVE.with(|active| {
            let mut slot = active
                .try_borrow_mut()
                .map_err(|_| invalid("TLS inspection is in use"))?;
            let active = slot
                .as_mut()
                .filter(|active| active.token == token)
                .ok_or_else(|| invalid("TLS inspection token is inactive on this thread"))?;
            Ok(
                match std::mem::replace(&mut active.attribution, AttributionSlot::Disabled) {
                    AttributionSlot::Set(attribution) => attribution,
                    _ => Attribution {
                        member: None,
                        selector_digest: None,
                    },
                },
            )
        })
    } else {
        Err(Problem::new(
            Class::Refused,
            "bigip.tls.inspection-refused",
            "the caller refused the verified TLS inspection",
        )
        .into())
    }
}

fn with_live<T>(
    token: u64,
    work: impl FnOnce(&mut LiveConnection<'_>) -> Outcome<T>,
) -> Outcome<T> {
    ACTIVE.with(|active| {
        let mut slot = active
            .try_borrow_mut()
            .map_err(|_| invalid("the TLS inspection is already in use"))?;
        let active = slot
            .as_mut()
            .filter(|active| active.token == token)
            .ok_or_else(|| invalid("TLS inspection token is inactive on this thread"))?;
        // SAFETY: scoped installs a unique reborrow of this exact LiveConnection, and
        // restores the slot before that borrow ends. Holding the mutable slot loan
        // excludes another access to the connection while work uses it.
        unsafe { work(active.connection.cast::<LiveConnection<'_>>().as_mut()) }
    })
}

pub(super) fn deadline() -> Error {
    Problem::new(
        Class::Deadline,
        "bigip.tls.inspection-deadline",
        "the verified TLS inspection has no remaining budget",
    )
    .into()
}

fn io_problem(kind: io::ErrorKind) -> Error {
    match kind {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => deadline(),
        _ => Problem::new(
            Class::Unavailable,
            "bigip.tls.inspection-io",
            "application I/O on the verified TLS connection failed",
        )
        .os_error(kind)
        .into(),
    }
}

/// # Safety
/// The callback context remains valid for the synchronous invocation.
pub(super) unsafe fn run_inspection(
    connection: &mut LiveConnection<'_>,
    inspect: Inspect,
    context: *mut c_void,
    collect_attribution: bool,
) -> Outcome<(Handshake, Attribution)> {
    let observation = Handshake::from_observation(
        connection.observation().clone(),
        sni_code(connection.observation().sni),
    )?;
    let local = connection.local_addr();
    let peer = connection.peer_addr();
    let local_ip = text(&local.ip().to_string());
    let peer_ip = text(&peer.ip().to_string());
    let summary = InspectionSummary {
        local: SocketEndpoint::new(local, &local_ip),
        peer: SocketEndpoint::new(peer, &peer_ip),
        handshake: observation.summary(),
    };
    let attribution = scoped(connection, collect_attribution, |token| {
        // SAFETY: the callback borrows the summary for this invocation.
        unsafe { inspect(context, token, &raw const summary) }
    })?;
    Ok((observation, attribution))
}

pub(super) fn set_attribution(token: u64, attribution: Attribution) -> Outcome<()> {
    ACTIVE.with(|active| {
        let mut slot = active
            .try_borrow_mut()
            .map_err(|_| invalid("TLS inspection is in use"))?;
        let active = slot
            .as_mut()
            .filter(|active| {
                active.token == token && matches!(active.attribution, AttributionSlot::Pending)
            })
            .ok_or_else(|| {
                invalid("TLS serving attribution is unavailable on this thread or already set")
            })?;
        active.attribution = AttributionSlot::Set(attribution);
        Ok(())
    })
}

/// # Safety
/// Strings, PEM, the callback context and output slots must remain valid for
/// this call. The callback must not access the outer output slots. It runs
/// synchronously, must not unwind, and may use
/// the borrowed summary pointers only until it returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_inspect_handshake(
    endpoint: *const c_char,
    verification_name: *const c_char,
    sni: u32,
    ca_pem: Bytes,
    timeout_ms: u64,
    inspect: Option<Inspect>,
    context: *mut c_void,
    out: Out<'_, Option<Box<Handshake>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let output_present = out.is_some();
    status(out, error, || {
        if !output_present {
            return Err(invalid("missing TLS handshake output slot"));
        }
        let inspect = inspect.ok_or_else(|| invalid("missing TLS inspection callback"))?;
        let mode = sni_mode(sni)?;
        // SAFETY: the caller keeps both strings and the counted PEM buffer live.
        let (endpoint, verification_name, roots) =
            unsafe { inputs(endpoint, verification_name, &ca_pem)? };
        let (_, observation) = handshake::with_verified_connection(
            endpoint,
            verification_name,
            mode,
            &roots,
            Duration::from_millis(timeout_ms),
            |connection| {
                // SAFETY: the callback borrows this inspection during the call.
                unsafe { run_inspection(connection, inspect, context, false) }
                    .map(|(observation, _)| observation)
            },
        )
        .map_err(|error| match error {
            InspectionError::Probe(error) => error.problem().into(),
            InspectionError::Inspection(error) => error,
            InspectionError::Deadline => deadline(),
            _ => Problem::new(
                Class::Internal,
                "bigip.c.panic",
                "unknown TLS inspection failure",
            )
            .into(),
        })?;
        Ok(observation)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_inspection_remaining_ms(
    token: u64,
    out: Out<'_, u64>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let out = out.ok_or_else(|| invalid("missing TLS inspection budget output"))?;
        out.write(0);
        let budget = with_live(token, |live| {
            let time = live.remaining().map_err(|error| io_problem(error.kind()))?;
            u64::try_from(time.as_millis())
                .ok()
                .filter(|value| *value > 0)
                .ok_or_else(deadline)
        })?;
        out.write(budget);
        Ok(())
    })
}

/// # Safety
/// The caller supplies capacity writable bytes which do not alias any other
/// argument, and a writable count output slot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_inspection_read(
    token: u64,
    buffer: *mut u8,
    capacity: usize,
    out: Out<'_, usize>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let out = out.ok_or_else(|| invalid("missing TLS inspection read count"))?;
        out.write(0);
        if buffer.is_null() || !(1..=MAX_IO).contains(&capacity) {
            return Err(invalid(
                "TLS inspection read needs 1 through 65536 writable bytes",
            ));
        }
        let count = with_live(token, |live| {
            let mut bytes = vec![0; capacity];
            let count = live
                .read(&mut bytes)
                .map_err(|error| io_problem(error.kind()))?;
            // SAFETY: count does not exceed capacity, and buffer is writable and
            // separate from the temporary initialized source.
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, count) };
            Ok(count)
        })?;
        out.write(count);
        Ok(())
    })
}

/// # Safety
/// The input bytes must be readable during the call, with a separate writable
/// count output slot.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_inspection_write(
    token: u64,
    bytes: Bytes,
    out: Out<'_, usize>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let out = out.ok_or_else(|| invalid("missing TLS inspection write count"))?;
        out.write(0);
        // SAFETY: the caller keeps these input bytes readable.
        let input = unsafe { bytes.readable() }.map_err(|error| invalid(error.to_string()))?;
        if !(1..=MAX_IO).contains(&input.len()) {
            return Err(invalid("TLS inspection write needs 1 through 65536 bytes"));
        }
        let count = with_live(token, |live| {
            live.write(input).map_err(|error| io_problem(error.kind()))
        })?;
        out.write(count);
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_inspection_flush(token: u64, error: ErrorOut<'_>) -> u32 {
    done(error, || {
        with_live(token, |live| {
            live.flush().map_err(|error| io_problem(error.kind()))
        })
    })
}
