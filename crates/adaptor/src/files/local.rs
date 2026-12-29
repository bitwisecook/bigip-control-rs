// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::{Digest, Fetched};

impl Fetched {
    /// Publishes a complete download at a new path, with owner-only Unix
    /// permissions. The destination directory must support hard links.
    ///
    /// # Errors
    ///
    /// Returns an error if the content fails its digest check, the destination
    /// exists, or the file cannot be written or published.
    pub fn write_private(&self, path: &Path) -> io::Result<()> {
        if Digest::of(&self.bytes) != self.digest {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "download content differs from its digest",
            ));
        }
        let mut partial = path.as_os_str().to_os_string();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&partial)?;
        let partial = PartialFile(partial);
        file.write_all(&self.bytes)?;
        file.sync_all()?;
        drop(file);
        // Publishing with a hard link also detects destinations created
        // after the write started.
        fs::hard_link(&partial.0, path)
    }
}

struct PartialFile(PathBuf);

impl Drop for PartialFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_is_published_privately_and_never_replaces_a_file() {
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).unwrap();
        let directory = std::env::temp_dir().join(hex::encode(nonce));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("archive.ucs");
        let bytes = b"fixture".to_vec();
        let mut fetched = Fetched {
            digest: Digest::of(&bytes),
            bytes,
            unencrypted_export: false,
        };
        fetched.bytes.push(b'!');
        assert_eq!(
            fetched.write_private(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!path.exists());
        fetched.bytes.pop();

        fetched.write_private(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"fixture");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::write(&path, b"existing").unwrap();
        assert_eq!(
            fetched.write_private(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        let partial = directory.join("archive.ucs.partial");
        assert!(!partial.exists());
        fs::write(&partial, b"other download").unwrap();
        assert_eq!(
            fetched.write_private(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&partial).unwrap(), b"other download");
        fs::remove_dir_all(&directory).unwrap();
    }
}
