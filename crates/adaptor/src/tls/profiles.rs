// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Finds what each SSL profile inherits, and which key exchanges it can make.

use std::collections::{BTreeMap, BTreeSet};

use bigip_conf_tree::value::ObjectPath;

use super::{Ciphers, NotAPath, Side, SslProfile};

fn object_path(text: &str) -> Result<ObjectPath, NotAPath> {
    ObjectPath::parse_qualified(text).map_err(|_| NotAPath(text.to_owned()))
}

/// The names are full paths.
#[derive(Debug, Default)]
pub(super) struct Configuration {
    pub profiles: BTreeMap<(Side, String), Profile>,
    pub groups: BTreeMap<String, Group>,
    /// The key exchange groups of each cipher rule.
    pub rules: BTreeMap<String, String>,
}

/// `None` is a setting that the source does not show. The profile then inherits
/// it.
#[derive(Clone, Debug, Default)]
pub(super) struct Profile {
    pub parent: Option<String>,
    pub ciphers: Option<String>,
    pub cipher_group: Option<String>,
    pub options: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Group {
    pub allow: Vec<String>,
    pub require: Vec<String>,
    pub exclude: Vec<String>,
}

impl Configuration {
    pub fn resolve(&self) -> Result<Vec<SslProfile>, NotAPath> {
        let mut resolved = Vec::with_capacity(self.profiles.len());
        for (side, path) in self.profiles.keys() {
            let settings = self.settings(*side, path);
            let ciphers = match (&settings.cipher_group, &settings.ciphers) {
                (Some(group), _) if is_set(group) => Some(Ciphers::Group(object_path(group)?)),
                (Some(_), Some(suites)) => Some(Ciphers::Suites(suites.clone())),
                _ => None,
            };
            resolved.push(SslProfile {
                path: object_path(path)?,
                side: *side,
                post_quantum: self.post_quantum(ciphers.as_ref(), settings.options.as_deref()),
                ciphers,
            });
        }
        Ok(resolved)
    }

    /// Returns the settings of a profile, with those of its parents.
    fn settings(&self, side: Side, path: &str) -> Profile {
        let mut settings = Profile::default();
        let mut seen = BTreeSet::new();
        let mut next = Some(path.to_owned());
        while let Some(path) = next.filter(|path| seen.insert(path.clone())) {
            let key = (side, path);
            let Some(profile) = self
                .profiles
                .get(&key)
                .cloned()
                .or_else(|| factory_profile(side, &key.1))
            else {
                break;
            };
            settings.ciphers = settings.ciphers.or(profile.ciphers);
            settings.cipher_group = settings.cipher_group.or(profile.cipher_group);
            settings.options = settings.options.or(profile.options);
            next = profile.parent;
        }
        settings
    }

    fn post_quantum(
        &self,
        ciphers: Option<&Ciphers>,
        options: Option<&str>,
    ) -> Option<Vec<String>> {
        let tls_1_3 = options.map(|options| {
            !options
                .split_whitespace()
                .any(|option| matches!(option, "no-tls" | "no-tlsv1.3"))
        });
        if tls_1_3 == Some(false) {
            return Some(Vec::new());
        }
        let groups = match ciphers? {
            // A cipher string cannot select key exchange groups, and the
            // default groups are not post-quantum.
            Ciphers::Suites(_) => Vec::new(),
            Ciphers::Group(path) => self.group(&path.to_string())?,
        };
        (groups.is_empty() || tls_1_3.is_some()).then_some(groups)
    }

    /// Applies the BIG-IP rule for cipher groups: first remove what `exclude`
    /// names from `allow`, then keep only what each `require` also has.
    fn group(&self, path: &str) -> Option<Vec<String>> {
        let Some(group) = self.groups.get(path) else {
            return is_factory_cipher(path).then(Vec::new);
        };
        let rules = |names: &[String]| -> Option<Vec<Vec<&str>>> {
            names.iter().map(|name| self.rule(name)).collect()
        };
        let allow = rules(&group.allow)?;
        let require = rules(&group.require)?;
        let exclude = rules(&group.exclude)?;
        let mut usable: Vec<String> = Vec::new();
        for name in allow.into_iter().flatten() {
            let excluded = exclude.iter().flatten().any(|other| same(other, name));
            let required = require
                .iter()
                .all(|rule| rule.iter().any(|other| same(other, name)));
            if !excluded && required && !usable.iter().any(|other| same(other, name)) {
                usable.push(name.to_owned());
            }
        }
        Some(usable)
    }

    fn rule(&self, path: &str) -> Option<Vec<&str>> {
        match self.rules.get(path) {
            Some(groups) => Some(
                groups
                    .split([':', ' '])
                    .filter(|name| is_post_quantum(name))
                    .collect(),
            ),
            None => is_factory_cipher(path).then(Vec::new),
        }
    }
}

fn is_set(value: &str) -> bool {
    !matches!(value, "" | "none")
}

fn same(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

/// Each post-quantum group of BIG-IP combines a curve with ML-KEM, or with
/// Kyber, its draft form. Examples are `X25519MLKEM768` and `X25519KYBER768`.
fn is_post_quantum(group: &str) -> bool {
    let group = group.to_ascii_uppercase();
    group.contains("MLKEM") || group.contains("KYBER")
}

/// An archive can omit the profiles that each BIG-IP has from the factory. On
/// 21.1.0.4 the two basic profiles use the cipher group `/Common/f5-default`.
/// The options of a factory profile stay unknown.
fn factory_profile(side: Side, path: &str) -> Option<Profile> {
    let basic = match side {
        Side::Client => "/Common/clientssl",
        Side::Server => "/Common/serverssl",
    };
    (path == basic).then(|| Profile {
        ciphers: Some("none".into()),
        cipher_group: Some("/Common/f5-default".into()),
        ..Profile::default()
    })
}

/// An archive can also omit the cipher rules and groups from the factory, such
/// as `/Common/f5-default`. None of them has a post-quantum group.
fn is_factory_cipher(path: &str) -> bool {
    path.starts_with("/Common/f5-")
}
