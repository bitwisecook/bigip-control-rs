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

use std::borrow::Cow;

use bigip_conf_tree::{
    model::{ModelObject, port_names::name_to_port},
    parser::driver::parse_single_bigip_conf,
    value::{Folder, ListItemValue, MonitorExpression, ObjectPath},
};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::archive::{MembersBlock, members_block, model_kind, project};

use super::{ReadDriver, ReadError, projected};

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
            let output = read(&self.transport, &request)?.text;
            let output = match id.kind {
                Kind::Virtual => with_port_numbers(&output, |line| {
                    line.starts_with("destination ").then_some(line)
                }),
                Kind::Pool => with_port_numbers(&output, |line| {
                    let member = line.strip_suffix(" {")?;
                    (!member.starts_with("ltm pool ")).then_some(member)
                }),
                Kind::Rule => only_source(&output),
                _ => output,
            };
            decode(id, &output, native)
        })
    }
}

/// Removes the settings that tmsh writes before the source of an iRule. For
/// example, it shows the partition if this is not `/Common`. No other source of
/// an iRule has these lines.
fn only_source(output: &str) -> String {
    let mut lines = output.split_inclusive('\n').peekable();
    let mut kept: String = lines.next().unwrap_or_default().into();
    while lines
        .next_if(|line| line.starts_with("    partition ") || line.starts_with("    app-service "))
        .is_some()
    {}
    kept.extend(lines);
    kept
}

/// By default, tmsh shows the name of a service in place of its port number. The
/// name of a pool member and all other sources have the number.
fn with_port_numbers(output: &str, endpoint: impl Fn(&str) -> Option<&str>) -> String {
    let numbered = |line: &str| {
        let (_, service) = endpoint(line.trim())?.rsplit_once([':', '.'])?;
        let port = name_to_port(&service.to_ascii_lowercase())?;
        let (start, end) = line.rsplit_once(service)?;
        Some(format!("{start}{port}{end}"))
    };
    output
        .split_inclusive('\n')
        .map(|line| numbered(line).map_or(Cow::Borrowed(line), Cow::Owned))
        .collect()
}

/// The folder in which a tmsh session starts. The output gives the names in this
/// folder without the folder. All other sources give full names.
const SESSION_FOLDER: &str = "Common";

fn qualify(object: &mut ModelObject) {
    let full = |name: &mut String| {
        if !name.is_empty() && name != "none" && !name.starts_with('/') {
            *name = format!("/{SESSION_FOLDER}/{name}");
        }
    };
    match object {
        ModelObject::VirtualServer(listener) => {
            full(&mut listener.pool);
            for rule in &mut listener.rules.items {
                if let ListItemValue::Str(name) = &mut rule.value {
                    full(name);
                }
            }
            if let Some(destination) = &mut listener.destination
                && destination.folder.is_none()
            {
                destination.folder = Folder::parse(&format!("/{SESSION_FOLDER}")).ok();
            }
        }
        ModelObject::Pool(pool) => {
            for member in &mut pool.members.items {
                if let ListItemValue::PoolMember(member) = &mut member.value {
                    full(&mut member.name);
                }
            }
            if let Some(mut policy) = MonitorExpression::try_parse(&pool.monitor) {
                policy.monitors.iter_mut().for_each(full);
                pool.monitor = policy.to_string();
            }
        }
        _ => {}
    }
}

fn decode(id: &ObjectId, output: &str, projection: &Value) -> Result<Observation, ReadError> {
    let unexpected = || ReadError::invalid("tmsh output", "it is not the requested object");
    let mut config = parse_single_bigip_conf(output, SESSION_FOLDER).ok_or_else(unexpected)?;
    let [row] = config.objects.as_mut_slice() else {
        return Err(unexpected());
    };
    qualify(&mut row.object);
    let [(_, generic)] = config.generic_objects.as_slice() else {
        return Err(unexpected());
    };
    if row.full_path != id.name
        || model_kind(&row.object, row.table_name) != Some(id.kind)
        || matches!(&row.object, ModelObject::Monitor(monitor) if monitor.monitor_type != "tcp")
    {
        return Err(unexpected());
    }
    let members_block = if id.kind == Kind::Pool {
        members_block(&generic.body)
    } else {
        MembersBlock::Unknown
    };
    let fields: Option<Map<_, _>> = projection
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| {
            project(&row.object, key, false, members_block).map(|value| (key.clone(), value))
        })
        .collect();
    Ok(
        fields.map_or(Observation::Unknown, |fields| Observation::Present {
            revision: format!("tmsh:{}", hex::encode(Sha256::digest(output))),
            owner: None,
            value: Value::Object(fields),
            restorable: false,
        }),
    )
}
