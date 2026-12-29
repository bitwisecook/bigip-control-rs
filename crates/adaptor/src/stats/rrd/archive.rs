// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Original RRD database bytes from a qualified snapshot provider.

use std::{
    fmt,
    io::{self, Write},
    num::NonZeroUsize,
};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};

use super::Dataset;
use crate::files::Digest;

/// A fixed appliance dataset and a caller-selected transfer ceiling.
/// The provider resolves the dataset to a canonical source for its build.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub dataset: Dataset,
    pub max_bytes: NonZeroUsize,
}

/// Physical evidence on the provider's pinned, authenticated connection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Origin {
    pub authority: String,
    pub device: DeviceIdentity,
    /// The observed boot identifier of the physical appliance.
    pub boot_id: String,
}

/// How the provider obtained a consistent image of an actively updated RRD.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Consistency {
    /// An immutable snapshot of the exact source, taken consistently on the appliance.
    ImmutableSnapshot,
    /// A descriptor held under a synchronization mechanism verified to coordinate with the writer.
    CoordinatedRead,
    /// Ordinary path copies or metadata-only checks cannot establish consistency.
    Unverified,
}

/// Evidence for the exact bytes exported by the provider.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub origin: Origin,
    pub dataset: Dataset,
    pub consistency: Consistency,
    pub length: usize,
    pub digest: Digest,
}

/// A trusted host implementation for a specifically qualified raw RRD route.
///
/// Bind both methods to one authenticated appliance connection. Check the
/// account's read authority for this dataset and resolve the canonical file on
/// the exact running build. Use a no-follow regular-file open and check and
/// enforce the size on the opened object before transfer. Establish writer
/// coordination or use an independently consistent immutable snapshot. The
/// provider must check the call while it reads and return the actual origin,
/// size and digest of the bytes. A generic download does not meet this contract.
pub trait Provider: Send + Sync {
    /// Reads the authority, physical member, build and boot of this connection.
    ///
    /// # Errors
    /// The observation could not establish an exact identity.
    fn origin(&self, call: &Call) -> Result<Origin, Problem>;

    /// Copies the exact source to the SDK's bounded private writer.
    ///
    /// # Errors
    /// The read was refused or incomplete, or the writer rejected the bytes.
    fn copy(
        &self,
        call: &Call,
        expected: &Origin,
        request: Request,
        output: &mut dyn Write,
    ) -> Result<Receipt, Problem>;
}

/// An owned native database image and its verified export evidence.
/// The original bytes are preserved, including the native file layout.
pub struct Archive {
    receipt: Receipt,
    bytes: Vec<u8>,
}

impl Archive {
    #[must_use]
    pub const fn receipt(&self) -> &Receipt {
        &self.receipt
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

impl fmt::Debug for Archive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Archive")
            .field("receipt", &self.receipt)
            .finish_non_exhaustive()
    }
}

/// Read one raw RRD file through an explicit provider. The SDK releases bytes
/// only after independently checking the byte count, digest, header and the
/// provider's origin before and after the transfer.
///
/// # Errors
/// Invalid input, refusal, cancellation, change of origin or snapshot, or
/// incomplete or invalid evidence. A failed transfer publishes no archive.
pub fn read(
    call: &Call,
    expected: &Origin,
    request: Request,
    provider: &dyn Provider,
) -> Result<Archive, Problem> {
    let call = &call.fresh();
    validate_origin(expected)?;
    call.check()?;
    verify_origin(expected, &provider.origin(call)?, Delivery::NotSent)?;
    call.check()?;
    let mut buffer = BoundedArchive {
        call,
        bytes: Vec::new(),
        limit: request.max_bytes.get(),
        failure: None,
    };
    let receipt = provider.copy(call, expected, request, &mut buffer);
    call.check()
        .map_err(|error| error.delivered(Delivery::Answered))?;
    if let Some(message) = buffer.failure {
        return Err(
            Problem::new(Class::Exhausted, "bigip.rrd.archive-size", message)
                .delivered(Delivery::Answered),
        );
    }
    let receipt = receipt?;
    verify_origin(expected, &receipt.origin, Delivery::Answered)?;
    verify_origin(expected, &provider.origin(call)?, Delivery::Answered)?;
    call.check()
        .map_err(|error| error.delivered(Delivery::Answered))?;
    let archive = verify_image(request, receipt, buffer.bytes)?;
    call.check()
        .map_err(|error| error.delivered(Delivery::Answered))?;
    Ok(archive)
}

