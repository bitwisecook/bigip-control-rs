// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The `asm` codec: WAF policies and their parts over the iControl REST
//! driver, through HTTPS or a carrier of the `/mgmt/tm/asm` routes such as
//! asm over shell. The driver pages, batches and follows tasks; this codec
//! holds what knows the WAF service.
//!
//! - **Read.** A policy is found by its full path, then read with each
//!   collection of parts in one batch. A part has the name that its key
//!   fields make, such as `http:/login` for a URL. The identifier of the
//!   service is never a name.
//! - **Write.** Every change to one policy is one bulk task, which the service
//!   commits or rolls back whole. The apply of the policy goes as the last
//!   request of the same task. The steps name the policy and each part by
//!   placeholders, and `submit` reads the identifiers just before the send.
//! - **Proof.** The first request of the task carries the mark of the unit
//!   and the attempt, which the service keeps. A task whose reply was lost
//!   is found by that mark. The task is never sent again.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use bigip_call::clock::{self, Instant};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_rest::{RestDriver, encode, is_absent, page_items};
use bigip_object::{
    Activation, Applier, Field, Form, Kind, KindSchema, ObjectRef, Observation, Unapplied, Value,
};
use bigip_planner::{Change, Operation, waf};
use bigip_transport::{HttpExchange, HttpRequest};
use serde_json::{Value as Json, json};

use crate::port::{
    ChangeSet, Evidence, Expect, Expected, Guarantee, Outcome, Proof, Receipt, Recorder, Step,
    Unit, fence_name, next_check,
};
use crate::{Batch, Native};

mod entities;

/// The route of a WAF bulk task: every request for one policy in one task.
pub const ROUTE: &str = "route:waf-bulk:1";
/// The collection of WAF bulk tasks.
const BULK_PATH: &str = "/mgmt/tm/asm/tasks/bulk";
/// The task that applies a policy.
pub const APPLY_PATH: &str = "/mgmt/tm/asm/tasks/apply-policy";
/// The query names of the mark on the first command of a bulk task.
const UNIT_MARK: &str = "bigip_unit";
const ATTEMPT_MARK: &str = "bigip_attempt";
/// How long `submit` follows a bulk task before it leaves it in doubt.
const FOLLOW: Duration = Duration::from_secs(120);
/// The placeholder of the policy in a step.
pub const POLICY: &str = "{policy}";
/// The start of the placeholder of a link to an entity by its name, such as
/// `{link:asm/signature-sets:Generic}`.
const LINK: &str = "{link:";
/// The size of a page of parts.
const PAGE: usize = 500;

/// The route of the WAF policies.
pub const POLICIES: &str = "/mgmt/tm/asm/policies";

/// True for a task of the WAF service that has a final status.
#[must_use]
pub fn is_final(task: &Json) -> bool {
    matches!(task["status"].as_str(), Some("COMPLETED" | "FAILURE"))
}

/// True for the WAF policy and its parts, and for the signatures and the
/// signature sets of the device.
#[must_use]
pub fn is_waf(kind: &Kind) -> bool {
    is_policy(kind) || entities::is_entity(kind)
}

/// True for the WAF policy and its parts.
#[must_use]
pub fn is_policy(kind: &Kind) -> bool {
    kind.as_str() == "asm policy" || kind.as_str().starts_with("asm policy ")
}

/// The `asm` codec over the iControl REST driver of one carrier.
pub struct AsmCodec<X> {
    driver: Arc<RestDriver<X>>,
}

impl<X> std::fmt::Debug for AsmCodec<X> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsmCodec").finish_non_exhaustive()
    }
}

impl<X> Clone for AsmCodec<X> {
    fn clone(&self) -> Self {
        Self {
            driver: Arc::clone(&self.driver),
        }
    }
}

/// One collection of parts of a policy: the field, the kind of its parts,
/// and the last word of its route.
struct PartsField {
    field: std::sync::Arc<str>,
    rest: Box<str>,
    kind: Kind,
    segment: String,
}

/// The kinds of the parameters that are not on the level of the policy, with the
/// word that a placeholder has for them. One route has the parameters of each level.
const LEVELS: [(&str, &str, &str); 2] = [
    ("asm/policy/url-parameter", "url-parameters", "url"),
    (FLOW_PARAMETER, "flow-parameters", "flow"),
];
const PARAMETERS: &str = "parameters";
const FLOW: &str = "asm/policy/flow";
const FLOW_PARAMETER: &str = "asm/policy/flow-parameter";

/// The level of the parameters that a kind has.
fn level_of(kind: &Kind) -> Option<&'static str> {
    let path = kind.path();
    LEVELS
        .iter()
        .find(|(known, ..)| *known == path)
        .map(|(.., level)| *level)
}

/// Whether an entry of a route is a part of this kind.
fn is_of(kind: &Kind, item: &Json) -> bool {
    segment(kind).as_deref() != Some(PARAMETERS)
        || item["level"].as_str().unwrap_or("global") == level_of(kind).unwrap_or("global")
}

/// The word of a placeholder for the parts of a kind.
fn word(kind: &Kind) -> Option<String> {
    let path = kind.path();
    let level = LEVELS.iter().find(|(known, ..)| *known == path);
    level.map_or_else(|| segment(kind), |(_, word, _)| Some((*word).into()))
}

fn parts_fields(kind: &Kind) -> Vec<PartsField> {
    let Some(known) = crate::schema().get(kind) else {
        return vec![];
    };
    known
        .fields
        .iter()
        .filter_map(|field| match &field.form {
            Form::Parts(part) => Some(PartsField {
                field: field.name.clone(),
                rest: field.rest.clone(),
                kind: part.clone(),
                segment: segment(part)?,
            }),
            _ => None,
        })
        .collect()
}

/// The settings resources of a policy, such as `general`. A field of one has
/// a REST name such as `general/trustXff`.
fn settings(kind: &Kind) -> std::collections::BTreeSet<&'static str> {
    let known = crate::schema().get(kind);
    let fields = known.into_iter().flat_map(|known| &known.fields);
    fields
        .filter_map(|field| Some(field.rest.split_once('/')?.0))
        .collect()
}

/// The settings that are a list in the service, by REST name. The model has the
/// text with one item on each line. True for a list of numbers.
const LISTS: [(&str, bool); 9] = [
    ("accessValidation/responseHttpStatusOmits", false),
    ("data-guard/customPatternsList", false),
    ("data-guard/enforcementUrls", false),
    ("data-guard/exceptionPatternsList", false),
    ("deception-settings/responseStatusCodes", false),
    ("general/allowedResponseCodes", true),
    ("general/customXffHeaders", false),
    ("login-enforcement/authenticatedUrls", false),
    ("parametersList", false),
];

/// The settings that are a list of references to an entity of the device, by
/// REST name, with the collection of the entity.
const REFERENCES: [(&str, &str); 2] = [
    (
        "data-guard/fileContentDetectionFormatReferences",
        "asm/file-content-detection-formats",
    ),
    ("signatureReferences", "asm/signatures"),
];

/// The headers of a response. The service has CRLF at the end of each line, and
/// the model has a line feed.
const HEADERS: [&str; 2] = ["responseHeader", "responseHeaders"];

/// The settings that are a table in the service, by REST name, with the columns
/// of a line of the model.
const TABLES: [(&str, &[(&str, Column)]); 17] = [
    (
        "dynamicFlows",
        &[
            ("prefix", Column::Text),
            ("regexp", Column::Text),
            ("suffix", Column::Text),
        ],
    ),
    (
        "html5CrossOriginRequestsEnforcement/crossDomainAllowedHeader",
        &[("allowedHeaderName", Column::Text)],
    ),
    (
        "html5CrossOriginRequestsEnforcement/crossDomainAllowedMethod",
        &[("methodName", Column::Text)],
    ),
    (
        "html5CrossOriginRequestsEnforcement/crossDomainAllowedOrigin",
        &[
            ("originProtocol", Column::Text),
            ("originName", Column::Text),
            ("originPort", Column::Text),
            ("includeSubDomains", Column::Flag),
        ],
    ),
    (
        "html5CrossOriginRequestsEnforcement/crossDomainExposedHeader",
        &[("exposedHeaderName", Column::Text)],
    ),
    (
        "evasionOverrides",
        &[
            ("evasionReference", Column::Device(EVASIONS)),
            ("enabled", Column::Flag),
            ("learn", Column::Flag),
            ("", Column::Limit),
        ],
    ),
    (
        "httpProtocolOverrides",
        &[
            ("httpProtocolReference", Column::Device(HTTP_PROTOCOLS)),
            ("enabled", Column::Flag),
            ("learn", Column::Flag),
            ("", Column::Limit),
        ],
    ),
    (
        CATEGORIES,
        &[
            ("category", Column::Text),
            ("alarm", Column::Flag),
            ("block", Column::Flag),
        ],
    ),
    (
        "keyFiles",
        &[("fileName", Column::Text), ("contents", Column::Text)],
    ),
    (
        "keywords",
        &[
            ("comparison", Column::Text),
            ("context", Column::Text),
            ("matchCase", Column::Flag),
            ("value", Column::Text),
        ],
    ),
    (
        "login-enforcement/logoutUrls",
        &[
            (URL_KEY, Column::Url),
            ("requestContains", Column::Text),
            ("requestOmits", Column::Text),
        ],
    ),
    (
        "metacharOverrides",
        &[("metachar", Column::Text), ("isAllowed", Column::Flag)],
    ),
    (
        "methodOverrides",
        &[("method", Column::Text), ("allowed", Column::Flag)],
    ),
    (
        "positionalParameters",
        &[
            ("urlSegmentIndex", Column::Number),
            ("parameterReference", Column::Part("parameters")),
        ],
    ),
    (
        "systems",
        &[("systemReference", Column::Device("asm/signature-systems"))],
    ),
    (
        CONTENT_PROFILES,
        &[
            ("headerName", Column::Text),
            ("headerValue", Column::Text),
            ("type", Column::Text),
            ("contentProfileReference", Column::Profile),
            ("decodeValueAsBase64", Column::Text),
        ],
    ),
    (
        "violationOverrides",
        &[
            ("violationReference", Column::Device("asm/violations")),
            ("alarm", Column::Flag),
            ("block", Column::Flag),
            ("learn", Column::Flag),
        ],
    ),
];
const EVASIONS: &str = "asm/sub-violations/evasions";
const HTTP_PROTOCOLS: &str = "asm/sub-violations/http-protocols";
/// The table that the service merges with its own lines.
const CATEGORIES: &str = "ip-intelligence/ipIntelligenceCategories";
/// The evasion techniques and the HTTP protocol checks that have a limit, by
/// description. The service gives the limit its default in a change without it.
const LIMITS: [(&str, &str); 4] = [
    ("Check maximum number of cookies", "maxCookies"),
    ("Check maximum number of headers", "maxHeaders"),
    ("Check maximum number of parameters", "maxParams"),
    ("Multiple decoding", "maxDecodingPasses"),
];
/// The table whose lines have an order, and whose last line is the default.
const CONTENT_PROFILES: &str = "urlContentProfiles";

