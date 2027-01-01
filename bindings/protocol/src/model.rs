// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Views and drafts for the language bindings.
//!
//! A binding in the same process keeps a [`View`] and an [`ObjectDraft`]. A
//! binding in a different process gets the full view as a [`ViewMessage`], and
//! sends it back with its edits. The two use the same code, so every language
//! gets the same answers.
//!
//! A position in these messages is valid only with the view that it came with.
//! A binding never shows a position to its user.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
    time::{Duration, UNIX_EPOCH},
};

use bigip_control::{
    DraftPreview, Report,
    order::{Blocked, Plan, Rules, Settings, Step},
};
use bigip_object::{
    Address, BuildError, Coverage, Draft, Endpoint, Form, Handle, Kind, ObjectRef, Reason, Refusal,
    Schema, Span, User, Value, Via, View,
    graph::{Graph, Link, Name, Node, NodeId, Target},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Code, Failure, refused_input};

/// A value as JSON: text, a number, true or false, an address, or a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Plain {
    Flag(bool),
    Integer(i64),
    Text(Box<str>),
    List(Vec<Plain>),
    Address {
        ip: IpAddr,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route_domain: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
    },
}

impl From<&Value> for Plain {
    fn from(value: &Value) -> Self {
        let address = |address: &Address, port| Self::Address {
            ip: address.ip,
            route_domain: address.route_domain,
            port,
        };
        match value {
            Value::Text(text) => Self::Text(text.clone()),
            Value::Integer(number) => Self::Integer(*number),
            Value::Flag(flag) => Self::Flag(*flag),
            Value::Address(a) => address(a, None),
            Value::Endpoint(end) => address(&end.address, Some(end.port)),
            Value::List(items) => Self::List(items.iter().map(Into::into).collect()),
        }
    }
}

impl From<Plain> for Value {
    fn from(plain: Plain) -> Self {
        match plain {
            Plain::Flag(flag) => Self::Flag(flag),
            Plain::Integer(number) => Self::Integer(number),
            Plain::Text(text) => Self::Text(text),
            Plain::List(items) => Self::List(items.into_iter().map(Into::into).collect()),
            Plain::Address {
                ip,
                route_domain,
                port,
            } => {
                let address = Address { ip, route_domain };
                match port {
                    Some(port) => Self::Endpoint(Endpoint { address, port }),
                    None => Self::Address(address),
                }
            }
        }
    }
}

/// A link to a position, or to a name that has no object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a key of the message"
)]
struct LinkRecord {
    field: Box<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<Box<str>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kinds: Vec<Box<str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<Box<str>>,
    /// True if the name comes from code or from a field that is not in the
    /// schema.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_text: bool,
    /// True if a command in code gives the name. The field is the command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_code: bool,
    /// True if the field names the object and does not hold it, such as the
    /// account that made a file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mention: bool,
    /// True if a nested block of the object has the link. The field is then the
    /// path in the object, such as `explicit-proxy.tunnel-name`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_block: bool,
}

/// The numbers that a binding uses. The objects come first, then the nested
/// blocks, which have a list of their own.
#[derive(Debug)]
struct Positions {
    objects: Vec<NodeId>,
    blocks: Vec<NodeId>,
    of: Vec<usize>,
}

impl Positions {
    fn new(view: &View) -> Self {
        let is_block = |id: &NodeId| view.node(*id).is_some_and(|node| node.block.is_some());
        let (blocks, objects): (Vec<_>, Vec<_>) = view.ids().into_iter().partition(is_block);
        let mut of = vec![0; objects.len() + blocks.len()];
        for list in [&objects, &blocks] {
            for (position, id) in list.iter().enumerate() {
                of[id.index()] = position;
            }
        }
        Self {
            objects,
            blocks,
            of,
        }
    }

    fn is_block(&self, id: NodeId) -> bool {
        self.blocks.binary_search(&id).is_ok()
    }

    /// The position in the list that has the object or the block.
    fn of(&self, id: NodeId) -> usize {
        let added = || id.index() - self.blocks.len();
        self.of.get(id.index()).copied().unwrap_or_else(added)
    }
}

