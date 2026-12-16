// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Loads objects from a device or an archive into one view.

use std::collections::BTreeSet;

use bigip_archive_input::PassphraseOptions;
use bigip_conf_tree::objects::read_objects;
use bigip_model::{
    ltm,
    object::{Coverage, Form, Input, Kind, Schema, View},
    rest::read_object,
};
use serde_json::Value;

use crate::{
    api::{self, Api},
    appliance::{Appliance, Error},
    archive::{ArchiveSnapshot, Format},
    http::{HeaderMap, Method},
    managed::{ArchiveFormat, ReadConnection, ReadError},
    transport::Transport,
};

const PAGE: usize = 500;
/// How many times to read before giving up on a device that keeps changing.
const ATTEMPTS: usize = 4;

/// What to load.
#[derive(Clone, Debug)]
pub struct Load {
    /// A name for the device or archive.
    pub authority: String,
    /// Read every object of this kind.
    pub kind: Kind,
    /// Links to follow from it, such as `default-pool.members.node`. Every object
    /// of each linked kind is read.
    pub follow: Vec<String>,
    /// Whether the source covers every partition of the whole configuration. For
    /// a device, that depends on the account. Only then can a missing object be
    /// *not found*, or a deletion be allowed. A UCS archive always does.
    pub whole: bool,
}

/// Load a view. An archive is always read completely.
///
/// # Errors
/// Returns driver errors, unknown kinds or links, and unreadable objects.
pub fn load(source: ReadConnection, request: &Load) -> Result<View, ReadError> {
    let kinds = kinds(&ltm::schema(), request)?;
    match source {
        ReadConnection::Archive {
            path,
            format,
            passphrase,
        } => {
            let whole = request.whole || matches!(format, ArchiveFormat::Ucs);
            let options = PassphraseOptions {
                explicit: passphrase,
                allow_prompt: false,
                ..PassphraseOptions::default()
            };
            let text = ArchiveSnapshot::all_text(&path, Format::from(format), &options);
            from_text(&request.authority, &text.map_err(driver)?, whole)
        }
        source @ ReadConnection::Rest { tmsh: false, .. } => {
            from_device(&source.rest_appliance()?, request, &kinds)
        }
        ReadConnection::Rest { .. } => Err(unsupported()),
        #[cfg(feature = "ssh")]
        ReadConnection::Ssh { .. } => Err(unsupported()),
    }
}

fn unsupported() -> ReadError {
    driver("loading objects needs native REST or an archive")
}

/// Build a view from configuration text. `whole` says whether the text is the
/// whole configuration. Text that cannot be fully understood never is.
///
/// # Errors
/// Refuses an object that is there twice.
pub fn from_text(authority: &str, source: &str, whole: bool) -> Result<View, ReadError> {
    let schema = ltm::schema();
    let read = read_objects(source, "/Common", &schema);
    let coverage = if whole && read.complete {
        Coverage::Everything
    } else {
        Coverage::Kinds(BTreeSet::new())
    };
    View::build(authority, &schema, coverage, read.inputs).map_err(driver)
}

/// Read kinds from a device until two readings in a row agree.
fn from_device<T: Transport>(
    device: &Appliance<T>,
    request: &Load,
    kinds: &BTreeSet<Kind>,
) -> Result<View, ReadError> {
    let wrong_device = || Error::WrongDevice(request.authority.clone());
    let identity = device.identity().ok_or_else(wrong_device)?;
    let mut before = read_kinds(device.api(), kinds)?;
    for _ in 1..ATTEMPTS {
        let after = read_kinds(device.api(), kinds)?;
        if revisions(&before) != revisions(&after) {
            before = after;
            continue;
        }
        if device.current_identity().map_err(Error::from)? != *identity {
            return Err(wrong_device().into());
        }
        let schema = ltm::schema();
        let mut inputs: Vec<Input> = vec![];
        for (kind, items) in &after {
            for item in items {
                inputs.push(read_object(kind, item, &schema).map_err(driver)?);
            }
        }
        let read = if request.whole {
            kinds.clone()
        } else {
            BTreeSet::new()
        };
        return View::build(&request.authority, &schema, Coverage::Kinds(read), inputs)
            .map_err(driver);
    }
    Err(driver("the configuration kept changing while it was read"))
}

/// The kinds to read for a request, from the links that it follows.
fn kinds(schema: &Schema, request: &Load) -> Result<BTreeSet<Kind>, ReadError> {
    let unknown = |what: &dyn std::fmt::Display| driver(format!("{what} is not known"));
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
            for member in family_members(api, family)? {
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

/// The kinds in a family, such as each type of monitor.
fn family_members<T: Transport>(api: &Api<T>, family: &str) -> Result<Vec<Kind>, ReadError> {
    let path = path(family);
    let reply = get(api, &path, |value| {
        value.get("items").is_some_and(Value::is_array)
    })?;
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
        let last = last.ok_or_else(|| driver(format!("{path} lists an unexpected address")))?;
        kinds.push(Kind::new(&format!("{family} {last}")));
    }
    Ok(kinds)
}

/// Read every object of a kind. Each page is asked for by number, because a page
/// without its subcollections looks the same as pools that have no members.
fn read_collection<T: Transport>(api: &Api<T>, kind: &Kind) -> Result<Vec<Value>, ReadError> {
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
        let is_page = |value: &Value| value.get("kind").and_then(Value::as_str) == Some(&state);
        let mut reply = get(api, &path, is_page)?;
        let page = match reply.get_mut("items").map(Value::take) {
            Some(Value::Array(page)) => page,
            None => vec![],
            Some(_) => return Err(driver(format!("{kind}: a page has no list of items"))),
        };
        let count = page.len();
        items.extend(page);
        match reply.get("totalItems").and_then(Value::as_u64) {
            Some(total) if items.len() as u64 == total => return Ok(items),
            Some(_) if count > 0 => {}
            None if count < PAGE => return Ok(items),
            _ => return Err(driver(format!("{kind}: the pages do not add up"))),
        }
    }
}

fn get<T: Transport>(
    api: &Api<T>,
    path: &str,
    accepts: impl FnOnce(&Value) -> bool,
) -> Result<Value, ReadError> {
    let reply = api.json(Method::GET, path, None, HeaderMap::new(), accepts);
    let reply = reply.map_err(|error: api::Error| Error::from(error))?;
    Ok(reply.into_body())
}

/// The name and generation of everything read. BIG-IP gives an object a new
/// generation whenever it changes.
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

fn driver(error: impl std::fmt::Display) -> ReadError {
    ReadError::Driver(error.to_string())
}

#[cfg(test)]
mod tests;
