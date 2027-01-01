// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Predicates evaluated on retained configuration evidence.

use std::collections::BTreeSet;
use std::net::IpAddr;

use bigip_call::{Call, Class, Problem};
use bigip_object::{Address, FieldState, Kind, Observation, Value};

/// A local search of one pinned inventory revision.
#[derive(Clone, Debug)]
pub struct SearchQuery {
    /// An exact catalogue kind. None searches all observed kinds, including named parts.
    pub kind: Option<Kind>,
    /// An exact partition. For parts this is the containing object's partition.
    pub partition: Option<String>,
    /// All criteria must match. Provide at least one.
    pub criteria: Vec<SearchCriterion>,
    /// Fields to return. Omit to keep all observed fields, even those not used as criteria.
    pub fields: Option<BTreeSet<String>>,
}

/// One selection criterion for a search.
#[derive(Clone, Debug)]
pub enum SearchCriterion {
    /// Case-insensitive substring or fuzzy name search. A query containing a slash
    /// searches the path. Other queries search the local object name.
    Name {
        /// Search text, matched literally before considering edits.
        text: String,
        /// Allow this many insertions, deletions or substitutions in the full name
        /// or local name selected above. Zero keeps only substring matches.
        max_edits: u8,
    },
    /// Compare a catalogue field from the observed record.
    Field {
        /// Exact field name.
        field: String,
        /// The field state or value to match.
        test: FieldMatch,
    },
    /// Match an IP in an observed typed Address, Endpoint, or a list of these.
    Address {
        /// A specific field, or None to search all observed fields.
        field: Option<String>,
        /// The address without port or route domain.
        ip: IpAddr,
        /// Which written route domains may match.
        route_domain: RouteDomainMatch,
    },
}

/// A comparison for a field. Unread values leave the match unresolved, as do opaque values in typed comparisons.
#[derive(Clone, Debug)]
pub enum FieldMatch {
    /// Compare typed values, including order and elements in lists.
    Equals(Value),
    /// Match a substring of text or a text element of a list, without case sensitivity.
    TextContains(String),
    /// Match a substring of the original text of an opaque field.
    OpaqueContains(String),
    /// Match an explicit null reported by a source.
    Null,
    /// Match a field reported as unset.
    Unset,
}

/// Route-domain selection for addresses. An address with no explicit domain is
/// retained as written. The search does not guess the partition default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouteDomainMatch {
    /// Match regardless of the written route domain.
    Any,
    /// Only match values written without a domain.
    Unqualified,
    /// Only match values written with this exact domain, including zero.
    Exact(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Match {
    Yes,
    No,
    Unresolved,
}

impl From<bool> for Match {
    fn from(value: bool) -> Self {
        if value { Self::Yes } else { Self::No }
    }
}

pub(super) struct Predicate<'a>(Vec<Test<'a>>);

enum Test<'a> {
    Name {
        text: String,
        chars: Vec<char>,
        path: bool,
        max_edits: usize,
    },
    ExactField {
        field: &'a str,
        test: &'a FieldMatch,
    },
    TextField {
        field: &'a str,
        text: String,
        opaque: bool,
    },
    Address {
        field: Option<&'a str>,
        ip: IpAddr,
        route_domain: RouteDomainMatch,
    },
}

