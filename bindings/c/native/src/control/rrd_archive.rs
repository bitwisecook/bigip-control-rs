// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{ffi::c_void, io::Write, num::NonZeroUsize};

use bigip_control::{
    Call, Class, DeviceIdentity, Problem,
    files::Digest,
    stats::rrd::archive::{self, Archive, Consistency, Origin, Receipt, Request},
};

use crate::{
    ffi::{Bytes, Out, write_view},
    profile::ReadDevice,
    rrd::{dataset_id, dataset_of},
};

use super::{
    call::{CallHandle, with_call_budget},
    device::DeviceHandle,
    error::{ErrorOut, Outcome, invalid, status},
};

#[repr(C)]
pub struct OriginView {
    authority: Bytes,
    device: ReadDevice,
    boot_id: Bytes,
}

impl From<&Origin> for OriginView {
    fn from(origin: &Origin) -> Self {
        Self {
            authority: origin.authority.as_bytes().into(),
            device: (&origin.device).into(),
            boot_id: origin.boot_id.as_bytes().into(),
        }
    }
}

unsafe fn utf8(bytes: &Bytes) -> Outcome<&str> {
    // SAFETY: the C caller promises readable bytes for the duration of this call.
    let bytes = unsafe { bytes.readable() }.map_err(|error| invalid(error.to_string()))?;
    std::str::from_utf8(bytes).map_err(|_| invalid("expected UTF-8 snapshot evidence"))
}

impl OriginView {
    unsafe fn owned(&self) -> Outcome<Origin> {
        // SAFETY: each borrowed byte span follows the C callback contract.
        unsafe {
            Ok(Origin {
                authority: utf8(&self.authority)?.into(),
                device: DeviceIdentity {
                    member: utf8(&self.device.member)?.into(),
                    version: utf8(&self.device.version)?.into(),
                    build: utf8(&self.device.build)?.into(),
                },
                boot_id: utf8(&self.boot_id)?.into(),
            })
        }
    }
}

#[repr(C)]
pub struct ReceiptView {
    origin: OriginView,
    dataset: u32,
    consistency: u32,
    length: usize,
    sha256: Bytes,
}

impl From<&Receipt> for ReceiptView {
    fn from(receipt: &Receipt) -> Self {
        Self {
            origin: (&receipt.origin).into(),
            dataset: dataset_id(receipt.dataset),
            consistency: match receipt.consistency {
                Consistency::Unverified => 0,
                Consistency::ImmutableSnapshot => 1,
                Consistency::CoordinatedRead => 2,
            },
            length: receipt.length,
            sha256: receipt.digest.as_str().as_bytes().into(),
        }
    }
}

impl ReceiptView {
    unsafe fn owned(&self) -> Outcome<Receipt> {
        let dataset = dataset_of(self.dataset).ok_or_else(|| invalid("unknown RRD dataset"))?;
        let consistency = match self.consistency {
            0 => Consistency::Unverified,
            1 => Consistency::ImmutableSnapshot,
            2 => Consistency::CoordinatedRead,
            _ => return Err(invalid("unknown RRD snapshot consistency")),
        };
        // SAFETY: each borrowed byte span follows the C callback contract.
        let (origin, digest) = unsafe {
            (
                self.origin.owned()?,
                Digest::from_hex(utf8(&self.sha256)?)
                    .map_err(|error| invalid(error.to_string()))?,
            )
        };
        Ok(Receipt {
            origin,
            dataset,
            consistency,
            length: self.length,
            digest,
        })
    }
}

/// A callback supplies one answer. A malformed or repeated submission poisons it.
#[derive(Default)]
enum Answer<T> {
    #[default]
    Empty,
    Value(T),
    Invalid,
}

impl<T> Answer<T> {
    fn give(&mut self, value: Option<T>) -> bool {
        *self = match (&*self, value) {
            (Self::Empty, Some(value)) => Self::Value(value),
            _ => Self::Invalid,
        };
        matches!(self, Self::Value(_))
    }

    fn result(self, completed: bool) -> Result<T, Problem> {
        if let (Self::Value(value), true) = (self, completed) {
            return Ok(value);
        }
        Err(Problem::new(
            Class::Unavailable,
            "bigip.rrd.archive-provider",
            "the RRD snapshot provider did not return complete evidence",
        ))
    }
}

pub struct OriginAnswer<'a> {
    call: &'a Call,
    answer: Answer<Origin>,
}

pub struct Transfer<'a> {
    call: &'a Call,
    output: &'a mut dyn Write,
    answer: Answer<Receipt>,
}

type ReadOrigin = for<'a> unsafe extern "C" fn(*mut c_void, &mut OriginAnswer<'a>) -> bool;
type CopyArchive =
    for<'a> unsafe extern "C" fn(*mut c_void, &OriginView, u32, usize, &mut Transfer<'a>) -> bool;

#[repr(C)]
pub struct Callbacks {
    context: *mut c_void,
    origin: Option<ReadOrigin>,
    copy: Option<CopyArchive>,
}

struct Provider {
    context: *mut c_void,
    origin: ReadOrigin,
    copy: CopyArchive,
}

// SAFETY: this adapter is created inside a synchronous ABI call and lives only
// on that calling thread. It is never registered, cloned, shared or moved to
// a worker. Foreign callers hold the context alive until the call returns.
unsafe impl Send for Provider {}
// SAFETY: as for Send. Only synchronous calls hold a reference to this adapter.
unsafe impl Sync for Provider {}