/// What a column of a table has.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Text,
    Flag,
    Number,
    /// The name of a part in this collection of the policy.
    Part(&'static str),
    /// The name of a profile, in the collection for the `type` of the line.
    Profile,
    /// A URL of the policy, such as `https:/login`.
    Url,
    /// The name of an entity in this collection of the device.
    Device(&'static str),
    /// One of `LIMITS` with its value, such as `maxParams=500`.
    Limit,
}

/// The references to a part of the policy by its name, by REST name, with the
/// collection of the part.
const NAMED: [(&str, &str); 3] = [
    ("accessProfileReference", "access-profiles"),
    ("jsonProfileReference", "json-profiles"),
    ("plainTextProfileReference", "plain-text-profiles"),
];

/// The server technologies that a build knows, and the field that names one.
const TECHNOLOGIES: &str = "asm/server-technologies";
const TECHNOLOGY_NAME: &str = "serverTechnologyName";

/// The references to an entity of the device by its name, by REST name, with the
/// collection of the entity.
const DEVICE: [(&str, &str); 2] = [
    ("attackTypeReference", "asm/attack-types"),
    ("deception-settings/serverTechnologyReference", TECHNOLOGIES),
];

/// The key of a part that belongs to a URL of the policy, such as a login page.
/// The model has the name of the URL, such as `https:/login`.
const URL_KEY: &str = "urlReference";
/// The brute force protection of each login page that has none of its own. The
/// service makes it, and gives no URL for it.
const DEFAULT_PROTECTION: &str = "default";
/// The keys of a flow that are a URL.
const FLOW_FROM: &str = "fromUrlReference";
const FLOW_TO: &str = "toUrlReference";

/// The name of the URL that a reference names, such as `https:/login`.
fn url_name(url: &Json) -> Option<String> {
    let text = |name: &str| url[name].as_str();
    Some(format!("{}:{}", text("protocol")?, text("name")?))
}

/// Puts the REST name in place of the name that a policy document gives a
/// reference, which has no `Reference`.
fn long_names(item: &mut Json) {
    let one = NAMED.iter().chain(&DEVICE).map(|(rest, _)| (*rest, ""));
    let many = REFERENCES.iter().map(|(rest, _)| (*rest, "s"));
    for (rest, end) in one.chain(many) {
        let short = rest.trim_end_matches('s').trim_end_matches("Reference");
        let short = format!("{short}{end}");
        if let Some(named) = item.as_object_mut().and_then(|item| item.remove(&short)) {
            item[rest] = named;
        }
    }
}

/// Puts an entry of the service in the form of the model. A policy document
/// gives the URL of a login page as `url`. Gives the name of the part, which has
/// no escapes.
fn plain_part(kind: &Kind, item: &mut Json) -> Option<String> {
    let values = std::mem::take(item);
    *item = json!({});
    add_values(kind, item, "", &values);
    // The link to the parameters of a URL, which have a kind of their own.
    if kind.path() == "asm/policy/url" {
        item.as_object_mut()
            .map(|item| item.remove("parameterReference"));
    }
    // The kind tells the level.
    if level_of(kind).is_some() {
        item.as_object_mut().map(|item| item.remove("level"));
    }
    plain_links(kind, item);
    for (_, rest) in key_fields(kind) {
        let url = match &**rest {
            // A policy document gives the URL without `Reference`.
            URL_KEY => {
                let url = item.as_object_mut().and_then(|item| item.remove("url"));
                url.as_ref().or(item.get(URL_KEY)).and_then(url_name)
            }
            FLOW_TO => url_name(&item[FLOW_TO]),
            // A flow from an entry point has no URL.
            FLOW_FROM => Some(url_name(&item[FLOW_FROM]).unwrap_or_else(|| "-".into())),
            _ => continue,
        };
        let is_default = kind.path() == "asm/policy/brute-force" && url.is_none();
        let url = url.or_else(|| is_default.then(|| DEFAULT_PROTECTION.into()));
        item[&**rest] = json!(url);
    }
    long_names(item);
    let name = part_name(kind, item);
    plain_texts(kind, item);
    name
}

fn list_of(field: &Field) -> Option<bool> {
    let found = LISTS.iter().find(|(rest, _)| *rest == &*field.rest)?;
    Some(found.1)
}

fn table_of(field: &Field) -> Option<&'static [(&'static str, Column)]> {
    let found = TABLES.iter().find(|(rest, _)| *rest == &*field.rest)?;
    Some(found.1)
}

/// The lines of a table, or `None` for a table that has something else.
fn lines(rest: &str, columns: &[(&str, Column)], rows: &[Json]) -> Option<String> {
    let mut rows: Vec<&Json> = rows.iter().collect();
    if rest == CONTENT_PROFILES {
        rows.sort_by_key(|row| {
            let order = link_or_text(&row["headerOrder"]);
            order
                .and_then(|order| order.parse().ok())
                .unwrap_or(u32::MAX)
        });
    }
    let line = |row: &Json| -> Option<String> {
        let cells = columns.iter().map(|(name, column)| {
            let short = name.trim_end_matches("Reference");
            let value = row.get(*name).or_else(|| row.get(short));
            match (value, column) {
                (Some(url), Column::Url) => Some(waf::cell(&url_name(url)?)),
                (_, Column::Device(EVASIONS | HTTP_PROTOCOLS)) => {
                    Some(waf::cell(row["description"].as_str()?))
                }
                (None, Column::Device(_)) => Some(waf::cell(row["name"].as_str()?)),
                (_, Column::Limit) => {
                    let mut limits = LIMITS
                        .iter()
                        .filter_map(|(_, name)| Some((name, row.get(*name)?)));
                    let limit = limits.next().map(|(name, value)| format!("{name}={value}"));
                    Some(limit.unwrap_or_else(|| waf::cell("")))
                }
                (Some(value), _) => Some(waf::cell(&link_or_text(value)?)),
                (None, Column::Profile) => Some(waf::cell("")),
                (None, _) => None,
            }
        });
        Some(cells.collect::<Option<Vec<_>>>()?.join(" "))
    };
    let all: Option<Vec<String>> = rows.into_iter().map(line).collect();
    Some(all?.join("\n"))
}

/// The collection of the profiles of a type of content.
fn profiles_of(content: &str) -> Option<&'static str> {
    match content {
        "gwt" => Some("gwt-profiles"),
        "graphql" => Some("graphql-profiles"),
        "json" => Some("json-profiles"),
        "xml" => Some("xml-profiles"),
        _ => None,
    }
}

/// The placeholder of the link to a part of the policy by its name.
fn part_link(segment: &str, name: &str) -> Json {
    json!({"link": format!("{{part:{segment}:{}}}", encode(name))})
}

/// The placeholder of the link to an entity of the device by its name.
fn device_link(route: &str, name: &str) -> Json {
    json!({"link": format!("{LINK}{route}:{}}}", encode(name))})
}

/// The JSON of the lines of a table.
fn rows(
    field: &Field,
    columns: &[(&str, Column)],
    key: &ObjectRef,
    text: &str,
) -> Result<Json, Problem> {
    let refuse = |what: String| {
        Problem::new(
            Class::Invalid,
            "bigip.units.field",
            format!("{}: {what}", field.name),
        )
        .target(key.to_string())
    };
    let names = columns
        .iter()
        .map(|(name, _)| if name.is_empty() { "limit" } else { name });
    let names: Vec<_> = names.collect();
    let mut all = Vec::new();
    for line in text.lines() {
        let cells: Vec<String> = line
            .split(' ')
            .map(|cell| {
                if cell == "-" {
                    String::new()
                } else {
                    decode(cell)
                }
            })
            .collect();
        if cells.len() != columns.len() {
            let names = names.join(" ");
            return Err(refuse(format!("a line has {names}, not {line:?}")));
        }
        let mut row = json!({});
        for ((name, column), cell) in columns.iter().zip(&cells) {
            let not = |what: &str| refuse(format!("{name} is {what}, not {cell:?}"));
            row[*name] = match column {
                Column::Text => json!(cell),
                Column::Flag => json!(cell.parse::<bool>().map_err(|_| not("true or false"))?),
                Column::Number => json!(cell.parse::<u32>().map_err(|_| not("a number"))?),
                Column::Part(segment) => part_link(segment, cell),
                Column::Url => part_link("urls", cell),
                Column::Device(route) => device_link(route, cell),
                Column::Limit => {
                    let of = LIMITS.iter().find(|(check, _)| *check == cells[0]);
                    let Some((check, name)) = of else {
                        if cell.is_empty() {
                            continue;
                        }
                        return Err(refuse(format!("{:?} has no limit, so give -", cells[0])));
                    };
                    let value = cell
                        .strip_prefix(name)
                        .and_then(|cell| cell.strip_prefix('='));
                    let Some(value) = value.and_then(|value| value.parse::<u32>().ok()) else {
                        return Err(refuse(format!(
                            "{check:?} needs its limit, such as {name}=10, not {:?}: without it, BIG-IP sets the default",
                            waf::cell(cell)
                        )));
                    };
                    row[*name] = json!(value);
                    continue;
                }
                Column::Profile => match (profiles_of(&cells[2]), cell.as_str()) {
                    (None, "") => continue,
                    (Some(segment), name) if !name.is_empty() => part_link(segment, name),
                    (Some(_), _) => return Err(not("the name of a profile")),
                    (None, _) => return Err(not("- for this type")),
                },
            };
        }
        all.push(row);
    }
    if &*field.rest == CONTENT_PROFILES {
        let is_default = |row: &Json| row["headerName"] == "*" && row["headerValue"] == "*";
        // The service answers 401 to a list without it.
        if all.iter().position(is_default) != all.len().checked_sub(1) || all.is_empty() {
            return Err(refuse(
                "the last line, and only that one, is the default for the header * with the value *"
                    .into(),
            ));
        }
        let last = all.len() - 1;
        for (at, row) in all.iter_mut().enumerate() {
            row["headerOrder"] = if at == last {
                json!("default")
            } else {
                json!((at + 1).to_string())
            };
        }
    }
    Ok(Json::Array(all))
}

