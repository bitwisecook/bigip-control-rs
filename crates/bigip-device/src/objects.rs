// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads and writes one native object, and renders it as configuration text.

use std::fmt;
use std::str::FromStr;

use serde_json::Value;

use crate::{
    api::{Api, Error, ObjectRequest, object_path},
    http::{Method, Response},
    transport::{self, Transport},
};

/// A kind of object that these functions can read and write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ObjectKind {
    DataGroupInternal,
    MonitorHttp,
    MonitorTcp,
    Node,
    Pool,
    Rule,
    Virtual,
}

impl ObjectKind {
    /// The kinds in order of name, for help and error text.
    pub const ALL: &[Self] = &[
        Self::DataGroupInternal,
        Self::MonitorHttp,
        Self::MonitorTcp,
        Self::Node,
        Self::Pool,
        Self::Rule,
        Self::Virtual,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DataGroupInternal => "data-group-internal",
            Self::MonitorHttp => "monitor-http",
            Self::MonitorTcp => "monitor-tcp",
            Self::Node => "node",
            Self::Pool => "pool",
            Self::Rule => "rule",
            Self::Virtual => "virtual",
        }
    }

    const fn collection(self) -> &'static str {
        match self {
            Self::DataGroupInternal => "/mgmt/tm/ltm/data-group/internal",
            Self::MonitorHttp => "/mgmt/tm/ltm/monitor/http",
            Self::MonitorTcp => "/mgmt/tm/ltm/monitor/tcp",
            Self::Node => "/mgmt/tm/ltm/node",
            Self::Pool => "/mgmt/tm/ltm/pool",
            Self::Rule => "/mgmt/tm/ltm/rule",
            Self::Virtual => "/mgmt/tm/ltm/virtual",
        }
    }

    /// The `kind` field that the appliance puts in a response.
    const fn response_kind(self) -> &'static str {
        match self {
            Self::DataGroupInternal => "tm:ltm:data-group:internal:internalstate",
            Self::MonitorHttp => "tm:ltm:monitor:http:httpstate",
            Self::MonitorTcp => "tm:ltm:monitor:tcp:tcpstate",
            Self::Node => "tm:ltm:node:nodestate",
            Self::Pool => "tm:ltm:pool:poolstate",
            Self::Rule => "tm:ltm:rule:rulestate",
            Self::Virtual => "tm:ltm:virtual:virtualstate",
        }
    }
}

impl fmt::Display for ObjectKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A name that is not the name of an [`ObjectKind`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectKindError(String);

impl fmt::Display for ObjectKindError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?} is not one of these kinds:", self.0)?;
        for (index, kind) in ObjectKind::ALL.iter().enumerate() {
            let separator = if index == 0 { " " } else { ", " };
            write!(formatter, "{separator}{kind}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ObjectKindError {}

impl FromStr for ObjectKind {
    type Err = ObjectKindError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.as_str() == name)
            .ok_or_else(|| ObjectKindError(name.to_owned()))
    }
}

/// Reads one object over iControl REST.
///
/// # Errors
/// Returns a transport or appliance error.
pub fn pull_object(
    api: &Api<impl Transport>,
    kind: ObjectKind,
    full_path: &str,
) -> Result<Value, Error> {
    let path = object_path(kind.collection(), full_path);
    request(api, kind, Method::GET, &path, None, Some(full_path))
}

/// Creates one object.
///
/// # Errors
/// Returns a transport or appliance error.
pub fn create_object(
    api: &Api<impl Transport>,
    kind: ObjectKind,
    payload: &Value,
) -> Result<Value, Error> {
    request(
        api,
        kind,
        Method::POST,
        kind.collection(),
        Some(payload),
        payload["fullPath"].as_str(),
    )
}

/// Replaces one object that exists.
///
/// # Errors
/// Returns a transport or appliance error, or an error if the payload has no
/// `fullPath` and no `name`.
pub fn replace_object(
    api: &Api<impl Transport>,
    kind: ObjectKind,
    payload: &Value,
) -> Result<Value, Error> {
    let name = ["fullPath", "name"]
        .into_iter()
        .find_map(|field| nonempty_str(payload.get(field)))
        .ok_or_else(|| transport::Error::request("the payload has no fullPath and no name"))?;
    let path = object_path(kind.collection(), name);
    request(
        api,
        kind,
        Method::PUT,
        &path,
        Some(payload),
        payload["fullPath"].as_str(),
    )
}

