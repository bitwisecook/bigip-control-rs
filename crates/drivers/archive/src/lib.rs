// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A thin driver over `bigip-archive`. It gets bytes from its transport,
//! gives them to `bigip-archive`, and returns the configuration text with its
//! provenance. All format, decryption and limit logic is in `bigip-archive`.

use bigip_call::{Call, Class, Problem};
use bigip_transport::ByteSource;
use sha2::{Digest, Sha256};

/// The largest archive that the driver reads.
pub const LIMIT: u64 = 512 * 1024 * 1024;

/// The configuration of one archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    /// The configuration text, as one SCF.
    pub text: String,
    /// The format: `ucs` or `scf`.
    pub format: &'static str,
    /// The SHA-256 digest of the bytes of the source.
    pub digest: String,
    /// The name of the source.
    pub name: String,
}

/// Opens an archive: a UCS or a saved configuration file.
///
/// # Errors
/// `exhausted` over the limit, `invalid` for bytes that are not an archive.
pub fn open(call: &Call, source: &dyn ByteSource) -> Result<Opened, Problem> {
    let bytes = source.read_all(call, LIMIT)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    let (text, format) = if bigip_archive::ucs::is_ucs_bytes(&bytes) {
        let text = bigip_archive::ucs::ucs_to_scf(&bytes, false)
            .map_err(|e| Problem::new(Class::Invalid, "bigip.archive.ucs", e.0))?;
        (text, "ucs")
    } else {
        let text = String::from_utf8(bytes).map_err(|_| {
            Problem::new(
                Class::Invalid,
                "bigip.archive.text",
                "the archive is not text or UCS",
            )
        })?;
        (text, "scf")
    };
    Ok(Opened {
        text,
        format,
        digest,
        name: source.name().into(),
    })
}

#[cfg(test)]
mod tests {
    use bigip_transport_file::Bytes;

    use super::*;

    #[test]
    fn a_saved_configuration_opens_as_text() {
        let opened = open(
            &Call::new(),
            &Bytes::new("a.scf", b"ltm pool /Common/p { }\n".to_vec()),
        )
        .unwrap();
        assert_eq!(opened.format, "scf");
        assert_eq!(opened.digest.len(), 64);
    }
}
