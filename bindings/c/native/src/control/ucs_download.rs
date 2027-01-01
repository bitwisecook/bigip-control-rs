// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes an acknowledged encrypted UCS into caller-owned private staging.

use std::{
    ffi::{c_char, c_void},
    io::{self, Write},
};

use bigip_control::{
    DeviceIdentity,
    files::{Area, Digest, EncryptedUcsReceipt, FileName, artefact::ArtefactRef},
};

use crate::{
    ffi::{Bytes, Out, write_view},
    profile::ReadDevice,
};

use super::{
    call::{CallHandle, with_call_budget},
    device::DeviceHandle,
    error::{ErrorOut, Outcome, invalid, status},
    value::text_in,
};

#[repr(C)]
pub struct UcsRequest {
    device: ReadDevice,
    name: *const c_char,
    sha256: *const c_char,
    size: u64,
}

type WritePart = unsafe extern "C" fn(*mut c_void, Bytes) -> bool;
type Flush = unsafe extern "C" fn(*mut c_void) -> bool;

#[repr(C)]
pub struct UcsWriter {
    context: *mut c_void,
    write: Option<WritePart>,
    flush: Option<Flush>,
}

/// A callback that is local to the blocking ABI call.
struct Staging {
    context: *mut c_void,
    write: WritePart,
    flush: Flush,
}

impl Write for Staging {
    fn write(&mut self, part: &[u8]) -> io::Result<usize> {
        // SAFETY: this callback and its context are valid until the outer
        // call returns. The bytes are borrowed only during this callback.
        if unsafe { (self.write)(self.context, part.into()) } {
            Ok(part.len())
        } else {
            Err(io::Error::other("the UCS staging callback refused a part"))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        // SAFETY: the foreign context is live throughout the outer call.
        if unsafe { (self.flush)(self.context) } {
            Ok(())
        } else {
            Err(io::Error::other("the UCS staging callback could not flush"))
        }
    }
}

#[repr(C)]
pub struct ReceiptInfo {
    device: ReadDevice,
    size: u64,
    sha256: Bytes,
}

/// Copies one physical identity field from a readable span.
unsafe fn identity_field(bytes: &Bytes) -> Outcome<String> {
    // SAFETY: the C request guarantees the lifetime and readability of the span.
    let bytes = unsafe { bytes.readable() }.map_err(|error| invalid(error.to_string()))?;
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("expected UTF-8 device identity"))?;
    if text.is_empty() || text.contains('\0') {
        return Err(invalid("expected a complete physical device identity"));
    }
    Ok(text.into())
}

/// Downloads an encrypted UCS into a synchronous caller-owned staged writer.
///
/// # Safety
/// Request spans and strings must be readable until the call returns. The
/// writer's context and callbacks must be valid during the call. Callbacks
/// must neither unwind nor retain the supplied spans.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_download_encrypted_ucs(
    device: Option<&DeviceHandle>,
    request: Option<&UcsRequest>,
    max_bytes: u64,
    writer: Option<&UcsWriter>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<EncryptedUcsReceipt>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let have_output = out.is_some();
    status(out, error, || {
        if !have_output {
            return Err(invalid("missing UCS receipt output"));
        }
        let device = &device.ok_or_else(|| invalid("missing device"))?.device;
        let request = request.ok_or_else(|| invalid("missing UCS download request"))?;
        let writer = writer.ok_or_else(|| invalid("missing UCS staging writer"))?;
        let mut staging = Staging {
            context: writer.context,
            write: writer
                .write
                .ok_or_else(|| invalid("missing UCS write callback"))?,
            flush: writer
                .flush
                .ok_or_else(|| invalid("missing UCS flush callback"))?,
        };
        // SAFETY: request strings and spans are live for this call and are
        // copied before any device or callback work.
        let (expected, name, digest) = unsafe {
            (
                DeviceIdentity {
                    member: identity_field(&request.device.member)?,
                    version: identity_field(&request.device.version)?,
                    build: identity_field(&request.device.build)?,
                },
                FileName::new(text_in(request.name, "UCS basename")?)?,
                Digest::from_hex(text_in(request.sha256, "UCS digest")?)?,
            )
        };
        with_call_budget(call, device.authority(), |budget| {
            let session = device.files(budget)?;
            let reference = ArtefactRef {
                file: session.file(&Area::new("ucs"), &name)?,
                size: request.size,
                digest,
                warnings: Vec::new(),
                unencrypted_export: false,
            };
            Ok(session.download_encrypted_ucs_to(
                budget,
                &expected,
                &reference,
                max_bytes,
                &mut staging,
            )?)
        })
    })
}

/// Copies metadata whose spans borrow from the receipt.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_ucs_receipt_get_info(
    receipt: Option<&EncryptedUcsReceipt>,
    out: Out<'_, ReceiptInfo>,
) -> bool {
    write_view(
        out,
        receipt.map(|receipt| ReceiptInfo {
            device: (&receipt.device).into(),
            size: receipt.size,
            sha256: receipt.digest.as_str().as_bytes().into(),
        }),
    )
}

/// Frees only the local receipt.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_ucs_receipt_free(_: Option<Box<EncryptedUcsReceipt>>) {}
