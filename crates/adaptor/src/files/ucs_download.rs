// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::io::Write;
use std::path::Path;

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use sha2::{Digest as _, Sha256};

use super::artefact::{ArtefactRef, LIMIT};
use super::{
    Carrier, Digest, FileError, REST_PART, Transfer, export, files, never, no_carrier, too_large,
};

/// Evidence that the complete encrypted UCS reached a staged writer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedUcsReceipt {
    /// The physical member and running build checked around the download.
    pub device: DeviceIdentity,
    /// The independent streamed byte count.
    pub size: u64,
    /// The independent streamed SHA-256 digest.
    pub digest: Digest,
}

impl Transfer {
    /// Streams a previously observed encrypted UCS from this session's REST member.
    ///
    /// Provide a private staged writer and publish its output only after this call succeeds.
    /// On failure the writer can contain partial or unverified bytes. The SDK does not
    /// create a device artefact or change the device. It checks the encrypted prefix
    /// before writing, verifies the observed size and digest, and checks the physical
    /// member and build before and after the transfer. Each request asks for at most 1 MiB.
    ///
    /// # Errors
    /// The file is unqualified, the member, size or digest changed, the byte limit or
    /// deadline was reached, or the carrier or staged writer failed.
    pub fn download_encrypted_ucs_to(
        &self,
        call: &Call,
        expected: &DeviceIdentity,
        artefact: &ArtefactRef,
        limit: u64,
        output: &mut dyn Write,
    ) -> Result<EncryptedUcsReceipt, FileError> {
        let call = &call.or_within(LIMIT);
        call.check()?;
        let file = &artefact.file;
        if file.area.as_str() != "ucs"
            || Path::new(file.name.as_str())
                .extension()
                .is_none_or(|ext| ext != "ucs")
        {
            return Err(never(Problem::new(
                Class::Invalid,
                "bigip.artefact.name",
                "the encrypted download requires an artefact in the UCS area",
            )));
        }
        if artefact.size == 0 || artefact.unencrypted_export {
            return Err(never(Problem::new(
                Class::Denied,
                "bigip.artefact.unencrypted",
                "the artefact is empty or was approved for unencrypted export",
            )));
        }
        if artefact.size > limit {
            return Err(too_large(file, limit).delivered(Delivery::NotSent));
        }
        let area = self.checked_area(file)?;
        let rest = self
            .rest
            .as_ref()
            .filter(|_| area.read.contains(&Carrier::Rest))
            .ok_or_else(|| no_carrier(file, "read through REST"))?;
        let route = files()
            .download_route(&file.area)
            .ok_or_else(|| no_carrier(file, "read through REST"))?;
        if !rest.exchange().protects_secrets() {
            return Err(bigip_call::secret::problem(
                "not_allowed",
                "the encrypted archive requires a verified REST carrier",
            )
            .delivered(Delivery::NotSent));
        }
        rest.verify_appliance(call, expected, &file.path)?;

        let mut digest = Sha256::new();
        let mut offset = 0;
        while offset < artefact.size {
            call.check()?;
            let requested = (artefact.size - offset).min(REST_PART as u64);
            let (part, total) =
                rest.download_part(call, route, file.name.as_str(), offset, requested)?;
            let length = part.len() as u64;
            if total != artefact.size || length == 0 || length > requested {
                return Err(Problem::new(
                    Class::Integrity,
                    "bigip.file.range",
                    "the UCS part does not match the reviewed byte range",
                )
                .delivered(Delivery::Answered));
            }
            if offset == 0 && !export::is_encrypted(part.get(..export::START).unwrap_or(&part)) {
                return Err(never(
                    Problem::new(
                        Class::Denied,
                        "bigip.artefact.unencrypted",
                        "the streamed UCS does not have a qualified encrypted prefix",
                    )
                    .delivered(Delivery::Answered),
                ));
            }
            call.check()?;
            output.write_all(&part).map_err(|_| sink_failed())?;
            digest.update(&part);
            offset += length; // length is bounded by the remaining reviewed size.
        }

        let digest = Digest::from_sha256(digest.finalize().into());
        if digest != artefact.digest {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.file.digest",
                "the streamed UCS digest differs from the reviewed artefact",
            )
            .delivered(Delivery::Answered));
        }
        rest.verify_appliance(call, expected, &file.path)?;
        call.check()?;
        output.flush().map_err(|_| sink_failed())?;
        call.check()?;
        Ok(EncryptedUcsReceipt {
            device: expected.clone(),
            size: offset,
            digest,
        })
    }
}

fn sink_failed() -> FileError {
    never(
        Problem::new(
            Class::Unavailable,
            "bigip.file.sink",
            "the staged output could not be written",
        )
        .delivered(Delivery::Answered),
    )
}
