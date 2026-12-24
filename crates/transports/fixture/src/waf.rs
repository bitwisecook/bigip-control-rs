// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! WAF policies as the WAF service keeps them: each policy and part has an
//! identifier that the service makes, a stored change sets `isModified`, and
//! an apply clears it.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

mod parts;

/// One WAF policy.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// The full path.
    pub full_path: String,
    /// The fields of the policy, by REST name. An object is a settings
    /// resource, such as `general`.
    pub fields: Map<String, Value>,
    /// The parts by the last word of their route, such as `urls`.
    pub parts: BTreeMap<String, Vec<Value>>,
    /// True while a stored change waits for an apply.
    pub modified: bool,
    /// True for a policy that no apply has run on yet. As on the device,
    /// its first apply marks it modified again a moment later.
    pub fresh: bool,
}

/// The WAF policies of the device.
#[derive(Clone, Debug, Default)]
pub struct Policies {
    /// The policies by identifier.
    pub by_id: BTreeMap<String, Policy>,
    /// The signature sets of the device: the name by identifier.
    pub signature_sets: BTreeMap<String, String>,
    /// The server technologies that the build knows: the name by identifier.
    pub server_technologies: BTreeMap<String, String>,
    /// The names of the other entities of the device that a part can name, by the
    /// route of the collection and by identifier.
    pub entities: parts::Entities,
    /// The signatures and the signature sets in full, by the route of the
    /// collection and by identifier.
    pub own: BTreeMap<String, BTreeMap<String, Value>>,
    /// The number of applies that the service ran.
    pub applies: u32,
    next_part: u64,
}

impl Policies {
    /// The answer to `list asm policy` in the root folder. With `all-properties`,
    /// tmsh finds only a policy in `/Common` (WB-077).
    pub(crate) fn tmsh_policy(&self, rest: &str) -> bigip_transport::TmshReply {
        let (name, options) = rest.split_once(' ').unwrap_or((rest, ""));
        let shown = |policy: &&Policy| {
            (name == "recursive" || policy.full_path == name)
                && (options != "all-properties" || policy.full_path.starts_with("/Common/"))
        };
        let stdout: String = self
            .by_id
            .values()
            .filter(shown)
            .map(|policy| &policy.full_path[1..])
            .flat_map(|name| {
                [
                    "asm policy ",
                    name,
                    " {\n    active\n    encoding utf-8\n}\n",
                ]
            })
            .collect();
        let missing = stdout.is_empty() && name != "recursive";
        let stderr = if missing {
            format!("The requested ASM policy ({name}) was not found")
        } else {
            String::new()
        };
        bigip_transport::TmshReply {
            stdout,
            stderr,
            exit: Some(missing.into()),
        }
    }
}

pub(crate) const POLICIES: &str = "/mgmt/tm/asm/policies";
/// The settings resources that a build can have. A policy without one of them
/// answers as a build that does not know the route.
const SETTINGS: [&str; 14] = [
    "deception-settings",
    "ip-intelligence",
    "redirection-protection",
    "login-enforcement",
    "csrf-protection",
    "data-guard",
    "antivirus",
    "behavioral-enforcement",
    "cookie-settings",
    "database-protection",
    "general",
    "header-settings",
    "policy-builder",
    "signature-settings",
];
const SIGNATURE_SETS: &str = "/mgmt/tm/asm/signature-sets";
const SIGNATURES: &str = "/mgmt/tm/asm/signatures";
const TECHNOLOGIES: &str = "/mgmt/tm/asm/server-technologies";

/// The identifier at the end of the link of a reference.
fn link_id(reference: &Value) -> String {
    let link = reference["link"].as_str().unwrap_or_default();
    let path = link.split('?').next().unwrap_or_default();
    path.rsplit('/').next().unwrap_or_default().to_owned()
}

/// The collections whose parts belong to a URL of the policy.
const OF_A_URL: [&str; 2] = ["brute-force-attack-preventions", "login-pages"];

