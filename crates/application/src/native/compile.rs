// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Problem, secret};
use bigip_object::{Field, Form, Kind, ObjectRef, Schema, Value};
use bigip_planner::{Activation, Desired, Edit, FieldPath};

use super::{
    ComponentActivation, Document, Json, Management, Placement, Resource, SitePlacement, Workload,
    dimensions::{Bindings, Instance, Instances, expand},
    expression, invalid, reference,
};

pub(super) fn compile(
    document: &Document,
    schema: &Schema,
    authority: &str,
    placement: &Placement,
) -> Result<Workload, Problem> {
    if authority.trim().is_empty() {
        return Err(invalid("a workload needs a nonempty authority"));
    }
    let inputs = Inputs::new(document, schema, PlacementInput::Explicit(placement))?;
    if inputs.authorities.iter().any(|placed| *placed != authority) {
        return Err(invalid(format!(
            "the workload has components placed outside {authority}"
        )));
    }
    compile_on(document, schema, authority, &inputs, true)
}

pub(super) fn compile_estate(
    document: &Document,
    schema: &Schema,
    placement: PlacementInput<'_>,
) -> Result<BTreeMap<String, Workload>, Problem> {
    let inputs = Inputs::new(document, schema, placement)?;
    if inputs.authorities.is_empty() {
        return Err(invalid("an estate workload needs a placed component"));
    }
    inputs
        .authorities
        .iter()
        .map(|&authority| {
            compile_on(document, schema, authority, &inputs, false)
                .map(|workload| (authority.into(), workload))
        })
        .collect()
}

/// What the placement selected for one component.
pub(super) struct Target<'a> {
    pub authority: &'a str,
    pub labels: Option<&'a BTreeMap<String, String>>,
    pub folder: Option<&'a str>,
    pub read_only: Option<&'a str>,
}

/// The inventory label of each derived dimension.
pub(super) fn labels_of(document: &Document) -> BTreeMap<&str, &str> {
    document
        .dimensions
        .iter()
        .filter_map(|(name, dimension)| Some((name.as_str(), dimension.label(name)?)))
        .collect()
}

#[derive(Clone, Copy)]
pub(super) enum PlacementInput<'a> {
    Explicit(&'a Placement),
    Sites(&'a SitePlacement),
}

impl<'a> PlacementInput<'a> {
    pub fn target(
        self,
        role: &str,
        bindings: &Bindings,
        labels: &BTreeMap<&str, &str>,
        component: &str,
    ) -> Result<Target<'a>, Problem> {
        let target = match self {
            Self::Explicit(roles) => roles.get(role).map(|authority| Target {
                authority,
                labels: None,
                folder: None,
                read_only: None,
            }),
            Self::Sites(roles) => {
                let mut selected = roles.get(role).into_iter().flatten().filter(|target| {
                    labels.iter().all(|(dimension, label)| {
                        bindings
                            .get(*dimension)
                            .is_none_or(|value| target.labels.get(*label) == Some(value))
                    })
                });
                let target = selected.next();
                if selected.next().is_some() {
                    return Err(invalid(format!(
                        "component {component} does not select one authority for role {role}"
                    )));
                }
                target.map(|target| Target {
                    authority: &target.authority,
                    labels: Some(&target.labels),
                    folder: target.folder.as_deref(),
                    read_only: target.read_only.as_deref(),
                })
            }
        };
        target
            .filter(|target| !target.authority.trim().is_empty())
            .ok_or_else(|| {
                invalid(format!(
                    "component {component} has no role binding for {role}"
                ))
            })
    }
}

pub(super) struct Inputs<'a> {
    pub instances: Instances<'a>,
    pub keys: BTreeMap<String, ObjectRef>,
    authorities: BTreeSet<&'a str>,
    pub locations: BTreeMap<String, Option<&'a str>>,
}

