// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A [`ByteSource`] from a local file or from bytes in memory.
//!
//! Bytes in memory work on every platform, also in a browser. A local file
//! needs a file system.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use bigip_call::{Call, Class, Problem};
use bigip_transport::ByteSource;

fn too_large() -> Problem {
    Problem::new(
        Class::Exhausted,
        "bigip.transport.too-large",
        "the file is larger than the limit",
    )
}

/// Bytes in memory.
#[derive(Clone, Debug)]
pub struct Bytes {
    name: String,
    bytes: Vec<u8>,
}

impl Bytes {
    /// Bytes with a name for provenance.
    #[must_use]
    pub fn new(name: &str, bytes: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            bytes,
        }
    }
}

impl ByteSource for Bytes {
    fn read_all(&self, call: &Call, limit: u64) -> Result<Vec<u8>, Problem> {
        call.check()?;
        if self.bytes.len() as u64 > limit {
            return Err(too_large());
        }
        Ok(self.bytes.clone())
    }

    fn name(&self) -> &str {
        &self.name
    }
}

/// A local file. It is read when the driver asks, not when it is made.
#[derive(Clone, Debug)]
pub struct File {
    path: PathBuf,
    name: String,
}

impl File {
    /// A file, named for provenance by its path.
    #[must_use]
    pub fn new(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        Self {
            name: path.display().to_string(),
            path,
        }
    }
}

impl ByteSource for File {
    fn read_all(&self, call: &Call, limit: u64) -> Result<Vec<u8>, Problem> {
        call.check()?;
        let unreadable = |error: std::io::Error| {
            let class = if error.kind() == std::io::ErrorKind::NotFound {
                Class::NotFound
            } else {
                Class::Unavailable
            };
            Problem::new(class, "bigip.transport.file", "the file cannot be read")
                .target(self.name.clone())
        };
        let file = std::fs::File::open(&self.path).map_err(unreadable)?;
        // One byte more than the limit shows a file that is too large,
        // without reading all of it.
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if bytes.len() as u64 > limit {
            return Err(too_large());
        }
        Ok(bytes)
    }

    fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_and_a_file_keep_their_limit() {
        let call = Call::new();
        let bytes = Bytes::new("a", b"abcd".to_vec());
        assert_eq!(bytes.read_all(&call, 4).unwrap(), b"abcd");
        assert_eq!(
            bytes.read_all(&call, 3).unwrap_err().class,
            Class::Exhausted
        );

        let path = std::env::temp_dir().join(format!("bigip-file-{}", std::process::id()));
        std::fs::write(&path, b"abcd").unwrap();
        let file = File::new(&path);
        assert_eq!(file.read_all(&call, 4).unwrap(), b"abcd");
        assert_eq!(file.read_all(&call, 3).unwrap_err().class, Class::Exhausted);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(file.read_all(&call, 4).unwrap_err().class, Class::NotFound);
    }
}
