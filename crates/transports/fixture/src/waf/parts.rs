// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What the WAF service does with the values of a part: the names that it adds
//! to a reference, and the values that it keeps only while another one permits
//! them (lab reads of 21.1.0.4).

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::{POLICIES, Policy, link_id};

/// The collections of the device that a part can name an entity of, by route.
pub type Entities = BTreeMap<String, BTreeMap<String, String>>;

/// The field with the name of an entity of a collection.
pub(super) fn name_field(route: &str) -> &'static str {
    if route.starts_with("/mgmt/tm/asm/sub-violations/") {
        "description"
    } else {
        "name"
    }
}

/// Adds the name of the target to each reference in a value.
pub(super) fn resolve(
    value: &mut Value,
    parts: &BTreeMap<String, Vec<Value>>,
    entities: &Entities,
) -> Result<(), String> {
    if let Value::Array(items) = value {
        return items
            .iter_mut()
            .try_for_each(|item| resolve(item, parts, entities));
    }
    let Value::Object(fields) = value else {
        return Ok(());
    };
    let descriptions: Vec<Value> = fields
        .values()
        .filter_map(|value| {
            let route = value["link"].as_str()?.strip_prefix("https://localhost")?;
            let (route, id) = route.split('?').next()?.rsplit_once('/')?;
            let name = entities.get(route)?.get(id)?;
            (name_field(route) == "description").then(|| json!(name))
        })
        .collect();
    if let Some(description) = descriptions.into_iter().next() {
        fields.insert("description".into(), description);
    }
    for value in fields.values_mut() {
        resolve(value, parts, entities)?;
    }
    let Some(link) = fields.get("link").and_then(Value::as_str) else {
        return Ok(());
    };
    let id = link_id(&json!({"link": link}));
    let route = link.trim_start_matches("https://localhost");
    if let Some(rest) = route.strip_prefix(POLICIES) {
        let segment = rest.split('/').nth(2).unwrap_or_default();
        let target = parts.get(segment).into_iter().flatten();
        let target = target.clone().find(|part| part["id"] == *id);
        let target = target.ok_or_else(|| format!("Could not find {segment} {id}"))?;
        // The service does not give the start of a flow.
        for name in ["name", "protocol", "method", "toUrlReference"] {
            if let Some(value) = target.get(name) {
                fields.insert(name.into(), value.clone());
            }
        }
        return Ok(());
    }
    let Some((collection, _)) = route.rsplit_once('/') else {
        return Ok(());
    };
    if let Some(known) = entities.get(collection)
        && name_field(collection) == "name"
    {
        let name = known.get(&id).ok_or("Could not find the reference")?;
        fields.insert("name".into(), json!(name));
    }
    Ok(())
}

/// A value that the service keeps only while others permit it: its name, the
/// switches with their values, and the value that a switch to on gives. `None`
/// for a value that the service does not make.
type Detail = (&'static str, Vec<(&'static str, Value)>, Option<Value>);

fn details(segment: &str) -> Vec<Detail> {
    let on = json!(true);
    match segment {
        "urls" => urls(&on),
        "websocket-urls" => websocket_urls(on),
        "parameters" => vec![
            (
                "mandatory",
                vec![("type", json!("explicit"))],
                Some(json!(false)),
            ),
            wildcard("checkMetachars", Some(json!(false))),
        ],
        "access-profiles" => vec![
            (
                "maximumLength",
                vec![("enforceMaximumLength", on.clone())],
                Some(json!(2000)),
            ),
            ("keyFiles", vec![("verifyDigitalSignature", on)], None),
        ],
        "flows" => vec![
            (
                "checkPostData",
                vec![("allowPostData", on.clone())],
                Some(on.clone()),
            ),
            (
                "checkQueryString",
                vec![("allowQueryString", on.clone())],
                Some(on),
            ),
        ],
        "csrf-urls" => vec![(
            "parametersList",
            vec![("requiredParameters", json!("from-parameters-list"))],
            Some(json!([])),
        )],
        "redirection-protection-domains" => vec![(
            "includeSubdomains",
            vec![("type", json!("explicit"))],
            Some(json!(false)),
        )],
        "microservices" => vec![(
            "wildcardUrlIncludesSlash",
            vec![("urlType", json!("wildcard"))],
            Some(on),
        )],
        "response-pages" => response_pages(),
        _ => vec![],
    }
}

