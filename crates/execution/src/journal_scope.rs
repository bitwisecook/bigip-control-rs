// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Opt-in association of a shared authority namespace with one physical journal.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use bigip_call::{Class, Problem};
use serde::{Deserialize, Serialize};

use crate::{FileStore, create_record, read_record, store_problem};

const BINDING: &str = ".authority-journal";

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Directory {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl Directory {
    fn open(path: &Path) -> Result<Self, Problem> {
        let path = fs::canonicalize(path).map_err(store_problem)?;
        let metadata = fs::metadata(&path).map_err(store_problem)?;
        if !metadata.is_dir() {
            return Err(scope_problem(
                "the authority scope and journal must be directories",
            ));
        }
        Ok(Self {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }
}

#[derive(Debug)]
pub(crate) struct JournalScope {
    namespace: Directory,
    journal: Directory,
}

impl FileStore {
    /// Opens a journal bound to one explicitly shared authority namespace.
    ///
    /// The namespace directory must already exist and reside outside the
    /// journal. The first participating opener binds it atomically. Use a
    /// filesystem that exposes the same canonical paths, physical directory
    /// identities, and advisory locks to each participating process.
    ///
    /// # Errors
    /// The namespace is already bound to another journal, has been replaced,
    /// or cannot be read or written.
    pub fn open_scoped(directory: &Path, namespace: &Path) -> Result<Self, Problem> {
        let namespace = Directory::open(namespace)?;
        fs::create_dir_all(directory).map_err(store_problem)?;
        let journal = Directory::open(directory)?;
        if namespace.path.starts_with(&journal.path) {
            return Err(scope_problem(
                "the authority namespace must be outside its journal",
            ));
        }
        let scope = JournalScope { namespace, journal };
        if read_record::<Directory>(&scope.namespace.path, BINDING)?.is_none() {
            create_record(&scope.namespace.path, BINDING, &scope.journal)?;
        }
        scope.validate()?;
        fs::File::open(&scope.namespace.path)
            .and_then(|directory| directory.sync_all())
            .map_err(store_problem)?;
        Ok(Self {
            directory: scope.journal.path.clone(),
            scope: Some(scope),
        })
    }

    pub(crate) fn validate_scope(&self) -> Result<(), Problem> {
        if let Some(scope) = &self.scope {
            scope.validate()?;
        }
        Ok(())
    }
}

impl JournalScope {
    fn validate(&self) -> Result<(), Problem> {
        if Directory::open(&self.namespace.path)? != self.namespace
            || Directory::open(&self.journal.path)? != self.journal
        {
            return Err(scope_problem(
                "the authority namespace or its journal was replaced",
            ));
        }
        match read_record::<Directory>(&self.namespace.path, BINDING)? {
            Some(bound) if bound == self.journal => Ok(()),
            Some(_) => Err(scope_problem(
                "the authority namespace is bound to another journal",
            )),
            None => Err(scope_problem(
                "the authority namespace has lost its journal binding",
            )),
        }
    }
}

fn scope_problem(message: &str) -> Problem {
    Problem::new(Class::Unsupported, "bigip.journal.estate", message)
}