/// The fields that make a part unique in its collection.
fn key_of(segment: &str, item: &Value) -> Vec<String> {
    if segment == "signature-sets" {
        return vec![link_id(&item["signatureSetReference"])];
    }
    if segment == "server-technologies" {
        return vec![link_id(&item["serverTechnologyReference"])];
    }
    if OF_A_URL.contains(&segment) {
        return vec![link_id(&item["urlReference"])];
    }
    let link = |name: &str| link_id(&item[name]);
    match segment {
        "flows" => {
            let method = item["method"].to_string();
            return vec![link("fromUrlReference"), link("toUrlReference"), method];
        }
        "parameters" => {
            let owner = link("urlReference") + &link("flowReference");
            return vec![item["name"].to_string(), owner];
        }
        _ => {}
    }
    let fields: &[&str] = match segment {
        "csrf-urls" => &["method", "url"],
        "deception-response-pages" => &["responseStatusCode"],
        "microservices" => &["hostName", "urlName"],
        "navigation-parameters" => &["urlName", "name"],
        "redirection-protection-domains" => &["domainName"],
        "response-pages" => &["responsePageType"],
        "ssrf-hosts" => &["host"],
        "whitelist-ips" => &["ipAddress", "ipMask"],
        "urls" | "websocket-urls" => &["protocol", "name"],
        "disallowed-geolocations" => &["countryCode"],
        _ => &["name"],
    };
    fields
        .iter()
        .map(|f| match &item[*f] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .collect()
}

impl Policy {
    /// True when a virtual server uses the policy.
    #[must_use]
    pub fn attached(&self) -> bool {
        self.fields
            .get("virtualServers")
            .and_then(Value::as_array)
            .is_some_and(|servers| !servers.is_empty())
    }
}

impl Policies {
    /// Adds a policy with no parts.
    pub fn add(&mut self, id: &str, full_path: &str, fields: Map<String, Value>) {
        self.by_id.insert(
            id.into(),
            Policy {
                full_path: full_path.into(),
                fields,
                ..Policy::default()
            },
        );
    }

    /// The names of the URLs of a policy.
    #[must_use]
    pub fn url_names(&self, id: &str) -> Vec<String> {
        self.by_id
            .get(id)
            .and_then(|p| p.parts.get("urls"))
            .into_iter()
            .flatten()
            .filter_map(|u| u["name"].as_str().map(str::to_owned))
            .collect()
    }

    /// A read of the policies route, or `None` for another route.
    #[must_use]
    pub fn get(&self, route: &str, query: &str) -> Option<Result<Value, (u16, String)>> {
        let named = match route {
            SIGNATURE_SETS => Some((&self.signature_sets, "name")),
            TECHNOLOGIES => Some((&self.server_technologies, "serverTechnologyName")),
            _ => None,
        };
        if let Some((all, field)) = named {
            let wanted = filter_path(query);
            let items: Vec<Value> = all
                .iter()
                .filter(|(_, name)| wanted.as_ref().is_none_or(|w| w == *name))
                .map(|(id, name)| self.own_or(route, id, json!({"id": id, field: name})))
                .collect();
            return Some(Ok(json!({"items": items})));
        }
        let none = BTreeMap::new();
        let known = self.entities.get(route);
        if let Some(known) = known.or((route == SIGNATURES).then_some(&none)) {
            let wanted = filter_path(query);
            let field = parts::name_field(route);
            let items: Vec<Value> = known
                .iter()
                .filter(|(_, name)| wanted.as_ref().is_none_or(|w| w == *name))
                .map(|(id, name)| self.own_or(route, id, json!({"id": id, field: name})))
                .collect();
            return Some(Ok(json!({"items": items})));
        }
        let rest = route.strip_prefix(POLICIES)?;
        if rest.is_empty() {
            let wanted = filter_path(query);
            let items: Vec<Value> = self
                .by_id
                .iter()
                .filter(|(_, p)| wanted.as_ref().is_none_or(|w| *w == p.full_path))
                .map(|(id, p)| json!({"id": id, "fullPath": p.full_path}))
                .collect();
            return Some(Ok(
                json!({"kind": "tm:asm:policies:policycollectionstate", "items": items}),
            ));
        }
        let rest = rest.trim_start_matches('/');
        let (id, tail) = rest.split_once('/').unwrap_or((rest, ""));
        let Some(policy) = self.by_id.get(id) else {
            return Some(Err((404, format!("Could not find the policy {id}"))));
        };
        if tail.is_empty() {
            let mut reply = policy_json(id, policy);
            // The settings have routes of their own.
            if let Some(fields) = reply.as_object_mut() {
                fields.retain(|_, value| !value.is_object());
            }
            return Some(Ok(reply));
        }
        if let Some(settings) = policy.fields.get(tail).filter(|value| value.is_object()) {
            let mut settings = settings.clone();
            if let Some(fields) = settings.as_object_mut() {
                fields.remove(HIDDEN);
            }
            return Some(Ok(settings));
        }
        if SETTINGS.contains(&tail) {
            return Some(Err((
                404,
                format!("Public URI path not registered: {route}"),
            )));
        }
        let items = policy.parts.get(tail).cloned().unwrap_or_default();
        Some(Ok(json!({"items": items})))
    }

    /// Runs one command of a bulk task.
    ///
    /// # Errors
    /// The message of the service for a refused command.
    pub fn command(&mut self, method: &str, uri: &str, body: &Value) -> Result<(), String> {
        let route = uri.split('?').next().unwrap_or_default();
        if route == "/mgmt/tm/asm/tasks/apply-policy" {
            let link = body["policyReference"]["link"].as_str().unwrap_or_default();
            let id = link.split(POLICIES).nth(1).map_or("", |r| {
                r.trim_start_matches('/')
                    .split(['?', '/'])
                    .next()
                    .unwrap_or_default()
            });
            let policy = self
                .by_id
                .get_mut(id)
                .ok_or_else(|| format!("Policy {id} not found"))?;
            // The device marks a new policy modified again after its first
            // apply; a second apply settles it.
            policy.modified = std::mem::take(&mut policy.fresh);
            self.applies += 1;
            return Ok(());
        }
        let of_device = [SIGNATURES, SIGNATURE_SETS].into_iter().find_map(|all| {
            let rest = route.strip_prefix(all)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| (all, rest.trim_start_matches('/')))
        });
        if let Some((all, id)) = of_device {
            return self.own_command(method, all, id, body);
        }
        let rest = route
            .strip_prefix(POLICIES)
            .ok_or_else(|| format!("unsupported command {uri}"))?
            .trim_start_matches('/');
        let mut words = rest.splitn(3, '/');
        let id = words.next().unwrap_or_default();
        let segment = words.next();
        let part = words.next();
        self.next_part += 1;
        let next = format!("part{}", self.next_part);
        let entities = &self.entities;
        let sets = &self.signature_sets;
        let technologies = &self.server_technologies;
        let policy = self
            .by_id
            .get_mut(id)
            .ok_or_else(|| format!("Policy {id} not found"))?;
        let mut body = body.clone();
        parts::resolve(&mut body, &policy.parts, entities)?;
        let body = &body;
        match (method, segment, part) {
            ("PATCH", None, None) => merge(&mut policy.fields, body)?,
            ("PATCH", Some(segment), None) => {
                let settings = policy
                    .fields
                    .get_mut(segment)
                    .and_then(Value::as_object_mut);
                let settings = settings.ok_or("Could not find the settings")?;
                if segment == "ip-intelligence" {
                    merge_categories(settings, body);
                } else {
                    merge(settings, body)?;
                }
                switched(segment, settings);
            }
            ("POST", Some(segment), None) => {
                let items = policy.parts.entry(segment.into()).or_default();
                let key = key_of(segment, body);
                if items.iter().any(|i| key_of(segment, i) == key) {
                    return Err(format!(
                        "'{}' already exists in this policy.",
                        key.join(" ")
                    ));
                }
                let mut item = body.clone();
                item["id"] = json!(next);
                let urls = policy.parts.get("urls").map_or(&[][..], Vec::as_slice);
                add_names(segment, &key[0], &mut item, [sets, technologies], urls)?;
                parts::defaults(segment, &mut item, &policy.parts);
                if let Some(fields) = item.as_object_mut() {
                    parts::settle(segment, fields);
                }
                parts::check(segment, &item)?;
                policy.parts.entry(segment.into()).or_default().push(item);
            }
            ("PATCH" | "DELETE", Some(segment), Some(part)) => {
                let items = policy.parts.entry(segment.into()).or_default();
                let at = items
                    .iter()
                    .position(|i| i["id"] == part)
                    .ok_or_else(|| format!("Could not find {segment} {part}"))?;
                if method == "DELETE" {
                    items.remove(at);
                    if segment == "urls" {
                        parts::delete_with_url(policy, part);
                    }
                } else if let Some(fields) = items[at].as_object_mut() {
                    merge(fields, body)?;
                    parts::settle(segment, fields);
                    parts::check(segment, &items[at])?;
                }
            }
            _ => return Err(format!("unsupported command {method} {uri}")),
        }
        policy.modified = true;
        Ok(())
    }
}