fn websocket_urls(on: Value) -> Vec<Detail> {
    vec![
        (
            "allowTextMessage",
            vec![("isAllowed", on.clone())],
            Some(on.clone()),
        ),
        (
            "allowJsonMessage",
            vec![("isAllowed", on.clone())],
            Some(json!(false)),
        ),
        (
            "allowBinaryMessage",
            vec![("isAllowed", on.clone())],
            Some(json!(false)),
        ),
        wildcard("wildcardIncludesSlash", Some(on.clone())),
        wildcard("metacharsOnWebsocketUrlCheck", Some(json!(false))),
        (
            "metacharOverrides",
            vec![("metacharsOnWebsocketUrlCheck", on.clone())],
            Some(json!([])),
        ),
        (
            "checkBinaryMessageMaxSize",
            vec![("allowBinaryMessage", on.clone())],
            Some(json!(false)),
        ),
        (
            "binaryMessageMaxSize",
            vec![
                ("allowBinaryMessage", on.clone()),
                ("checkBinaryMessageMaxSize", on.clone()),
            ],
            Some(json!(10000)),
        ),
        (
            "messageFrameMaxSize",
            vec![("checkMessageFrameMaxSize", on.clone())],
            Some(json!(10000)),
        ),
        (
            "messageFrameMaxCount",
            vec![("checkMessageFrameMaxCount", on.clone())],
            Some(json!(100)),
        ),
        (
            "jsonProfileReference",
            vec![("allowJsonMessage", on.clone())],
            None,
        ),
        (
            "plainTextProfileReference",
            vec![("allowTextMessage", on)],
            None,
        ),
    ]
}

fn response_pages() -> Vec<Detail> {
    let of = |field, action: &str, value| {
        let value = json!(value);
        (
            field,
            vec![("responseActionType", json!(action))],
            Some(value),
        )
    };
    let ajax = |field, action: &str, value: &str| {
        let value = json!(value);
        (field, vec![("ajaxActionType", json!(action))], Some(value))
    };
    vec![
        of("responseContent", "custom", "<html>rejected</html>"),
        of(
            "responseHeader",
            "custom",
            "HTTP/1.1 200 OK\r\nPragma: no-cache",
        ),
        of("responseRedirectUrl", "redirect", ""),
        ajax("ajaxPopupMessage", "alert-popup", "rejected"),
        ajax("ajaxCustomContent", "custom", ""),
        ajax("ajaxRedirectUrl", "redirect", ""),
    ]
}

fn wildcard(name: &'static str, value: Option<Value>) -> Detail {
    (name, vec![("type", json!("wildcard"))], value)
}

fn urls(on: &Value) -> Vec<Detail> {
    let explicit = ("type", json!("explicit"));
    let framed = ("clickjackingProtection", on.clone());
    let only_from = ("allowRenderingInFrames", json!("only-from"));
    vec![
        wildcard("wildcardIncludesSlash", Some(on.clone())),
        wildcard("metacharsOnUrlCheck", Some(json!(false))),
        wildcard("positionalParameters", Some(json!([]))),
        (
            "metacharOverrides",
            vec![("metacharsOnUrlCheck", on.clone())],
            Some(json!([])),
        ),
        ("flowsToThisUrlCheck", vec![explicit], Some(json!(false))),
        (
            "isEntryPoint",
            vec![("flowsToThisUrlCheck", on.clone())],
            Some(json!(false)),
        ),
        (
            "urlIsReferrer",
            vec![("flowsToThisUrlCheck", on.clone())],
            Some(json!(false)),
        ),
        (
            "canChangeDomainCookie",
            vec![("urlIsReferrer", on.clone())],
            Some(json!(false)),
        ),
        (
            "allowRenderingInFrames",
            vec![framed.clone()],
            Some(json!("never")),
        ),
        (
            "allowRenderingInFramesOnlyFrom",
            vec![framed, only_from],
            Some(json!("")),
        ),
        (
            "methodOverrides",
            vec![("methodsOverrideOnUrlCheck", on.clone())],
            Some(json!([])),
        ),
    ]
}