/// Puts the text of the model in place of each text and each list. The WAF
/// service keeps a backslash as it is, so a text has no escapes. A list
/// with an item that no line can hold stays as it is, and reads as opaque.
fn plain_texts(kind: &Kind, reply: &mut Json) {
    let known = crate::schema().get(kind);
    let fields = known.into_iter().flat_map(|known| &known.fields);
    for field in fields.filter(|field| field.form == Form::Text) {
        let text = match reply.get(&*field.rest) {
            Some(Json::String(text)) if HEADERS.contains(&&*field.rest) => {
                Some(text.replace("\r\n", "\n"))
            }
            Some(Json::String(text)) => Some(text.clone()),
            Some(Json::Array(items)) if table_of(field).is_some() => {
                table_of(field).and_then(|columns| lines(&field.rest, columns, items))
            }
            Some(value @ Json::Object(_))
                if NAMED
                    .iter()
                    .chain(&DEVICE)
                    .any(|(rest, _)| *rest == &*field.rest) =>
            {
                link_or_text(value)
            }
            Some(Json::Array(items)) => items
                .iter()
                .map(|item| link_or_text(item).filter(|t| !t.is_empty() && !t.contains('\n')))
                .collect::<Option<Vec<_>>>()
                .map(|items| items.join("\n")),
            _ => None,
        };
        if let Some(text) = text {
            // The reader of the reply takes the escapes away again.
            reply[&*field.rest] = json!(bigip_object::escape(&text));
        }
    }
}

/// The JSON of a text or a list.
fn plain_value(field: &Field, key: &ObjectRef, text: &str) -> Result<Json, Problem> {
    if let Some(columns) = table_of(field) {
        return rows(field, columns, key, text);
    }
    if let Some((_, segment)) = NAMED.iter().find(|(rest, _)| *rest == &*field.rest) {
        return Ok(part_link(segment, text));
    }
    if let Some((_, route)) = DEVICE.iter().find(|(rest, _)| *rest == &*field.rest) {
        return Ok(device_link(route, text));
    }
    if let Some((_, route)) = REFERENCES.iter().find(|(rest, _)| *rest == &*field.rest) {
        return Ok(text.lines().map(|name| device_link(route, name)).collect());
    }
    if HEADERS.contains(&&*field.rest) {
        return Ok(json!(text.replace("\r\n", "\n").replace('\n', "\r\n")));
    }
    let Some(numbers) = list_of(field) else {
        return Ok(json!(text));
    };
    let refuse = |line: &str| {
        let what = if numbers { "a number" } else { "a value" };
        Problem::new(
            Class::Invalid,
            "bigip.units.field",
            format!("{} needs {what} on each line, not {line:?}", field.name),
        )
        .target(key.to_string())
    };
    let items = text.lines().map(|line| match line.parse::<u32>() {
        Ok(number) if numbers => Ok(json!(number)),
        _ if numbers || line.trim().is_empty() => Err(refuse(line)),
        _ => Ok(json!(line)),
    });
    items.collect::<Result<_, _>>().map(Json::Array)
}

/// True when a setting that the reply does not give has no value, because a
/// setting that it depends on has another value.
fn is_switched_off(known: &KindSchema, field: &Field, reply: &Json) -> bool {
    let now = |name: &str| {
        let switch = known.get(name)?;
        let text = link_or_text(reply.get(&*switch.rest)?)?;
        Some(switch.form.read(&text))
    };
    waf::off(&known.kind, &field.name, now, false).is_some()
}

/// Refuses a value for a setting whose resource is off after the change. Gives
/// the operations without each clear of such a setting, because the switch
/// clears it.
///
/// # Errors
/// `invalid` for a value that the device would drop.
fn under_switches<'o>(
    baseline: Option<&Observation>,
    ops: &[&'o Operation],
) -> Result<Vec<&'o Operation>, Problem> {
    let mut out = Vec::new();
    for op in ops {
        let kind = &op.target.kind;
        let known = crate::schema().get(kind);
        let default = |name: &str| {
            let field = known?.get(name)?;
            Some(field.form.read(field.omitted.as_deref()?))
        };
        let refuse = |name: &str, switch: &waf::Switch| {
            let (on, values) = (switch.field, switch.values());
            Problem::new(
                Class::Invalid,
                "bigip.units.field",
                format!("BIG-IP keeps {name} only while {on} is {values}: set {on} in the same transaction"),
            )
            .target(op.target.to_string())
        };
        if let (Change::Create(fields), None) = (&op.change, &op.field) {
            let now = |name: &str| fields.get(name).cloned().or_else(|| default(name));
            for name in fields.keys() {
                if let Some(switch) = waf::off(kind, name, now, true) {
                    return Err(refuse(name, &switch));
                }
            }
            check_access_profile(&op.target, now)?;
        }
        let Some(field) = op.field.as_deref() else {
            out.push(*op);
            continue;
        };
        let object = baseline.and_then(|policy| object_of(policy, &op.target));
        let now = |name: &str| {
            let planned = ops
                .iter()
                .find(|other| other.target == op.target && other.field.as_deref() == Some(name));
            match planned.map(|other| &other.change) {
                Some(Change::Set(value)) => Some(value.clone()),
                Some(_) => default(name),
                None => object?.field(name).value().cloned(),
            }
        };
        match (waf::off(kind, field, now, true), &op.change) {
            (None, _) => {
                if matches!(field, "location-in" | "location-name" | "key-files") {
                    check_access_profile(&op.target, now)?;
                }
                out.push(*op);
            }
            (Some(_), Change::Clear) => {}
            (Some(switch), _) => return Err(refuse(field, &switch)),
        }
    }
    Ok(out)
}

/// Refuses a location and the key files of an access profile that the service
/// refuses (lab reads of 21.1.0.4).
fn check_access_profile(
    target: &ObjectRef,
    now: impl Fn(&str) -> Option<Value>,
) -> Result<(), Problem> {
    if target.kind.path().as_str() != "asm/policy/access-profile" {
        return Ok(());
    }
    let refuse = |what: String| {
        Err(Problem::new(Class::Invalid, "bigip.units.field", what).target(target.to_string()))
    };
    let text = |name: &str| match now(name) {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    };
    match (text("location-in").as_deref(), text("location-name")) {
        (Some("header"), Some(name)) if *name != *"authorization" => {
            return refuse(format!(
                "location-name is authorization while location-in is header, not {name:?}"
            ));
        }
        (Some(place), _) if !matches!(place, "header" | "query") => {
            return refuse(format!("location-in is header or query, not {place:?}"));
        }
        _ => {}
    }
    for line in text("key-files").as_deref().unwrap_or_default().lines() {
        // The table refuses a line of another form.
        let Some((file, contents)) = line.split_once(' ') else {
            continue;
        };
        if let Err(what) = check_keys(&decode(contents)) {
            return refuse(format!("key-files: {}: {what}", decode(file)));
        }
    }
    Ok(())
}

/// Refuses a key file with a key that the service does not take. The message
/// has no part of a key.
fn check_keys(contents: &str) -> Result<(), &'static str> {
    let file: Json = serde_json::from_str(contents).map_err(|_| "the content is not JSON")?;
    let keys = file["keys"].as_array().filter(|keys| !keys.is_empty());
    for key in keys.ok_or("the content has no list of keys")? {
        if key["kty"] != "RSA" {
            return Err("the kty of each key must be RSA");
        }
        if key["x5c"].as_array().is_none_or(Vec::is_empty) {
            return Err("each key needs its certificate chain, x5c");
        }
        if key.get("alg").is_some_and(|alg| alg != "RS256") {
            return Err("the alg of a key must be RS256");
        }
    }
    Ok(())
}

/// The policy or one of its parts.
fn object_of<'b>(policy: &'b Observation, key: &ObjectRef) -> Option<&'b Observation> {
    if policy.key == *key {
        return Some(policy);
    }
    policy.parts.values().find(|part| part.key == *key)
}

/// Puts each value of a settings resource in the policy, under the name of
/// the resource and its own. A group of values that the catalogue knows, such as
/// `autoApply`, gives each of its values.
fn add_settings(kind: &Kind, policy: &mut Json, resource: &str, values: &Json) {
    add_values(kind, policy, &format!("{resource}/"), values);
}

fn add_values(kind: &Kind, all: &mut Json, prefix: &str, values: &Json) {
    let known = crate::schema().get(kind);
    for (name, value) in values.as_object().into_iter().flatten() {
        let path = format!("{prefix}{name}");
        let group = format!("{path}/");
        let mut fields = known.into_iter().flat_map(|known| &known.fields);
        if value.is_object() && fields.any(|field| field.rest.starts_with(&group)) {
            add_values(kind, all, &group, value);
        } else if !(prefix.ends_with('/') && matches!(name.as_str(), "kind" | "selfLink")) {
            all[path] = value.clone();
        }
    }
}

/// Puts a value in a body, by a REST name such as `autoApply/frequency`. The
/// device keeps the other values of the group (LAB-91).
fn put(body: &mut Json, name: &str, value: Json) {
    match name.split_once('/') {
        Some((group, name)) => put(&mut body[group], name, value),
        None => body[name] = value,
    }
}

/// What the catalogue knows of the route of a part kind: its last word, such as
/// `urls`, and the key fields with their REST names.
#[derive(Default)]
struct Route {
    segment: Option<String>,
    keys: Vec<(Box<str>, Box<str>)>,
}

/// Every entry of a reply asks for it, so it is made one time.
fn route_of(kind: &Kind) -> &'static Route {
    static ROUTES: LazyLock<BTreeMap<String, Route>> = LazyLock::new(|| {
        let policy = crate::schema().get(&Kind::new("asm/policy"));
        let fields = policy.into_iter().flat_map(|known| &known.fields);
        let parts = fields.filter_map(|field| match &field.form {
            Form::Parts(part) => Some(part),
            _ => None,
        });
        parts
            .cloned()
            .chain(entities::KINDS.map(Kind::new))
            .map(|part| (part.path().clone(), read_route(&part)))
            .collect()
    });
    static NONE: Route = Route {
        segment: None,
        keys: vec![],
    };
    ROUTES.get(&kind.path()).unwrap_or(&NONE)
}

fn read_route(kind: &Kind) -> Route {
    let Some(entry) = crate::catalogue().kind(&kind.path()) else {
        return Route::default();
    };
    let route = entry.rest.as_deref();
    let known = crate::schema().get(kind);
    let rest = |name: &str| {
        let field = known.and_then(|known| known.get(name));
        field.map_or_else(|| name.into(), |field| field.rest.clone())
    };
    Route {
        segment: route.and_then(|route| Some(route.rsplit('/').next()?.to_owned())),
        keys: entry
            .unique
            .into_iter()
            .map(|name| (name.clone(), rest(&name)))
            .collect(),
    }
}

