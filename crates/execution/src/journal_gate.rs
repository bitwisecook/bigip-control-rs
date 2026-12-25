// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Coordinates executors using the same file journal.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::time::Duration;

use bigip_call::{Call, Problem};
use sha2::{Digest, Sha256};

use crate::store_problem;

pub(crate) fn enter(
    directory: &Path,
    call: &Call,
    authority: &str,
    key: Option<&str>,
) -> Result<Box<dyn Send>, Problem> {
    let scope = hex::encode(Sha256::digest(authority));
    let directory = directory.join("execution-locks").join(scope);
    std::fs::create_dir_all(&directory).map_err(store_problem)?;

    // Always hold the authority first. A regular unit shares it, then takes
    // exclusive access to its key. A device-wide unit needs the authority
    // to itself. Lock files are never replaced or removed.
    let authority = lock(&directory.join("authority"), call, key.is_some())?;
    let key = key
        .map(|key| {
            lock(
                &directory.join(hex::encode(Sha256::digest(key))),
                call,
                false,
            )
        })
        .transpose()?;
    Ok(Box::new((key, authority)))
}

fn lock(path: &Path, call: &Call, shared: bool) -> Result<File, Problem> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(store_problem)?;
    loop {
        call.check().map_err(|p| p.operation("execution.gate"))?;
        let result = if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        };
        match result {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => call.sleep(Duration::from_millis(25))?,
            Err(TryLockError::Error(error)) => return Err(store_problem(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use bigip_call::Class;

    #[test]
    fn separate_processes_share_the_authority_gate() {
        const CHILD_DIRECTORY: &str = "BIGIP_EXECUTION_LOCK_CHILD_DIRECTORY";
        const CHILD_MODE: &str = "BIGIP_EXECUTION_LOCK_CHILD_MODE";
        if let Some(directory) = std::env::var_os(CHILD_DIRECTORY) {
            let directory = Path::new(&directory);
            let mode = std::env::var(CHILD_MODE).unwrap();
            let check_blocked = |key| {
                let call = Call::within(Duration::from_millis(80));
                let Some(error) = enter(directory, &call, "east", key).err() else {
                    panic!("acquired a conflicting lock");
                };
                assert_eq!(error.class, Class::Deadline);
            };
            if mode == "shared" {
                assert!(
                    enter(
                        directory,
                        &Call::within(Duration::from_secs(2)),
                        "east",
                        Some("pool-b")
                    )
                    .is_ok()
                );
                check_blocked(Some("pool-a"));
                check_blocked(None);
            } else {
                check_blocked(Some("pool-a"));
            }
            assert!(
                enter(
                    directory,
                    &Call::within(Duration::from_secs(2)),
                    "west",
                    None
                )
                .is_ok()
            );
            return;
        }

        let directory = std::env::temp_dir().join(format!(
            "bigip-journal-gate-{}-{}",
            std::process::id(),
            crate::now()
        ));
        std::fs::create_dir(&directory).unwrap();
        let child = |mode: &str| {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "journal_gate::tests::separate_processes_share_the_authority_gate",
                ])
                .env(CHILD_DIRECTORY, &directory)
                .env(CHILD_MODE, mode)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
        };
        {
            let _guard = enter(&directory, &Call::new(), "east", Some("pool-a")).unwrap();
            child("shared");
        }
        {
            let _guard = enter(&directory, &Call::new(), "east", None).unwrap();
            child("exclusive");
        }
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
