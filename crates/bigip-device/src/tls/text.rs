// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads configuration text, which tmsh and the archives both give.

use bigip_conf_tree::parser::{
    helpers::{parse_property_occurrences, unquote},
    parse_bigip_conf,
};

use super::{
    CERTIFICATE, CIPHER_GROUP, CIPHER_RULE, CLIENT_SSL, Certificate, Certificates, KeyAlgorithm,
    PublicKey, SERVER_SSL, Side, Unread,
    files::{self, Files},
    object_path,
    profiles::{Configuration, Group, Profile},
    reason, time,
};

/// How the text writes the names of objects.
#[derive(Clone, Copy, Debug)]
pub(super) enum Names {
    /// A name without a `/` in front is in `/Common`.
    Full,
    /// Every name starts from the root folder, without the `/`.
    #[cfg(not(target_family = "wasm"))]
    FromRoot,
}

impl Names {
    fn full(self, name: &str) -> String {
        let name = unquote(name);
        match self {
            _ if name.starts_with('/') => name.to_owned(),
            Self::Full => format!("/Common/{name}"),
            #[cfg(not(target_family = "wasm"))]
            Self::FromRoot => format!("/{name}"),
        }
    }
}

struct Object {
    name: String,
    settings: Vec<(String, String)>,
}

impl Object {
    fn get(&self, key: &str) -> Option<&str> {
        let (_, value) = self.settings.iter().find(|(name, _)| name == key)?;
        Some(unquote(value))
    }

    fn text(&self, key: &str) -> Option<String> {
        self.get(key).map(str::to_owned)
    }

    /// Returns the names in a block such as `{ /Common/one { } two }`.
    fn names(&self, key: &str, names: Names) -> Vec<String> {
        let block = self.get(key).and_then(block);
        parse_property_occurrences(block.unwrap_or_default())
            .iter()
            .map(|property| names.full(&property.key))
            .collect()
    }
}

fn block(value: &str) -> Option<&str> {
    value.trim().strip_prefix('{')?.strip_suffix('}')
}

/// Returns each object of these kinds, with the kind that it has.
fn objects<'a>(source: &str, kinds: &[&'a str], names: Names) -> Vec<(&'a str, Object)> {
    let mut found = Vec::new();
    for (_, row) in parse_bigip_conf(source, "Common").generic_objects {
        // The parsed identifier is already full, as if each short name were in
        // `/Common`. Only the header shows how the source wrote the name.
        let Some((kind, name)) = kinds.iter().find_map(|kind| {
            let name = row.header.strip_prefix(kind)?.strip_prefix(' ')?;
            Some((*kind, name.trim()))
        }) else {
            continue;
        };
        found.push((
            kind,
            Object {
                name: names.full(name),
                settings: parse_property_occurrences(&row.body)
                    .into_iter()
                    .map(|property| (property.key, property.value))
                    .collect(),
            },
        ));
    }
    found
}

/// `files` is the certificate files of the archive. tmsh has none, but it
/// describes the first certificate of each file.
pub(super) fn certificates(source: &str, names: Names, files: Option<&Files>) -> Certificates {
    let mut result = Certificates::default();
    for (_, object) in objects(source, &[CERTIFICATE], names) {
        let file = ["cache-path", "system-path"]
            .into_iter()
            .filter_map(|key| object.get(key))
            .find_map(|path| files?.get(path));
        let read = match file {
            Some(file) => files::certificates(&object.name, file),
            None => described(&object).map(|certificate| vec![certificate]),
        };
        match read {
            Ok(found) => result.certificates.extend(found),
            Err(reason) => result.unread.push(Unread {
                path: object.name,
                reason,
            }),
        }
    }
    result
        .certificates
        .sort_by_cached_key(|found| (found.path.to_string(), found.position));
    result
        .unread
        .sort_by(|left, right| left.path.cmp(&right.path));
    result
}

fn described(object: &Object) -> Result<Certificate, String> {
    let absent = || "the source has only the name of the certificate file".to_owned();
    let expires = object.get("expiration-date").ok_or_else(absent)?;
    let bits = object.get("certificate-key-size").ok_or_else(absent)?;
    let unknown = |field: &str, value: &str| format!("{field} is not a known number: {value}");
    Ok(Certificate {
        path: object_path(&object.name).map_err(|error| reason(&error))?,
        position: 1,
        subject: object.text("subject").unwrap_or_default(),
        issuer: object.text("issuer").unwrap_or_default(),
        expires: expires
            .parse()
            .ok()
            .and_then(time)
            .ok_or_else(|| unknown("expiration-date", expires))?,
        key: PublicKey {
            algorithm: KeyAlgorithm::from(object.get("key-type").unwrap_or_default()),
            bits: bits
                .parse()
                .map_err(|_| unknown("certificate-key-size", bits))?,
            curve: object
                .text("certificate-key-curve-name")
                .filter(|curve| curve != "none"),
        },
    })
}

pub(super) fn profiles(source: &str, names: Names) -> Configuration {
    let mut configuration = Configuration::default();
    let kinds = [CLIENT_SSL, SERVER_SSL, CIPHER_GROUP, CIPHER_RULE];
    for (kind, object) in objects(source, &kinds, names) {
        match kind {
            CIPHER_RULE => {
                // A saved rule with the default groups can omit them.
                let groups = object.text("dh-groups").unwrap_or_else(|| "DEFAULT".into());
                configuration.rules.insert(object.name, groups);
            }
            CIPHER_GROUP => {
                let group = Group {
                    allow: object.names("allow", names),
                    require: object.names("require", names),
                    exclude: object.names("exclude", names),
                };
                configuration.groups.insert(object.name, group);
            }
            _ => {
                let path = |key| match object.get(key)? {
                    "none" => Some("none".to_owned()),
                    name => Some(names.full(name)),
                };
                let profile = Profile {
                    parent: path("defaults-from").filter(|parent| parent != "none"),
                    cipher_group: path("cipher-group"),
                    ciphers: object.text("ciphers"),
                    options: object
                        .get("options")
                        .map(|options| block(options).unwrap_or(options).to_owned()),
                };
                let side = if kind == CLIENT_SSL {
                    Side::Client
                } else {
                    Side::Server
                };
                configuration.profiles.insert((side, object.name), profile);
            }
        }
    }
    configuration
}
