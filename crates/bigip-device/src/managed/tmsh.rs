// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads and changes through tmsh, the command line of BIG-IP.
//!
//! - A [`Query`] reads any component: its configuration, its state or its
//!   manual page. A read session and a [`TmshDriver`] can run it.
//! - A [`Command`] changes the device. Only a [`Writer`] can run it, and a read
//!   session has none.
//!
//! The same requests go over SSH and over the REST utility that runs a shell.
//! Over SSH, the login shell of the account can be a shell or tmsh.

mod change;
mod component;
mod output;
mod query;
mod rest;
mod words;

pub use change::{Change, ChangeError, ChangeTransport, Command, Mode, Verb, Writer};
pub use component::{Component, ComponentError};
pub use output::{Entry, Output};
pub use query::Query;
pub use words::Argument;

use bigip_adaptor::{Batch, Native, Reach, Read};
use bigip_conf_tree::{objects::read_objects, value::ObjectPath};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use bigip_model::object::ObjectRef;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{ReadDriver, ReadError, projected, view};

const MAX_OUTPUT: usize = 8 * 1024 * 1024;

/// A tmsh command that only reads.
#[derive(Debug)]
pub struct TmshList {
    command: String,
    input: String,
}

impl TmshList {
    fn object(id: &ObjectId) -> Option<Self> {
        let path = ObjectPath::parse_qualified(&id.name).ok()?;
        if path.partition().short_name() != id.partition {
            return None;
        }
        let collection = match id.kind {
            Kind::Rule => "ltm rule",
            Kind::Virtual => "ltm virtual",
            Kind::Pool => "ltm pool",
            Kind::Monitor => "ltm monitor tcp",
            _ => return None,
        };
        let line = format!("list {collection} {}", id.name);
        Some(Self {
            command: format!("tmsh {line}"),
            input: line + "\n",
        })
    }

    /// Lists every object of these kinds, with the settings that each object
    /// inherits. One command reads all of them, so that they agree.
    ///
    /// The session starts in the root folder, because `recursive` lists only
    /// the folders below that of the session. The output then gives each name
    /// without its first `/`.
    pub(crate) fn every(kinds: &[&'static str]) -> Self {
        let lists: Vec<_> = kinds
            .iter()
            .map(|kind| format!("list {kind} recursive all-properties"))
            .collect();
        Self {
            command: format!("tmsh -q -c 'cd /; {}'", lists.join("; ")),
            input: format!("cd /\n{}\n", lists.join("\n")),
        }
    }

    /// Returns the command for a shell.
    #[must_use]
    pub fn shell_command(&self) -> &str {
        &self.command
    }

    /// Returns the same command for an account whose login shell is tmsh. The
    /// server gives it to tmsh, which runs the steps in order, stops at the
    /// first one that fails, and then gives exit status 1.
    #[must_use]
    pub fn tmsh_command(&self) -> String {
        tmsh_command(&self.input)
    }
}

/// Joins lines of tmsh input into one command for a tmsh login shell. tmsh
/// reads `;` in a quoted value as a part of the value.
pub(crate) fn tmsh_command(input: &str) -> String {
    input
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// A connection that can run a typed tmsh read.
pub trait TmshTransport {
    /// Runs the command and returns its output. A line that starts with
    /// `[api-status-warning]` is a part of the output, not a failure.
    ///
    /// # Errors
    /// Returns [`ReadError::TmshRefused`] if tmsh reports a failure. Returns
    /// another error if the command did not run or the output is not complete.
    fn list(&self, request: &TmshList) -> Result<String, ReadError>;
}

impl<T: TmshTransport + ?Sized> TmshTransport for &T {
    fn list(&self, request: &TmshList) -> Result<String, ReadError> {
        (**self).list(request)
    }
}

/// The start of a line that tells the status of a component, for example that
/// it is deprecated. tmsh writes it to standard error also after a success.
const WARNING: &str = "[api-status-warning] ";

/// Returns true if tmsh wrote no error.
#[cfg(feature = "ssh")]
pub(crate) fn has_only_warnings(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr)
        .lines()
        .all(|line| line.is_empty() || line.starts_with(WARNING))
}

pub(crate) struct Answer {
    pub(crate) text: String,
    warnings: Vec<String>,
}

pub(crate) fn read(
    transport: &(impl TmshTransport + ?Sized),
    request: &TmshList,
) -> Result<Answer, ReadError> {
    let mut text = transport.list(request)?;
    if text.len() > MAX_OUTPUT {
        return Err(ReadError::invalid("tmsh output", "it is larger than 8 MiB"));
    }
    let mut warnings = Vec::new();
    if text.contains(WARNING) {
        let (found, rest): (Vec<_>, Vec<_>) = text
            .split_inclusive('\n')
            .partition(|line| line.starts_with(WARNING));
        warnings = found
            .into_iter()
            .filter_map(|line| line.strip_prefix(WARNING))
            .map(|warning| warning.trim_end().to_owned())
            .collect();
        text = rest.concat();
    }
    Ok(Answer { text, warnings })
}

/// Reads BIG-IP configuration through a tmsh transport.
#[derive(Debug)]
pub struct TmshDriver<T> {
    transport: T,
    writer: String,
}

impl<T> TmshDriver<T> {
    /// Binds the transport to the writer that the caller selects.
    #[must_use]
    pub fn new(writer: String, transport: T) -> Self {
        Self { transport, writer }
    }
}

impl<T: TmshTransport> ReadDriver for TmshDriver<T> {
    fn tmsh(&self, query: &Query) -> Result<Output, ReadError> {
        query.run(&self.transport)
    }

    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError> {
        if self.writer != writer {
            return Err(ReadError::WrongWriter);
        }
        let Some(request) = TmshList::object(id) else {
            return Ok(Observation::Unknown);
        };
        projected(id.kind, projection, |native| {
            if !view::reads(id.kind, native) {
                return Ok(Observation::Unknown);
            }
            let output = read(&self.transport, &request)?.text;
            observe_output(id, &output, native)
        })
    }
}

/// Reads one object of tmsh output through the text reader of the adaptor.
/// The output must hold exactly the requested object. Its revision is the
/// digest of the whole output, because tmsh gives no generation.
fn observe_output(id: &ObjectId, output: &str, fields: &Value) -> Result<Observation, ReadError> {
    let unexpected = || ReadError::invalid("tmsh output", "it is not the requested object");
    let kind = view::exact(id.kind).ok_or_else(unexpected)?;
    let key = ObjectRef::new(kind, &id.name);
    // The session starts in /Common, and tmsh gives names there without it.
    let read = read_objects(output, "/Common", bigip_adaptor::schema());
    let [input] = read.inputs.as_slice() else {
        return Err(unexpected());
    };
    if !read.complete || input.kind != key.kind || input.name.as_deref() != Some(id.name.as_str()) {
        return Err(unexpected());
    }
    let batch = Batch {
        inputs: vec![Native {
            input: input.clone(),
            revision: None,
        }],
        absent: vec![],
        source: "tmsh".into(),
        complete: true,
        supplied: false,
        reach: Reach::Kinds,
    };
    let view = bigip_adaptor::assemble(&id.authority, batch, &Read::key(key))?;
    let options = view::Options {
        revision: view::Revision::Fixed(format!("tmsh:{}", hex::encode(Sha256::digest(output)))),
        implicit_empty_rules: true,
    };
    Ok(view::observe_in(&view, id, fields, &options))
}
