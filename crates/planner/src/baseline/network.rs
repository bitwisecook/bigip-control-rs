// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Device baseline intent for management DNS and NTP.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use bigip_call::{Class, Problem};
use bigip_object::{ObjectRef, Observation, Value};
use serde::{Deserialize, Serialize};

use crate::{Change, Edit, FieldPath, Operation, Plan, Planner, Requirement, blocker};

/// The synthetic keys for the management singletons.
pub const KIND: &str = "sys/management-network";
/// The route of one device-scoped network settings change.
pub const ROUTE: &str = "route:tmsh-management-network:1";

const DNS_SERVERS: &str = "name-servers";
const SEARCH: &str = "search";
const NTP_SERVERS: &str = "servers";

/// The singleton that a review observes and changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// Management DNS.
    Dns,
    /// Network time.
    Ntp,
}

impl Service {
    /// The native command word of the singleton.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dns => "dns",
            Self::Ntp => "ntp",
        }
    }

    /// Reads the public name of the singleton.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "dns" => Some(Self::Dns),
            "ntp" => Some(Self::Ntp),
            _ => None,
        }
    }

    /// The journal key that binds the desired and running values.
    #[must_use]
    pub fn key(self) -> ObjectRef {
        ObjectRef::new(KIND, &format!("/{}", self.name()))
    }

    /// The exact key of one management singleton.
    #[must_use]
    pub fn from_key(key: &ObjectRef) -> Option<Self> {
        let service = Self::parse(key.name.as_deref()?.strip_prefix('/')?)?;
        (service.key() == *key).then_some(service)
    }

    /// The managed lists within this singleton.
    #[must_use]
    pub const fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Dns => &[DNS_SERVERS, SEARCH],
            Self::Ntp => &[NTP_SERVERS],
        }
    }

    /// Normalizes words without accepting an unrecognized field or token.
    ///
    /// # Errors
    /// A non-address DNS server, malformed domain, unknown field or duplicate.
    pub fn normalize(self, field: &str, values: &[String]) -> Result<String, Problem> {
        if !self.fields().contains(&field) {
            return Err(invalid());
        }
        let words = values
            .iter()
            .map(|value| {
                let address = || value.parse::<IpAddr>().ok().map(|addr| addr.to_string());
                match field {
                    DNS_SERVERS => address(),
                    SEARCH => domain(value),
                    NTP_SERVERS => address().or_else(|| domain(value)),
                    _ => None,
                }
                .ok_or_else(invalid)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if words.iter().collect::<BTreeSet<_>>().len() != words.len() {
            return Err(invalid());
        }
        Ok(words.join(" "))
    }
}

fn domain(word: &str) -> Option<String> {
    let word = word.strip_suffix('.').unwrap_or(word);
    if word.len() > 253
        || !word.split('.').all(|label| {
            label.len() <= 63
                && label.starts_with(|c: char| c.is_ascii_alphanumeric())
                && label.ends_with(|c: char| c.is_ascii_alphanumeric())
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    Some(word.to_ascii_lowercase())
}

/// A selection of management network lists. An omitted list stays unmanaged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "service", rename_all = "snake_case", deny_unknown_fields)]
pub enum Settings {
    /// Management DNS.
    Dns {
        /// DNS resolver addresses in order.
        name_servers: Option<Vec<String>>,
        /// Search domains in order.
        search: Option<Vec<String>>,
    },
    /// Management NTP.
    Ntp {
        /// NTP peer addresses or hostnames, in order.
        servers: Option<Vec<String>>,
    },
}

type ListChoice<'a> = (&'static str, Option<&'a [String]>);

impl Settings {
    /// Creates the exact list replacements for this review.
    ///
    /// # Errors
    /// The request has no list to manage or contains invalid list values.
    pub fn edits(&self) -> Result<Vec<Edit>, Problem> {
        let (service, choices): (_, &[ListChoice<'_>]) = match self {
            Self::Dns {
                name_servers,
                search,
            } => (
                Service::Dns,
                &[
                    (DNS_SERVERS, name_servers.as_deref()),
                    (SEARCH, search.as_deref()),
                ],
            ),
            Self::Ntp { servers } => (Service::Ntp, &[(NTP_SERVERS, servers.as_deref())]),
        };
        let edits = choices
            .iter()
            .filter_map(|(field, values)| values.map(|values| (*field, values)))
            .map(|(field, values)| {
                Ok(Edit::Set {
                    key: service.key(),
                    path: FieldPath::new([field]),
                    value: Value::Text(service.normalize(field, values)?.into()),
                })
            })
            .collect::<Result<Vec<_>, Problem>>()?;
        if edits.is_empty() {
            return Err(invalid());
        }
        Ok(edits)
    }

    /// Reads supported lists from a singleton observation.
    #[must_use]
    pub fn observed(observation: &Observation) -> Option<Self> {
        let values = |name| {
            let field = observation.field(name);
            let Some(Value::Text(text)) = field.value() else {
                return None;
            };
            Some(text.split_ascii_whitespace().map(str::to_owned).collect())
        };
        Some(match Service::from_key(&observation.key)? {
            Service::Dns => Self::Dns {
                name_servers: values(DNS_SERVERS),
                search: values(SEARCH),
            },
            Service::Ntp => Self::Ntp {
                servers: values(NTP_SERVERS),
            },
        })
    }
}

fn invalid() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "management networking requires unique address or hostname entries for one reviewed singleton",
    )
}

fn canonical(service: Service, field: &str, value: &Value) -> Result<(), Problem> {
    let Value::Text(text) = value else {
        return Err(invalid());
    };
    let words = text
        .split_ascii_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if service.normalize(field, &words)? != **text {
        return Err(invalid());
    }
    Ok(())
}

/// The verified lists of a single native request.
#[derive(Debug)]
pub struct Replacements<'a> {
    /// The singleton that owns the lists.
    pub service: Service,
    /// Field names and their canonical lists, in request order.
    pub lists: Vec<(&'a str, &'a str)>,
}

/// Rechecks the exact semantic operations that form one native request.
///
/// # Errors
/// The plan does not consist of validated list replacements for one singleton.
pub fn replacements(ops: &[Operation]) -> Result<Replacements<'_>, Problem> {
    let first = ops.first().ok_or_else(invalid)?;
    let service = Service::from_key(&first.target).ok_or_else(invalid)?;
    let mut fields = BTreeSet::new();
    let changes = ops
        .iter()
        .map(|op| {
            let (Some(field), Change::Set(value @ Value::Text(text))) =
                (op.field.as_deref(), &op.change)
            else {
                return Err(invalid());
            };
            if op.target != first.target
                || op.inverse != Change::Irreversible
                || !fields.insert(field)
            {
                return Err(invalid());
            }
            canonical(service, field, value)?;
            Ok((field, text.as_ref()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Replacements {
        service,
        lists: changes,
    })
}

pub(crate) fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    fn prepare(
        baselines: &BTreeMap<ObjectRef, Observation>,
        edits: &[Edit],
    ) -> Result<Plan, Problem> {
        let target = edits[0].key();
        let service = Service::from_key(target).ok_or_else(invalid)?;
        let mut fields = BTreeSet::new();
        for edit in edits {
            let Edit::Set { key, path, value } = edit else {
                return Err(invalid());
            };
            let [field] = path.0.as_slice() else {
                return Err(invalid());
            };
            if key != target || !fields.insert(field.as_ref()) {
                return Err(invalid());
            }
            canonical(service, field, value)?;
        }
        let Some(baseline) = baselines.get(target) else {
            return Ok(Plan {
                requirements: vec![Requirement::Read(target.clone())],
                ..Plan::default()
            });
        };
        for field in fields {
            if !matches!(baseline.field(field).value(), Some(value) if canonical(service, field, value).is_ok())
            {
                return Err(blocker(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    format!("the device did not report the complete management {field} list"),
                    target,
                ));
            }
        }
        let mut planner = Planner {
            baselines,
            schema: None,
            plan: Plan::default(),
        };
        for edit in edits {
            planner.edit(edit);
        }
        if !planner.plan.operations.is_empty() {
            for operation in &mut planner.plan.operations {
                operation.inverse = Change::Irreversible;
            }
            let effect = match service {
                Service::Dns => {
                    "changing the device's DNS lists can interrupt management name resolution"
                }
                Service::Ntp => "changing the device's time sources may adjust its clock",
            };
            planner.plan.irreversible.push(blocker(
                Class::Invalid,
                "bigip.preview.irreversible",
                effect.into(),
                target,
            ));
        }
        Ok(planner.plan)
    }
    prepare(baselines, edits).unwrap_or_else(|problem| Plan {
        blockers: vec![problem],
        ..Plan::default()
    })
}