impl<'a> Inputs<'a> {
    fn new(
        document: &'a Document,
        schema: &Schema,
        placement: PlacementInput<'a>,
    ) -> Result<Self, Problem> {
        if document.version != 1
            || document.application.trim().is_empty()
            || document.owner.trim().is_empty()
            || document.components.is_empty()
        {
            return Err(invalid(
                "a version 1 workload needs an application, an owner and components",
            ));
        }
        let sites = match placement {
            PlacementInput::Explicit(_) => None,
            PlacementInput::Sites(sites) => Some(sites),
        };
        if !document.packs.is_empty() {
            return Err(invalid(
                "the workload uses packs: expand their composite kinds first",
            ));
        }
        if let Some((name, _)) = document
            .components
            .iter()
            .find(|(_, component)| component.when.is_some())
        {
            return Err(invalid(format!(
                "component {name} has a condition outside a composite kind"
            )));
        }
        let instances = expand(document, sites)?;
        let labels = labels_of(document);
        let mut keys = BTreeMap::new();
        let mut authorities = BTreeSet::new();
        let mut locations = BTreeMap::new();
        for (&name, family) in &instances {
            if name.trim().is_empty() {
                return Err(invalid("every component needs a name"));
            }
            for instance in family {
                let component = instance.component;
                let id = &instance.id;
                let authority = match &component.role {
                    Some(role) => {
                        let target = placement.target(role, &instance.bindings, &labels, id)?;
                        if let Some(reason) = target.read_only
                            && component.management == Management::Managed
                        {
                            return Err(invalid(format!(
                                "component {id} cannot change {}, because the role {role} is {reason}",
                                target.authority
                            )));
                        }
                        Some(target.authority)
                    }
                    None if component.management != Management::Managed => None,
                    None => {
                        return Err(invalid(format!(
                            "managed component {id} needs a placed role"
                        )));
                    }
                };
                authorities.extend(authority);
                locations.insert(id.clone(), authority);
                let bound = authority.and_then(|authority| document.names.get(id, authority));
                let name = match bound {
                    Some(bound) if component.name.is_none() && bound.kind == component.kind => {
                        &bound.path
                    }
                    _ => &instance.native_name,
                };
                keys.insert(id.clone(), key_of(instance, name, schema)?);
            }
        }
        Ok(Self {
            instances,
            keys,
            authorities,
            locations,
        })
    }

    /// The component that is the object which gets the entry of a bridge.
    fn holders<'i>(
        &'i self,
        bridge: &'i super::Bridge,
        authority: &'i str,
    ) -> impl Iterator<Item = String> + 'i {
        let holder = bigip_planner::root(&bridge.through);
        self.keys
            .iter()
            .filter(move |(id, key)| {
                *key == holder && self.locations[*id].is_none_or(|at| at == authority)
            })
            .map(|(id, _)| id.clone())
    }
}

fn compile_on(
    document: &Document,
    schema: &Schema,
    authority: &str,
    inputs: &Inputs<'_>,
    include_all_borrowed: bool,
) -> Result<Workload, Problem> {
    let mut components = BTreeMap::new();
    let mut borrowed = BTreeSet::new();
    let mut bridges = Vec::new();
    for instance in inputs.instances.values().flatten() {
        let placed = inputs.locations[&instance.id];
        if placed == Some(authority) || (placed.is_none() && include_all_borrowed) {
            let (mut edits, mut requires) = compile_component(schema, instance, inputs, authority)?;
            if let Some(ComponentActivation::Draft) = instance.component.activation {
                edits.push(Edit::Activation {
                    key: inputs.keys[&instance.id].clone(),
                    mode: Activation::Draft,
                });
            }
            // The entry of a server goes before the pool that names it.
            let mut before = Vec::new();
            for bridge in super::bridges::resolve(instance, inputs, schema, authority)? {
                let (first, last) = bridge.edits();
                before.extend(first);
                edits.extend(last);
                if bridge.authority == authority {
                    requires.insert(bridge.provider.clone());
                }
                requires.extend(inputs.holders(&bridge, authority));
                bridges.push(bridge);
            }
            edits.splice(0..0, before);
            borrowed.extend(requires.iter().cloned());
            components.insert(instance.id.clone(), (instance, edits, requires));
        }
    }
    if !include_all_borrowed {
        for instance in inputs.instances.values().flatten().filter(|instance| {
            inputs.locations[&instance.id].is_none() && borrowed.contains(&instance.id)
        }) {
            let edits = vec![Edit::RequirePresent {
                key: inputs.keys[&instance.id].clone(),
            }];
            components.insert(instance.id.clone(), (instance, edits, BTreeSet::new()));
        }
    }
    let mut distinct = BTreeSet::new();
    for name in components.keys() {
        let key = &inputs.keys[name];
        if !distinct.insert(key) {
            return Err(invalid(format!(
                "multiple components use {key} on {authority}"
            )));
        }
    }
    let order = dependency_order(&components)?;
    let mut resources = Vec::new();
    let mut dimensions = BTreeMap::new();
    let mut edits = Vec::new();
    for name in order {
        let (instance, component_edits, requires) =
            components.remove(&name).expect("ordered component");
        let key = inputs.keys[&name].clone();
        dimensions.insert(name.clone(), instance.bindings.clone());
        resources.push(Resource {
            component: name,
            role: instance.component.role.clone(),
            key,
            managed: instance.component.management == Management::Managed,
            requires: requires.into_iter().collect(),
            origin: instance.component.origin.clone(),
            artefact: instance
                .component
                .document
                .as_ref()
                .map(|content| content.artifact.clone()),
        });
        for edit in component_edits {
            if edit.is_requirement() && edits.contains(&edit) {
                continue;
            }
            // Two components can use one entry, if both give it the same fields.
            if let Edit::Ensure { key, .. } = &edit
                && let Some(other) = edits
                    .iter()
                    .find(|other| matches!(other, Edit::Ensure { key: other, .. } if other == key))
            {
                if *other != edit {
                    return Err(invalid(format!(
                        "two components give {key} different fields on {authority}"
                    )));
                }
                continue;
            }
            edits.push(edit);
        }
    }
    one_writer(&edits)?;
    Ok(Workload {
        application: document.application.clone(),
        owner: document.owner.clone(),
        authority: authority.into(),
        resources,
        dimensions,
        bridges,
        edits,
    })
}