fn request(
    api: &Api<impl Transport>,
    kind: ObjectKind,
    method: Method,
    path: &str,
    payload: Option<&Value>,
    full_path: Option<&str>,
) -> Result<Value, Error> {
    api.object(ObjectRequest {
        method,
        path,
        payload,
        kind: kind.response_kind(),
        full_path,
        projected: false,
    })
    .map(Response::into_body)
}

fn nonempty_str(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|x| !x.is_empty())
}

/// Renders a virtual server, pool, node or iRule from REST as an SCF stanza.
///
/// The stanza contains only the main fields. Any other kind becomes a comment.
#[must_use]
pub fn object_to_scf_stanza(kind: ObjectKind, obj: &Value) -> String {
    let s = nonempty_str;
    let name = s(obj.get("fullPath"))
        .or_else(|| obj.get("name").and_then(Value::as_str))
        .unwrap_or("");
    match kind {
        ObjectKind::Virtual => {
            let mut lines = vec![format!("ltm virtual {name} {{")];
            if let Some(d) = s(obj.get("destination")) {
                lines.push(format!("    destination {d}"));
            }
            if let Some(p) = s(obj.get("pool")) {
                lines.push(format!("    pool {p}"));
            }
            if let Some(rules) = obj.get("rules").and_then(Value::as_array)
                && !rules.is_empty()
            {
                lines.push("    rules {".to_owned());
                for r in rules {
                    if let Some(r) = r.as_str() {
                        lines.push(format!("        {r}"));
                    }
                }
                lines.push("    }".to_owned());
            }
            lines.push("}".to_owned());
            lines.join("\n") + "\n"
        }
        ObjectKind::Pool => {
            let mut lines = vec![format!("ltm pool {name} {{")];
            let members = obj
                .get("membersReference")
                .and_then(|m| m.get("items"))
                .and_then(Value::as_array)
                .or_else(|| obj.get("members").and_then(Value::as_array));
            if let Some(members) = members
                && !members.is_empty()
            {
                lines.push("    members {".to_owned());
                for m in members {
                    let mname = s(m.get("fullPath"))
                        .or_else(|| m.get("name").and_then(Value::as_str))
                        .unwrap_or("");
                    lines.push(format!("        {mname} {{"));
                    if let Some(a) = s(m.get("address")) {
                        lines.push(format!("            address {a}"));
                    }
                    lines.push("        }".to_owned());
                }
                lines.push("    }".to_owned());
            }
            if let Some(m) = s(obj.get("monitor")) {
                lines.push(format!("    monitor {m}"));
            }
            if let Some(lb) = s(obj.get("loadBalancingMode")) {
                lines.push(format!("    load-balancing-mode {lb}"));
            }
            lines.push("}".to_owned());
            lines.join("\n") + "\n"
        }
        ObjectKind::Node => {
            let mut lines = vec![format!("ltm node {name} {{")];
            if let Some(a) = s(obj.get("address")) {
                lines.push(format!("    address {a}"));
            }
            lines.push("}".to_owned());
            lines.join("\n") + "\n"
        }
        ObjectKind::Rule => {
            let body = obj
                .get("apiAnonymous")
                .and_then(Value::as_str)
                .unwrap_or("");
            format!("ltm rule {name} {{\n{body}\n}}\n")
        }
        _ => {
            let json = serde_json::to_string(obj).unwrap_or_default();
            format!("# {kind} {name}\n# {json}\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_reads_back_from_its_name() {
        for kind in ObjectKind::ALL {
            assert_eq!(kind.as_str().parse(), Ok(*kind));
        }
        assert!(ObjectKind::ALL.is_sorted_by_key(|kind| kind.as_str()));
    }

    #[test]
    fn the_response_kind_agrees_with_the_collection() {
        for kind in ObjectKind::ALL {
            let words: Vec<_> = kind.collection().split('/').skip(2).collect();
            let leaf = words.last().unwrap();
            assert_eq!(
                kind.response_kind(),
                format!("{}:{leaf}state", words.join(":"))
            );
        }
    }

    #[test]
    fn the_error_for_an_unknown_kind_names_every_kind() {
        let message = "nonesuch".parse::<ObjectKind>().unwrap_err().to_string();
        assert!(
            message.starts_with("\"nonesuch\" is not one of these kinds: data-group-internal,")
        );
        for kind in ObjectKind::ALL {
            assert!(message.contains(kind.as_str()));
        }
    }
}