/// The last word of the route of a part kind, such as `urls`.
fn segment(kind: &Kind) -> Option<String> {
    route_of(kind).segment.clone()
}

/// The key fields of a part kind, with their REST names.
fn key_fields(kind: &Kind) -> &'static [(Box<str>, Box<str>)] {
    &route_of(kind).keys
}

/// What is between the key values in the name of a part.
fn separator(kind: &Kind) -> char {
    match kind.path().as_str() {
        "asm/policy/ip-exception" => '/',
        FLOW | FLOW_PARAMETER | "asm/policy/url-parameter" => ' ',
        _ => ':',
    }
}

/// The name of a part from its key fields: one value, or the values joined
/// by `:`, such as `http:/login`. Between spaces, each value but the last has the
/// form of a cell of a table.
fn part_name(kind: &Kind, item: &Json) -> Option<String> {
    let values: Option<Vec<String>> = key_fields(kind)
        .iter()
        .map(|(_, rest)| link_or_text(&item[&**rest]))
        .collect();
    let mut values = values?;
    let separator = separator(kind);
    if separator == ' '
        && let Some((_, first)) = values.split_last_mut()
    {
        for value in first.iter_mut().filter(|value| *value != "-") {
            *value = waf::cell(value);
        }
    }
    (!values.is_empty()).then(|| values.join(&separator.to_string()))
}

/// The key values of a part name, in the order of the key fields.
fn key_values(kind: &Kind, name: &str) -> Vec<(Box<str>, String)> {
    let fields = key_fields(kind);
    let count = fields.len().max(1);
    let separator = separator(kind);
    let values: Vec<&str> = name.splitn(count, separator).collect();
    let last = values.len() - 1;
    let values = values.into_iter().enumerate().map(|(at, value)| {
        if separator == ' ' && at < last {
            decode(value)
        } else {
            value.to_owned()
        }
    });
    fields
        .iter()
        .zip(values)
        .map(|((_, rest), value)| (rest.clone(), value))
        .collect()
}

/// A value as text: a reference gives the name of its target.
fn link_or_text(value: &Json) -> Option<String> {
    match value {
        Json::String(text) => Some(text.clone()),
        Json::Object(fields) => fields
            .get("fullPath")
            .or_else(|| fields.get("name"))
            .or_else(|| fields.get(TECHNOLOGY_NAME))
            .and_then(Json::as_str)
            .map(str::to_owned),
        Json::Bool(_) | Json::Number(_) => Some(value.to_string()),
        _ => None,
    }
}

/// Puts the name of the target in place of each reference of a link field,
/// so that the REST reader reads it as a link.
fn plain_links(kind: &Kind, item: &mut Json) {
    let Some(known) = crate::schema().get(kind) else {
        return;
    };
    for field in &known.fields {
        if matches!(field.form, Form::Link(_))
            && let Some(value) = item.get(&*field.rest)
            && value.is_object()
            && let Some(name) = link_or_text(value)
        {
            item[&*field.rest] = json!(name);
        }
    }
}

fn unreadable(message: String) -> Problem {
    Problem::new(Class::Invalid, "bigip.waf.reply", message).operation("adaptor.load")
}

/// The page of each kind of part, in order. `None` for a kind that the build does
/// not have.
type Pages = Vec<Option<Json>>;

impl<X: HttpExchange> AsmCodec<X> {
    /// A codec over a carrier of the `/mgmt/tm/asm` routes, such as asm over
    /// shell.
    pub fn new(carrier: X) -> Self {
        Self::over(Arc::new(
            RestDriver::new(carrier).with_classifier(crate::classify),
        ))
    }

    /// A codec over the REST driver of a session.
    #[must_use]
    pub fn over(driver: Arc<RestDriver<X>>) -> Self {
        Self { driver }
    }

    /// The driver.
    #[must_use]
    pub fn driver(&self) -> &RestDriver<X> {
        &self.driver
    }

    /// The identifier that the service gave the policy with the full path,
    /// or `None` when there is no such policy.
    ///
    /// # Errors
    /// The problem of the driver.
    pub fn policy_id(&self, call: &Call, full_path: &str) -> Result<Option<String>, Problem> {
        let filter = format!("fullPath eq '{full_path}'");
        let mut reply = self.driver.get(
            call,
            &format!(
                "{POLICIES}?%24filter={}&%24select=id,fullPath",
                encode(&filter)
            ),
        )?;
        Ok(page_items(&mut reply, POLICIES)?
            .iter()
            .find(|item| item["fullPath"] == full_path)
            .and_then(|item| item["id"].as_str())
            .map(str::to_owned))
    }

    /// The flows of a policy, which give the parameters of a flow their names.
    fn flows_of(
        &self,
        call: &Call,
        base: &str,
        paths: &[String],
        pages: &[Option<Json>],
    ) -> Result<Vec<Json>, Problem> {
        let path = format!("{base}/flows");
        let page = paths
            .iter()
            .position(|of| of.split('?').next() == Some(&path))
            .and_then(|at| pages.get(at)?.as_ref()?["items"].as_array());
        match page {
            Some(flows) if flows.len() >= PAGE => self.driver.collection(call, &path),
            flows => Ok(flows.cloned().unwrap_or_default()),
        }
    }

    /// Reads one policy with its parts into the batch, or records it absent.
    ///
    /// # Errors
    /// The problem of the driver, or `invalid` for a reply that does not fit.
    pub fn read_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        if entities::is_entity(&key.kind) {
            return self.read_entity(call, key, batch);
        }
        // A part is read with its policy.
        if let Some(owner) = key.parent.as_deref() {
            if !batch.inputs.iter().any(|n| {
                n.input.kind == owner.kind && n.input.name.as_deref() == owner.name.as_deref()
            }) && !batch.absent.contains(owner)
            {
                return self.read_into(call, owner, batch);
            }
            return Ok(());
        }
        let name = key.name.as_deref().unwrap_or_default();
        let Some(id) = self.policy_id(call, name)? else {
            batch.absent.push(key.clone());
            return Ok(());
        };
        let base = format!("{POLICIES}/{id}");
        let parts = parts_fields(&key.kind);
        let mut paths = vec![base.clone()];
        paths.extend(
            parts
                .iter()
                .map(|p| format!("{base}/{}?%24top={PAGE}", p.segment)),
        );
        let Some((mut reply, pages)) = self.policy_of(call, &paths)? else {
            batch.absent.push(key.clone());
            return Ok(());
        };
        if let Some(fields) = reply.as_object_mut() {
            fields.remove("id");
        }
        for (resource, values) in self.settings_of(call, &key.kind, &base)? {
            add_settings(&key.kind, &mut reply, resource, &values);
        }
        plain_links(&key.kind, &mut reply);
        plain_texts(&key.kind, &mut reply);
        let mut missing = Vec::new();
        let flows = self.flows_of(call, &base, &paths[1..], &pages[..])?;
        for (part, page) in parts.iter().zip(pages) {
            let Some(mut page) = page else {
                missing.push(&part.field);
                continue;
            };
            let mut items = page_items(&mut page, &format!("{base}/{}", part.segment))?;
            if items.len() >= PAGE {
                items = self
                    .driver
                    .collection(call, &format!("{base}/{}", part.segment))?;
            }
            let mut named = Vec::with_capacity(items.len());
            for mut item in items.into_iter().filter(|item| is_of(&part.kind, item)) {
                add_flow(&part.kind, &mut item, &flows);
                // The identifier of the service is no field of the model.
                if let Some(fields) = item.as_object_mut() {
                    fields.remove("id");
                }
                let name = plain_part(&part.kind, &mut item).ok_or_else(|| {
                    unreadable(format!("a part of {} in {key} has no key", part.field))
                })?;
                item["fullPath"] = json!(name);
                named.push(item);
            }
            reply[format!("{}Reference", part.rest)] = json!({"items": named});
        }
        let unapplied = match reply["isModified"].as_bool() {
            Some(true) => Unapplied::Yes,
            Some(false) => Unapplied::No,
            None => Unapplied::Unknown,
        };
        batch.activations.insert(
            key.clone(),
            Activation {
                owner: key.clone(),
                stored: None,
                active: None,
                unapplied,
                applier: Applier::Both,
                source: "waf".into(),
            },
        );
        let mut input = crate::codec::rest::read_object(&key.kind, &reply, crate::schema())
            .map_err(|error| unreadable(error.to_string()))?;
        for field in missing {
            input.not_given.insert(field.as_ref().into());
        }
        // The service gives each setting, also at its default. One that it
        // does not give is not known to this build or this account.
        let known = crate::schema().get(&key.kind);
        for field in known.into_iter().flat_map(|known| &known.fields) {
            if field.rest.contains('/')
                && reply.get(&*field.rest).is_none()
                && !known.is_some_and(|known| is_switched_off(known, field, &reply))
            {
                input.not_given.insert(field.name.as_ref().into());
            }
        }
        batch.inputs.push(Native {
            input,
            revision: None,
        });
        Ok(())
    }

    /// The policy at the first path, and the page of parts at each other path.
    /// `None` when the policy is not there.
    fn policy_of(&self, call: &Call, paths: &[String]) -> Result<Option<(Json, Pages)>, Problem> {
        match self.driver.get_all(call, paths) {
            Ok(mut replies) => {
                let pages = replies.split_off(1);
                let policy = replies.pop().unwrap_or_default();
                return Ok(Some((policy, pages.into_iter().map(Some).collect())));
            }
            Err(problem) if problem.class == Class::NotFound => {}
            Err(problem) => return Err(problem),
        }
        // The answer does not say which of the paths the service did not find.
        let mut found = paths.iter().map(|path| match self.driver.get(call, path) {
            Ok(reply) => Ok(Ok(reply)),
            Err(problem) if problem.class == Class::NotFound => Ok(Err(problem)),
            Err(problem) => Err(problem),
        });
        match found.next().transpose()? {
            Some(Ok(policy)) => {
                let pages = found.map(|page| page.map(Result::ok));
                Ok(Some((policy, pages.collect::<Result<_, _>>()?)))
            }
            Some(Err(problem)) if !is_absent(&problem) => Err(problem),
            _ => Ok(None),
        }
    }

    /// The settings resources of a policy. One that the build does not have
    /// is left out.
    fn settings_of(
        &self,
        call: &Call,
        kind: &Kind,
        base: &str,
    ) -> Result<Vec<(&'static str, Json)>, Problem> {
        let names = settings(kind);
        let paths: Vec<String> = names.iter().map(|name| format!("{base}/{name}")).collect();
        match self.driver.get_all(call, &paths) {
            Ok(replies) => return Ok(names.into_iter().zip(replies).collect()),
            Err(problem) if problem.class == Class::NotFound => {}
            Err(problem) => return Err(problem),
        }
        let mut found = Vec::new();
        for (name, path) in names.into_iter().zip(&paths) {
            match self.driver.get(call, path) {
                Ok(reply) => found.push((name, reply)),
                Err(problem) if problem.class == Class::NotFound => {}
                Err(problem) => return Err(problem),
            }
        }
        Ok(found)
    }

    /// Reads every object of a kind into the batch: the policies, the signatures or
    /// the signature sets. A policy is read with its parts, so a kind of part gives
    /// nothing.
    ///
    /// # Errors
    /// As [`Self::read_into`].
    pub fn read_all(&self, call: &Call, kind: &Kind, batch: &mut Batch) -> Result<(), Problem> {
        if entities::is_entity(kind) {
            return self.read_entities(call, kind, batch);
        }
        if kind.as_str() != "asm policy" {
            return Ok(());
        }
        let policies = self
            .driver
            .collection(call, &format!("{POLICIES}?%24select=fullPath"))?;
        for policy in policies {
            if let Some(name) = policy["fullPath"].as_str() {
                self.read_into(call, &ObjectRef::new(kind.clone(), name), batch)?;
            }
        }
        Ok(())
    }
}

