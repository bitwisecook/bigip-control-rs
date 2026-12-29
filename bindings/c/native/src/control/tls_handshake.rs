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
    handshake::{self, Sni},
};
use bigip_control::{Class, Problem};

use crate::ffi::{Bytes, Out};

use super::{
    error::{ErrorOut, borrowed, invalid, status, text},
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
        let mode = match sni {
            SEND => Sni::Send,
            OMIT => Sni::Omit,
            _ => return Err(invalid("invalid TLS SNI mode")),
        };
        // SAFETY: the caller keeps the strings and PEM bytes readable for this call.
        let (endpoint, verification_name, pem) = unsafe {
            (
                text_in(endpoint, "TLS endpoint")?,
                text_in(verification_name, "TLS verification name")?,
                ca_pem
                    .readable()
                    .map_err(|error| invalid(error.to_string()))?,
            )
        };
        let endpoint = endpoint
            .parse::<SocketAddr>()
            .map_err(|_| invalid("expected a literal TLS socket address and port"))?;
        let roots = CaCertificates::from_pem(pem).map_err(|error| error.problem())?;
        let evidence = handshake::verify(
            endpoint,
            verification_name,
            mode,
            &roots,
            Duration::from_millis(timeout_ms),
        )
        .map_err(|error| error.problem())?;
        let started_at = Timestamp::from_time(evidence.started_at).ok_or_else(|| {
            Problem::new(
                Class::Internal,
                "bigip.tls.probe-clock",
                "TLS observation time is out of range",
            )
        })?;
        Ok(Handshake {
            endpoint: text(&evidence.endpoint.to_string()),
            verified_name: text(&evidence.verified_name),
            sni,
            started_at,
            trust_roots_sha256: evidence.trust_roots_sha256,
            leaf_der: evidence.leaf_der,
        })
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
    out.write(HandshakeSummary {
        endpoint: borrowed(Some(&observation.endpoint)),
        verified_name: borrowed(Some(&observation.verified_name)),
        sni: observation.sni,
        started_at: observation.started_at,
        trust_roots_sha256: observation.trust_roots_sha256.as_slice().into(),
        leaf_der: observation.leaf_der.as_slice().into(),
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_handshake_free(_: Option<Box<Handshake>>) {}