impl Policies {
    fn own_or(&self, route: &str, id: &str, short: Value) -> Value {
        let own = self.own.get(route).and_then(|all| all.get(id));
        own.cloned().unwrap_or(short)
    }

    /// The names of the signatures or of the signature sets, by identifier.
    fn own_names(&mut self, route: &str) -> &mut BTreeMap<String, String> {
        if route == SIGNATURE_SETS {
            &mut self.signature_sets
        } else {
            self.entities.entry(route.into()).or_default()
        }
    }

    /// A command for a signature or a signature set.
    fn own_command(
        &mut self,
        method: &str,
        route: &str,
        id: &str,
        body: &Value,
    ) -> Result<(), String> {
        let mut body = body.clone();
        parts::resolve(&mut body, &BTreeMap::new(), &self.entities)?;
        let missing = || format!("Could not find {route}/{id}");
        match method {
            "POST" => {
                let name = body["name"].as_str().unwrap_or_default().to_owned();
                if self.own_names(route).values().any(|known| *known == name) {
                    return Err(format!("'{name}' already exists."));
                }
                self.next_part += 1;
                let id = format!("own{}", self.next_part);
                body["id"] = json!(id);
                body["isUserDefined"] = json!(true);
                parts::settle_own(route, &mut body);
                self.own_names(route).insert(id.clone(), name);
                let all = self.own.entry(route.into()).or_default();
                all.insert(id, body);
            }
            "PATCH" => {
                let all = self.own.get_mut(route);
                let item = all.and_then(|all| all.get_mut(id)).ok_or_else(missing)?;
                // The service answers 200 to a tag, and keeps the old one.
                if let Some(fields) = body.as_object_mut() {
                    fields.remove("tag");
                }
                if let Some(fields) = item.as_object_mut() {
                    merge(fields, &body)?;
                }
                parts::settle_own(route, item);
            }
            "DELETE" => {
                let all = self.own.get_mut(route);
                all.and_then(|all| all.remove(id)).ok_or_else(missing)?;
                self.own_names(route).remove(id);
            }
            _ => return Err(format!("unsupported command {method} {route}")),
        }
        Ok(())
    }