fn checked_text(text: &str, what: &str) -> Result<(), Problem> {
    if text.trim().is_empty() || text.chars().any(char::is_control) {
        return Err(invalid(format!("inventory search needs a valid {what}")));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.inventory.search", message)
}

impl<'a> Predicate<'a> {
    pub(super) fn compile(criteria: &'a [SearchCriterion]) -> Result<Self, Problem> {
        if criteria.is_empty() {
            return Err(invalid("inventory search needs at least one criterion"));
        }
        Ok(Self(
            criteria
                .iter()
                .map(Test::compile)
                .collect::<Result<_, _>>()?,
        ))
    }

    pub(super) fn evaluate(&self, call: &Call, row: &Observation) -> Result<Match, Problem> {
        let mut result = Match::Yes;
        for test in &self.0 {
            call.check()?;
            match test.evaluate(call, row)? {
                Match::No => return Ok(Match::No),
                Match::Unresolved => result = Match::Unresolved,
                Match::Yes => {}
            }
        }
        Ok(result)
    }
}

impl<'a> Test<'a> {
    fn compile(criterion: &'a SearchCriterion) -> Result<Self, Problem> {
        Ok(match criterion {
            SearchCriterion::Name { text, max_edits } => {
                checked_text(text, "object name")?;
                let text = text.to_lowercase();
                let chars = if *max_edits == 0 {
                    Vec::new()
                } else {
                    text.chars().collect()
                };
                Self::Name {
                    path: text.contains('/'),
                    text,
                    chars,
                    max_edits: usize::from(*max_edits),
                }
            }
            SearchCriterion::Field { field, test } => {
                checked_text(field, "field name")?;
                match test {
                    FieldMatch::TextContains(text) | FieldMatch::OpaqueContains(text) => {
                        checked_text(text, "text value")?;
                        Self::TextField {
                            field,
                            text: text.to_lowercase(),
                            opaque: matches!(test, FieldMatch::OpaqueContains(_)),
                        }
                    }
                    _ => Self::ExactField { field, test },
                }
            }
            SearchCriterion::Address {
                field,
                ip,
                route_domain,
            } => {
                if let Some(field) = field {
                    checked_text(field, "field name")?;
                }
                Self::Address {
                    field: field.as_deref(),
                    ip: *ip,
                    route_domain: *route_domain,
                }
            }
        })
    }

    fn evaluate(&self, call: &Call, row: &Observation) -> Result<Match, Problem> {
        match self {
            Self::Name {
                text,
                chars,
                path,
                max_edits,
            } => {
                let Some(name) = row.key.name.as_deref() else {
                    return Ok(Match::No);
                };
                let input = if *path {
                    name
                } else {
                    name.rsplit('/').next().unwrap_or(name)
                };
                let input = input.to_lowercase();
                if input.contains(text) {
                    return Ok(Match::Yes);
                }
                if *max_edits == 0 || input.chars().count().abs_diff(chars.len()) > *max_edits {
                    return Ok(Match::No);
                }
                Ok(Match::from(within_edits(call, &input, chars, *max_edits)?))
            }
            Self::ExactField { field, test } => {
                let matcher = |state: &FieldState| match (state, test) {
                    (FieldState::Known { value, .. }, FieldMatch::Equals(expected)) => {
                        value == expected
                    }
                    (FieldState::ExplicitNull, FieldMatch::Null)
                    | (FieldState::Unset, FieldMatch::Unset) => true,
                    _ => false,
                };
                Ok(observed_field(row, field)
                    .map_or(Match::Unresolved, |state| matcher(state).into()))
            }
            Self::TextField {
                field,
                text,
                opaque: true,
            } => Ok(match row.fields.get(*field) {
                Some(FieldState::Opaque(value)) => value.to_lowercase().contains(text).into(),
                None | Some(FieldState::Unread(_)) => Match::Unresolved,
                _ => Match::No,
            }),
            Self::TextField {
                field,
                text,
                opaque: false,
            } => match observed_field(row, field) {
                Some(state) => match_values(
                    call,
                    state,
                    |value| matches!(value, Value::Text(value) if value.to_lowercase().contains(text)),
                ),
                None => Ok(Match::Unresolved),
            },
            Self::Address {
                field,
                ip,
                route_domain,
            } => {
                let matcher = |value: &Value| {
                    let address = match value {
                        Value::Address(address) => address,
                        Value::Endpoint(endpoint) => &endpoint.address,
                        _ => return false,
                    };
                    address.ip == *ip && route_domain.matches(address)
                };
                if let Some(field) = field {
                    return match observed_field(row, field) {
                        Some(state) => match_values(call, state, matcher),
                        None => Ok(Match::Unresolved),
                    };
                }
                for state in row.fields.values() {
                    if match_values(call, state, matcher)? == Match::Yes {
                        return Ok(Match::Yes);
                    }
                }
                // A projection may have omitted other address-bearing fields.
                Ok(Match::Unresolved)
            }
        }
    }
}

impl RouteDomainMatch {
    fn matches(self, address: &Address) -> bool {
        match self {
            Self::Any => true,
            Self::Unqualified => address.route_domain.is_none(),
            Self::Exact(domain) => address.route_domain == Some(domain),
        }
    }
}

fn observed_field<'a>(row: &'a Observation, field: &str) -> Option<&'a FieldState> {
    row.fields
        .get(field)
        .filter(|state| !matches!(state, FieldState::Unread(_) | FieldState::Opaque(_)))
}