impl archive::Provider for Provider {
    fn origin(&self, call: &Call) -> Result<Origin, Problem> {
        let mut output = OriginAnswer {
            call,
            answer: Answer::Empty,
        };
        // SAFETY: the context is live throughout the outer call and output is
        // live for this callback. The callback may not retain it.
        let completed = unsafe { (self.origin)(self.context, &mut output) };
        output.answer.result(completed)
    }

    fn copy(
        &self,
        call: &Call,
        expected: &Origin,
        request: Request,
        output: &mut dyn Write,
    ) -> Result<Receipt, Problem> {
        let mut transfer = Transfer {
            call,
            output,
            answer: Answer::Empty,
        };
        // SAFETY: the context, expected identity and transfer are live during
        // this synchronous callback and are not retained by the caller.
        let completed = unsafe {
            (self.copy)(
                self.context,
                &expected.into(),
                dataset_id(request.dataset),
                request.max_bytes.get(),
                &mut transfer,
            )
        };
        transfer.answer.result(completed)
    }
}

/// Whether the origin callback's call can still admit work.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_origin_active(answer: Option<&OriginAnswer<'_>>) -> bool {
    answer
        .is_some_and(|answer| matches!(answer.answer, Answer::Empty) && answer.call.check().is_ok())
}

/// Supplies one observed physical origin. Copies the strings during the call.
///
/// # Safety
/// All non-null spans of the origin must be readable during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rrd_origin_set(
    output: Option<&mut OriginAnswer<'_>>,
    origin: Option<&OriginView>,
) -> bool {
    output.is_some_and(|output| {
        let value = origin.and_then(|origin| {
            // SAFETY: the caller promises readable spans throughout this callback setter.
            unsafe { origin.owned().ok() }
        });
        output.answer.give(value)
    })
}

/// Whether the transfer callback's call is active and still accepts bytes.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_transfer_active(transfer: Option<&Transfer<'_>>) -> bool {
    transfer.is_some_and(|transfer| {
        matches!(transfer.answer, Answer::Empty) && transfer.call.check().is_ok()
    })
}

/// Appends a bounded chunk to the SDK's private writer.
///
/// # Safety
/// Data must be readable during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rrd_transfer_write(
    output: Option<&mut Transfer<'_>>,
    bytes: Bytes,
) -> bool {
    let Some(output) = output else {
        return false;
    };
    // SAFETY: the caller promises readable bytes during the call.
    let result = matches!(output.answer, Answer::Empty)
        && unsafe { bytes.readable() }.is_ok_and(|bytes| output.output.write_all(bytes).is_ok());
    if !result {
        output.answer = Answer::Invalid;
    }
    result
}

/// Supplies one receipt at the end of a copy. Copies the strings immediately.
///
/// # Safety
/// All non-null spans of the receipt must be readable during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rrd_transfer_finish(
    output: Option<&mut Transfer<'_>>,
    receipt: Option<&ReceiptView>,
) -> bool {
    output.is_some_and(|output| {
        let value = receipt.and_then(|receipt| {
            // SAFETY: the caller promises readable spans throughout this callback setter.
            unsafe { receipt.owned().ok() }
        });
        output.answer.give(value)
    })
}

/// Reads one original RRD snapshot through caller-owned callbacks.
///
/// # Safety
/// The expected origin's spans and provider context must live throughout the
/// call. Callback arguments must not be used beyond the callback.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_rrd_archive(
    device: Option<&DeviceHandle>,
    expected: Option<&OriginView>,
    dataset: u32,
    max_bytes: usize,
    callbacks: Option<&Callbacks>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<Archive>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let expected = expected.ok_or_else(|| invalid("missing expected RRD origin"))?;
        let dataset = dataset_of(dataset).ok_or_else(|| invalid("unknown RRD dataset"))?;
        let max_bytes =
            NonZeroUsize::new(max_bytes).ok_or_else(|| invalid("missing RRD byte limit"))?;
        let callbacks = callbacks.ok_or_else(|| invalid("missing RRD snapshot provider"))?;
        let provider = Provider {
            context: callbacks.context,
            origin: callbacks
                .origin
                .ok_or_else(|| invalid("missing RRD origin callback"))?,
            copy: callbacks
                .copy
                .ok_or_else(|| invalid("missing RRD copy callback"))?,
        };
        // SAFETY: the caller promises readable spans for all expected fields.
        let expected = unsafe { expected.owned() }?;
        with_call_budget(call, device.device.authority(), |budget| {
            device.device.rrd_archive_with(
                budget,
                &expected,
                Request { dataset, max_bytes },
                &provider,
            )
        })
    })
}

/// Copies the receipt view. Text remains borrowed from the archive.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_archive_receipt(
    archive: Option<&Archive>,
    out: Out<'_, ReceiptView>,
) -> bool {
    write_view(out, archive.map(|archive| archive.receipt().into()))
}

/// Borrows the native file bytes from the verified archive.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_archive_bytes(archive: Option<&Archive>) -> Bytes {
    archive.map_or_else(Bytes::default, |archive| archive.bytes().into())
}

/// Frees an archive and all views into it. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rrd_archive_free(_: Option<Box<Archive>>) {}