/// The links in nested blocks, for the record of the object around them.
type BlockLinks = BTreeMap<NodeId, Vec<Link>>;

fn block_links(graph: &impl Graph, blocks: &[NodeId]) -> BlockLinks {
    let mut found = BlockLinks::new();
    for &id in blocks {
        for link in graph.node(id).map_or(&[][..], |node| &node.links) {
            let (owner, path) = graph.holder(id, &link.field);
            let link = Link {
                field: path.into(),
                ..link.clone()
            };
            found.entry(owner).or_default().push(link);
        }
    }
    found
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    kind: Box<str>,
    name: Option<Box<str>>,
    /// The object that gives the start of this name, and the port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    named_after: Option<(usize, Box<str>)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<usize>,
    /// For a nested block, the field that holds it. Its parent is then a
    /// position in the objects, or in the blocks if `nested` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    block: Option<Box<str>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    nested: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    values: BTreeMap<Box<str>, Plain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    links: Vec<LinkRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    repeated: bool,
    /// The address and port of a pool member. This is calculated, so a binding
    /// cannot change it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    destination: Option<Plain>,
    /// True if the view contains everything that can use the object.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    users_known: bool,
    /// Where the source wrote it: the file, the first byte and one past the
    /// last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    span: Option<(Option<Box<str>>, usize, usize)>,
}

impl Record {
    fn new(
        view: &View,
        graph: &impl Graph,
        positions: &Positions,
        blocks: &BlockLinks,
        id: NodeId,
    ) -> Self {
        let node = graph.node(id).expect("a listed object exists");
        let link = |link: &Link, in_block: bool| {
            let (to, name, kinds) = match &link.target {
                Target::Object(to) => (Some(positions.of(*to)), None, &[][..]),
                Target::Missing { name, kinds } => (None, Some(name.clone()), &kinds[..]),
            };
            LinkRecord {
                field: (*link.field).into(),
                to,
                name,
                kinds: kinds.iter().map(|kind| kind.as_str().into()).collect(),
                reason: to.is_none().then(|| reason(view.reason(kinds)).into()),
                in_text: link.via == Via::Text,
                in_code: link.via == Via::Code,
                mention: link.via == Via::Mention,
                in_block,
            }
        };
        let own = node.links.iter().map(|each| link(each, false));
        let within = blocks.get(&id).into_iter().flatten();
        let values = node.values.iter();
        Self {
            kind: node.kind.as_str().into(),
            name: graph.name_of(id).map(Into::into),
            named_after: match &node.name {
                Name::WithPort { object, port } => Some((positions.of(*object), port.clone())),
                _ => None,
            },
            parent: node.parent.map(|parent| positions.of(parent)),
            block: node.block.clone(),
            nested: node.parent.is_some_and(|parent| positions.is_block(parent)),
            values: values.map(|(k, v)| ((**k).into(), v.into())).collect(),
            links: own.chain(within.map(|each| link(each, true))).collect(),
            repeated: node.repeated,
            destination: bigip_adaptor::projection::pool_member_destination(graph, id)
                .map(|end| (&Value::Endpoint(end)).into()),
            users_known: false,
            span: node
                .span
                .as_ref()
                .map(|span| (span.file.as_deref().map(Into::into), span.start, span.end)),
        }
    }
}