fn match_values(
    call: &Call,
    state: &FieldState,
    predicate: impl Fn(&Value) -> bool,
) -> Result<Match, Problem> {
    call.check()?;
    match state {
        FieldState::Known { value, .. } => Ok(has_value(call, value, &predicate)?.into()),
        FieldState::ExplicitNull | FieldState::Unset => Ok(Match::No),
        FieldState::Unread(_) | FieldState::Opaque(_) => Ok(Match::Unresolved),
    }
}

fn has_value(
    call: &Call,
    value: &Value,
    predicate: &impl Fn(&Value) -> bool,
) -> Result<bool, Problem> {
    call.check()?;
    if let Value::List(items) = value {
        for item in items {
            if has_value(call, item, predicate)? {
                return Ok(true);
            }
        }
        Ok(false)
    } else {
        Ok(predicate(value))
    }
}

fn within_edits(call: &Call, input: &str, target: &[char], limit: usize) -> Result<bool, Problem> {
    let beyond = limit + 1;
    let mut previous: Vec<usize> = (0..=target.len()).map(|cost| cost.min(beyond)).collect();
    let mut next = vec![beyond; previous.len()];
    for (index, ch) in input.chars().enumerate() {
        call.check()?;
        let row = index + 1;
        let first = row.saturating_sub(limit).max(1);
        let last = (row + limit).min(target.len());
        next[first - 1] = if first == 1 { row.min(beyond) } else { beyond };
        let mut minimum = next[first - 1];
        for i in first..=last {
            let substitution = previous[i - 1] + usize::from(ch != target[i - 1]);
            next[i] = substitution.min(previous[i] + 1).min(next[i - 1] + 1);
            minimum = minimum.min(next[i]);
        }
        if last < target.len() {
            next[last + 1] = beyond;
        }
        if minimum > limit {
            return Ok(false);
        }
        std::mem::swap(&mut previous, &mut next);
    }
    Ok(previous[target.len()] <= limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banded_distance_matches_full_distance() {
        fn full_distance(input: &str, target: &[char]) -> usize {
            let mut row: Vec<_> = (0..=target.len()).collect();
            for (i, ch) in input.chars().enumerate() {
                let mut diagonal = row[0];
                row[0] = i + 1;
                for (j, expected) in target.iter().enumerate() {
                    let cost = (diagonal + usize::from(ch != *expected))
                        .min(row[j + 1] + 1)
                        .min(row[j] + 1);
                    diagonal = std::mem::replace(&mut row[j + 1], cost);
                }
            }
            row[target.len()]
        }

        let call = Call::new();
        let names = [
            "pool", "", "pools", "pilots", "école", "écoles", "ceckout", "checkout", "xy",
        ];
        for candidate in names {
            for target in names {
                let target: Vec<_> = target.chars().collect();
                for limit in 0..=4 {
                    let nearby = candidate.chars().count().abs_diff(target.len()) <= limit
                        && within_edits(&call, candidate, &target, limit).unwrap();
                    assert_eq!(nearby, full_distance(candidate, &target) <= limit);
                }
            }
        }
    }
}
