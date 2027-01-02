// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Portable listener placement over a qualified fleet and its physical views.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{
    definitions::{Digest, Document, DocumentRole},
    inventory::Time,
    placement::qualification::{AuthorityStamp, MemberIdentity, Population, Qualified},
};
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use super::private_path::{Backend, Verified};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum ListenerKind {
    Edge,
    Handoff,
    Private,
}

/// The exact address purpose that a listener consumes. Ports sharing a
/// managed address share the same acquisition slot.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Address {
    Managed {
        site: String,
        authority: String,
        name: String,
        source: String,
    },
    MemberLocal(MemberIdentity),
    Floating {
        authority: String,
        generation: u64,
    },
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ListenerKey {
    pub name: String,
    pub site: String,
    pub authority: String,
    pub generation: u64,
    pub kind: ListenerKind,
}

/// Workload intent on a particular configuration authority. The native
/// compiler must resolve source classes and referenced handles before sending.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Listener {
    pub key: ListenerKey,
    pub hostname: Option<String>,
    pub port: u16,
    pub transport: String,
    pub address: Address,
    pub allow_from: BTreeSet<String>,
    pub certificates: BTreeSet<String>,
    /// Portable service behaviour for the terminating leg of this listener.
    /// Transport-only ingress uses the separately qualified handoff joins.
    pub service_intent: Option<Value>,
    /// A single deployment-wide writer and its exact path from this listener.
    pub private_backend: Option<Backend>,
    pub redirect: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum PublicationRoute {
    External,
    BigIpDns,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Name {
    pub listener: String,
    pub hostname: String,
    pub source: String,
    pub view: String,
    pub ttl: u64,
    pub answers: BTreeSet<ListenerKey>,
    pub dns_authorities: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum DeviceDisposition {
    Writer,
    Receiver,
    InventoryOnly,
    External,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeviceView {
    pub authority: String,
    pub member: MemberIdentity,
    pub disposition: DeviceDisposition,
    pub common: BTreeSet<ListenerKey>,
    pub publication: BTreeSet<String>,
}

/// Listener and publication scopes with explicit dormant and external members.
#[derive(Debug)]
pub struct Projection {
    pub listeners: BTreeMap<ListenerKey, Listener>,
    pub addresses: BTreeSet<Address>,
    pub names: Vec<Name>,
    pub public_sites: BTreeSet<String>,
    pub publication: PublicationRoute,
    pub devices: BTreeMap<String, DeviceView>,
    pub material: Digest,
}

#[derive(Debug, Error)]
pub enum ProjectionError {
    #[error("definition, assignment, inventory and selection pins must agree")]
    Pin,
    #[error("the approved inventory or path lacks a target for {0}")]
    Target(String),
    #[error("listener {0} has unsupported or ambiguous intent")]
    Listener(String),
    #[error("the selected projection has no canonical encoding")]
    Encoding,
}

struct Inputs<'a> {
    sites: BTreeSet<&'a str>,
    classes: BTreeSet<&'a str>,
    roles: BTreeMap<&'a str, BTreeMap<&'a str, Vec<&'a AuthorityStamp>>>,
    estate: &'a Value,
    workload: &'a Value,
    assignment: Digest,
    population: Digest,
    private_paths: Option<(&'a BTreeMap<String, Verified>, Time)>,
}

impl Projection {
    /// Expand the approved public, handoff and private listener sets. Managed
    /// addresses and certificate handles stay as inputs to the native stage.
    ///
    /// # Errors
    /// Incomplete population or scope, unsupported listener or DNS intent,
    /// or missing, foreign, or ambiguous placement.
    pub fn render(
        estate: &Document,
        workload: &Document,
        assignment: &Document,
        population: &Population,
        selected: &Qualified,
    ) -> Result<Self, ProjectionError> {
        Self::render_bound(estate, workload, assignment, population, selected, None)
    }

    /// Render listeners whose deployment-wide private writer and path from
    /// each site have already been independently qualified. Missing or stale
    /// path evidence holds that projection.
    ///
    /// # Errors
    /// The problem of [`Self::render`] or an unverified private backend.
    pub fn render_with_private_paths(
        estate: &Document,
        workload: &Document,
        assignment: &Document,
        population: &Population,
        selected: &Qualified,
        proofs: &BTreeMap<String, Verified>,
        now: Time,
    ) -> Result<Self, ProjectionError> {
        Self::render_bound(
            estate,
            workload,
            assignment,
            population,
            selected,
            Some((proofs, now)),
        )
    }

    fn render_bound(
        estate: &Document,
        workload: &Document,
        assignment: &Document,
        population: &Population,
        selected: &Qualified,
        private_paths: Option<(&BTreeMap<String, Verified>, Time)>,
    ) -> Result<Self, ProjectionError> {
        let mut inputs = Inputs::check(estate, workload, assignment, population, selected)?;
        inputs.private_paths = private_paths;
        let publication = match inputs.estate["publication"]["mode"].as_str() {
            Some("external-a") => PublicationRoute::External,
            Some("gtm-wide-ip-a") => PublicationRoute::BigIpDns,
            _ => return Err(ProjectionError::Target("public DNS".into())),
        };
        let published: BTreeSet<_> = words(&inputs.estate["publication"]["eligibleSites"])
            .ok_or(ProjectionError::Pin)?
            .intersection(&inputs.sites)
            .copied()
            .collect();
        if published.is_empty() {
            return Err(ProjectionError::Target("public sites".into()));
        }
        let mut listeners = BTreeMap::new();
        let mut addresses = BTreeSet::new();
        let mut names = Vec::new();
        let declarations = inputs.workload["listeners"]
            .as_object()
            .ok_or(ProjectionError::Pin)?;
        for (name, raw) in declarations {
            let shape = intent(name, raw, declarations, &inputs)?;
            let mut answer_keys = BTreeSet::new();
            for site in &inputs.sites {
                let mut placed = distribute(&inputs, &shape, site)?;
                for listener in placed.drain(..) {
                    if let Address::Managed { .. } = listener.address {
                        addresses.insert(listener.address.clone());
                    }
                    if listener.key.kind == ListenerKind::Private
                        || (listener.key.kind == ListenerKind::Edge && published.contains(site))
                    {
                        answer_keys.insert(listener.key.clone());
                    }
                    if listeners.insert(listener.key.clone(), listener).is_some() {
                        return Err(ProjectionError::Listener(name.clone()));
                    }
                }
            }
            names.extend(names_for(&inputs, &shape, raw, answer_keys, publication)?);
        }
        if !listeners.keys().any(|key| key.kind == ListenerKind::Edge) {
            return Err(ProjectionError::Target("public listeners".into()));
        }
        let devices = physical_views(&inputs, population, &listeners, &names)?;
        let material = Digest::of(
            "estate.listener-projection",
            &(
                assignment.digest(),
                estate.digest(),
                workload.digest(),
                selected.digest(),
                listeners.values().collect::<Vec<_>>(),
                &addresses,
                &names,
                &devices,
            ),
        )
        .map_err(|_| ProjectionError::Encoding)?;
        Ok(Self {
            listeners,
            addresses,
            names,
            devices,
            publication,
            material,
            public_sites: published.into_iter().map(str::to_owned).collect(),
        })
    }
}

impl<'a> Inputs<'a> {
    fn check(
        estate: &'a Document,
        workload: &'a Document,
        assignment: &'a Document,
        population: &'a Population,
        selected: &'a Qualified,
    ) -> Result<Self, ProjectionError> {
        let request = assignment.value();
        let estate_value = estate.value();
        let workload_value = workload.value();
        if estate.role() != DocumentRole::Definition
            || workload.role() != DocumentRole::Definition
            || assignment.role() != DocumentRole::Assignment
            || estate_value["kind"] != "estate"
            || workload_value["kind"] != "workload"
            || !pin_matches(&request["estate"], estate_value)
            || !pin_matches(&request["definition"], workload_value)
            || selected.proposal().assignment != assignment.digest()
            || selected.proposal().population != population.identity
            || !population.complete
        {
            return Err(ProjectionError::Pin);
        }
        let sites = words(&request["subjectScope"]["sites"]).ok_or(ProjectionError::Pin)?;
        let classes = words(&request["subjectScope"]["classes"]).ok_or(ProjectionError::Pin)?;
        let estate = &estate_value["spec"];
        let workload = &workload_value["spec"];
        let mut roles: BTreeMap<_, BTreeMap<_, Vec<_>>> = BTreeMap::new();
        let mut authorities = BTreeSet::new();
        for (slot, authority) in &selected.proposal().selected {
            let target = &selected.slots()[slot];
            if !sites.contains(target.site.as_str())
                || estate["roles"].get(&target.role).is_none()
                || !authorities.insert(&authority.authority)
                || population
                    .authorities
                    .get(&authority.authority)
                    .is_none_or(|current| {
                        current.stamp != *authority
                            || current.site != target.site
                            || !current.roles.contains(&target.role)
                    })
            {
                return Err(ProjectionError::Target(slot.clone()));
            }
            roles
                .entry(target.site.as_str())
                .or_default()
                .entry(target.role.as_str())
                .or_default()
                .push(authority);
        }
        Ok(Self {
            sites,
            classes,
            roles,
            estate,
            workload,
            assignment: assignment.digest(),
            population: population.identity,
            private_paths: None,
        })
    }

    fn target(&self, site: &str, role: &str) -> Result<&[&AuthorityStamp], ProjectionError> {
        self.roles
            .get(site)
            .and_then(|roles| roles.get(role))
            .map(Vec::as_slice)
            .ok_or_else(|| ProjectionError::Target(format!("{site}/{role}")))
    }

    fn external(&self, role: &str) -> bool {
        let role = &self.estate["roles"][role];
        role["management"] == "observe-only" || role["static"] == true
    }
}

struct Intent<'a> {
    name: &'a str,
    hostname: Option<&'a str>,
    port: u16,
    transport: &'a str,
    address: &'a str,
    source: &'a str,
    private: bool,
    remote_backend: Option<(&'a str, Digest)>,
    allow_from: BTreeSet<&'a str>,
    certificates: BTreeSet<&'a str>,
    raw: &'a Value,
    redirect: Option<&'a str>,
}

fn intent<'a>(
    name: &'a str,
    raw: &'a Value,
    declarations: &'a serde_json::Map<String, Value>,
    inputs: &Inputs<'a>,
) -> Result<Intent<'a>, ProjectionError> {
    let bad = || ProjectionError::Listener(name.into());
    let private = match raw["visibility"].as_str() {
        Some("private") => true,
        Some("public") => false,
        _ => return Err(bad()),
    };
    if !raw["exposureClass"]
        .as_str()
        .is_some_and(|class| inputs.classes.contains(class))
    {
        return Err(bad());
    }
    let transport = raw["transport"]
        .as_str()
        .filter(|&value| matches!(value, "tcp" | "udp"))
        .ok_or_else(bad)?;
    let port = raw["port"]
        .as_u64()
        .and_then(|value| u16::try_from(value).ok())
        .filter(|&p| p > 0)
        .ok_or_else(bad)?;
    let address = raw["address"].as_str().ok_or_else(bad)?;
    let bound = &inputs.workload["addresses"][address];
    let source = bound["source"]
        .as_str()
        .filter(|_| bound["scope"] == "per-site" && bound["visibility"] == raw["visibility"])
        .ok_or_else(bad)?;
    let allow_from = if private {
        words(&raw["allowFrom"]).ok_or_else(bad)?
    } else {
        BTreeSet::new()
    };
    let certificates = if raw["clientTls"].is_object() {
        let names = words(&raw["clientTls"]["certKeys"]).ok_or_else(bad)?;
        if names
            .iter()
            .any(|id| inputs.workload["certificates"].get(id).is_none())
        {
            return Err(bad());
        }
        names
    } else {
        BTreeSet::new()
    };
    let redirect = raw["redirect"]["target"].as_str();
    if raw["redirect"].is_object()
        && !redirect.is_some_and(|target| {
            target != name
                && declarations.get(target).is_some_and(|destination| {
                    destination["visibility"] == raw["visibility"]
                        && destination["hostname"] == raw["hostname"]
                        && destination.get("redirect").is_none()
                })
        })
    {
        return Err(bad());
    }
    Ok(Intent {
        name,
        hostname: raw["hostname"].as_str(),
        port,
        transport,
        address,
        source,
        private,
        remote_backend: remote_backend(inputs, raw, private, name)?,
        allow_from,
        certificates,
        raw,
        redirect,
    })
}

/// The backend definition identity used to bind directory and path evidence.
///
/// # Errors
/// Unknown backend, different document role or invalid canonical material.
pub fn backend_identity(workload: &Document, name: &str) -> Result<Digest, ProjectionError> {
    if workload.role() != DocumentRole::Definition || workload.value()["kind"] != "workload" {
        return Err(ProjectionError::Pin);
    }
    let backend = workload.value()["spec"]["backends"]
        .get(name)
        .ok_or_else(|| ProjectionError::Target(name.into()))?;
    backend_material(backend)
}

fn backend_material(backend: &Value) -> Result<Digest, ProjectionError> {
    Digest::of("estate.backend-definition", backend).map_err(|_| ProjectionError::Encoding)
}

fn remote_backend<'a>(
    inputs: &Inputs<'a>,
    listener: &'a Value,
    private: bool,
    listener_name: &str,
) -> Result<Option<(&'a str, Digest)>, ProjectionError> {
    let Some(name) = listener["forward"].as_str() else {
        return Ok(None);
    };
    let backend = &inputs.workload["backends"][name];
    if backend["remotePath"] != "verified-private-only" {
        return Ok(None);
    }
    if !private
        || listener["tls"] != "passthrough"
        || backend["cardinalityScope"] != "per-deployment"
        || backend["dataOwnership"] != "single-fenced-writer"
        || backend["health"]["minimum"] != 1
        || backend["health"]["maximum"] != 1
        || backend["health"]["require"] != "fenced-writer"
        || backend["port"] != listener["port"]
    {
        return Err(ProjectionError::Listener(listener_name.into()));
    }
    backend_material(backend).map(|material| Some((name, material)))
}

