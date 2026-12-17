// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Loads objects from a device or an archive into one view.

use std::{collections::BTreeSet, fmt::Display};

use bigip_adaptor::rest::read_object;
use bigip_conf_tree::objects::read_objects;
use bigip_model::{
    ltm,
    object::{Coverage, Form, Input, Kind, Schema, View},
};
use serde_json::Value;

use crate::{
    api::Api,
    appliance::Appliance,
    archive::{ArchiveSnapshot, Format, without_prompt},
    http::{HeaderMap, Method},
    managed::{ReadConnection, ReadError, RestConnection},
    transport::Transport,
};

const PAGE: usize = 500;
/// The limit for a device that changes during each read.
const ATTEMPTS: usize = 4;

/// The objects to load.
#[derive(Clone, Debug)]
pub struct Load {
    /// A name for the device or archive.
    pub authority: String,
    /// Read every object of this kind.
    pub kind: Kind,
    /// Links to follow from that kind, for example `default-pool.members.node`.
    /// `load` reads every object of each linked kind.
    pub follow: Vec<String>,
    /// True if the source covers every partition of the full configuration. For
    /// a device, that depends on the account. A UCS archive always covers
    /// everything.
    ///
    /// Only a full source can show that an object is *not found*, or let a
    /// draft delete one.
    pub whole: bool,
}

const UNSUPPORTED: ReadError = ReadError::Unsupported {
    operation: "a load of objects",
    driver: "the native REST driver or an archive",
};

/// Loads a view. An archive is always read completely.
///
/// # Errors
/// Returns an error if the driver fails, a kind or a link is unknown, or an
/// object is not readable.
pub fn load(source: impl Into<ReadConnection>, request: &Load) -> Result<View, ReadError> {
    let kinds = kinds(&ltm::schema(), request)?;
    match source.into() {
        ReadConnection::Archive(file) => {
            let whole = request.whole || file.format == Format::Ucs;
            let passphrase = without_prompt(file.passphrase);
            let text = ArchiveSnapshot::all_text(&file.path, file.format, &passphrase)?;
            from_text(&request.authority, &text, whole)
        }
        ReadConnection::Rest(connection @ RestConnection { tmsh: false, .. }) => {
            from_device(&connection.connect()?, request, &kinds)
        }
        ReadConnection::Rest(_) => Err(UNSUPPORTED),
        #[cfg(feature = "ssh")]
        ReadConnection::Ssh(_) => Err(UNSUPPORTED),
    }
}

/// Loads a view over a connection that is open.
///
/// # Errors
/// Returns an error if the driver fails, a kind or a link is unknown, or an
/// object is not readable.
pub fn load_over<T: Transport>(device: &Appliance<T>, request: &Load) -> Result<View, ReadError> {
    let kinds = kinds(&ltm::schema(), request)?;
    from_device(device, request, &kinds)
}

/// Makes a view from configuration text.
///
/// `whole` is true if the text is the full configuration. Text that the parser
/// does not fully understand never counts as full.
///
/// # Errors
/// Returns an error if the text contains the same object twice.
pub fn from_text(authority: &str, source: &str, whole: bool) -> Result<View, ReadError> {
    let schema = ltm::schema();
    let read = read_objects(source, "/Common", &schema);
    let coverage = if whole && read.complete {
        Coverage::Everything
    } else {
        Coverage::Kinds(BTreeSet::new())
    };
    View::build(authority, &schema, coverage, read.inputs).map_err(unreadable)
}

/// Reads until two results in a row agree, because the configuration can change
/// during a read.
fn from_device<T: Transport>(
    device: &Appliance<T>,
    request: &Load,
    kinds: &BTreeSet<Kind>,
) -> Result<View, ReadError> {
    let mut before = read_kinds(device.api(), kinds)?;
    for _ in 1..ATTEMPTS {
        let after = read_kinds(device.api(), kinds)?;
        if revisions(&before) != revisions(&after) {
            before = after;
            continue;
        }
        device.verify_device(&request.authority)?;
        let schema = ltm::schema();
        let mut inputs: Vec<Input> = vec![];
        for (kind, items) in &after {
            for item in items {
                inputs.push(read_object(kind, item, &schema).map_err(unreadable)?);
            }
        }
        let read = if request.whole {
            kinds.clone()
        } else {
            BTreeSet::new()
        };
        return View::build(&request.authority, &schema, Coverage::Kinds(read), inputs)
            .map_err(unreadable);
    }
    Err(ReadError::Unstable)
}