/// Removes each value whose switch is off, and gives each other one a value.
pub(super) fn settle(segment: &str, fields: &mut Map<String, Value>) {
    if segment == "whitelist-ips" {
        let names = [
            "ignoreAnomalies",
            "ignoreIpReputation",
            "neverLogRequests",
            "trustedByPolicyBuilder",
        ];
        let always = fields.get("blockRequests") == Some(&json!("always"));
        super::keep(fields, !always, names.map(|name| (name, json!(false))));
    }
    if segment == "sections" && !fields.contains_key("childInheritanceStatus") {
        fields.remove("comment");
    }
    if segment.ends_with("urls") && fields.contains_key("protocol") {
        fields.entry("isAllowed").or_insert(json!(true));
    }
    for (name, switches, value) in details(segment) {
        let on = |(switch, value): &(&str, Value)| fields.get(*switch) == Some(value);
        if !switches.iter().all(on) {
            fields.remove(name);
        } else if let Some(value) = value {
            fields.entry(name).or_insert(value);
        }
    }
    if let Some(Value::Object(cors)) = fields.get_mut("html5CrossOriginRequestsEnforcement") {
        cross_origin(cors);
    }
    for name in [
        "crossDomainAllowedOrigin",
        "dynamicFlows",
        "metacharOverrides",
        "methodOverrides",
        "responseHttpStatusOmits",
    ] {
        if let Some(Value::Array(items)) = fields.get_mut(name) {
            items.sort_by_key(ToString::to_string);
        }
    }
}

fn cross_origin(cors: &mut Map<String, Value>) {
    let mode = cors["enforcementMode"].clone();
    let replace = mode == "replace-headers";
    let details = [
        ("allowOriginsEnforcementMode", json!("unmodified")),
        ("checkAllowedMethods", json!(false)),
        ("checkAllowedHeaders", json!(false)),
        ("checkExposedHeaders", json!(false)),
        ("checkCredentials", json!(false)),
        ("checkMaximumAge", json!(false)),
    ];
    super::keep(cors, replace, details);
    let origins =
        mode == "enforce" || replace && cors["allowOriginsEnforcementMode"] == "replace-with";
    super::keep(cors, origins, [("crossDomainAllowedOrigin", json!([]))]);
    for (switch, name, value) in [
        ("checkAllowedMethods", "crossDomainAllowedMethod", json!([])),
        ("checkAllowedHeaders", "crossDomainAllowedHeader", json!([])),
        ("checkExposedHeaders", "crossDomainExposedHeader", json!([])),
        ("checkCredentials", "allowCredentials", json!(false)),
        ("checkMaximumAge", "maximumAge", json!(600)),
    ] {
        let on = replace && cors[switch] == true;
        super::keep(cors, on, [(name, value)]);
    }
}

/// The values that the service gives a new part, under those of the request.
pub(super) fn defaults(segment: &str, item: &mut Value, parts: &BTreeMap<String, Vec<Value>>) {
    let defaults = match segment {
        "urls" => {
            let profile = |name: &str| {
                let of = parts.get(name).and_then(|all| all.first())?;
                let link = format!(
                    "https://localhost{POLICIES}/x/{name}/{}",
                    of["id"].as_str()?
                );
                Some(json!({"link": link, "name": of["name"]}))
            };
            let mut all = vec![
                json!({"headerName": "*", "headerValue": "*", "headerOrder": "default",
                "type": "apply-value-and-content-signatures", "decodeValueAsBase64": "disabled"}),
            ];
            if let Some(profile) = profile("json-profiles") {
                all.push(
                    json!({"headerName": "Content-Type", "headerValue": "*json*",
                    "headerOrder": "1", "type": "json", "decodeValueAsBase64": "disabled",
                    "contentProfileReference": profile}),
                );
            }
            json!({"protocol": "http", "type": "explicit", "urlContentProfiles": all,
                "dynamicFlows": [], "methodsOverrideOnUrlCheck": false,
                "clickjackingProtection": false,
                "html5CrossOriginRequestsEnforcement": {"enforcementMode": "disabled"}})
        }
        "websocket-urls" => json!({"type": "explicit",
            "html5CrossOriginRequestsEnforcement": {"enforcementMode": "disabled"}}),
        "parameters" => json!({"type": "explicit", "level": "global"}),
        "access-profiles" => json!({"description": "", "enforceMaximumLength": true,
            "enforceValidityPeriod": true, "verifyDigitalSignature": true,
            "usernameExtraction": {"enabled": true, "claimPropertyName": "sub", "isMandatory": true}}),
        "whitelist-ips" => json!({"blockRequests": "policy-default", "description": "",
            "neverLearnRequests": false}),
        "csrf-urls" => json!({"requiredParameters": "ignore"}),
        "redirection-protection-domains" => json!({"type": "explicit"}),
        "microservices" => json!({"description": "", "enforcementMode": "policy-default",
            "hostNameType": "wildcard", "urlType": "wildcard", "violationOverrides": [],
            "evasionOverrides": [], "httpProtocolOverrides": []}),
        "flows" => json!({"isEntryPoint": false, "allowQueryString": true,
            "checkQueryString": true, "frameIndex": 0}),
        _ => return,
    };
    for (name, value) in defaults.as_object().into_iter().flatten() {
        if item.get(name).is_none() {
            item[name] = value.clone();
        }
    }
}