fn distribute(
    inputs: &Inputs<'_>,
    intent: &Intent<'_>,
    site: &str,
) -> Result<Vec<Listener>, ProjectionError> {
    let route = if intent.private { "private" } else { "public" };
    let path = inputs.estate["paths"][route]
        .as_array()
        .ok_or_else(|| ProjectionError::Target(route.into()))?;
    let first = path
        .first()
        .and_then(Value::as_str)
        .ok_or_else(|| ProjectionError::Target(route.into()))?;
    let edge = inputs.target(site, first)?;
    if edge.len() != 1 || inputs.external(first) {
        return Err(ProjectionError::Target(format!("{site}/{first}")));
    }
    let primary = edge[0];
    let handoff = !intent.private && inputs.estate["placement"]["handoff"] != "none";
    let kind = if intent.private {
        ListenerKind::Private
    } else {
        ListenerKind::Edge
    };
    let address = Address::Managed {
        site: site.into(),
        authority: primary.authority.clone(),
        name: intent.address.into(),
        source: intent.source.into(),
    };
    let mut edge = listener(
        intent,
        site,
        primary,
        kind,
        address,
        &intent.allow_from,
        !handoff,
    );
    if let Some((name, backend)) = intent.remote_backend {
        let resolved = inputs
            .private_paths
            .and_then(|(proofs, now)| {
                proofs.get(name)?.for_listener(
                    inputs.assignment,
                    inputs.population,
                    backend,
                    site,
                    primary,
                    now,
                )
            })
            .ok_or_else(|| ProjectionError::Target(format!("{site}/{name}/private-path")))?;
        edge.private_backend = Some(resolved.clone());
    }
    let mut placed = vec![edge];
    if handoff {
        let next = path
            .get(1)
            .and_then(Value::as_str)
            .ok_or_else(|| ProjectionError::Target(route.into()))?;
        if next == first
            || inputs.external(next)
            || inputs.estate["placement"]["handoff"] != "deployed-frontend-per-port"
        {
            return Err(ProjectionError::Target(format!("{site}/{next}")));
        }
        for authority in inputs.target(site, next)? {
            let address = match authority.physical.iter().next() {
                Some(member) if authority.physical.len() == 1 => {
                    Address::MemberLocal(member.clone())
                }
                Some(_) => Address::Floating {
                    authority: authority.authority.clone(),
                    generation: authority.target_generation,
                },
                None => return Err(ProjectionError::Target(format!("{site}/{next}"))),
            };
            let required_sources = BTreeSet::from(["selected-ingress-attachments"]);
            placed.push(listener(
                intent,
                site,
                authority,
                ListenerKind::Handoff,
                address,
                &required_sources,
                true,
            ));
        }
    }
    Ok(placed)
}

