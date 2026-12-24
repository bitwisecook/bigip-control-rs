// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The drafts of steps that install certificate, key and data group files.

use bigip_call::secret::SecretToken;
use bigip_call::{Class, Problem};
pub use bigip_planner::baseline::file_objects::{
    Checksum, FileKind, FileObject, FileStep, Observed, RecordType,
};
use bigip_planner::baseline::step::DeviceStep as _;

/// The checksum that the device shows for this content.
#[must_use]
pub fn checksum(content: &str) -> Checksum {
    use sha1::Digest as _;
    Checksum {
        sha1: hex::encode(sha1::Sha1::digest(content.as_bytes())),
        size: content.len() as u64,
    }
}

/// The install of a file under a new name. The token names the same content
/// for the driver. Only digests of the content are kept. Put the version in
/// the name, such as `/Common/web-2027.crt`, because a step never changes the
/// content of a file.
///
/// # Errors
/// `invalid` for a name outside the reviewed form, for an empty or too large
/// content, for a type of record that does not fit the file, and for a private
/// key that would go in a file that is not a key.
pub fn install(
    object: FileObject,
    token: SecretToken,
    content: &str,
    record_type: Option<RecordType>,
) -> Result<FileStep, Problem> {
    if object.kind != FileKind::SslKey && content.contains("PRIVATE KEY-----") {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.preview.path",
            "the content holds a private key, and the file is not a key",
        ));
    }
    let step = FileStep::Install {
        object,
        content: token,
        sha256: super::license::sha256(content),
        checksum: checksum(content),
        record_type,
    };
    step.validate()?;
    Ok(step)
}