/// Refuses an entry that a table and a managed bridge both make.
fn one_writer(edits: &[Edit]) -> Result<(), Problem> {
    for edit in edits {
        if let Edit::Ensure { key, .. } = edit
            && edits
                .iter()
                .any(|other| matches!(other, Edit::Converge { .. }) && other.key() == key)
        {
            return Err(invalid(format!(
                "{key} is in a table of the document and in a managed bridge"
            )));
        }
    }
    Ok(())
}

fn key_of(
    instance: &Instance<'_>,
    native_name: &str,
    schema: &Schema,
) -> Result<ObjectRef, Problem> {
    let name = &instance.id;
    let component = instance.component;
    let kind = Kind::new(&component.kind);
    let managed = component.management == Management::Managed;
    if schema.get(&kind).is_none() || kind.path().ends_with('*') {
        return Err(invalid(format!("component {name} needs a catalogue kind")));
    }
    if !full_path(native_name) {
        return Err(invalid(format!(
            "component {name} needs an explicit native partition path"
        )));
    }
    if !managed
        && (!component.spec.is_empty()
            || !component.uses.is_empty()
            || component.document.is_some()
            || component.activation.is_some()
            || !component.bridges.is_empty())
    {
        return Err(invalid(format!(
            "read-only component {name} cannot declare writes"
        )));
    }
    if component.activation.is_some() && kind.path() != "ltm/policy" {
        return Err(invalid(format!(
            "component {name} must be an LTM policy to store a draft"
        )));
    }
    if managed && let Some(why) = only_borrowed(&kind) {
        return Err(invalid(format!("component {name} {why}")));
    }
    Ok(ObjectRef::new(kind, native_name))
}

pub(super) fn full_path(path: &str) -> bool {
    let Some(path) = path.strip_prefix('/') else {
        return false;
    };
    path.contains('/')
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.-:".contains(&byte))
        })
}

/// Why no component can write an object of this kind.
pub(super) fn only_borrowed(kind: &Kind) -> Option<&'static str> {
    let path = kind.path();
    match path.as_str() {
        "sys/app-service" | bigip_planner::iapps::SERVICE | bigip_planner::iapps::TEMPLATE => {
            Some("requires its application engine")
        }
        crate::iapps_lx::KIND => Some("requires its iApps LX workload codec"),
        path => baseline_kind(path).then_some("must borrow its device baseline resource"),
    }
}

