// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Verify original RRD bytes supplied by a trusted browser host.

use std::num::NonZeroUsize;

use bigip_control::files::Digest;
use bigip_control::stats::rrd::{
    Dataset,
    archive::{Consistency, Origin, Receipt, Request, verify_import},
};
use bigip_control::{Class, Delivery, DeviceIdentity, Problem};
use js_sys::Uint8Array;
use serde::Deserialize;
use wasm_bindgen::prelude::*;

#[derive(Deserialize)]
struct Identity {
    member: String,
    version: String,
    build: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostOrigin {
    authority: String,
    device: Identity,
    boot_id: String,
}

impl From<HostOrigin> for Origin {
    fn from(value: HostOrigin) -> Self {
        Self {
            authority: value.authority,
            device: DeviceIdentity {
                member: value.device.member,
                version: value.device.version,
                build: value.device.build,
            },
            boot_id: value.boot_id,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum HostConsistency {
    Unverified,
    ImmutableSnapshot,
    CoordinatedRead,
}

#[derive(Deserialize)]
struct HostReceipt {
    origin: HostOrigin,
    dataset: Dataset,
    consistency: HostConsistency,
    length: usize,
    sha256: String,
}

impl TryFrom<HostReceipt> for Receipt {
    type Error = Problem;

    fn try_from(value: HostReceipt) -> Result<Self, Problem> {
        Ok(Self {
            origin: value.origin.into(),
            dataset: value.dataset,
            consistency: match value.consistency {
                HostConsistency::Unverified => Consistency::Unverified,
                HostConsistency::ImmutableSnapshot => Consistency::ImmutableSnapshot,
                HostConsistency::CoordinatedRead => Consistency::CoordinatedRead,
            },
            length: value.length,
            digest: Digest::from_hex(&value.sha256).map_err(|_| {
                Problem::new(
                    Class::Integrity,
                    "bigip.rrd.archive-receipt",
                    "the RRD receipt requires a SHA-256 digest",
                )
                .delivered(Delivery::Answered)
            })?,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Import {
    expected: HostOrigin,
    before: HostOrigin,
    after: HostOrigin,
    dataset: Dataset,
    max_bytes: NonZeroUsize,
    receipt: HostReceipt,
}

fn verify(metadata: &str, data: &Uint8Array) -> Result<Vec<u8>, Problem> {
    let capture: Import = serde_json::from_str(metadata).map_err(|_| {
        Problem::new(
            Class::Invalid,
            "bigip.wasm.argument",
            "expected complete RRD request and snapshot evidence",
        )
        .delivered(Delivery::NotSent)
    })?;
    let request = Request {
        dataset: capture.dataset,
        max_bytes: capture.max_bytes,
    };
    let len = data.length() as usize;
    if len > request.max_bytes.get() {
        return Err(Problem::new(
            Class::Exhausted,
            "bigip.rrd.archive-size",
            "the RRD snapshot exceeds the selected byte limit",
        )
        .delivered(Delivery::Answered));
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).map_err(|_| {
        Problem::new(
            Class::Exhausted,
            "bigip.rrd.archive-size",
            "there is insufficient memory to import the RRD snapshot",
        )
        .delivered(Delivery::Answered)
    })?;
    bytes.resize(len, 0);
    data.copy_to(&mut bytes);
    Ok(verify_import(
        &capture.expected.into(),
        &capture.before.into(),
        &capture.after.into(),
        request,
        capture.receipt.try_into()?,
        bytes,
    )?
    .into_bytes())
}

/// Returns owned bytes only after verifying the trusted host's capture.
/// Metadata is JSON and the image crosses as binary bytes.
///
/// # Errors
/// Invalid evidence, a changed source, invalid bytes or an exceeded budget.
#[wasm_bindgen(js_name = verifyRrdArchive)]
pub fn verify_rrd_archive(metadata: &str, data: &Uint8Array) -> Result<Vec<u8>, JsValue> {
    verify(metadata, data).map_err(|error| {
        JsValue::from_str(&bigip_control::record::record(&error.into()).to_string())
    })
}