    /// The ID of the policy with this full path.
    #[must_use]
    pub fn id_of(&self, full_path: &str) -> Option<String> {
        self.by_id
            .iter()
            .find(|(_, p)| p.full_path == full_path)
            .map(|(id, _)| id.clone())
    }

    /// An `export-policy` task: the document of the policy that the link
    /// names, as the `file` of its result.
    ///
    /// # Errors
    /// The message of the service for a policy that is missing.
    pub fn export(&self, body: &Value) -> Result<Value, String> {
        let link = body["policyReference"]["link"].as_str().unwrap_or_default();
        let id = link.rsplit('/').next().unwrap_or_default();
        let policy = self
            .by_id
            .get(id)
            .ok_or_else(|| format!("Policy {id} not found"))?;
        let mut document = policy_json(id, policy);
        if let Some(fields) = document.as_object_mut() {
            for name in ["id", "isModified", "kind", "virtualServers"] {
                fields.remove(name);
            }
        }
        if let Some(Value::Object(fields)) = document.get_mut("ip-intelligence") {
            fields.remove(HIDDEN);
        }
        for resource in ["data-guard", "deception-settings", "login-enforcement"] {
            if let Some(settings) = document.get_mut(resource) {
                parts::document_form(settings);
            }
        }
        for (segment, items) in &policy.parts {
            // A document has neither of these.
            if ["flows", "sections"].contains(&segment.as_str()) {
                continue;
            }
            let items: Vec<Value> = items
                .iter()
                .filter(|item| item["level"] != "flow")
                .cloned()
                .map(|mut item| {
                    if let Some(fields) = item.as_object_mut() {
                        fields.remove("id");
                        // A document names a signature set.
                        if let Some(set) = fields.remove("signatureSetReference") {
                            fields.insert("name".into(), set["name"].clone());
                        }
                        if let Some(it) = fields.remove("serverTechnologyReference") {
                            let name = "serverTechnologyName";
                            fields.insert(name.into(), it[name].clone());
                        }
                        if let Some(url) = fields.remove("urlReference") {
                            let url = json!({"name": url["name"], "protocol": url["protocol"]});
                            fields.insert("url".into(), url);
                        }
                    }
                    parts::document_form(&mut item);
                    item
                })
                .collect();
            document[segment] = json!(items);
        }
        let file = json!({"policy": document}).to_string();
        Ok(json!({"status": "COMPLETED", "result": {"file": file, "message": "exported"}}))
    }