impl Record {
    /// The node of a view that has this number of objects before its blocks.
    fn node(self, objects: usize) -> Node {
        let record = self;
        let link = |link: LinkRecord| Link {
            field: link.field.into(),
            target: match link.to {
                Some(to) => Target::Object(NodeId::at(to)),
                None => Target::Missing {
                    name: link.name.unwrap_or_default(),
                    kinds: link.kinds.iter().map(|kind| Kind::new(kind)).collect(),
                },
            },
            via: match (link.in_code, link.in_text) {
                _ if link.mention => Via::Mention,
                (true, _) => Via::Code,
                (false, true) => Via::Text,
                (false, false) => Via::Field,
            },
        };
        Node {
            kind: Kind::new(&record.kind),
            name: match (record.named_after, record.name) {
                (Some((object, port)), _) => Name::WithPort {
                    object: NodeId::at(object),
                    port,
                },
                (None, Some(name)) => Name::Given(name),
                (None, None) => Name::Nameless,
            },
            parent: record
                .parent
                .map(|at| NodeId::at(if record.nested { objects + at } else { at })),
            block: record.block,
            values: record
                .values
                .into_iter()
                .map(|(field, value)| (field.into(), value.into()))
                .collect(),
            links: record
                .links
                .into_iter()
                .filter(|each| !each.in_block)
                .map(link)
                .collect(),
            repeated: record.repeated,
            span: record.span.map(|(file, start, end)| Span {
                file: file.map(|file| (*file).into()),
                start,
                end,
            }),
        }
    }
}

/// A full view, in a form that can go to a different process and back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewMessage {
    authority: String,
    /// The digest of the catalogue whose rules made the view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    catalogue: Option<Box<str>>,
    /// The time of the oldest answer in the view, in milliseconds since 1970.
    /// An earlier version of the library does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    read_at_ms: Option<u64>,
    /// The kinds that were read in full. `None` means the full configuration.
    coverage: Option<Vec<Box<str>>>,
    /// The kinds for which a name that is not here does not exist.
    #[serde(default)]
    proved: Vec<Box<str>>,
    objects: Vec<Record>,
    /// The nested blocks, each after the one around it. A link in one is also in
    /// the record of the object around it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blocks: Vec<Record>,
}

impl ViewMessage {
    /// Returns the message for a view.
    #[must_use]
    pub fn new(view: &View) -> Self {
        let schema = view.schema();
        let proved = schema.kinds().map(|known| &known.kind);
        let proved = proved.filter(|kind| view.reason(&[(*kind).clone()]) == Reason::NotFound);
        let positions = Positions::new(view);
        let within = block_links(view, &positions.blocks);
        let plain = |id: &NodeId| Record::new(view, view, &positions, &within, *id);
        let record = |object: bigip_object::Object<'_>| Record {
            users_known: object.users_known(),
            ..plain(&object.id())
        };
        Self {
            authority: view.authority().to_owned(),
            catalogue: view.catalogue().map(Into::into),
            read_at_ms: view
                .read_at()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|age| age.as_millis().try_into().ok()),
            coverage: match view.coverage() {
                Coverage::Everything => None,
                Coverage::Kinds(kinds) => Some(kinds.iter().map(|k| k.as_str().into()).collect()),
            },
            proved: proved.map(|kind| kind.as_str().into()).collect(),
            objects: view.objects().map(record).collect(),
            blocks: positions.blocks.iter().map(plain).collect(),
        }
    }

    /// The digest of the catalogue whose rules made the view.
    #[must_use]
    pub fn catalogue(&self) -> Option<&str> {
        self.catalogue.as_deref()
    }

    /// Returns the view for a message.
    ///
    /// # Errors
    /// Returns an error if the positions in the message do not agree.
    pub fn view(self, schema: &Schema) -> Result<View, BuildError> {
        let coverage = match self.coverage {
            None => Coverage::Everything,
            Some(kinds) => Coverage::Kinds(kinds.iter().map(|kind| Kind::new(kind)).collect()),
        };
        let objects = self.objects.len();
        let records = self.objects.into_iter().chain(self.blocks);
        let nodes = records.map(|record| record.node(objects)).collect();
        let view = View::from_nodes(&self.authority, schema, coverage, nodes)?;
        let read_at = self
            .read_at_ms
            .and_then(|ms| UNIX_EPOCH.checked_add(Duration::from_millis(ms)));
        Ok(match read_at {
            Some(time) => view.with_read_at(time),
            None => view,
        })
    }
}

