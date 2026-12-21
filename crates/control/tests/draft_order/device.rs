// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A model of the rules of BIG-IP. It shares no code with the planner, so a
//! fault in the planner cannot hide here.
//!
//! It refuses:
//!
//! - a name that another object has
//! - an owner or a target that does not exist
//! - a value that only one object can have
//! - a change to a fixed field
//! - the deletion of an object that is in use
//! - the deletion or move of a pool that code names.

use std::collections::{BTreeMap, BTreeSet};

use bigip_conf_tree::ltm::POOL;
use bigip_control::order::{Setting, Settings, Step};
use bigip_object::{
    Form, ObjectRef, Schema, Value,
    graph::{Graph, NodeId, Target, Via},
    name::partition,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    objects: BTreeMap<ObjectRef, Settings>,
    schema: Schema,
    /// The pools that each object with code names. No step changes the code.
    code: BTreeMap<ObjectRef, BTreeSet<ObjectRef>>,
}

impl Device {
    pub fn of(graph: &impl Graph, schema: &Schema) -> Self {
        let mut objects = BTreeMap::new();
        for id in graph.ids() {
            let node = graph.node(id).unwrap();
            let mut settings = Settings::new();
            for (field, value) in &node.values {
                settings.entry(field.clone()).or_default().value = Some(value.clone());
            }
            for link in node.links.iter().filter(|link| link.via == Via::Field) {
                let target = match &link.target {
                    Target::Object(id) => Target::Object(graph.reference_of(*id).unwrap()),
                    Target::Missing { name, kinds } => Target::Missing {
                        name: name.clone(),
                        kinds: kinds.clone(),
                    },
                };
                let setting = settings.entry(link.field.clone()).or_default();
                setting.links.push(target);
            }
            let old = objects.insert(graph.reference_of(id).unwrap(), settings);
            assert!(old.is_none(), "two objects share a name");
        }
        let schema = schema.clone();
        let code = BTreeMap::new();
        Self {
            objects,
            schema,
            code,
        }
    }

    /// Records the pools that code names, except in code that a person
    /// reviewed.
    pub fn with_code(mut self, graph: &impl Graph, reviewed: impl Fn(NodeId) -> bool) -> Self {
        for id in graph.ids().into_iter().filter(|id| !reviewed(*id)) {
            let links = graph.node(id).unwrap().links.iter();
            let named = links.filter(|link| link.in_code());
            let named = named.filter_map(|link| match &link.target {
                Target::Object(target) => graph.reference_of(*target),
                Target::Missing { .. } => None,
            });
            let pools = named.filter(|target| target.kind.as_str() == POOL);
            self.code
                .insert(graph.reference_of(id).unwrap(), pools.collect());
        }
        self
    }

    pub fn holds_the_same(&self, other: &Self) -> bool {
        self.objects == other.objects
    }

    fn not_in_code(&self, object: &ObjectRef) -> Result<(), String> {
        match self.code.iter().find(|(_, named)| named.contains(object)) {
            Some((user, _)) => Err(format!("{object} is named in {user}")),
            None => Ok(()),
        }
    }

    pub fn apply(&mut self, step: &Step) -> Result<(), String> {
        match step {
            Step::Create {
                object,
                copy_of,
                settings,
            } => self.create(object, copy_of.as_ref(), settings),
            Step::Move { object, to } => self.rename(object, to),
            Step::Change { object, settings } => {
                self.needs(object)?;
                for field in settings.keys() {
                    let known = self.schema.get(&object.kind).and_then(|k| k.get(field));
                    if known.is_some_and(|known| known.fixed) || **field == *"node" {
                        return Err(format!("{object} {field} cannot change"));
                    }
                }
                self.set(object, settings)
            }
            Step::Delete { object } => {
                self.needs(object)?;
                let used = self.objects.iter().find(|(user, settings)| {
                    !user.within(object) && targets(settings).any(|t| t.within(object))
                });
                if let Some((user, _)) = used {
                    return Err(format!("{object} is in use by {user}"));
                }
                self.not_in_code(object)?;
                self.objects.retain(|other, _| !other.within(object));
                self.code.remove(object);
                Ok(())
            }
        }
    }

    fn needs(&self, object: &ObjectRef) -> Result<(), String> {
        let found = self.objects.contains_key(object);
        found
            .then_some(())
            .ok_or(format!("{object} does not exist"))
    }

    fn create(
        &mut self,
        object: &ObjectRef,
        copy_of: Option<&ObjectRef>,
        settings: &Settings,
    ) -> Result<(), String> {
        if self.objects.contains_key(object) {
            return Err(format!("{object} already exists"));
        }
        if let Some(parent) = &object.parent {
            self.needs(parent)?;
        }
        // BIG-IP gives a new object the defaults of its kind.
        let defaults = self.schema.get(&object.kind).into_iter();
        let defaults = defaults
            .flat_map(|known| &known.fields)
            .filter_map(|field| {
                let value = match &field.form {
                    Form::Monitors(_) => Value::Text(field.omitted.clone()?),
                    form if form.targets().is_empty() => form.read(field.omitted.as_deref()?),
                    _ => return None,
                };
                let setting = Setting {
                    value: Some(value),
                    links: vec![],
                };
                Some((field.name.clone(), setting))
            });
        let mut new = vec![(object.clone(), defaults.collect::<Settings>())];
        if let Some(source) = copy_of {
            self.needs(source)?;
            let copied = |other: &ObjectRef| {
                let within = other.within(source);
                within.then(|| replace(other, source, object))
            };
            let originals = self.objects.iter();
            new = originals
                .filter_map(|(other, settings)| {
                    let settings = settings.iter().map(|(field, setting)| {
                        let links = setting.links.iter().map(|link| match link {
                            Target::Object(t) => {
                                Target::Object(copied(t).unwrap_or_else(|| t.clone()))
                            }
                            missing @ Target::Missing { .. } => missing.clone(),
                        });
                        let links = links.collect();
                        let value = setting.value.clone();
                        (field.clone(), Setting { value, links })
                    });
                    Some((copied(other)?, settings.collect()))
                })
                .collect();
        }
        for (other, settings) in &new {
            if self
                .objects
                .insert(other.clone(), settings.clone())
                .is_some()
            {
                return Err(format!("{other} already exists"));
            }
        }
        self.set(object, settings)?;
        new.iter().try_for_each(|(other, _)| self.valid(other))
    }