    /// Moves the virtual servers of one policy to another, as a publish of
    /// an LTM policy that now names the other does.
    pub fn move_attachment(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        let (Some(from), Some(to)) = (self.id_of(from), self.id_of(to)) else {
            return;
        };
        let servers = self
            .by_id
            .get_mut(&from)
            .and_then(|p| p.fields.remove("virtualServers"));
        if let (Some(servers), Some(policy)) = (servers, self.by_id.get_mut(&to)) {
            policy.fields.insert("virtualServers".into(), servers);
        }
    }

    /// An `import-policy` task. As on 21.1.0.4, only the full path at the
    /// top of the request places the policy; without it the policy goes to
    /// `/Common`, and a name that exists gets `_2`.
    ///
    /// # Errors
    /// The message of the service for a document that does not parse.
    pub fn import(&mut self, body: &Value) -> Result<Value, String> {
        let file = body["file"].as_str().unwrap_or_default();
        let document: Value = serde_json::from_str(file).map_err(|e| e.to_string())?;
        let policy = &document["policy"];
        let name = policy["name"].as_str().unwrap_or("imported");
        let mut full_path = body["fullPath"]
            .as_str()
            .map_or_else(|| format!("/Common/{name}"), str::to_owned);
        if self.id_of(&full_path).is_some() {
            full_path.push_str("_2");
        }
        self.next_part += 1;
        let id = format!("imported{}", self.next_part);
        let mut fields = Map::new();
        let mut parts = BTreeMap::new();
        for (field, value) in policy.as_object().into_iter().flatten() {
            match (field.as_str(), value) {
                ("name" | "fullPath" | "partition", _) => {}
                (segment, Value::Array(items)) => {
                    let items = items
                        .iter()
                        .cloned()
                        .map(|mut item| {
                            self.next_part += 1;
                            item["id"] = json!(format!("part{}", self.next_part));
                            if segment == "signature-sets" {
                                let name = item.as_object_mut().and_then(|f| f.remove("name"));
                                let name = name.unwrap_or_default();
                                let set = self.signature_sets.iter().find(|(_, n)| name == **n);
                                let id = set.map_or("unknown", |(id, _)| id);
                                item["signatureSetReference"] = json!({
                                    "link": format!("https://localhost{SIGNATURE_SETS}/{id}"),
                                    "name": name,
                                });
                            }
                            item
                        })
                        .collect();
                    parts.insert(segment.to_owned(), items);
                }
                _ => {
                    fields.insert(field.clone(), value.clone());
                }
            }
        }
        self.by_id.insert(
            id,
            Policy {
                full_path: full_path.clone(),
                fields,
                parts,
                modified: false,
                fresh: true,
            },
        );
        Ok(
            json!({"status": "COMPLETED", "result": {"message": format!("The security policy name is '{full_path}'.")}}),
        )
    }
}

/// Adds what the reply says of the target of each link of a new part, and the
/// name of a country.
fn add_names(
    segment: &str,
    key: &str,
    item: &mut Value,
    [sets, technologies]: [&BTreeMap<String, String>; 2],
    urls: &[Value],
) -> Result<(), String> {
    match segment {
        // A set is named by its link only; the reply adds the name.
        "signature-sets" => {
            let set = sets.get(key).ok_or("Could not find the signature set")?;
            item["signatureSetReference"]["name"] = json!(set);
        }
        "server-technologies" => {
            let name = technologies.get(key);
            let name = name.ok_or("internal data inconsistency was detected")?;
            item["serverTechnologyReference"]["serverTechnologyName"] = json!(name);
        }
        // The device takes any text as a code. One that it does not know is
        // the name too.
        "disallowed-geolocations" => {
            let name = if key == "NZ" { "New Zealand" } else { key };
            item["countryName"] = json!(name);
        }
        _ if OF_A_URL.contains(&segment) => {
            let url = urls.iter().find(|url| url["id"] == *key);
            let url = url.ok_or("Could not find the URL")?;
            for name in ["name", "protocol"] {
                item["urlReference"][name] = url[name].clone();
            }
        }
        _ => {}
    }
    Ok(())
}