/// The steps of the operations on one policy, with placeholders.
///
/// # Errors
/// `unsupported` for a change that the WAF routes do not carry.
fn steps(
    owner: &ObjectRef,
    baseline: Option<&Observation>,
    ops: &[&Operation],
) -> Result<Vec<Step>, Problem> {
    let mut steps: Vec<Step> = Vec::new();
    let mut patches: Vec<(String, Json)> = Vec::new();
    let add_patch = |patches: &mut Vec<(String, Json)>, path: String, name: &str, value: Json| {
        let at = patches
            .iter()
            .position(|(p, _)| *p == path)
            .unwrap_or_else(|| {
                patches.push((path, json!({})));
                patches.len() - 1
            });
        put(&mut patches[at].1, name, value);
    };
    for op in in_order(ops) {
        let target = &op.target;
        check_part(op)?;
        check_categories(op, baseline)?;
        let path = match target.parent.as_deref() {
            None => POLICY.to_owned(),
            Some(parent) if parent == owner => part_path(owner, target)?,
            Some(_) => {
                return Err(unsupported(
                    target,
                    "a part of a part is not written yet".into(),
                ));
            }
        };
        match (&op.change, op.field.as_deref()) {
            (Change::Create(fields), None) if target.parent.is_some() => {
                let mut body = json!({});
                for (name, value) in fields {
                    let rest = rest_name(&target.kind, name);
                    let value =
                        waf_change(&target.kind, target, name, &Change::Set(value.clone()))?;
                    put(&mut body, &rest, value);
                }
                add_keys(target, &mut body);
                let collection = path
                    .rsplit_once('/')
                    .map_or(path.clone(), |(c, _)| c.to_owned());
                steps.push(rest_step("POST", collection, body));
            }
            (Change::Delete, None) if target.parent.is_some() => {
                steps.push(rest_step("DELETE", path, Json::Null));
            }
            (change, Some(field)) => {
                let value = waf_change(&target.kind, target, field, change)?;
                let rest = rest_name(&target.kind, field);
                match rest.split_once('/') {
                    Some((resource, name)) if target.parent.is_none() => {
                        add_patch(&mut patches, format!("{path}/{resource}"), name, value);
                    }
                    _ => add_patch(&mut patches, path, &rest, value),
                }
            }
            _ => {
                return Err(unsupported(
                    target,
                    "a WAF policy is made and deleted through its own request, which this codec does not send yet".into(),
                ));
            }
        }
    }
    for (path, mut body) in patches {
        // The switch to on gives each category its first values, so theirs follow.
        let (_, name) = CATEGORIES.split_once('/').unwrap_or_default();
        let categories = (body.get("enabled") == Some(&json!(true)))
            .then(|| body.as_object_mut()?.remove(name))
            .flatten();
        steps.push(rest_step("PATCH", path.clone(), body));
        if let Some(categories) = categories {
            steps.push(rest_step("PATCH", path, json!({name: categories})));
        }
    }
    check_links(ops, &steps)?;
    Ok(steps)
}

/// Refuses a link to a part that the same change makes. The service gives a part
/// its identifier only when the task runs.
fn check_links(ops: &[&Operation], steps: &[Step]) -> Result<(), Problem> {
    let bodies = steps.iter().filter_map(|step| match step {
        Step::Rest { body, .. } => Some(body.to_string()),
        _ => None,
    });
    let bodies: String = bodies.collect();
    let made = ops
        .iter()
        .filter(|op| matches!(op.change, Change::Create(_)));
    for part in made.map(|op| &op.target) {
        let word = word(&part.kind).unwrap_or_default();
        let link = part_link(&word, part.name.as_deref().unwrap_or_default());
        if bodies.contains(&link.to_string()) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.units.field",
                format!(
                    "make {part} first, in its own transaction: another part of this one names it"
                ),
            )
            .target(part.to_string()));
        }
    }
    Ok(())
}

/// The operations with each delete of a URL after the other deletes. The service
/// deletes a login page with its URL, and then does not find it.
fn in_order<'o>(ops: &[&'o Operation]) -> Vec<&'o Operation> {
    let is_delete = |op: &&Operation| op.field.is_none() && matches!(op.change, Change::Delete);
    let mut deletes: Vec<&Operation> = ops.iter().copied().filter(is_delete).collect();
    // The parameters of a flow go before the flow, and the flow before its URLs.
    deletes.sort_by_key(|op| match op.target.kind.path().as_str() {
        "asm/policy/url" => 2,
        FLOW => 1,
        _ => 0,
    });
    let mut deletes = deletes.into_iter();
    ops.iter()
        .map(|op| {
            if is_delete(op) {
                deletes.next().unwrap_or(op)
            } else {
                op
            }
        })
        .collect()
}

/// Puts the key of a new part in its body, over the fields.
fn add_keys(target: &ObjectRef, body: &mut Json) {
    let name = target.name.as_deref().unwrap_or_default();
    if let Some(level) = level_of(&target.kind) {
        body["level"] = json!(level);
    }
    if target.kind.path() == FLOW_PARAMETER
        && let Some((flow, name)) = name
            .match_indices(' ')
            .nth(2)
            .map(|(at, _)| (&name[..at], &name[at + 1..]))
    {
        body["flowReference"] = part_link("flows", flow);
        body["name"] = json!(name);
        return;
    }
    for (rest, value) in key_values(&target.kind, name) {
        body[&*rest] = match (&*rest, link_target(&target.kind, &rest)) {
            (FLOW_FROM, _) if value == "-" => {
                body["isEntryPoint"] = json!(true);
                continue;
            }
            (URL_KEY | FLOW_FROM | FLOW_TO, _) => part_link("urls", &value),
            (_, Some(route)) => device_link(&route, &value),
            (_, None) => json!(value),
        };
    }
}

/// Refuses a list of categories without a category that the device has. The
/// service would keep that one as it is.
fn check_categories(op: &Operation, baseline: Option<&Observation>) -> Result<(), Problem> {
    let Some(name) = op.field.as_deref() else {
        return Ok(());
    };
    if rest_name(&op.target.kind, name) != CATEGORIES {
        return Ok(());
    }
    let text = |value: &Value| match value {
        Value::Text(text) => text.to_string(),
        _ => String::new(),
    };
    let after = match &op.change {
        Change::Set(value) => text(value),
        _ => String::new(),
    };
    let before = baseline.and_then(|policy| policy.field(name).value().map(text));
    let first = |line: &str| line.split(' ').next().unwrap_or_default().to_owned();
    let after: Vec<String> = after.lines().map(first).collect();
    let before = before.unwrap_or_default();
    match before.lines().map(first).find(|line| !after.contains(line)) {
        None => Ok(()),
        Some(line) => Err(Problem::new(
            Class::Invalid,
            "bigip.units.field",
            format!(
                "{name} has no line for {line}, which BIG-IP keeps as it is: give each category"
            ),
        )
        .target(op.target.to_string())),
    }
}

/// Refuses a create or a delete of a part that the service would not do.
fn check_part(op: &Operation) -> Result<(), Problem> {
    let target = &op.target;
    let name = target.name.as_deref().unwrap_or_default();
    match (target.kind.path().as_str(), &op.change) {
        ("asm/policy/brute-force", Change::Create(_) | Change::Delete)
            if name == DEFAULT_PROTECTION =>
        {
            Err(unsupported(
                target,
                "the WAF service makes the default protection, so a change can only set its fields"
                    .into(),
            ))
        }
        ("asm/policy/response-page" | "asm/policy/section", Change::Create(_) | Change::Delete) => {
            Err(unsupported(
                target,
                "the WAF service makes these parts, so a change can only set their fields".into(),
            ))
        }
        // The service answers 200 for another entry, and changes nothing.
        ("asm/policy/brute-force", change)
            if name != DEFAULT_PROTECTION && sets(op, change, "for-all-login-pages") =>
        {
            Err(unsupported(
                target,
                "only the default protection has for-all-login-pages".into(),
            ))
        }
        ("asm/policy/ip-exception", Change::Create(_)) if !is_network(name) => Err(Problem::new(
            Class::Invalid,
            "bigip.units.field",
            format!(
                "{target} needs an address and a mask in their shortest form, such as 192.0.2.0/255.255.255.0"
            ),
        )
        .target(target.to_string())),
        // The service takes any text as the code of a country.
        ("asm/policy/disallowed-geolocation", Change::Create(_)) if !is_country(name) => {
            Err(Problem::new(
                Class::Invalid,
                "bigip.units.field",
                format!("{target} needs the ISO code of a country, such as NZ"),
            )
            .target(target.to_string()))
        }
        _ => Ok(()),
    }
}

/// Whether an operation gives a flag the value true.
fn sets(op: &Operation, change: &Change, name: &str) -> bool {
    let value = match change {
        Change::Create(fields) => fields.get(name),
        Change::Set(value) if op.field.as_deref() == Some(name) => Some(value),
        _ => None,
    };
    value == Some(&Value::Flag(true))
}