/// Refuses a part that the service refuses.
pub(super) fn check(segment: &str, item: &Value) -> Result<(), String> {
    let no_keys = item.get("keyFiles").is_none_or(|files| files == &json!([]));
    if segment == "access-profiles" && item["verifyDigitalSignature"] == true && no_keys {
        return Err("keyFiles is mandatory when verifyDigitalSignature is set to true".into());
    }
    let profiles = item["urlContentProfiles"].as_array();
    let is_default = |row: &Value| row["headerOrder"] == "default";
    if segment == "urls" && profiles.is_some_and(|all| !all.iter().any(is_default)) {
        return Err("the default content profile cannot be deleted".into());
    }
    Ok(())
}

/// Deletes what belongs to a URL.
pub(super) fn delete_with_url(policy: &mut Policy, id: &str) {
    for (segment, names) in [
        ("login-pages", &["urlReference"][..]),
        ("brute-force-attack-preventions", &["urlReference"]),
        ("flows", &["fromUrlReference", "toUrlReference"]),
        ("parameters", &["urlReference"]),
    ] {
        if let Some(items) = policy.parts.get_mut(segment) {
            items.retain(|item| {
                let mut links = names.iter().map(|name| &item[*name]);
                links.all(|link| link.is_null() || link_id(link) != id)
            });
        }
    }
    let flows = policy.parts.get("flows").cloned().unwrap_or_default();
    if let Some(items) = policy.parts.get_mut("parameters") {
        items.retain(|item| {
            let flow = &item["flowReference"];
            flow.is_null() || flows.iter().any(|known| known["id"] == *link_id(flow))
        });
    }
    let pages = policy
        .fields
        .get_mut("login-enforcement")
        .and_then(|login| login.get_mut("logoutUrls"));
    if let Some(Value::Array(pages)) = pages {
        pages.retain(|page| link_id(&page["urlReference"]) != id);
    }
}

/// Puts a value in the form of a policy document: a reference has the name of
/// its target only, and a name without `Reference`.
pub(super) fn document_form(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(document_form),
        Value::Object(fields) => {
            for (name, mut value) in std::mem::take(fields) {
                let many = name.strip_suffix("References");
                let one = name.strip_suffix("Reference");
                document_form(&mut value);
                if name == "evasionReference" || name == "httpProtocolReference" {
                    continue;
                }
                let name = match (many, one) {
                    (Some(name), _) => format!("{name}s"),
                    (_, Some(name)) => name.to_owned(),
                    _ => name,
                };
                if name != "link" {
                    fields.insert(name, value);
                }
            }
        }
        _ => {}
    }
}

/// The values that the service gives a signature or a signature set.
pub(super) fn settle_own(route: &str, item: &mut Value) {
    let defaults = if route.ends_with("/signatures") {
        // The service reads the keywords from the rule.
        let value = item["rule"]
            .as_str()
            .and_then(|rule| rule.split('"').nth(1));
        let value = value.unwrap_or_default();
        item["keywords"] = json!([{"comparison": "string-match", "matchCase": false,
            "value": value, "context": "request"}]);
        json!({"tag": "", "description": ""})
    } else {
        json!({"type": "filter-based", "defaultAlarm": true, "defaultBlock": true,
            "defaultLearn": true, "assignToPolicyByDefault": false, "category": "User-defined"})
    };
    for (name, value) in defaults.as_object().into_iter().flatten() {
        if item.get(name).is_none() {
            item[name] = value.clone();
        }
    }
    if item["type"] == "filter-based" {
        let filter = json!({"riskFilter": "all", "accuracyFilter": "all",
            "signatureType": "all", "userDefinedFilter": "all"});
        for (name, value) in filter.as_object().into_iter().flatten() {
            if item["filter"].get(name).is_none() {
                item["filter"][name] = value.clone();
            }
        }
        // The service finds the signatures by the filter.
        item["signatureReferences"] = json!([{"link": "https://localhost/x", "name": "found"}]);
    }
}
