// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tagged search predicate inputs for consumers that send JSON to the native SDK.

use std::{collections::BTreeSet, net::IpAddr};

use bigip_control::{
    Class, Kind, Problem,
    inventory::{FieldMatch, RouteDomainMatch, SearchCriterion, SearchQuery},
};
use serde::Deserialize;

use crate::projected_inventory::Atom;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    kind: Option<String>,
    partition: Option<String>,
    criteria: Vec<Criterion>,
    fields: Option<BTreeSet<String>>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
enum Criterion {
    Name {
        text: String,
        #[serde(default)]
        max_edits: u8,
    },
    Field {
        field: String,
        test: Comparison,
    },
    Address {
        field: Option<String>,
        ip: IpAddr,
        #[serde(default)]
        route_domain: Domain,
    },
}

#[derive(Deserialize)]
#[serde(
    tag = "match",
    content = "value",
    rename_all = "kebab-case",
    deny_unknown_fields
)]
enum Comparison {
    Equals(Atom),
    TextContains(String),
    OpaqueContains(String),
    Null,
    Unset,
}

#[derive(Default, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case", deny_unknown_fields)]
enum Domain {
    #[default]
    Any,
    Unqualified,
    Exact {
        id: u32,
    },
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.inventory.search", message)
}

/// Decode a local search over a retained view.
/// # Errors
/// Invalid JSON or a malformed field comparison, IP or route-domain selector.
pub fn query(document: &str) -> Result<SearchQuery, Problem> {
    let input: Input = serde_json::from_str(document)
        .map_err(|error| invalid(format!("inventory search: {error}")))?;
    Ok(SearchQuery {
        kind: input.kind.as_deref().map(Kind::new),
        partition: input.partition,
        criteria: input
            .criteria
            .into_iter()
            .map(Criterion::into_search)
            .collect::<Result<_, _>>()?,
        fields: input.fields,
    })
}

impl Criterion {
    fn into_search(self) -> Result<SearchCriterion, Problem> {
        Ok(match self {
            Self::Name { text, max_edits } => SearchCriterion::Name { text, max_edits },
            Self::Field { field, test } => SearchCriterion::Field {
                field,
                test: test.into_match()?,
            },
            Self::Address {
                field,
                ip,
                route_domain,
            } => SearchCriterion::Address {
                field,
                ip,
                route_domain: match route_domain {
                    Domain::Any => RouteDomainMatch::Any,
                    Domain::Unqualified => RouteDomainMatch::Unqualified,
                    Domain::Exact { id } => RouteDomainMatch::Exact(id),
                },
            },
        })
    }
}

impl Comparison {
    fn into_match(self) -> Result<FieldMatch, Problem> {
        Ok(match self {
            Self::Equals(value) => {
                FieldMatch::Equals(value.value().map_err(|error| invalid(error.message))?)
            }
            Self::TextContains(text) => FieldMatch::TextContains(text),
            Self::OpaqueContains(text) => FieldMatch::OpaqueContains(text),
            Self::Null => FieldMatch::Null,
            Self::Unset => FieldMatch::Unset,
        })
    }
}