fn baseline_kind(kind: &str) -> bool {
    kind.starts_with("cm/")
        || kind.starts_with("auth/")
        || kind.starts_with("sys/management-")
        || kind == bigip_planner::baseline::extensions::KIND
        || kind == bigip_planner::baseline::software::KIND
        || kind == bigip_planner::baseline::network::KIND
        || kind == bigip_planner::baseline::network_objects::KIND
        || kind == bigip_planner::baseline::file_objects::KIND
        || [
            "sys/provision",
            bigip_planner::baseline::first_contact::KIND,
            "sys/declarative-onboarding",
            "sys/license",
            "sys/global-settings",
            "sys/failover",
            "sys/software",
            "sys/dns",
            "sys/ntp",
            "net/interface",
            "net/trunk",
            "net/vlan",
            "net/vlan-group",
            "net/self",
            "net/route-domain",
            "net/route",
        ]
        .iter()
        .any(|base| {
            kind == *base
                || kind
                    .strip_prefix(base)
                    .is_some_and(|part| part.starts_with('/'))
        })
}

const SNAT_ADDRESS: &str = "ltm/snat-translation";

type Dependencies = BTreeSet<String>;
type Compiled<'a> = (&'a Instance<'a>, Vec<Edit>, Dependencies);

fn compile_component(
    schema: &Schema,
    instance: &Instance<'_>,
    inputs: &Inputs<'_>,
    authority: &str,
) -> Result<(Vec<Edit>, Dependencies), Problem> {
    let name = &instance.id;
    let component = instance.component;
    let key = &inputs.keys[name];
    if component.management != Management::Managed {
        let present = Edit::RequirePresent { key: key.clone() };
        return Ok((vec![present], BTreeSet::new()));
    }
    let known = schema.get(&key.kind).expect("validated catalogue kind");
    let field = |name: &str| {
        known
            .get(name)
            .filter(|field| !field.device && field.form.block().is_none())
            .ok_or_else(|| invalid(format!("{key} has no writable catalogue field {name}")))
    };
    let secrets = secret::tokens(&serde_json::to_value(&component.spec).expect("JSON spec"))
        .map_err(|_| {
            invalid(format!(
                "component {name} has an invalid secret field or token"
            ))
        })?;
    let mut links = Links {
        consumer: instance,
        inputs,
        authority,
        dependencies: BTreeSet::new(),
        outside: BTreeSet::new(),
    };
    let mut desired = BTreeMap::new();
    let mut secret_edits = Vec::new();
    for (name, value) in &component.spec {
        if super::tables::is_table_field(key, name) {
            continue;
        }
        if let Some(text) = super::inputs::inline_code(instance, known, name, value)? {
            desired.insert(name.as_str().into(), Desired::Value(text.into()));
            continue;
        }
        let field = field(name)?;
        if let Some((_, token)) = secrets.iter().find(|(pointer, _)| {
            pointer == &format!("/{}", name.replace('~', "~0").replace('/', "~1"))
        }) {
            if !secret::is_secret(&key.kind.path(), name) {
                return Err(invalid(format!(
                    "{key}.{name} requires a content artefact codec"
                )));
            }
            secret_edits.push(Edit::Secret {
                key: key.clone(),
                path: FieldPath::new([name.as_str()]),
                token: token.clone(),
                recorded: None,
            });
            continue;
        }
        let value = spec_value(&key.kind, field, value, &mut links)?;
        desired.insert(name.as_str().into(), value);
    }
    let mut used = BTreeMap::new();
    for (name, references) in &component.uses {
        let slot = super::tables::slot(key, name);
        if slot.is_none() && component.spec.contains_key(name) {
            return Err(invalid(format!(
                "{key}.{name} is set in both spec and uses"
            )));
        }
        if matches!(references, super::References::Other(_)) {
            return Err(invalid(format!(
                "{key}.{name} takes a component or a list of components, and a list means all of them"
            )));
        }
        if let Some(slot) = slot {
            let names = references.names().iter().map(String::as_str);
            if let Desired::Value(Value::List(names)) = links.resolve(&slot, names)? {
                used.insert(name.as_str(), names);
            }
            continue;
        }
        let field = field(name)?;
        desired.insert(
            name.as_str().into(),
            links.resolve(field, references.names().iter().map(String::as_str))?,
        );
    }
    if let Some(content) = &component.document {
        let text = super::inputs::code_of(&instance.id, known, content)?;
        desired.insert(super::inputs::CODE.into(), Desired::Value(text.into()));
    }
    let mut edits = vec![Edit::Converge {
        key: key.clone(),
        managed: desired.keys().cloned().collect(),
        desired,
    }];
    edits.extend(secret_edits);
    let components: Vec<_> = inputs.keys.values().collect();
    let spec = links.with_names(key, &component.spec)?;
    let entries = super::tables::edits(key, &spec, &used, &components, schema)?;
    links.entry_targets(&entries);
    edits.extend(entries);
    Ok(links.finish(edits))
}