    fn set(&mut self, object: &ObjectRef, settings: &Settings) -> Result<(), String> {
        for target in targets(settings) {
            self.needs(target)?;
        }
        let held = self.objects.get_mut(object).unwrap();
        for (field, setting) in settings {
            if *setting == Setting::default() {
                held.remove(field);
            } else {
                held.insert(field.clone(), setting.clone());
            }
        }
        self.valid(object)
    }

    /// The name of a member starts with the name of its node, and some values
    /// can belong to only one object.
    fn valid(&self, object: &ObjectRef) -> Result<(), String> {
        let settings = &self.objects[object];
        if let Some(node) = settings.get("node").and_then(|s| target(s.links.first()?)) {
            let (name, node_name) = (object.name.as_deref(), node.name.as_deref());
            let port = name.unwrap().strip_prefix(node_name.unwrap());
            if !port.is_some_and(|port| port.starts_with(':')) {
                return Err(format!("{object} is not named after {node}"));
            }
        }
        let unique = self.schema.get(&object.kind).map(|kind| &kind.unique);
        let unique = unique.filter(|fields| !fields.is_empty());
        let key = |of: &ObjectRef| -> Option<(Option<String>, Vec<Option<Value>>)> {
            let values = unique?.iter().map(|field| {
                let setting = self.objects[of].get(field)?;
                setting.value.clone()
            });
            let values: Vec<_> = values.collect();
            values[0].as_ref()?;
            Some((partition(of.name.as_deref()?).map(Into::into), values))
        };
        let mine = key(object);
        let same = |other: &&ObjectRef| *other != object && other.kind == object.kind;
        let mut others = self.objects.keys().filter(same);
        match others.find(|other| mine.is_some() && key(other) == mine) {
            Some(other) => Err(format!("{object} has the same address as {other}")),
            None => Ok(()),
        }
    }

    /// A native move also changes links, and names that contain the old one.
    fn rename(&mut self, object: &ObjectRef, to: &ObjectRef) -> Result<(), String> {
        self.needs(object)?;
        self.not_in_code(object)?;
        if self.objects.contains_key(to) {
            return Err(format!("{to} already exists"));
        }
        if let Some(named) = self.code.remove(object) {
            self.code.insert(to.clone(), named);
        }
        let (old, new) = (object.name.as_deref(), to.name.as_deref());
        let mut names = BTreeMap::from([(object.clone(), to.clone())]);
        for (other, settings) in &self.objects {
            let node = settings.get("node").and_then(|s| target(s.links.first()?));
            if node == Some(object) {
                let port = other.name.as_deref().unwrap().strip_prefix(old.unwrap());
                let name = format!("{}{}", new.unwrap(), port.unwrap());
                let mut renamed = other.clone();
                renamed.name = Some(name.into());
                names.insert(other.clone(), renamed);
            }
        }
        let count = self.objects.len();
        let objects = std::mem::take(&mut self.objects).into_iter();
        let objects = objects.map(|(other, mut settings)| {
            for link in settings.values_mut().flat_map(|s| &mut s.links) {
                if let Target::Object(target) = link {
                    *target = follow(target, &names);
                }
            }
            (follow(&other, &names), settings)
        });
        self.objects = objects.collect();
        if self.objects.len() == count {
            Ok(())
        } else {
            Err("a move gave two objects the same name".into())
        }
    }
}

fn target(link: &Target<ObjectRef>) -> Option<&ObjectRef> {
    match link {
        Target::Object(target) => Some(target),
        Target::Missing { .. } => None,
    }
}

fn targets(settings: &Settings) -> impl Iterator<Item = &ObjectRef> {
    settings.values().flat_map(|s| &s.links).filter_map(target)
}

/// The same part, with a different owner.
fn replace(object: &ObjectRef, old: &ObjectRef, new: &ObjectRef) -> ObjectRef {
    if object == old {
        return new.clone();
    }
    let mut object = object.clone();
    object.parent = object
        .parent
        .map(|parent| replace(&parent, old, new).into());
    object
}

fn follow(object: &ObjectRef, names: &BTreeMap<ObjectRef, ObjectRef>) -> ObjectRef {
    let mut renamed = names.get(object).unwrap_or(object).clone();
    let parent = object.parent.as_ref();
    renamed.parent = parent.map(|parent| follow(parent, names).into());
    renamed
}

pub fn run(start: &Device, steps: &[Step]) -> Result<Device, String> {
    let mut device = start.clone();
    for (index, step) in steps.iter().enumerate() {
        let applied = device.apply(step);
        applied.map_err(|error| format!("step {index}, {step:?}: {error}"))?;
    }
    Ok(device)
}