fn listener(
    intent: &Intent<'_>,
    site: &str,
    authority: &AuthorityStamp,
    kind: ListenerKind,
    address: Address,
    sources: &BTreeSet<&str>,
    terminates: bool,
) -> Listener {
    let certificates = if terminates {
        intent
            .certificates
            .iter()
            .map(|name| (*name).into())
            .collect()
    } else {
        BTreeSet::new()
    };
    Listener {
        key: ListenerKey {
            name: intent.name.into(),
            site: site.into(),
            authority: authority.authority.clone(),
            generation: authority.target_generation,
            kind,
        },
        hostname: intent.hostname.map(str::to_owned),
        port: intent.port,
        transport: intent.transport.into(),
        address,
        allow_from: sources.iter().map(|name| (*name).into()).collect(),
        certificates,
        service_intent: terminates.then(|| intent.raw.clone()),
        private_backend: None,
        redirect: intent.redirect.filter(|_| terminates).map(str::to_owned),
    }
}

fn names_for(
    inputs: &Inputs<'_>,
    intent: &Intent<'_>,
    raw: &Value,
    answers: BTreeSet<ListenerKey>,
    publication: PublicationRoute,
) -> Result<Vec<Name>, ProjectionError> {
    let publish = &raw["publish"];
    if publish.is_null() || publish == "none" {
        return Ok(Vec::new());
    }
    let bad = || ProjectionError::Listener(intent.name.into());
    let hostname = intent
        .hostname
        .filter(|host| !host.is_empty())
        .ok_or_else(bad)?;
    let source = publish["source"].as_str().ok_or_else(bad)?;
    let ttl = publish["ttlSeconds"]
        .as_u64()
        .filter(|&value| value > 0)
        .ok_or_else(bad)?;
    let view = publish["view"].as_str().ok_or_else(bad)?;
    if publish["type"] != "A"
        || (intent.private && view != "site-private")
        || (!intent.private && view != "public")
        || answers.is_empty()
    {
        return Err(bad());
    }
    let name = |answers, dns_authorities| Name {
        listener: intent.name.into(),
        hostname: hostname.into(),
        source: source.into(),
        view: view.into(),
        ttl,
        answers,
        dns_authorities,
    };
    if intent.private {
        return Ok(answers
            .into_iter()
            .map(|key| name([key].into(), BTreeSet::new()))
            .collect());
    }
    let mut authorities = BTreeSet::new();
    if publication == PublicationRoute::BigIpDns {
        if inputs.external("dns") {
            return Err(ProjectionError::Target("dns".into()));
        }
        for site in answers
            .iter()
            .map(|answer| &answer.site)
            .collect::<BTreeSet<_>>()
        {
            authorities.extend(
                inputs
                    .target(site, "dns")?
                    .iter()
                    .map(|stamp| stamp.authority.clone()),
            );
        }
    }
    Ok(vec![name(answers, authorities)])
}