/// The value of a field that takes no reference and no input.
pub(super) fn literal(kind: &Kind, field: &Field, value: &Json) -> Result<Value, Problem> {
    let refuse = || invalid(format!("{} needs a literal value of its type", field.name));
    if secret::is_secret(&kind.path(), &field.name) {
        return Err(refuse());
    }
    if let Some(word) = value.as_str()
        && field.keywords.iter().any(|keyword| &**keyword == word)
    {
        return Ok(word.into());
    }
    if matches!(field.form, Form::Monitors(_)) {
        return Err(refuse());
    }
    let value = match value {
        Json::String(text) => field.form.read(text),
        Json::Number(number) => Value::Integer(number.as_i64().ok_or_else(refuse)?),
        Json::Bool(flag) => Value::Flag(*flag),
        _ => return Err(refuse()),
    };
    field
        .form
        .accepts(&value)
        .then_some(value)
        .ok_or_else(refuse)
}

fn spec_value(
    kind: &Kind,
    field: &Field,
    value: &Json,
    links: &mut Links<'_>,
) -> Result<Desired, Problem> {
    if secret::is_secret(&kind.path(), &field.name) {
        return Err(invalid(format!("{} requires a secret token", field.name)));
    }
    if let Some(source) = expression(value, "deferred") {
        if matches!(
            field.form,
            Form::Link(_) | Form::Links(_) | Form::Monitors(_) | Form::Parts(_)
        ) {
            return Err(invalid(format!(
                "{} takes no deferred input: use a component reference",
                field.name
            )));
        }
        return Ok(Desired::Pending(source.into()));
    }
    let resolved;
    let value = if let Some(dimension) = expression(value, "dimension") {
        let bound = links.consumer.bindings.get(dimension).ok_or_else(|| {
            invalid(format!(
                "component {} field {} uses unbound dimension {dimension}",
                links.consumer.id, field.name
            ))
        })?;
        resolved = Json::String(bound.clone());
        &resolved
    } else {
        value
    };
    if value.is_null() && !matches!(field.form, Form::Parts(_)) {
        return Ok(Desired::Null);
    }
    if let Some(reference) = reference(value) {
        return links.resolve(field, [reference]);
    }
    if matches!(field.form, Form::Links(_) | Form::Monitors(_))
        && let Some(values) = value.as_array()
    {
        return links.resolve_values(field, values);
    }
    if let (Form::List(item), Some(items)) = (&field.form, value.as_array()) {
        let words = items.iter().map(|value| match value {
            serde_json::Value::String(word) => Some(item.read(word)),
            serde_json::Value::Number(number) => Some(item.read(&number.to_string())),
            _ => None,
        });
        return words
            .collect::<Option<Vec<_>>>()
            .map(|words| Desired::Value(Value::List(words)))
            .ok_or_else(|| invalid(format!("{} takes a list of words", field.name)));
    }
    let keyword = |text: &str| field.keywords.iter().any(|word| &**word == text);
    if matches!(field.form, Form::Monitors(_)) && !value.as_str().is_some_and(keyword) {
        return Err(invalid(format!(
            "{} takes component references, and all of them must pass: a rule of at least N monitors is not supported",
            field.name
        )));
    }
    // The full path of an object that the document does not make, such as a strategy
    // of BIG-IP.
    if let (Form::Link(kinds), Some(name)) = (&field.form, value.as_str())
        && name.starts_with('/')
    {
        links.outside(kinds, name);
        return Ok(Desired::Value(name.into()));
    }
    let candidate = match value {
        Json::String(text) if keyword(text) => {
            return Ok(Desired::Value(Value::from(text.as_str())));
        }
        // The device writes a service, such as `https`, as its number.
        Json::String(text) if matches!(field.form, Form::Endpoint(_)) => field
            .form
            .read(&bigip_planner::names::with_port_number(text)),
        Json::String(text) => field.form.read(text),
        Json::Number(number) => Value::Integer(
            number
                .as_i64()
                .ok_or_else(|| invalid(format!("{} needs a whole number", field.name)))?,
        ),
        Json::Bool(flag) => Value::Flag(*flag),
        _ => {
            return Err(invalid(format!(
                "{} has no scalar catalogue value in this document",
                field.name
            )));
        }
    };
    if !field.form.accepts(&candidate) {
        return Err(invalid(format!(
            "{} has the wrong type or needs a component reference",
            field.name
        )));
    }
    Ok(Desired::Value(candidate))
}