/// Verify an owned database image and both observations from an explicit trusted host.
///
/// The host must authenticate the same appliance as in [Provider] and establish
/// snapshot consistency independently. These checks bind its evidence to the
/// selected identity and the exact bytes imported by the caller.
///
/// # Errors
/// Invalid input, a change of origin, an oversized image or invalid receipt.
pub fn verify_import(
    expected: &Origin,
    before: &Origin,
    after: &Origin,
    request: Request,
    receipt: Receipt,
    bytes: Vec<u8>,
) -> Result<Archive, Problem> {
    validate_origin(expected)?;
    verify_origin(expected, before, Delivery::Answered)?;
    verify_origin(expected, &receipt.origin, Delivery::Answered)?;
    verify_origin(expected, after, Delivery::Answered)?;
    if bytes.len() > request.max_bytes.get() {
        return Err(too_large());
    }
    verify_image(request, receipt, bytes)
}

fn validate_origin(expected: &Origin) -> Result<(), Problem> {
    let identity = &expected.device;
    if [
        &expected.authority,
        &identity.member,
        &identity.version,
        &identity.build,
        &expected.boot_id,
    ]
    .iter()
    .any(|value| value.trim().is_empty())
    {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.rrd.archive-origin",
            "raw RRD requires the authority, physical member, build and boot",
        )
        .delivered(Delivery::NotSent));
    }
    Ok(())
}

fn verify_image(request: Request, receipt: Receipt, bytes: Vec<u8>) -> Result<Archive, Problem> {
    if receipt.consistency == Consistency::Unverified {
        return Err(integrity(
            "the provider did not establish a consistent RRD snapshot",
        ));
    }
    if receipt.dataset != request.dataset
        || receipt.length != bytes.len()
        || receipt.digest != Digest::of(&bytes)
    {
        return Err(integrity(
            "the RRD receipt does not match the dataset or bytes",
        ));
    }
    if !matches!(
        bytes.get(..9),
        Some([b'R', b'R', b'D', 0, version @ .., 0])
            if version.iter().all(u8::is_ascii_digit) && version != b"0000"
    ) {
        return Err(integrity("the archive has no valid RRD file header"));
    }
    Ok(Archive { receipt, bytes })
}

fn too_large() -> Problem {
    Problem::new(
        Class::Exhausted,
        "bigip.rrd.archive-size",
        "the RRD snapshot exceeds the selected byte limit",
    )
    .delivered(Delivery::Answered)
}

fn verify_origin(expected: &Origin, observed: &Origin, delivery: Delivery) -> Result<(), Problem> {
    if observed == expected {
        return Ok(());
    }
    Err(Problem::new(
        Class::Integrity,
        "bigip.device.identity-changed",
        "the RRD source authority, member, build or boot changed",
    )
    .delivered(delivery))
}

fn integrity(message: &'static str) -> Problem {
    Problem::new(Class::Integrity, "bigip.rrd.archive-receipt", message)
        .delivered(Delivery::Answered)
}

struct BoundedArchive<'a> {
    call: &'a Call,
    bytes: Vec<u8>,
    limit: usize,
    failure: Option<&'static str>,
}

impl Write for BoundedArchive<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.call.check().map_err(io::Error::other)?;
        if let Some(message) = self.failure {
            return Err(io::Error::other(message));
        }
        let length = self.bytes.len();
        if bytes.len() > self.limit - length {
            let message = "the RRD snapshot exceeds the selected byte limit";
            self.failure = Some(message);
            return Err(io::Error::other(message));
        }
        let required = length + bytes.len();
        let capacity = self.bytes.capacity();
        if required > capacity {
            let next = required.max(capacity.saturating_mul(2)).min(self.limit);
            if self.bytes.try_reserve_exact(next - length).is_err() {
                let message = "the SDK could not reserve space for the RRD snapshot";
                self.failure = Some(message);
                return Err(io::Error::other(message));
            }
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.call.check().map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests;