fn kinds(schema: &Schema, request: &Load) -> Result<BTreeSet<Kind>, ReadError> {
    let unknown = |what: &dyn Display| ReadError::invalid("load", format!("{what} is not known"));
    if schema.get(&request.kind).is_none() {
        return Err(unknown(&request.kind));
    }
    let mut kinds = BTreeSet::from([request.kind.clone()]);
    for path in &request.follow {
        let mut at = request.kind.clone();
        for step in path.split('.') {
            let field = schema.get(&at).and_then(|known| known.get(step));
            let form = field.map(|field| &field.form);
            at = match form {
                Some(Form::Parts(part)) => part.clone(),
                Some(form) if !form.targets().is_empty() => {
                    kinds.extend(form.targets().iter().cloned());
                    form.targets()[0].clone()
                }
                _ => return Err(unknown(&format!("the link {step} of {at}"))),
            };
        }
    }
    Ok(kinds)
}

type Read = Vec<(Kind, Vec<Value>)>;

fn read_kinds<T: Transport>(api: &Api<T>, kinds: &BTreeSet<Kind>) -> Result<Read, ReadError> {
    let mut read = vec![];
    for kind in kinds {
        if let Some(family) = kind.as_str().strip_suffix(" *") {
            for member in kinds_in_family(api, family)? {
                let items = read_collection(api, &member)?;
                read.push((member, items));
            }
        } else {
            read.push((kind.clone(), read_collection(api, kind)?));
        }
    }
    Ok(read)
}

fn path(kind: &str) -> String {
    format!("/mgmt/tm/{}", kind.replace(' ', "/"))
}

/// A family is a group of kinds, for example all the types of monitor.
fn kinds_in_family<T: Transport>(api: &Api<T>, family: &str) -> Result<Vec<Kind>, ReadError> {
    let path = path(family);
    let reply = get(api, &path, |value| value["items"].is_array())?;
    let mut kinds = vec![];
    for item in reply["items"].as_array().into_iter().flatten() {
        let link = item.pointer("/reference/link").and_then(Value::as_str);
        let last = link
            .and_then(|link| link.split('?').next()?.rsplit_once(&format!("{path}/")))
            .map(|(_, last)| last)
            .filter(|last| {
                let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
                !last.is_empty() && last.chars().all(plain)
            });
        let last = last.ok_or_else(|| unreadable(format!("{path} lists an unexpected address")))?;
        kinds.push(Kind::new(&format!("{family} {last}")));
    }
    Ok(kinds)
}

/// Asks for each page by number, so that each request expands the
/// subcollections. A page without them looks the same as pools that have no
/// members.
pub(crate) fn read_collection<T: Transport>(
    api: &Api<T>,
    kind: &Kind,
) -> Result<Vec<Value>, ReadError> {
    let words: Vec<_> = kind.as_str().split(' ').collect();
    let last = words.last().copied().unwrap_or_default();
    let state = format!("tm:{}:{last}collectionstate", words.join(":"));
    let mut items: Vec<Value> = vec![];
    loop {
        let path = format!(
            "{}?expandSubcollections=true&%24top={PAGE}&%24skip={}",
            path(kind.as_str()),
            items.len()
        );
        let is_page = |value: &Value| value["kind"] == state;
        let mut reply = get(api, &path, is_page)?;
        let page = match reply.get_mut("items").map(Value::take) {
            Some(Value::Array(page)) => page,
            None => vec![],
            Some(_) => return Err(unreadable(format!("{kind}: a page has no list of items"))),
        };
        // Without this test, a device that ignores `$skip` never stops.
        if page.first().is_some_and(|first| items.contains(first)) {
            return Err(unreadable(format!("{kind}: the same page came again")));
        }
        let count = page.len();
        items.extend(page);
        match reply["totalItems"].as_u64() {
            Some(total) if items.len() as u64 == total => return Ok(items),
            Some(total) if count > 0 && (items.len() as u64) < total => {}
            None if count < PAGE => return Ok(items),
            None => {}
            _ => return Err(unreadable(format!("{kind}: the pages do not add up"))),
        }
    }
}

fn get<T: Transport>(
    api: &Api<T>,
    path: &str,
    accepts: impl FnOnce(&Value) -> bool,
) -> Result<Value, ReadError> {
    let reply = api.json(Method::GET, path, None, HeaderMap::new(), accepts)?;
    Ok(reply.into_body())
}

/// BIG-IP gives an object a new generation after each change, so equal results
/// show that nothing changed.
fn revisions(read: &Read) -> BTreeSet<(String, Option<u64>)> {
    fn collect(owner: &str, item: &Value, found: &mut BTreeSet<(String, Option<u64>)>) {
        let name = item.get("fullPath").or_else(|| item.get("name"));
        let name = name.and_then(Value::as_str).unwrap_or_default();
        let name = format!("{owner} {name}");
        for (key, value) in item.as_object().into_iter().flatten() {
            for part in value
                .get("items")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                collect(&format!("{name} {key}"), part, found);
            }
        }
        found.insert((name, item.get("generation").and_then(Value::as_u64)));
    }
    let mut found = BTreeSet::new();
    for (kind, items) in read {
        for item in items {
            collect(kind.as_str(), item, &mut found);
        }
    }
    found
}

fn unreadable(reason: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> ReadError {
    ReadError::invalid("configuration", reason)
}

#[cfg(test)]
mod tests;