struct Links<'a> {
    consumer: &'a Instance<'a>,
    inputs: &'a Inputs<'a>,
    authority: &'a str,
    dependencies: Dependencies,
    /// The objects that the document names only by their path. The plan requires
    /// each of them, and writes and claims none.
    outside: BTreeSet<ObjectRef>,
}

impl Links<'_> {
    /// Puts the component that an entry names before the consumer, such as the
    /// server of a DNS pool member.
    fn entry_targets(&mut self, entries: &[Edit]) {
        for (kinds, name) in entries
            .iter()
            .filter_map(|edit| super::tables::target(edit.key()))
        {
            self.names(&kinds, name);
        }
        let ltm_node = [Kind::new("ltm/node")];
        for node in entries
            .iter()
            .filter_map(super::tables::referenced_ltm_node)
        {
            self.names(&ltm_node, node);
        }
    }

    /// The edits after the requirements of the component, and what it needs first.
    fn finish(self, edits: Vec<Edit>) -> (Vec<Edit>, Dependencies) {
        let outside = self.outside.into_iter();
        let required = outside.map(|key| Edit::RequirePresent { key });
        (required.chain(edits).collect(), self.dependencies)
    }

    /// Requires an object that a path names, unless a component of the document
    /// makes it. False if the path does not tell the kind of the object.
    fn outside(&mut self, kinds: &[Kind], name: &str) -> bool {
        if self.names(kinds, name) {
            return true;
        }
        let [kind] = kinds else { return false };
        let path = kind.path();
        // The device makes the address of a SNAT pool with the pool, and it has
        // the strategies itself.
        if path.ends_with('*') || [SNAT_ADDRESS, "ltm/policy-strategy"].contains(&&*path) {
            return false;
        }
        self.outside.insert(ObjectRef::new(kind.clone(), name));
        true
    }

    fn names(&mut self, kinds: &[Kind], name: &str) -> bool {
        let provider = self.inputs.keys.iter().find(|(id, key)| {
            let placed = self.inputs.locations[*id];
            key.name.as_deref() == Some(name)
                && kinds.iter().any(|kind| key.kind.is(kind))
                && placed.is_none_or(|placed| placed == self.authority)
        });
        let provider = provider.map(|(id, _)| id.clone());
        let found = provider.is_some();
        self.dependencies.extend(provider);
        found
    }

    /// The spec with the native name of each object that a rule names.
    fn with_names(
        &mut self,
        key: &ObjectRef,
        spec: &BTreeMap<String, Json>,
    ) -> Result<BTreeMap<String, Json>, Problem> {
        let mut spec = spec.clone();
        if let Some(rules) = spec.get_mut("rules") {
            *rules = super::rules::resolved(key, rules, |word, kinds, value| {
                self.object(word, kinds, value)
            })?;
        }
        Ok(spec)
    }

    /// The native name of an object that a rule names. A component of the document
    /// with this name goes before the consumer.
    fn object(&mut self, word: &str, kinds: &[Kind], value: &Json) -> Result<Json, Problem> {
        if let Some(name) = reference(value) {
            let field = Field::new(word, Form::Link(kinds.to_vec()));
            let Desired::Value(value) = self.resolve(&field, [name])? else {
                return Err(invalid(format!("{word} needs one component")));
            };
            return Ok(value.to_string().into());
        }
        if let Some(name) = value.as_str() {
            self.names(kinds, name);
        }
        Ok(value.clone())
    }

    /// The objects of a list. An item is a reference to a component or the full
    /// path of an object that the document does not make. A member of a SNAT pool
    /// can also be an address.
    fn resolve_values(&mut self, field: &Field, values: &[Json]) -> Result<Desired, Problem> {
        let kinds = field.form.targets();
        let addresses = kinds.iter().any(|kind| kind.path() == SNAT_ADDRESS);
        let mut names = Vec::new();
        for value in values {
            let text = value.as_str().filter(|name| {
                name.starts_with('/') || addresses && name.parse::<std::net::IpAddr>().is_ok()
            });
            if let Some(name) = text {
                if !self.outside(kinds, name) && !addresses {
                    return Err(invalid(format!(
                        "{} names {name}, which can have more than one kind: add it to the document as a borrowed component",
                        field.name
                    )));
                }
                names.push(Value::from(name));
                continue;
            }
            let name = reference(value).ok_or_else(|| {
                invalid(format!(
                    "{} needs component references or full paths",
                    field.name
                ))
            })?;
            names.extend(self.collect(field, [name])?.0);
        }
        joined(field, names)
    }

    fn resolve<'a>(
        &mut self,
        field: &Field,
        targets: impl IntoIterator<Item = &'a str>,
    ) -> Result<Desired, Problem> {
        let (values, selected) = self.collect(field, targets)?;
        if matches!(field.form, Form::Link(_)) && values.len() != 1 {
            return Err(invalid(format!(
                "component {} slot {} needs exactly one component, collected [{}]",
                self.consumer.id,
                field.name,
                selected.join(", ")
            )));
        }
        joined(field, values)
    }

    /// The native name and the instance of each component that a field names.
    fn collect<'a>(
        &mut self,
        field: &Field,
        targets: impl IntoIterator<Item = &'a str>,
    ) -> Result<(Vec<Value>, Vec<String>), Problem> {
        if !matches!(
            field.form,
            Form::Link(_) | Form::Links(_) | Form::Monitors(_)
        ) {
            return Err(invalid(format!(
                "{} has no catalogue link slot",
                field.name
            )));
        }
        let mut values = Vec::new();
        let mut selected = Vec::new();
        for name in targets {
            let candidates = self.inputs.instances.get(name).ok_or_else(|| {
                invalid(format!("{} refers to unknown component {name}", field.name))
            })?;
            let first = selected.len();
            for candidate in candidates
                .iter()
                .filter(|target| target.aligned_with(self.consumer))
            {
                if let Some(remote) = self.inputs.locations[&candidate.id]
                    && remote != self.authority
                {
                    return Err(invalid(format!(
                        "component {} slot {} on {} cannot link to {name} on {remote}",
                        self.consumer.id, field.name, self.authority
                    )));
                }
                let key = &self.inputs.keys[&candidate.id];
                if !field.form.targets().iter().any(|kind| key.kind.is(kind)) {
                    return Err(invalid(format!(
                        "component {} has the wrong kind for {}",
                        candidate.id, field.name
                    )));
                }
                selected.push(candidate.id.as_str());
                values.push(Value::from(key.name.as_deref().expect("named component")));
            }
            if selected.len() == first {
                return Err(invalid(format!(
                    "component {} slot {} has no aligned instance of {name}",
                    self.consumer.id, field.name
                )));
            }
        }
        let selected: Vec<String> = selected.into_iter().map(str::to_owned).collect();
        self.dependencies.extend(selected.iter().cloned());
        Ok((values, selected))
    }
}