/// One change to a draft. Each object is a position, and a new object takes the
/// next position.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    /// Rename one object.
    Rename { object: usize, name: String },
    /// Rename everything in a folder.
    MoveFolder { from: String, to: String },
    /// Delete an object and its parts.
    Delete { object: usize },
    /// Add an object.
    Add { kind: String, name: String },
    /// Add a part that takes its name from another object, for example a pool
    /// member.
    AddPart {
        owner: usize,
        kind: String,
        named_after: usize,
        port: u16,
    },
    /// Set a field. The type of the field decides how its text is read.
    Set {
        object: usize,
        field: String,
        value: JsonValue,
    },
    /// Replace the targets of a field.
    Link {
        object: usize,
        field: String,
        targets: Vec<usize>,
    },
    /// Clear a field.
    Clear { object: usize, field: String },
    /// Record that a person examined the names in the text of an object.
    Reviewed { object: usize },
}

/// A value of a field.
#[derive(Clone, Debug, Deserialize)]
#[serde(transparent)]
pub struct JsonValue(Plain);

/// The limits that the administrator sets for a plan.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allowed {
    /// The kinds that can be renamed in place.
    #[serde(default, rename = "move")]
    pub move_kinds: Vec<String>,
    /// The text to add to a name to make a temporary one. Without it, the plan
    /// refuses names that form a loop.
    #[serde(default)]
    pub temporary: Option<String>,
}

/// A draft, and the objects that it adds.
#[derive(Debug)]
pub struct ObjectDraft {
    draft: Draft,
    positions: Positions,
    before: Vec<Record>,
    added: Vec<Handle>,
}

impl ObjectDraft {
    /// Returns a draft with no changes.
    #[must_use]
    pub fn new(view: &View) -> Self {
        let positions = Positions::new(view);
        let within = block_links(view, &positions.blocks);
        let record = |id: &NodeId| Record::new(view, view, &positions, &within, *id);
        Self {
            draft: view.draft(),
            before: positions.objects.iter().map(record).collect(),
            positions,
            added: vec![],
        }
    }

    fn handle(&self, position: usize) -> Result<Handle, Failure> {
        if let Some(object) = self.draft.view().objects().nth(position) {
            return Ok(object.into());
        }
        let added = position - self.before.len();
        let handle = self.added.get(added).cloned();
        handle.ok_or_else(|| Failure::invalid(format!("there is no object {position}")))
    }