/// Where the categories of the IP address intelligence are while it is off.
const HIDDEN: &str = "hidden";

/// Changes the categories of the IP address intelligence. The service keeps a
/// category that the change does not name.
fn merge_categories(settings: &mut Map<String, Value>, body: &Value) {
    if let Some(enabled) = body.get("enabled") {
        settings.insert("enabled".into(), enabled.clone());
    }
    let hidden = settings.remove(HIDDEN);
    if let Some(hidden) = hidden {
        settings.insert("ipIntelligenceCategories".into(), hidden);
    }
    let new = body["ipIntelligenceCategories"].as_array();
    if let Some(Value::Array(all)) = settings.get_mut("ipIntelligenceCategories") {
        for new in new.into_iter().flatten() {
            let mut known = all.iter_mut();
            if let Some(old) = known.find(|old| old["category"] == new["category"]) {
                for name in ["alarm", "block"] {
                    old[name] = new[name].clone();
                }
            }
        }
    }
}

/// The fields of a settings resource with a switch, after a change. While the
/// switch is off, the device keeps no other field, and it drops a change of
/// one without an error. A switch to on gives each other field a value.
fn switched(segment: &str, settings: &mut Map<String, Value>) {
    match segment {
        "policy-builder" => {
            // Only automatic learning has an automatic apply.
            let automatic = settings.get("learningMode") == Some(&json!("automatic"));
            let apply = [("autoApply", json!({"frequency": "real-time"}))];
            keep(settings, automatic, apply);
            if let Some(Value::Object(apply)) = settings.get_mut("autoApply") {
                auto_apply(apply);
            }
            return;
        }
        "ip-intelligence" => {
            let name = "ipIntelligenceCategories";
            if settings["enabled"] == false {
                if let Some(all) = settings.remove(name) {
                    settings.insert(HIDDEN.into(), all);
                }
            } else {
                let category = |name| json!({"category": name, "alarm": false, "block": false, "description": name});
                let all = ["Spam Sources", "Tor Proxies"].map(category);
                settings.entry(name).or_insert_with(|| json!(all));
            }
            return;
        }
        "deception-settings" => {
            if settings.get("enableCustomResponses") == Some(&json!(true)) {
                settings.remove("serverTechnologyReference");
            }
            return;
        }
        "general" => {
            let details = ["dynamicSessionIdInUrl", "dynamicSessionIdDescription"];
            let on = settings.get("useDynamicSessionIdInUrl") == Some(&json!(true));
            keep(settings, on, details.map(|name| (name, json!(""))));
            if let Some(Value::Array(all)) = settings.get_mut("allowedResponseCodes") {
                all.sort_by_key(Value::as_u64);
            }
            if let Some(Value::Array(all)) = settings.get_mut("customXffHeaders") {
                all.sort_by_key(ToString::to_string);
            }
            return;
        }
        _ => {}
    }
    let (kept, details) = match segment {
        "data-guard" => (
            ["enabled", "enforcementMode", "enforcementUrls"].as_slice(),
            json!({"creditCardNumbers": true, "usSocialSecurityNumbers": true,
                "customPatterns": false, "exceptionPatterns": false,
                "fileContentDetection": false, "maskData": false,
                "lastCcnDigitsToExpose": 4, "lastSsnDigitsToExpose": 4}),
        ),
        "csrf-protection" => (
            ["enabled"].as_slice(),
            json!({"expirationTimeInSeconds": "disabled", "sslOnly": false}),
        ),
        _ => return,
    };
    if settings["enabled"] == false {
        settings.retain(|name, _| kept.contains(&name.as_str()));
        return;
    }
    for (name, value) in details.as_object().into_iter().flatten() {
        settings.entry(name).or_insert_with(|| value.clone());
    }
    if segment == "data-guard" {
        // The device gives the details of the patterns only while they are on
        // (LAB-110).
        let custom = settings["customPatterns"] == true;
        let details = [
            ("customPatternsList", json!([])),
            ("firstCustomCharactersToExpose", json!(0)),
            ("lastCustomCharactersToExpose", json!(0)),
        ];
        keep(settings, custom, details);
        let exceptions = settings["exceptionPatterns"] == true;
        keep(settings, exceptions, [("exceptionPatternsList", json!([]))]);
        let content = settings["fileContentDetection"] == true;
        let name = "fileContentDetectionFormatReferences";
        keep(settings, content, [(name, json!([]))]);
    }
}