/// Whether text is an address and a mask of one family, as the service gives them.
fn is_network(text: &str) -> bool {
    let read = |text: &str| -> Option<std::net::IpAddr> {
        let address: std::net::IpAddr = text.parse().ok()?;
        (address.to_string() == text).then_some(address)
    };
    let parts = text.split_once('/');
    parts
        .and_then(|(address, mask)| Some((read(address)?, read(mask)?)))
        .is_some_and(|(address, mask)| address.is_ipv4() == mask.is_ipv4())
}

/// Whether text has the form of the code of a country: two characters, as in
/// `NZ` and `A1`, or `N/A` for an address of no known country.
fn is_country(code: &str) -> bool {
    match code.as_bytes() {
        b"N/A" => true,
        [first, second] => {
            first.is_ascii_uppercase() && (second.is_ascii_uppercase() || second.is_ascii_digit())
        }
        _ => false,
    }
}

/// Puts the flow of a parameter in it. The service gives only the end of a flow
/// with the parameter, so the flow comes from its own route.
fn add_flow(kind: &Kind, item: &mut Json, flows: &[Json]) {
    if kind.path() != FLOW_PARAMETER {
        return;
    }
    let flow = item
        .as_object_mut()
        .and_then(|item| item.remove("flowReference"));
    let flow = flow.unwrap_or_default();
    let link = flow["link"].as_str().unwrap_or_default();
    let id = link
        .split('?')
        .next()
        .and_then(|link| link.rsplit('/').next());
    if let Some(flow) = flows.iter().find(|flow| flow["id"].as_str() == id) {
        for name in [FLOW_FROM, FLOW_TO, "method"] {
            item[name] = flow[name].clone();
        }
    }
}

/// The JSON of a change of a field. The service checks the type of each value,
/// so the default of a flag is a flag, not its word.
fn waf_change(kind: &Kind, key: &ObjectRef, name: &str, change: &Change) -> Result<Json, Problem> {
    let known = crate::schema().get(kind).and_then(|k| k.get(name));
    if let (Some(field), Change::Set(Value::Text(text))) = (known, change)
        && field.form == Form::Text
    {
        return plain_value(field, key, text);
    }
    if let (Some(field), Change::Clear) = (known, change)
        && field.omitted.is_none()
    {
        let mut references = NAMED.iter().chain(&DEVICE);
        if references.any(|(rest, _)| *rest == &*field.rest) {
            let message = format!("BIG-IP does not clear {name} of {key}: give it another value");
            return Err(unsupported(key, message));
        }
        if list_of(field).is_some() || table_of(field).is_some() {
            return Ok(json!([]));
        }
    }
    let value = crate::codec::rest::rest_change(kind, key, name, change)?;
    Ok(match (known.map(|field| &field.form), value.as_str()) {
        (Some(Form::Flag), Some("true")) => json!(true),
        (Some(Form::Flag), Some("false")) => json!(false),
        _ => value,
    })
}

/// The collection that a link field of the service points to, such as
/// `asm/signature-sets`.
fn link_target(kind: &Kind, rest: &str) -> Option<String> {
    let known = crate::schema().get(kind)?;
    let field = known.fields.iter().find(|field| &*field.rest == rest)?;
    match &field.form {
        Form::Link(kinds) => Some(kinds.first()?.path().clone()),
        _ => None,
    }
}

fn rest_name(kind: &Kind, field: &str) -> String {
    crate::schema()
        .get(kind)
        .and_then(|k| k.get(field))
        .map_or_else(|| field.to_owned(), |f| f.rest.to_string())
}

fn rest_step(method: &str, path: String, body: Json) -> Step {
    Step::Rest {
        method: method.into(),
        path,
        body,
    }
}

/// The placeholder path of a part: `{policy}/urls/{part:urls:http%3A%2Fa}`.
fn part_path(owner: &ObjectRef, part: &ObjectRef) -> Result<String, Problem> {
    let segment = segment(&part.kind)
        .ok_or_else(|| unsupported(part, format!("{} has no WAF route", part.kind)))?;
    let _ = owner;
    let word = word(&part.kind).unwrap_or_else(|| segment.clone());
    Ok(format!(
        "{POLICY}/{segment}/{{part:{word}:{}}}",
        encode(part.name.as_deref().unwrap_or_default())
    ))
}

fn unsupported(key: &ObjectRef, message: String) -> Problem {
    Problem::new(Class::Unsupported, "bigip.units.field", message).target(key.to_string())
}

/// Makes the units of a change to WAF policies: one bulk task for each
/// policy. The apply cycle adds the apply as the last request.
///
/// # Errors
/// `invalid` for an operation on a policy without a baseline, and
/// `unsupported` for a change that the WAF routes do not carry.
pub fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let mut owners: Vec<&ObjectRef> = Vec::new();
    for op in &change.operations {
        if !owners.contains(&op.owner()) {
            owners.push(op.owner());
        }
    }
    let mut out = Vec::new();
    for owner in owners {
        let baseline = change.baselines.iter().find(|o| &o.key == owner);
        let is_entity = entities::is_entity(&owner.kind);
        if !is_entity && !baseline.is_some_and(|o| o.presence == bigip_object::Presence::Present) {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.waf.create",
                format!(
                    "{owner} does not exist: make the policy first, from a template or a document"
                ),
            ));
        }
        let ops: Vec<&Operation> = change
            .operations
            .iter()
            .filter(|op| op.owner() == owner)
            .collect();
        let kept = under_switches(baseline, &ops)?;
        let steps = if is_entity {
            entities::steps(owner, baseline, &kept)?
        } else {
            steps(owner, baseline, &kept)?
        };
        let digest = digest_of(baseline, &steps);
        let footprint = ops
            .iter()
            .map(|op| match &op.field {
                Some(field) => format!("{}.{field}", op.target),
                None => op.target.to_string(),
            })
            .collect();
        out.push(Unit {
            key: owner.clone(),
            route: ROUTE.into(),
            driver: None,
            guarantee: entities::guarantee(&owner.kind),
            baseline: None,
            fence: fence_name(owner, &digest),
            guard: vec![],
            joined: vec![],
            baseline_digest: digest,
            additional_baseline: None,
            steps,
            footprint,
            expect: ops.iter().map(|op| crate::port::expect(op)).collect(),
            needs: needs(owner, &ops),
            operations: ops.into_iter().cloned().collect(),
        });
    }
    Ok(out)
}

/// The capability that each operation needs, by the kind of the policy.
fn needs(owner: &ObjectRef, ops: &[&Operation]) -> Vec<crate::port::Need> {
    let mut needs: Vec<crate::port::Need> = ops
        .iter()
        .map(|op| crate::port::Need {
            kind: owner.kind.path(),
            operation: crate::port::operation_name(op).into(),
            route: ROUTE.into(),
        })
        .collect();
    needs.sort();
    needs.dedup();
    needs
}

fn digest_of(baseline: Option<&Observation>, steps: &[Step]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    if let Some(object) = baseline {
        hash.update(object.key.to_string());
        hash.update(format!("{:?}{:?}", object.fields, object.parts));
    }
    for step in steps {
        hash.update(step.native());
    }
    hex::encode(hash.finalize())
}

/// A unit of a WAF bulk task: the requests for one policy, as REST steps
/// with the path of each entity.
#[must_use]
pub fn bulk_unit(policy: ObjectRef, steps: Vec<Step>) -> Unit {
    let digest = {
        use sha2::{Digest, Sha256};
        let text = steps
            .iter()
            .map(Step::native)
            .collect::<Vec<_>>()
            .join("\n");
        hex::encode(Sha256::digest(text.as_bytes()))
    };
    Unit {
        fence: fence_name(&policy, &digest),
        guard: vec![],
        joined: vec![],
        footprint: vec![policy.to_string()],
        key: policy,
        route: ROUTE.into(),
        driver: None,
        guarantee: Guarantee::Atomic,
        baseline: None,
        baseline_digest: digest,
        additional_baseline: None,
        steps,
        expect: vec![],
        needs: vec![],
        operations: vec![],
    }
}

/// The step that applies the policy, as the last request of its task.
#[must_use]
pub fn apply_step() -> Step {
    rest_step(
        "POST",
        APPLY_PATH.into(),
        json!({"policyReference": {"link": POLICY}}),
    )
}

/// The unit with each value of a create in its after-image. The object can be
/// there because another writer made it.
fn with_values(unit: &Unit) -> Unit {
    let mut unit = unit.clone();
    for op in &unit.operations {
        if let Change::Create(fields) = &op.change {
            unit.expect
                .extend(fields.iter().map(|(name, value)| Expect {
                    target: op.target.clone(),
                    field: Some(name.clone()),
                    expected: Expected::Value(value.clone()),
                }));
        }
    }
    unit
}

fn is_exact(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Committed { readback, .. }
        if readback.drift.is_empty() && readback.clear.is_empty())
}

fn bare() -> Evidence {
    Evidence {
        revision: None,
        digest: None,
        drift: vec![],
        clear: vec![],
        audit: None,
    }
}