    /// Makes one change.
    ///
    /// # Errors
    /// Returns the reason if the draft refuses the change. The draft then stays
    /// the same.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Failure> {
        let result = match edit {
            Edit::Rename { object, name } => self.draft.rename(self.handle(object)?, &name),
            Edit::MoveFolder { from, to } => self.draft.move_folder(&from, &to).map(|_| ()),
            Edit::Delete { object } => self.draft.delete(self.handle(object)?),
            Edit::Add { kind, name } => {
                let added = self.draft.add(kind.as_str(), &name);
                added.map(|handle| self.added.push(handle))
            }
            Edit::AddPart {
                owner,
                kind,
                named_after,
                port,
            } => {
                let (owner, source) = (self.handle(owner)?, self.handle(named_after)?);
                let added = self.draft.add_part(owner, kind.as_str(), source, port);
                added.map(|handle| self.added.push(handle))
            }
            Edit::Set {
                object,
                field,
                value,
            } => {
                let object = self.handle(object)?;
                let value = match value.0 {
                    Plain::Text(text) => {
                        let entry = self.draft.entry(object.clone()).map_err(refused)?;
                        let known = self.draft.view().schema().get(entry.kind());
                        match known.and_then(|known| known.get(&field)) {
                            Some(field) if field.form != Form::Text => field.form.read(&text),
                            _ => Value::Text(text),
                        }
                    }
                    value => value.into(),
                };
                self.draft.set(object, &field, value)
            }
            Edit::Link {
                object,
                field,
                targets,
            } => {
                let object = self.handle(object)?;
                let targets: Result<Vec<_>, _> =
                    targets.into_iter().map(|at| self.handle(at)).collect();
                self.draft.link(object, &field, targets?)
            }
            Edit::Clear { object, field } => self.draft.clear(self.handle(object)?, &field),
            Edit::Reviewed { object } => self.draft.reviewed(self.handle(object)?),
        };
        result.map_err(refused)
    }

    /// Returns the changed and removed objects, and every reason that the
    /// result is not valid.
    #[must_use]
    pub fn state(&self) -> serde_json::Value {
        let view = self.draft.view();
        let mut changed = BTreeMap::new();
        let is_block = |id: &NodeId| {
            let node = self.draft.node(*id);
            node.is_some_and(|node| node.block.is_some())
        };
        let (blocks, ids): (Vec<_>, Vec<_>) = self.draft.ids().into_iter().partition(is_block);
        let within = block_links(&self.draft, &blocks);
        for &id in &ids {
            let record = Record::new(view, &self.draft, &self.positions, &within, id);
            let at = self.positions.of(id);
            if self.before.get(at) != Some(&record) {
                changed.insert(at, record);
            }
        }
        let kept: BTreeSet<_> = ids.iter().map(|id| self.positions.of(*id)).collect();
        let all = 0..self.before.len() + self.added.len();
        let removed: Vec<_> = all.filter(|id| !kept.contains(id)).collect();
        let refusals = self.draft.check().err().unwrap_or_default();
        json!({
            "changed": changed,
            "removed": removed,
            "refusals": refusals.iter().map(refusal).collect::<Vec<_>>(),
        })
    }

    /// Returns the steps in a safe order, or the reason that there is no safe
    /// order.
    #[must_use]
    pub fn preview(&self, allowed: &Allowed) -> serde_json::Value {
        let kinds: Vec<_> = allowed.move_kinds.iter().map(|k| Kind::new(k)).collect();
        let can_move = |kind: &Kind| kinds.iter().any(|family| kind.is(family));
        let name = |object: &ObjectRef| object.name.clone();
        let mut taken: BTreeSet<_> = self
            .before
            .iter()
            .filter_map(|record| record.name.clone())
            .collect();
        let ids = self.draft.ids();
        taken.extend(
            ids.iter()
                .filter_map(|id| name(&self.draft.reference_of(*id)?)),
        );
        let suffix = allowed.temporary.as_deref().unwrap_or_default();
        let temporary = |name: &str| {
            let mut name = format!("{name}{suffix}");
            while taken.contains(name.as_str()) {
                name.push('_');
            }
            name
        };
        let rules = Rules {
            can_move: &can_move,
            temporary: if suffix.is_empty() {
                None
            } else {
                Some(&temporary)
            },
        };
        match self.draft.preview_with(&rules) {
            Ok(plan) => steps(&plan),
            Err(why) => json!({"blocked": blocked(&why)}),
        }
    }
}

fn refused(error: impl std::error::Error) -> Failure {
    Failure::new(Code::EditRefused, Report::new(&error).to_string())
}

/// A binding in a different process has no [`ObjectDraft`], so it sends the
/// view and all its edits each time.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftInput {
    view: ViewMessage,
    edits: Vec<Edit>,
    /// If this is present, the reply also contains the steps.
    preview: Option<Allowed>,
}

pub(crate) fn draft(input: serde_json::Value) -> Result<serde_json::Value, Failure> {
    let input: DraftInput = serde_json::from_value(input)?;
    let schema = bigip_adaptor::schema();
    if let (Some(sent), Some(own)) = (input.view.catalogue(), schema.digest.as_deref())
        && sent != own
    {
        let message =
            format!("the view was made with catalogue {sent}, and this library has {own}");
        return Err(Failure::invalid(message));
    }
    let view = input.view.view(schema).map_err(refused_input)?;
    let mut draft = ObjectDraft::new(&view);
    for edit in input.edits {
        draft.apply(edit)?;
    }
    let mut state = draft.state();
    if let Some(allowed) = input.preview {
        state["preview"] = draft.preview(&allowed);
    }
    Ok(state)
}

const fn reason(reason: Reason) -> &'static str {
    match reason {
        Reason::NotConfigured => "not_configured",
        Reason::NotFound => "not_found",
        Reason::NotLoaded => "not_loaded",
    }
}