/// Gives each field a value while it is on, and removes it while it is off.
fn keep<const N: usize>(settings: &mut Map<String, Value>, on: bool, details: [(&str, Value); N]) {
    for (name, value) in details {
        if on {
            settings.entry(name).or_insert(value);
        } else {
            settings.remove(name);
        }
    }
}

/// The automatic apply. The device forgets the days and the times with another
/// frequency than `scheduled` (LAB-91).
fn auto_apply(apply: &mut Map<String, Value>) {
    let days = [
        "applyOnMondays",
        "applyOnTuesdays",
        "applyOnWednesdays",
        "applyOnThursdays",
        "applyOnFridays",
        "applyOnSaturdays",
        "applyOnSundays",
    ];
    let scheduled = apply["frequency"] == "scheduled";
    let all = ["applyOnAllDays", "applyAtAllTimes"];
    keep(apply, scheduled, all.map(|name| (name, json!(true))));
    let some = |name: &str| scheduled && apply[name] == false;
    let (some_days, some_times) = (some("applyOnAllDays"), some("applyAtAllTimes"));
    keep(apply, some_days, days.map(|name| (name, json!(false))));
    let times = [("startTime", json!("00:00")), ("endTime", json!("23:59"))];
    keep(apply, some_times, times);
}

/// Changes the fields. A group of values keeps those that the change does not
/// name. As the service does, it refuses a value of another type.
fn merge(fields: &mut Map<String, Value>, body: &Value) -> Result<(), String> {
    for (name, value) in body.as_object().into_iter().flatten() {
        // The service answers 200 to these, and keeps the old value.
        if name == "isAllowed" || value.is_null() && name.ends_with("Reference") {
            continue;
        }
        if value.is_null() {
            fields.remove(name);
            continue;
        }
        // The expiration of a CSRF token or a login is a number or the word `disabled`.
        let expires = ["expirationTimeInSeconds", "expirationTimePeriod"].contains(&&**name);
        let word = |value: &Value| expires && value == "disabled";
        let same = |old: &Value| {
            word(old) || word(value) || std::mem::discriminant(old) == std::mem::discriminant(value)
        };
        if fields
            .get(name)
            .is_some_and(|old| !old.is_null() && !same(old))
        {
            return Err(format!("The value of '{name}' has the wrong type."));
        }
        match (fields.get_mut(name), value) {
            (Some(Value::Object(group)), Value::Object(_)) => merge(group, value)?,
            _ => {
                fields.insert(name.clone(), value.clone());
            }
        }
    }
    Ok(())
}

fn policy_json(id: &str, policy: &Policy) -> Value {
    let mut out = Value::Object(policy.fields.clone());
    let rest = policy.full_path.trim_start_matches('/');
    let (partition, name) = rest.split_once('/').unwrap_or(("Common", rest));
    out["id"] = json!(id);
    out["fullPath"] = json!(policy.full_path);
    out["name"] = json!(name);
    out["partition"] = json!(partition);
    out["isModified"] = json!(policy.modified);
    out["kind"] = json!("tm:asm:policies:policystate");
    out
}

/// The full path in a filter such as `fullPath eq '/P/wp'`, encoded.
pub(crate) fn filter_path(query: &str) -> Option<String> {
    let (_, text) = form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == "$filter")?;
    let start = text.find('\'')? + 1;
    let end = text[start..].find('\'')? + start;
    Some(text[start..end].to_owned())
}

#[cfg(test)]
#[test]
fn the_filter_path_comes_from_the_query() {
    assert_eq!(
        filter_path("%24filter=fullPath+eq+%27%2FP%2Fwp%27&%24select=id").as_deref(),
        Some("/P/wp")
    );
    assert_eq!(
        filter_path("$filter=fullPath%20eq%20%27%2FP%2Fwp%27").as_deref(),
        Some("/P/wp")
    );
    // A `%` before a character of more than one byte stays as it is. The
    // hand decoder before the library panicked on it.
    assert_eq!(
        filter_path("$filter=x%\u{e9}+eq+%27%2FP%2Fw\u{e9}%27").as_deref(),
        Some("/P/w\u{e9}")
    );
    assert_eq!(filter_path("%24top=1"), None);
}
