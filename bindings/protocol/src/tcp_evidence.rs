// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Validate an authenticated host's scoped TCP sample without device I/O.

use std::{net::IpAddr, time::Duration};

use bigip_adaptor::stats::tmsh::{TcpListenerOwnership, TcpListenerScope, TcpOwnerScope, TcpTuple};
use bigip_control::{Class, Problem};
use bigip_object::{Address, Endpoint};
use serde::Deserialize;
use serde_json::Value;

use crate::Failure;

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Identity {
    member: String,
    version: String,
    build: String,
}

impl Identity {
    pub(crate) fn validate(&self) -> Result<(), Failure> {
        for value in [&self.member, &self.version, &self.build] {
            label(value)?;
        }
        Ok(())
    }
}

impl From<Identity> for bigip_control::DeviceIdentity {
    fn from(identity: Identity) -> Self {
        Self {
            member: identity.member,
            version: identity.version,
            build: identity.build,
        }
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct ExactEndpoint {
    ip: IpAddr,
    route_domain: u32,
    port: u16,
}

impl ExactEndpoint {
    const fn endpoint(&self) -> Endpoint {
        Endpoint {
            address: Address {
                ip: self.ip,
                route_domain: Some(self.route_domain),
            },
            port: self.port,
        }
    }
}

#[derive(Deserialize, serde::Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Owner {
    group: String,
    local: String,
    members: Vec<String>,
}

impl Owner {
    fn scope(&self) -> Result<TcpOwnerScope, Failure> {
        let scope = TcpOwnerScope {
            group: self.group.clone(),
            local: self.local.clone(),
            members: self.members.iter().cloned().collect(),
        };
        if scope.members.len() != self.members.len() {
            return Err(Failure::invalid(
                "the reviewed TCP owner set contains a duplicate",
            ));
        }
        Ok(scope)
    }