/// The value of a field with these objects.
fn joined(field: &Field, mut names: Vec<Value>) -> Result<Desired, Problem> {
    let value = match field.form {
        Form::Links(_) => Value::List(names),
        // Each monitor must pass.
        Form::Monitors(_) if !names.is_empty() => {
            let names: Vec<_> = names.iter().map(Value::to_string).collect();
            Value::Text(names.join(" and ").into())
        }
        _ if names.len() == 1 => names.remove(0),
        _ => return Err(invalid(format!("{} needs a component", field.name))),
    };
    Ok(Desired::Value(value))
}

fn dependency_order(components: &BTreeMap<String, Compiled<'_>>) -> Result<Vec<String>, Problem> {
    let mut consumers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut remaining = BTreeMap::new();
    for (name, (_, _, requires)) in components {
        remaining.insert(name.as_str(), requires.len());
        for dependency in requires {
            consumers.entry(dependency).or_default().push(name);
        }
    }
    let mut ready: BTreeSet<_> = remaining
        .iter()
        .filter_map(|(&name, &count)| (count == 0).then_some(name))
        .collect();
    let mut order = Vec::new();
    while let Some(name) = ready.pop_first() {
        order.push(name.to_owned());
        for consumer in consumers.get(name).into_iter().flatten() {
            let count = remaining.get_mut(consumer).expect("known component");
            *count -= 1;
            if *count == 0 {
                ready.insert(consumer);
            }
        }
    }
    if order.len() != components.len() {
        return Err(invalid(
            "native workload component references contain a cycle",
        ));
    }
    Ok(order)
}