fn reference(object: &ObjectRef) -> serde_json::Value {
    json!({
        "kind": object.kind.as_str(),
        "name": object.name,
        "parent": object.parent.as_deref().map(reference),
    })
}

fn references(objects: &[ObjectRef]) -> serde_json::Value {
    objects.iter().map(reference).collect()
}

fn refusal(refusal: &Refusal) -> serde_json::Value {
    let users = |users: &[User]| -> Vec<_> {
        let user = |user: &User| json!({"object": reference(&user.object), "field": &*user.field});
        users.iter().map(user).collect()
    };
    let mut value = match refusal {
        Refusal::InUse { object, users: by } => json!({
            "reason": "in_use", "object": reference(object), "users": users(by),
        }),
        Refusal::MayBeInUse { object, users: by } => json!({
            "reason": "may_be_in_use", "object": reference(object), "users": users(by),
        }),
        Refusal::NotProved { object, .. } => json!({
            "reason": "not_proved", "object": reference(object),
        }),
        Refusal::NameTaken(object) => json!({
            "reason": "name_taken", "object": reference(object),
        }),
        Refusal::ValueTaken { object, other, .. } => json!({
            "reason": "value_taken", "object": reference(object), "other": reference(other),
        }),
        Refusal::NotVisible { user, target, .. } => json!({
            "reason": "not_visible", "object": reference(user), "other": reference(target),
        }),
    };
    value["message"] = refusal.to_string().into();
    value
}

fn settings(settings: &Settings) -> serde_json::Value {
    let mut fields = serde_json::Map::new();
    for (field, setting) in settings {
        let link = |target: &Target<ObjectRef>| match target {
            Target::Object(object) => reference(object),
            Target::Missing { name, .. } => json!({"kind": null, "name": name, "parent": null}),
        };
        let mut value = serde_json::Map::new();
        if let Some(set) = &setting.value {
            value.insert("value".into(), json!(Plain::from(set)));
        }
        if !setting.links.is_empty() {
            value.insert("links".into(), setting.links.iter().map(link).collect());
        }
        fields.insert(field.to_string(), value.into());
    }
    fields.into()
}

fn steps(plan: &Plan) -> serde_json::Value {
    let step = |step: &Step| match step {
        Step::Create {
            object,
            copy_of,
            settings: fields,
        } => json!({
            "action": "create", "object": reference(object),
            "copy_of": copy_of.as_ref().map(reference), "settings": settings(fields),
        }),
        Step::Move { object, to } => json!({
            "action": "move", "object": reference(object), "to": reference(to),
        }),
        Step::Change {
            object,
            settings: fields,
        } => json!({
            "action": "change", "object": reference(object), "settings": settings(fields),
        }),
        Step::Delete { object } => json!({"action": "delete", "object": reference(object)}),
    };
    let review = plan.review.iter().map(|review| {
        json!({
            "user": reference(&review.user),
            "old": reference(&review.old),
            "new": reference(&review.new),
        })
    });
    json!({
        "review": review.collect::<Vec<_>>(),
        "steps": plan.steps.iter().map(step).collect::<Vec<_>>(),
    })
}

fn blocked(why: &Blocked) -> serde_json::Value {
    let (reason, objects) = match why {
        Blocked::Refused(_) => ("refused", json!([])),
        Blocked::StillNamed(reviews) => {
            let users: Vec<_> = reviews.iter().map(|review| review.user.clone()).collect();
            ("still_named", references(&users))
        }
        Blocked::NotProved(object) => ("not_proved", json!([reference(object)])),
        Blocked::CannotCoexist(object) => ("cannot_coexist", json!([reference(object)])),
        Blocked::NeedsTemporaryName(all) => ("needs_temporary_name", references(all)),
        Blocked::ValuesInLoop(all) => ("values_in_loop", references(all)),
        Blocked::OnlyAtCreation { object, .. } => ("only_at_creation", json!([reference(object)])),
    };
    json!({"reason": reason, "objects": objects, "message": why.to_string()})
}

#[cfg(test)]
mod tests;