    pub(crate) fn validate(&self) -> Result<TcpOwnerScope, Failure> {
        label(&self.group)?;
        label(&self.local)?;
        if self.members.len() > 256 {
            return Err(Failure::invalid("too many reviewed TCP owner members"));
        }
        for member in &self.members {
            label(member)?;
        }
        let scope = self.scope()?;
        scope.validate()?;
        Ok(scope)
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Scope {
    Exact,
    Owner {
        owner: Owner,
    },
    Listener {
        virtual_server: String,
        virtual_address: String,
        owner: Option<Owner>,
    },
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    expected: Identity,
    client: ExactEndpoint,
    listener: ExactEndpoint,
    scope: Scope,
}

#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
pub(crate) enum ReadScope {
    Exact,
    Owner(TcpOwnerScope),
    Listener(TcpListenerScope),
}

impl Request {
    fn query(&self) -> TcpTuple {
        TcpTuple {
            client: self.client.endpoint(),
            listener: self.listener.endpoint(),
        }
    }

    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    pub(crate) fn native(
        self,
    ) -> Result<(bigip_control::DeviceIdentity, TcpTuple, ReadScope), Failure> {
        let query = self.query();
        let scope = match self.scope {
            Scope::Exact => ReadScope::Exact,
            Scope::Owner { owner } => ReadScope::Owner(owner.scope()?),
            Scope::Listener {
                virtual_server,
                virtual_address,
                owner,
            } => {
                let ownership = match owner {
                    None => TcpListenerOwnership::LocalOnly,
                    Some(owner) => TcpListenerOwnership::Floating(owner.scope()?),
                };
                ReadScope::Listener(TcpListenerScope {
                    virtual_server,
                    virtual_address,
                    ownership,
                })
            }
        };
        Ok((self.expected.into(), query, scope))
    }

    fn validate(&self) -> Result<TcpTuple, Failure> {
        self.expected.validate()?;
        let query = self.query();
        query.validate()?;
        match &self.scope {
            Scope::Exact => {}
            Scope::Owner { owner } => {
                owner.validate()?;
            }
            Scope::Listener {
                virtual_server,
                virtual_address,
                owner,
            } => {
                label(virtual_server)?;
                label(virtual_address)?;
                let ownership = match owner {
                    None => TcpListenerOwnership::LocalOnly,
                    Some(owner) => TcpListenerOwnership::Floating(owner.validate()?),
                };
                TcpListenerScope {
                    virtual_server: virtual_server.clone(),
                    virtual_address: virtual_address.clone(),
                    ownership,
                }
                .validate()?;
            }
        }
        Ok(query)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    vantage: String,
    scope_revision: String,
    request: Request,
    not_before_unix_ns: String,
    not_after_unix_ns: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowTuple {
    client: String,
    listener: String,
}

impl RowTuple {
    fn tuple(&self) -> Result<TcpTuple, Failure> {
        Ok(TcpTuple {
            client: endpoint(&self.client)?,
            listener: endpoint(&self.listener)?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connection {
    client_side: RowTuple,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    translated_source: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    origin: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "match", rename_all = "snake_case", deny_unknown_fields)]
enum Match {
    Absent { count: u32 },
    Unique { count: u32, connection: Connection },
    Ambiguous { count: u32 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sample {
    device: Identity,
    query: RowTuple,
    observed_at_unix_ns: String,
    result: Match,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Receipt {
    vantage: String,
    scope_revision: String,
    request: Request,
    sample: Sample,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    selection: Selection,
    receipt: Receipt,
}

fn label(value: &str) -> Result<(), Failure> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(Failure::invalid("expected a bounded TCP evidence identity"));
    }
    Ok(())
}

fn time(value: &str) -> Result<u128, Failure> {
    let bad_time = || Failure::invalid("expected unsigned Unix nanoseconds in range");
    if value.is_empty() || value.len() > 29 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(bad_time());
    }
    let nanos = value.parse().map_err(|_| bad_time())?;
    if nanos > Duration::MAX.as_nanos() {
        return Err(bad_time());
    }
    Ok(nanos)
}

fn endpoint(value: &str) -> Result<Endpoint, Failure> {
    let invalid = || Failure::invalid("expected a concrete TCP evidence endpoint");
    if value.len() > 64 || value.contains('/') {
        return Err(invalid());
    }
    let endpoint: Endpoint = value.parse().map_err(|_| invalid())?;
    if endpoint.port == 0 || endpoint.address.ip.is_unspecified() {
        return Err(invalid());
    }
    Ok(endpoint)
}

fn mismatched(message: &str) -> Failure {
    Problem::new(Class::Integrity, "bigip.connection.evidence", message).into()
}

impl Selection {
    fn checked(&self) -> Result<(TcpTuple, std::ops::RangeInclusive<u128>), Failure> {
        label(&self.vantage)?;
        label(&self.scope_revision)?;
        let before = time(&self.not_before_unix_ns)?;
        let after = time(&self.not_after_unix_ns)?;
        if after < before {
            return Err(Failure::invalid("the TCP evidence time window is inverted"));
        }
        Ok((self.request.validate()?, before..=after))
    }
}

pub(crate) fn review(input: Value) -> Result<Value, Failure> {
    serde_json::from_value::<Selection>(input)?.checked()?;
    Ok(Value::Null)
}

pub(crate) fn verify(input: Value) -> Result<Value, Failure> {
    let Evidence { selection, receipt } = serde_json::from_value(input)?;
    let (query, window) = selection.checked()?;
    if selection.vantage != receipt.vantage
        || selection.scope_revision != receipt.scope_revision
        || selection.request != receipt.request
    {
        return Err(mismatched(
            "the TCP receipt differs from the reviewed scope",
        ));
    }
    receipt
        .sample
        .check(&selection.request.expected, query, window)?;
    Ok(Value::Null)
}

impl Sample {
    pub(crate) fn is_unique(&self) -> bool {
        matches!(self.result, Match::Unique { count: 1, .. })
    }

    pub(crate) fn check(
        self,
        expected: &Identity,
        query: TcpTuple,
        window: std::ops::RangeInclusive<u128>,
    ) -> Result<(), Failure> {
        if &self.device != expected || self.query.tuple()? != query {
            return Err(mismatched(
                "the sample differs from the reviewed physical member or tuple",
            ));
        }
        if !window.contains(&time(&self.observed_at_unix_ns)?) {
            return Err(mismatched(
                "the TCP sample is outside the reviewed time window",
            ));
        }
        match self.result {
            Match::Absent { count: 0 } | Match::Ambiguous { count: 2..=65_536 } => {}
            Match::Unique {
                count: 1,
                connection,
            } if query.matches_row(connection.client_side.tuple()?) => {
                if let Some(value) = connection.translated_source {
                    endpoint(&value)?;
                }
                if let Some(value) = connection.origin {
                    endpoint(&value)?;
                }
            }
            _ => {
                return Err(mismatched(
                    "the TCP count or row does not confirm the sample",
                ));
            }
        }
        Ok(())
    }
}
