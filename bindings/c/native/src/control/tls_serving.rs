// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Own a fleet rollout receipt collected on a verified live TLS connection.

use std::{
    ffi::{CString, c_char, c_void},
    io, ptr,
    time::Duration,
};

use bigip_control::{
    Class, Problem,
    tls::{
        rollout::HandshakeProof,
        serving::{self, Attribution},
    },
    transport::https::handshake::InspectionError,
};

use crate::ffi::{Bytes, Out};

use super::{
    error::{ErrorOut, borrowed, done, invalid, status, text, text_out},
    tls_handshake::{endpoint_in, roots_in},
    tls_inspection::{Inspect, deadline, run_inspection, set_attribution},
    tls_rollout::{HandshakeRecord, LeafRecord, OwnedPath, PathRecord, Request, digest_in},
    value::optional,
};

pub struct Receipt {
    generation: CString,
    scope_revision: CString,
    path: OwnedPath,
    serving_member: Option<CString>,
    observed_at: u64,
    fresh_handshake: bool,
    leaf: Option<(CString, CString)>,
    selector_digest: Option<CString>,
    chain_verified: bool,
    trust_revision: Option<CString>,
    verified_name: Option<CString>,
}

impl From<HandshakeProof> for Receipt {
    fn from(proof: HandshakeProof) -> Self {
        Self {
            generation: text(&proof.generation),
            scope_revision: text(proof.scope_revision.as_str()),
            path: proof.path.into(),
            serving_member: proof.serving_member.as_deref().map(text),
            observed_at: proof.observed_at,
            fresh_handshake: proof.fresh_handshake,
            leaf: proof
                .leaf
                .map(|leaf| (text(&leaf.serial), text(leaf.sha256.as_str()))),
            selector_digest: proof
                .selector_digest
                .as_ref()
                .map(|digest| text(digest.as_str())),
            chain_verified: proof.chain_verified,
            trust_revision: proof
                .trust_revision
                .as_ref()
                .map(|digest| text(digest.as_str())),
            verified_name: proof.verified_name.as_deref().map(text),
        }
    }
}

/// # Safety
/// Keep the counted PEM buffer readable and both output slots writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_serving_trust_revision(
    ca_pem: Bytes,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    let output_present = out.is_some();
    text_out(out, error, || {
        if !output_present {
            return Err(invalid("missing TLS trust revision output slot"));
        }
        // SAFETY: the caller keeps the counted PEM buffer readable.
        let roots = unsafe { roots_in(&ca_pem)? };
        Ok(serving::trust_revision(&roots).to_string())
    })
}

/// # Safety
/// Non-null strings stay readable during the setter. The caller must pass the
/// active serving callback's token and keep its error slot separate.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_serving_set_attribution(
    token: u64,
    member: *const c_char,
    selector_digest: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        // SAFETY: both optional strings are readable for this call and are copied.
        let (member, selector_digest) = unsafe {
            (
                optional(member, "physical member")?.map(str::to_owned),
                optional(selector_digest, "selector digest")?
                    .map(|value| digest_in(value, "selector digest"))
                    .transpose()?,
            )
        };
        set_attribution(
            token,
            Attribution {
                member,
                selector_digest,
            },
        )
    })
}

/// # Safety
/// Keep all input records, arrays, strings, the PEM buffer, the callback context
/// and output slots valid during the call. The callback must return normally,
/// cannot touch the caller's output slots, and borrows summary pointers only
/// through its invocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tls_observe_serving(
    request: Option<&Request>,
    path: Option<&PathRecord>,
    endpoint: *const c_char,
    ca_pem: Bytes,
    timeout_ms: u64,
    inspect: Option<Inspect>,
    context: *mut c_void,
    out: Out<'_, Option<Box<Receipt>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let output_present = out.is_some();
    status(out, error, || {
        if !output_present {
            return Err(invalid("missing TLS serving receipt output slot"));
        }
        let request = request.ok_or_else(|| invalid("missing TLS rollout request"))?;
        let path = path.ok_or_else(|| invalid("missing TLS serving path"))?;
        let inspect = inspect.ok_or_else(|| invalid("missing TLS serving callback"))?;
        // SAFETY: input records and their nested data stay readable for parsing.
        let (request, path, endpoint, roots) = unsafe {
            (
                request.read()?,
                path.read()?,
                endpoint_in(endpoint)?,
                roots_in(&ca_pem)?,
            )
        };
        let mut callback_error = None;
        let result = serving::observe(
            &request,
            &path,
            endpoint,
            &roots,
            Duration::from_millis(timeout_ms),
            |connection| {
                // SAFETY: the caller keeps the callback context and borrowed arguments live.
                unsafe { run_inspection(connection, inspect, context, true) }
                    .map(|(_, attribution)| attribution)
                    .map_err(|error| {
                        callback_error = Some(error);
                        io::Error::other("TLS serving inspection refused")
                    })
            },
        );
        if let Some(error) = callback_error {
            return Err(error);
        }
        match result {
            Ok(proof) => Ok(proof.into()),
            Err(InspectionError::Probe(error)) => Err(error.problem().into()),
            Err(InspectionError::Deadline) => Err(deadline()),
            Err(InspectionError::Inspection(error))
                if error.kind() == io::ErrorKind::InvalidInput =>
            {
                Err(invalid(error.to_string()))
            }
            Err(error) => Err(Problem::new(
                Class::Integrity,
                "bigip.tls.probe-no-fresh-leaf",
                error.to_string(),
            )
            .into()),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_serving_receipt_get(
    receipt: Option<&Receipt>,
    proof: Out<'_, HandshakeRecord>,
    leaf: Out<'_, LeafRecord>,
) -> bool {
    let (Some(receipt), Some(proof), Some(leaf)) = (receipt, proof, leaf) else {
        return false;
    };
    let leaf = match &receipt.leaf {
        Some((serial, hash)) => ptr::from_ref(leaf.write(LeafRecord {
            serial: serial.as_ptr(),
            sha256: hash.as_ptr(),
        })),
        None => ptr::null(),
    };
    proof.write(HandshakeRecord {
        generation: receipt.generation.as_ptr(),
        scope_revision: receipt.scope_revision.as_ptr(),
        path: receipt.path.record(),
        serving_member: borrowed(receipt.serving_member.as_ref()),
        observed_at: receipt.observed_at,
        fresh_handshake: receipt.fresh_handshake,
        leaf,
        selector_digest: borrowed(receipt.selector_digest.as_ref()),
        chain_verified: receipt.chain_verified,
        trust_revision: borrowed(receipt.trust_revision.as_ref()),
        verified_name: borrowed(receipt.verified_name.as_ref()),
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_tls_serving_receipt_free(_: Option<Box<Receipt>>) {}
