// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Native serving TLS evidence through the C ABI.

use std::{
    ffi::{CString, c_char},
    net::SocketAddr,
    time::Duration,
};

use bigip_control::transport::https::{
    CaCertificates,
    handshake::{self, Observation, Sni},
};
use bigip_control::{Class, Problem};

use crate::ffi::{Bytes, Out};

use super::{
    error::{ErrorOut, Outcome, borrowed, invalid, status, text},
    tls::Timestamp,
    value::text_in,
};

const SEND: u32 = 1;
const OMIT: u32 = 2;

pub struct Handshake {
    endpoint: CString,
    verified_name: CString,
    sni: u32,
    started_at: Timestamp,
    trust_roots_sha256: [u8; 32],
    leaf_der: Vec<u8>,
}

#[repr(C)]
pub struct HandshakeSummary {
    endpoint: *const c_char,
    verified_name: *const c_char,
    sni: u32,
    started_at: Timestamp,
    trust_roots_sha256: Bytes,
    leaf_der: Bytes,
}

impl Handshake {
    pub(super) fn from_observation(evidence: Observation, sni: u32) -> Outcome<Self> {
        let started_at = Timestamp::from_time(evidence.started_at).ok_or_else(|| {
            Problem::new(
                Class::Internal,
                "bigip.tls.probe-clock",
                "TLS observation time is out of range",
            )
        })?;
        Ok(Self {
            endpoint: text(&evidence.endpoint.to_string()),
            verified_name: text(&evidence.verified_name),
            sni,
            started_at,
            trust_roots_sha256: evidence.trust_roots_sha256,
            leaf_der: evidence.leaf_der,
        })
    }

    pub(super) fn summary(&self) -> HandshakeSummary {
        HandshakeSummary {
            endpoint: borrowed(Some(&self.endpoint)),
            verified_name: borrowed(Some(&self.verified_name)),
            sni: self.sni,
            started_at: self.started_at,
            trust_roots_sha256: self.trust_roots_sha256.as_slice().into(),
            leaf_der: self.leaf_der.as_slice().into(),
        }
    }
}

pub(super) fn sni_mode(sni: u32) -> Outcome<Sni> {
    match sni {
        SEND => Ok(Sni::Send),
        OMIT => Ok(Sni::Omit),
        _ => Err(invalid("invalid TLS SNI mode")),
    }
}

/// # Safety
/// The strings and PEM must be readable during parsing, and the name must stay
/// readable for the lifetime of the returned reference.
pub(super) unsafe fn inputs<'a>(
    endpoint: *const c_char,
    verification_name: *const c_char,
    ca_pem: &Bytes,
) -> Outcome<(SocketAddr, &'a str, CaCertificates)> {
    // SAFETY: the caller keeps the strings and PEM bytes readable for this call.
    let (endpoint, verification_name, roots) = unsafe {
        (
            endpoint_in(endpoint)?,
            text_in(verification_name, "TLS verification name")?,
            roots_in(ca_pem)?,
        )
    };
    Ok((endpoint, verification_name, roots))
}

pub(super) unsafe fn endpoint_in(endpoint: *const c_char) -> Outcome<SocketAddr> {
    // SAFETY: the caller keeps the endpoint string readable.
    unsafe { text_in(endpoint, "TLS endpoint")? }
        .parse::<SocketAddr>()
        .map_err(|_| invalid("expected a literal TLS socket address and port"))
}

pub(super) unsafe fn roots_in(ca_pem: &Bytes) -> Outcome<CaCertificates> {
    // SAFETY: the caller keeps the counted PEM buffer readable.
    let pem = unsafe { ca_pem.readable() }.map_err(|error| invalid(error.to_string()))?;
    CaCertificates::from_pem(pem).map_err(|error| error.problem().into())
}

pub(super) fn sni_code(sni: Sni) -> u32 {
    match sni {
        Sni::Send => SEND,
        Sni::Omit => OMIT,
    }
}

/// # Safety
/// The two strings and the counted PEM buffer must be readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_probe_handshake(
    endpoint: *const c_char,
    verification_name: *const c_char,
    sni: u32,
    ca_pem: Bytes,
    timeout_ms: u64,
    out: Out<'_, Option<Box<Handshake>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let output_present = out.is_some();
    status(out, error, || {
        if !output_present {
            return Err(invalid("missing TLS handshake output slot"));
        }
        let mode = sni_mode(sni)?;
        // SAFETY: the caller keeps both strings and the counted PEM buffer live.
        let (endpoint, verification_name, roots) =
            unsafe { inputs(endpoint, verification_name, &ca_pem)? };
        let evidence = handshake::verify(
            endpoint,
            verification_name,
            mode,
            &roots,
            Duration::from_millis(timeout_ms),
        )
        .map_err(|error| error.problem())?;
        Handshake::from_observation(evidence, sni)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_handshake_get_summary(
    observation: Option<&Handshake>,
    out: Out<'_, HandshakeSummary>,
) -> bool {
    let (Some(observation), Some(out)) = (observation, out) else {
        return false;
    };
    out.write(observation.summary());
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_handshake_free(_: Option<Box<Handshake>>) {}