fn physical_views(
    inputs: &Inputs<'_>,
    population: &Population,
    listeners: &BTreeMap<ListenerKey, Listener>,
    names: &[Name],
) -> Result<BTreeMap<String, DeviceView>, ProjectionError> {
    let mut views = BTreeMap::new();
    for (authority, candidate) in &population.authorities {
        if !inputs.sites.contains(candidate.site.as_str()) {
            continue;
        }
        let stamp = &candidate.stamp;
        let common: BTreeSet<_> = listeners
            .keys()
            .filter(|key| key.authority == *authority)
            .cloned()
            .collect();
        let publication: BTreeSet<_> = names
            .iter()
            .filter(|name| name.dns_authorities.contains(authority))
            .map(|name| name.hostname.clone())
            .collect();
        let external = candidate.roles.iter().any(|role| inputs.external(role));
        if external && (!common.is_empty() || !publication.is_empty()) {
            return Err(ProjectionError::Target(authority.clone()));
        }
        for member in &stamp.physical {
            let disposition = if external {
                DeviceDisposition::External
            } else if common.is_empty() && publication.is_empty() {
                DeviceDisposition::InventoryOnly
            } else if member.name == stamp.layout.writer {
                DeviceDisposition::Writer
            } else {
                DeviceDisposition::Receiver
            };
            let view = DeviceView {
                authority: stamp.authority.clone(),
                member: member.clone(),
                disposition,
                common: common.clone(),
                publication: publication.clone(),
            };
            if views.insert(member.physical_id.clone(), view).is_some() {
                return Err(ProjectionError::Target(member.physical_id.clone()));
            }
        }
    }
    Ok(views)
}

fn pin_matches(reference: &Value, document: &Value) -> bool {
    reference["kind"] == document["kind"]
        && reference["id"] == document["id"]
        && reference["revision"] == document["revision"]
}

fn words(value: &Value) -> Option<BTreeSet<&str>> {
    let sequence = value.as_array()?;
    let set = sequence
        .iter()
        .map(|word| word.as_str().filter(|word| !word.is_empty()))
        .collect::<Option<BTreeSet<_>>>()?;
    (!set.is_empty() && sequence.len() == set.len()).then_some(set)
}