impl<X: HttpExchange> AsmCodec<X> {
    /// The steps with the identifiers of the policy and its parts in place
    /// of the placeholders.
    fn resolved(&self, call: &Call, unit: &Unit) -> Result<Vec<Step>, Problem> {
        if entities::is_entity(&unit.key.kind) {
            return self.resolved_entity(call, unit);
        }
        let needs_ids = unit.steps.iter().any(|s| s.native().contains(POLICY));
        if !needs_ids {
            return Ok(unit.steps.clone());
        }
        let name = unit.key.name.as_deref().unwrap_or_default();
        let id = self.policy_id(call, name)?.ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.waf.policy",
                format!("{} does not exist", unit.key),
            )
            .delivered(Delivery::NotSent)
        })?;
        let base = format!("{POLICIES}/{id}");
        let mut ids = std::collections::BTreeMap::<String, String>::new();
        let mut steps = Vec::with_capacity(unit.steps.len());
        for step in &unit.steps {
            let Step::Rest { method, path, body } = step else {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.units.step",
                    "a WAF bulk task carries only REST steps",
                ));
            };
            let mut path = path.replace(POLICY, &base);
            if let Some(start) = path.find("{part:")
                && let Some(end) = path[start..].find('}').map(|e| start + e)
            {
                let marker = path[start..=end].to_owned();
                let id = if let Some(id) = ids.get(&marker) {
                    id.clone()
                } else {
                    let id = self.part_id(call, unit, &base, &marker)?;
                    ids.insert(marker.clone(), id.clone());
                    id
                };
                path = path.replace(&marker, &id);
            }
            let mut body = body.clone();
            self.fill_links(call, unit, &base, &mut body)?;
            steps.push(rest_step(method, path, body));
        }
        Ok(steps)
    }

    fn resolved_entity(&self, call: &Call, unit: &Unit) -> Result<Vec<Step>, Problem> {
        let steps = unit.steps.iter().map(|step| match step {
            Step::Rest { method, path, body } => {
                let path = self.entity_path(call, &unit.key, path)?;
                let mut body = body.clone();
                self.fill_links(call, unit, "", &mut body)?;
                Ok(rest_step(method, path, body))
            }
            step => Ok(step.clone()),
        });
        steps.collect()
    }

    /// Fills each reference of a body.
    fn fill_links(
        &self,
        call: &Call,
        unit: &Unit,
        base: &str,
        body: &mut Json,
    ) -> Result<(), Problem> {
        self.fill_link(call, unit, base, body)?;
        match body {
            Json::Object(fields) => fields
                .values_mut()
                .try_for_each(|value| self.fill_links(call, unit, base, value)),
            Json::Array(items) => items
                .iter_mut()
                .try_for_each(|value| self.fill_links(call, unit, base, value)),
            _ => Ok(()),
        }
    }

    /// Puts the address of an entity in a reference that has a placeholder.
    /// Text of the change is never a reference, so it stays as it is.
    fn fill_link(
        &self,
        call: &Call,
        unit: &Unit,
        base: &str,
        value: &mut Json,
    ) -> Result<(), Problem> {
        let Some(link) = value.get("link").and_then(Json::as_str) else {
            return Ok(());
        };
        let path = if link == POLICY {
            base.to_owned()
        } else if let Some((segment, _)) = link
            .strip_prefix("{part:")
            .and_then(|rest| rest.split_once(':'))
        {
            format!("{base}/{segment}/{}", self.part_id(call, unit, base, link)?)
        } else if let Some((route, name)) = link
            .strip_prefix(LINK)
            .and_then(|rest| rest.strip_suffix('}'))
            .and_then(|rest| rest.split_once(':'))
        {
            let name = decode(name);
            let field = match route {
                TECHNOLOGIES => TECHNOLOGY_NAME,
                EVASIONS | HTTP_PROTOCOLS => "description",
                _ => "name",
            };
            let route = format!("/mgmt/tm/{route}");
            let filter = encode(&format!("{field} eq '{name}'"));
            let reply = self.driver.get(
                call,
                &format!("{route}?%24filter={filter}&%24select=id,{field}"),
            )?;
            let items = reply["items"].as_array().into_iter().flatten();
            let id = items
                .filter(|item| item[field] == *name)
                .find_map(|item| item["id"].as_str())
                .ok_or_else(|| {
                    Problem::new(
                        Class::Conflict,
                        "bigip.waf.part",
                        format!("{} needs {name}, which is not in {route}", unit.key),
                    )
                    .delivered(Delivery::NotSent)
                })?;
            format!("{route}/{id}")
        } else {
            return Ok(());
        };
        value["link"] = json!(format!("https://localhost{path}"));
        Ok(())
    }

    /// The identifier of the part that a placeholder such as
    /// `{part:urls:http%3A%2Fa}` names.
    fn part_id(
        &self,
        call: &Call,
        unit: &Unit,
        base: &str,
        marker: &str,
    ) -> Result<String, Problem> {
        let inner = &marker["{part:".len()..marker.len() - 1];
        let (seg, key) = inner.split_once(':').unwrap_or((inner, ""));
        let wanted = decode(key);
        let kind = part_kind(&unit.key.kind, seg);
        let route = |name: &str| format!("{base}/{name}");
        let is_level = kind.as_ref().is_some_and(|kind| level_of(kind).is_some());
        let items = route(if is_level { PARAMETERS } else { seg });
        let items = self.driver.collection(call, &items)?;
        let flows = match &kind {
            Some(kind) if kind.path() == FLOW_PARAMETER => {
                self.driver.collection(call, &route("flows"))?
            }
            _ => vec![],
        };
        let mut all = items.iter();
        let found = all.find(|item| {
            if !kind.as_ref().is_none_or(|kind| is_of(kind, item)) {
                return false;
            }
            let mut item = (*item).clone();
            if let Some(kind) = &kind {
                add_flow(kind, &mut item, &flows);
            }
            match &kind {
                Some(kind) => plain_part(kind, &mut item).as_deref() == Some(&wanted),
                None => item["name"] == *wanted,
            }
        });
        found
            .and_then(|item| item["id"].as_str())
            .map(str::to_owned)
            .ok_or_else(|| {
                Problem::new(
                    Class::Conflict,
                    "bigip.waf.part",
                    format!("{} has no {seg} part {wanted}", unit.key),
                )
                .delivered(Delivery::NotSent)
            })
    }

    /// The commands of a bulk task, with the mark on the first.
    fn commands(unit: &Unit, steps: &[Step], attempt: &str) -> Vec<Json> {
        steps
            .iter()
            .enumerate()
            .filter_map(|(index, step)| match step {
                Step::Rest { method, path, body } => {
                    let uri = if index == 0 {
                        let join = if path.contains('?') { '&' } else { '?' };
                        let marks = form_urlencoded::Serializer::new(String::new())
                            .append_pair(UNIT_MARK, &unit.fence)
                            .append_pair(ATTEMPT_MARK, attempt)
                            .finish();
                        format!("{path}{join}{marks}")
                    } else {
                        path.clone()
                    };
                    let mut command = json!({"method": method, "uri": uri});
                    if !body.is_null() {
                        command["body"] = body.clone();
                    }
                    Some(command)
                }
                _ => None,
            })
            .collect()
    }

    /// Sends the bulk task one time and follows it.
    #[must_use]
    pub fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
        source: &dyn crate::Source,
    ) -> Outcome {
        let not_committed = |cause: Problem| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        if unit.steps.is_empty() {
            return not_committed(Problem::new(
                Class::Invalid,
                "bigip.units.empty",
                "a WAF bulk task needs a request",
            ));
        }
        let steps = match self.resolved(call, unit) {
            Ok(steps) => steps,
            Err(cause) => return not_committed(cause.operation("adaptor.submit")),
        };
        // The receipt says the task may go out before it does: a lost reply
        // then goes to `resolve`, which finds the task by its mark.
        let mut receipt = Receipt::WafBulk {
            task: String::new(),
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return not_committed(cause);
        }
        let body =
            json!({"isTransaction": true, "commands": Self::commands(unit, &steps, attempt)});
        let request = HttpRequest::new("POST", BULK_PATH).json(&body.to_string());
        let task = match self
            .driver
            .send(call, &request, crate::steps::WAF_TASK.class)
            .map_err(crate::port::commit_error)
        {
            Ok(reply) => reply,
            Err(cause) if cause.delivery == Delivery::NotSent => return not_committed(cause),
            Err(cause) if cause.delivery == Delivery::MaybeDelivered => {
                return Outcome::InDoubt {
                    receipt: Some(receipt),
                    next_check: next_check(),
                    cause,
                };
            }
            Err(problem) => {
                return Outcome::Refused {
                    step: None,
                    problem,
                };
            }
        };
        let id = task["id"].as_str().unwrap_or_default().to_owned();
        receipt = Receipt::WafBulk {
            task: id.clone(),
            sent: true,
        };
        let _ = recorder.receipt(attempt, &receipt);
        let task = if is_final(&task) {
            Ok(task)
        } else {
            self.driver
                .follow(call, &format!("{BULK_PATH}/{id}"), FOLLOW, is_final)
        };
        match task {
            Ok(task) => self
                .settled(call, unit, attempt, &task, source)
                .unwrap_or_else(|| Outcome::InDoubt {
                    receipt: Some(receipt),
                    next_check: next_check(),
                    cause: Problem::new(
                        Class::Unavailable,
                        "bigip.waf.bulk-running",
                        "the bulk task did not end in time",
                    )
                    .delivered(Delivery::Answered),
                }),
            Err(cause) => Outcome::InDoubt {
                receipt: Some(receipt),
                next_check: next_check(),
                cause,
            },
        }
    }

    /// The outcome of a bulk task that ended, or `None` while it runs. A
    /// completed task is read back, and also a failed one without an error: the
    /// service can have kept its change.
    fn settled(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        task: &Json,
        source: &dyn crate::Source,
    ) -> Option<Outcome> {
        match task["status"].as_str() {
            Some("COMPLETED") => Some(self.readback(call, unit, attempt, source)),
            Some("FAILURE") => {
                let errors: Vec<&str> = task["errors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Json::as_str)
                    .collect();
                let undone = entities::is_undone(&unit.key.kind);
                if !undone || errors.is_empty() {
                    match crate::port::verify(source, call, &with_values(unit), attempt) {
                        // The service kept the whole change.
                        done @ Outcome::Committed { .. } if is_exact(&done) => return Some(done),
                        // The cause says why nothing shows what the service kept.
                        doubt @ Outcome::InDoubt { .. } => return Some(doubt),
                        _ => {}
                    }
                }
                if errors.is_empty() {
                    let cause = Problem::new(
                        Class::Unavailable,
                        "bigip.waf.bulk-unknown",
                        "the bulk task failed without an error, and the device does not show the change",
                    );
                    return Some(Outcome::InDoubt {
                        receipt: None,
                        next_check: next_check(),
                        cause: cause
                            .target(unit.key.to_string())
                            .delivered(Delivery::Answered),
                    });
                }
                Some(Outcome::Refused {
                    step: None,
                    problem: Problem::new(
                        Class::Refused,
                        "bigip.waf.bulk-failed",
                        errors.join("; "),
                    )
                    .target(unit.key.to_string())
                    .delivered(Delivery::Answered),
                })
            }
            _ => None,
        }
    }

    /// The readback of a committed task: the fields of the plan, and, after
    /// an apply, no stored change that waits for one.
    fn readback(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        source: &dyn crate::Source,
    ) -> Outcome {
        let applied = unit
            .steps
            .iter()
            .any(|s| matches!(s, Step::Rest { path, .. } if path == APPLY_PATH));
        let committed = Outcome::Committed {
            attempt: attempt.into(),
            readback: bare(),
        };
        if unit.expect.is_empty() && !applied {
            return committed;
        }
        // The service clears the marker of an apply just after the task ends.
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let outcome = crate::port::verify(source, call, unit, attempt);
            let Outcome::Committed {
                attempt,
                mut readback,
            } = outcome
            else {
                return outcome;
            };
            let pending = applied && self.unapplied(call, &unit.key) != Some(Unapplied::No);
            let ends = !pending || Instant::now() >= end;
            if ends || clock::sleep(Duration::from_millis(500)).is_err() {
                if pending {
                    readback.drift.push(format!("{}.is-modified", unit.key));
                }
                return Outcome::Committed { attempt, readback };
            }
        }
    }

    fn unapplied(&self, call: &Call, key: &ObjectRef) -> Option<Unapplied> {
        let id = self.policy_id(call, key.name.as_deref()?).ok()??;
        let reply = self
            .driver
            .get(call, &format!("{POLICIES}/{id}?%24select=isModified"))
            .ok()?;
        reply["isModified"]
            .as_bool()
            .map(|b| if b { Unapplied::Yes } else { Unapplied::No })
    }

    /// The bulk tasks whose first command carries the mark of the unit, and
    /// of the attempt where one is given.
    fn marked(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: Option<&str>,
    ) -> Result<Vec<Json>, Problem> {
        let mut tasks = self.driver.get(call, BULK_PATH)?;
        Ok(page_items(&mut tasks, BULK_PATH)?
            .iter()
            .filter(|task| {
                let uri = task["commands"][0]["uri"].as_str().unwrap_or_default();
                let query = uri.split_once('?').map_or("", |(_, q)| q);
                let pairs = form_urlencoded::parse(query.as_bytes());
                let has =
                    |name: &str, value: &str| pairs.clone().any(|(n, v)| n == name && v == value);
                has(UNIT_MARK, &unit.fence) && attempt.is_none_or(|a| has(ATTEMPT_MARK, a))
            })
            .cloned()
            .collect())
    }

    /// Resolves a bulk task by its ID, or by a unique match for its mark when
    /// the reply that gave the ID was lost. It never sends the task again. The
    /// source reads the policy back, and its folder, which these routes do not
    /// have.
    #[must_use]
    pub fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
        source: &dyn crate::Source,
    ) -> Outcome {
        let Some(Receipt::WafBulk { task, sent: true }) = receipt else {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the bulk task was not sent",
                ),
            };
        };
        let in_doubt = |cause: Problem| Outcome::InDoubt {
            receipt: receipt.cloned(),
            next_check: next_check(),
            cause,
        };
        let found = if task.is_empty() {
            Err(Problem::new(
                Class::NotFound,
                "bigip.waf.bulk-unknown",
                "no task ID",
            ))
        } else {
            self.driver.get(call, &format!("{BULK_PATH}/{task}"))
        };
        let found = match found {
            Ok(task) => Some(task),
            Err(problem) if problem.class == Class::NotFound => {
                match self.marked(call, unit, Some(attempt)) {
                    Ok(mut tasks) if tasks.len() <= 1 => tasks.pop(),
                    Ok(_) => {
                        return in_doubt(
                            Problem::new(
                                Class::Unavailable,
                                "bigip.waf.bulk-unknown",
                                "multiple bulk tasks carry the mark of the attempt",
                            )
                            .delivered(Delivery::MaybeDelivered),
                        );
                    }
                    Err(cause) => return in_doubt(cause),
                }
            }
            Err(cause) => return in_doubt(cause),
        };
        match found
            .as_ref()
            .and_then(|t| self.settled(call, unit, attempt, t, source))
        {
            Some(outcome) => outcome,
            None => in_doubt(
                Problem::new(
                    Class::Unavailable,
                    if found.is_some() {
                        "bigip.waf.bulk-running"
                    } else {
                        "bigip.waf.bulk-unknown"
                    },
                    if found.is_some() {
                        "the bulk task has not ended"
                    } else {
                        "no bulk task carries the mark of the attempt"
                    },
                )
                .delivered(Delivery::MaybeDelivered),
            ),
        }
    }

    /// Deletes each ended bulk task of the unit. The service keeps a task
    /// until a client deletes it.
    ///
    /// # Errors
    /// The problem of the driver.
    pub fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        for task in self.marked(call, unit, None)? {
            if !is_final(&task) {
                continue;
            }
            let id = task["id"].as_str().unwrap_or_default();
            let request = HttpRequest::new("DELETE", format!("{BULK_PATH}/{id}"));
            match self
                .driver
                .send(call, &request, crate::steps::WAF_TASK_DELETE.class)
            {
                Err(problem) if !is_absent(&problem) => return Err(problem),
                _ => {}
            }
        }
        Ok(())
    }
}

impl<X: HttpExchange> crate::Source for AsmCodec<X> {
    fn identity(&self, _call: &Call) -> Result<crate::DeviceIdentity, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.waf.identity",
            "the WAF service does not give the identity of the device",
        ))
    }

    fn sees_partition(&self, call: &Call, partition: &str) -> Result<bool, Problem> {
        super::rest::sees_partition(&self.driver, call, partition)
    }

    fn folder_owner(&self, call: &Call, folder: &str) -> Result<Option<Box<str>>, Problem> {
        super::rest::folder_owner(&self.driver, call, folder)
    }

    fn read(&self, call: &Call, plan: &crate::ReadPlan) -> Result<Batch, Problem> {
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            epochs: std::collections::BTreeMap::new(),
            source: "waf".into(),
            complete: true,
            supplied: true,
            reach: crate::Reach::Kinds,
            activations: std::collections::BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        for key in plan.names.iter().filter(|k| is_waf(&k.kind)) {
            self.read_into(call, key, &mut batch)
                .map_err(|problem| problem.operation("adaptor.load"))?;
        }
        for kind in plan.kinds.iter().filter(|k| is_waf(k)) {
            self.read_all(call, kind, &mut batch)
                .map_err(|problem| problem.operation("adaptor.load"))?;
        }
        Ok(batch)
    }
}

/// The view of a WAF policy from its policy document, such as the output of
/// `save asm policy NAME json-file FILE`, or of `min-json-file FILE` with
/// `minimal`. The
/// document has the policy fields with their REST names, and each list of
/// parts under the last word of its route. A minimal document has only the
/// fields that differ from the template, so a field that it does not give
/// is unread, not unset.
///
/// # Errors
/// `invalid` for a document that is not a WAF policy.
pub fn document_view(authority: &str, text: &str, minimal: bool) -> Result<crate::View, Problem> {
    let document: Json = serde_json::from_str(text)
        .map_err(|error| unreadable(format!("the policy document is not JSON: {error}")))?;
    let policy = &document["policy"];
    let kind = Kind::new("asm/policy");
    let name = policy["fullPath"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            policy["name"]
                .as_str()
                .map(|name| format!("/Common/{name}"))
        })
        .ok_or_else(|| unreadable("the policy document names no policy".into()))?;
    let mut reply = policy.clone();
    reply["fullPath"] = json!(name);
    for resource in settings(&kind) {
        let values = reply.as_object_mut().and_then(|all| all.remove(resource));
        add_settings(&kind, &mut reply, resource, &values.unwrap_or_default());
    }
    long_names(&mut reply);
    plain_links(&kind, &mut reply);
    plain_texts(&kind, &mut reply);
    for part in parts_fields(&kind) {
        // The document has no flows, so a parameter does not name its own.
        if part.kind.path() == FLOW_PARAMETER {
            continue;
        }
        let mut named = Vec::new();
        let items = policy[&part.segment].as_array().into_iter().flatten();
        for item in items.filter(|item| is_of(&part.kind, item)) {
            let mut item = item.clone();
            // A document names a linked key, such as the signature set of a
            // signature-set part, by `name`, and a server technology by its own.
            for (_, rest) in key_fields(&part.kind) {
                if item.get(&**rest).is_none()
                    && let Some(text) = item["name"].as_str().or(item[TECHNOLOGY_NAME].as_str())
                {
                    item[&**rest] = json!(text);
                }
            }
            let name = plain_part(&part.kind, &mut item)
                .ok_or_else(|| unreadable(format!("a part of {} has no key", part.field)))?;
            item["fullPath"] = json!(name);
            named.push(item);
        }
        if let Some(fields) = reply.as_object_mut() {
            fields.remove(&part.segment);
            fields.remove(&*part.rest);
        }
        if policy.get(&part.segment).is_some() {
            reply[format!("{}Reference", part.rest)] = json!({"items": named});
        }
    }
    let mut input = crate::codec::rest::read_object(&kind, &reply, crate::schema())
        .map_err(|error| unreadable(error.to_string()))?;
    // A field that the document does not give is not known to be unset. A
    // minimal document gives only the parts that differ from the template,
    // so it never gives a whole collection.
    if let Some(known) = crate::schema().get(&kind) {
        for field in &known.fields {
            let parts = matches!(field.form, Form::Parts(_));
            if is_switched_off(known, field, &reply) {
                continue;
            }
            if (minimal && parts)
                || (reply.get(&*field.rest).is_none()
                    && reply.get(format!("{}Reference", field.rest)).is_none())
            {
                input.not_given.insert(field.name.as_ref().into());
                if parts {
                    input.collections.remove(&*field.name);
                }
            }
        }
    }
    input.parts.iter_mut().for_each(leave_omitted);
    let key = ObjectRef::new(kind, &name);
    let batch = Batch {
        inputs: vec![Native {
            input,
            revision: None,
        }],
        absent: vec![],
        epochs: std::collections::BTreeMap::new(),
        source: "waf-document".into(),
        complete: true,
        supplied: true,
        reach: crate::Reach::Kinds,
        activations: std::collections::BTreeMap::new(),
        joined: crate::Joined::default(),
    };
    crate::assemble(authority, batch, &crate::Read::key(key))
}

/// Marks each field that the document does not give for a part, such as
/// `is-referrer` of a URL. The live policy can have it at its default.
fn leave_omitted(part: &mut bigip_object::Input) {
    let Some(known) = crate::schema().get(&part.kind) else {
        return;
    };
    let now = |name: &str| {
        let text = part.words.get(name)?;
        Some(known.get(name)?.form.read(text))
    };
    let missing = known.fields.iter().filter(|field| {
        let name = &*field.name;
        field.omitted.is_none()
            && !part.words.contains_key(name)
            && !part.lists.contains_key(name)
            && waf::off(&part.kind, name, now, false).is_none()
    });
    let missing: Vec<_> = missing.map(|field| field.name.as_ref().into()).collect();
    part.not_given.extend(missing);
}

/// The part kind of a policy with the route word.
fn part_kind(policy: &Kind, segment_word: &str) -> Option<Kind> {
    parts_fields(policy)
        .into_iter()
        .find(|p| word(&p.kind).as_deref() == Some(segment_word))
        .map(|p| p.kind)
}

/// Reverses [`encode`].
fn decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests;
