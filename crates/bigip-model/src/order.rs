// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The order in which to make the changes in a draft.
//!
//! A valid result does not make every order safe. Each step here is valid on the
//! device as the steps before it leave it. The same draft always gives the same
//! steps.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    error::Error,
    fmt,
    sync::Arc,
};

use bigip_object::{
    Draft, Kind, ObjectRef, Refusal, Schema, Value, View,
    graph::{Graph, Link, Name, Node, NodeId, Target, UniqueKey, Via},
    name::with_port,
};

/// What the administrator and the naming policy allow.
pub struct Rules<'r> {
    /// Whether objects of a kind can be renamed in place. If not, they are
    /// copied, their users are pointed at the copy, and the original is deleted.
    pub can_move: &'r dyn Fn(&Kind) -> bool,
    /// Gives a temporary name for an object, for names that form a loop.
    pub temporary: Option<&'r dyn Fn(&str) -> String>,
}

/// What a field is to become. With no value and no links, it is cleared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setting {
    /// The value, for a field that has one.
    pub value: Option<Value>,
    /// Everything the field links to, in order.
    pub links: Vec<Target<ObjectRef>>,
}

/// Fields to set or clear.
pub type Settings = BTreeMap<Arc<str>, Setting>;

/// One change to one object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Create an object.
    Create {
        /// The new object.
        object: ObjectRef,
        /// Take everything, including parts, from this object first.
        copy_of: Option<ObjectRef>,
        /// Its fields, or the ones that differ from the copied object.
        settings: Settings,
    },
    /// Rename an object in place.
    Move {
        /// The object.
        object: ObjectRef,
        /// What it becomes.
        to: ObjectRef,
    },
    /// Change some fields.
    Change {
        /// The object.
        object: ObjectRef,
        /// The fields that change.
        settings: Settings,
    },
    /// Delete an object and its parts.
    Delete {
        /// The object.
        object: ObjectRef,
    },
}

/// Code or other text with a name that is about to change. Nothing here
/// rewrites it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    /// The object with the code.
    pub user: ObjectRef,
    /// What it uses, by its old name.
    pub old: ObjectRef,
    /// What that becomes.
    pub new: ObjectRef,
}

/// Steps in order, and what a person has to look at first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Text to review. A person has already checked each one, or BIG-IP's own
    /// move is expected to update it.
    pub review: Vec<Review>,
    /// What to do.
    pub steps: Vec<Step>,
}

/// Why no safe order exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// The result itself would not be valid.
    Refused(Vec<Refusal>),
    /// Text still has the old name, so BIG-IP would refuse to move or delete the
    /// object. Change the text, then mark its owner as reviewed.
    StillNamed(Vec<Review>),
    /// A copy would be made and the original deleted, but not everything that
    /// could use it was read.
    NotProved(ObjectRef),
    /// Two copies cannot exist, so a rename needs a native move or an outage.
    CannotCoexist(ObjectRef),
    /// The names form a loop, and no temporary name is allowed.
    NeedsTemporaryName(Vec<ObjectRef>),
    /// Each object waits for a value that another one still has.
    ValuesInLoop(Vec<ObjectRef>),
    /// The field can be set only when the object is created. Replacing the
    /// object would interrupt its users.
    OnlyAtCreation {
        /// The object.
        object: ObjectRef,
        /// The field.
        field: Arc<str>,
    },
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusals) => {
                let texts: Vec<_> = refusals.iter().map(ToString::to_string).collect();
                f.write_str(&texts.join("; "))
            }
            Self::StillNamed(reviews) => {
                let text = |Review { user, old, .. }: &Review| {
                    format!("{user} still names {old}. Change it, then mark it as reviewed")
                };
                let texts: Vec<_> = reviews.iter().map(text).collect();
                f.write_str(&texts.join("; "))
            }
            Self::NotProved(object) => write!(
                f,
                "{object} would be copied and deleted, but not everything that \
                 could use it was read. Read a whole configuration, or allow it \
                 to be moved"
            ),
            Self::CannotCoexist(object) => {
                write!(f, "{object} cannot be copied. Allow it to be moved")
            }
            Self::NeedsTemporaryName(objects) => {
                write!(f, "the new names of {objects:?} form a loop")
            }
            Self::ValuesInLoop(objects) => {
                write!(f, "{objects:?} wait for each other's values")
            }
            Self::OnlyAtCreation { object, field } => {
                write!(f, "{object} {field} can be set only at creation")
            }
        }
    }
}

impl Error for Blocked {}

/// Work out how to make the changes in a draft.
///
/// # Errors
/// Says why, if the result would not be valid or no safe order exists.
pub fn plan(draft: &Draft, rules: &Rules<'_>) -> Result<Plan, Blocked> {
    draft.check().map_err(Blocked::Refused)?;
    let review = reviews(draft, rules)?;
    let mut planner = Planner::new(draft, rules)?;
    planner.run()?;
    Ok(Plan {
        review,
        steps: planner.now.steps,
    })
}

/// Names in text are listed for a person, and never replaced.
///
/// BIG-IP refuses to move an object that code names. Its move does update the
/// other fields, but after a copy they would still use the original.
fn reviews(draft: &Draft, rules: &Rules<'_>) -> Result<Vec<Review>, Blocked> {
    let view = draft.view();
    let (mut found, mut still_named) = (vec![], vec![]);
    for id in draft.ids() {
        let links = draft.node(id).map_or(&[][..], |node| &node.links);
        for link in links.iter().filter(|link| link.via == Via::Text) {
            if let Target::Object(target) = link.target
                && let (Some(old), Some(new)) =
                    (view.reference_of(target), draft.reference_of(target))
                && old != new
                && let Some(user) = draft.reference_of(id)
            {
                let follows = !link.in_code() && (rules.can_move)(&old.kind);
                let review = Review { user, old, new };
                if !follows && !draft.is_reviewed(id) {
                    still_named.push(review.clone());
                }
                found.push(review);
            }
        }
    }
    if still_named.is_empty() {
        Ok(found)
    } else {
        Err(Blocked::StillNamed(still_named))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Task {
    Rename(NodeId),
    Create(NodeId),
    Update(NodeId),
    Delete(NodeId),
}

/// One object as the device holds it at some point in the plan.
#[derive(Clone)]
struct Held {
    kind: Kind,
    parent: Option<NodeId>,
    name: Option<Box<str>>,
    /// What its name is built from, and the port.
    source: Option<(NodeId, Box<str>)>,
    values: BTreeMap<Arc<str>, Value>,
    links: Vec<Link>,
}

impl Held {
    fn new(graph: &impl Graph, id: NodeId, node: &Node, known: impl Fn(NodeId) -> NodeId) -> Self {
        let source = match &node.name {
            Name::WithPort { object, port } => Some((known(*object), port.clone())),
            _ => None,
        };
        let links = node.links.iter().filter(|link| link.via == Via::Field);
        let links = links.map(|link| Link {
            target: match &link.target {
                Target::Object(target) => Target::Object(known(*target)),
                missing @ Target::Missing { .. } => missing.clone(),
            },
            ..link.clone()
        });
        Self {
            kind: node.kind.clone(),
            parent: node.parent.map(&known),
            name: graph.name_of(id).map(Into::into),
            source,
            values: node.values.clone(),
            links: links.collect(),
        }
    }

    fn targets(&self) -> impl Iterator<Item = NodeId> {
        self.links.iter().filter_map(|link| match link.target {
            Target::Object(id) => Some(id),
            Target::Missing { .. } => None,
        })
    }

    fn place(&self) -> Place {
        (self.parent, self.kind.clone(), self.name.clone())
    }

    fn key(&self, schema: &Schema) -> Option<UniqueKey> {
        let known = schema.get(&self.kind)?;
        UniqueKey::new(known, self.name.as_deref()?, &self.values, &self.links)
    }

    /// The fields that are set, or that `other` sets.
    fn fields<'h>(&'h self, other: &'h Self) -> BTreeSet<&'h Arc<str>> {
        let links = self.links.iter().chain(&other.links);
        let values = self.values.keys().chain(other.values.keys());
        values.chain(links.map(|link| &link.field)).collect()
    }

    fn has_same(&self, other: &Self, field: &Arc<str>) -> bool {
        let links = |held: &Self| -> Vec<_> {
            let links = held.links.iter().filter(|link| link.field == *field);
            links.map(|link| link.target.clone()).collect()
        };
        self.values.get(field) == other.values.get(field) && links(self) == links(other)
    }
}

type Place = (Option<NodeId>, Kind, Option<Box<str>>);

/// The device as the steps so far would leave it.
struct Now<'d> {
    schema: &'d Schema,
    held: BTreeMap<NodeId, Held>,
    places: HashMap<Place, NodeId>,
    keys: HashMap<UniqueKey, BTreeSet<NodeId>>,
    users: HashMap<NodeId, BTreeSet<NodeId>>,
    parts: HashMap<NodeId, BTreeSet<NodeId>>,
    followers: HashMap<NodeId, BTreeSet<NodeId>>,
    /// Objects whose text names this one. Text does not change in a plan.
    named_by: HashMap<NodeId, BTreeSet<NodeId>>,
    steps: Vec<Step>,
}

impl<'d> Now<'d> {
    fn new(schema: &'d Schema) -> Self {
        Self {
            schema,
            held: BTreeMap::new(),
            places: HashMap::new(),
            keys: HashMap::new(),
            users: HashMap::new(),
            parts: HashMap::new(),
            followers: HashMap::new(),
            named_by: HashMap::new(),
            steps: vec![],
        }
    }

    fn insert(&mut self, id: NodeId, held: Held) {
        self.places.insert(held.place(), id);
        if let Some(key) = held.key(self.schema) {
            self.keys.entry(key).or_default().insert(id);
        }
        for target in held.targets() {
            self.users.entry(target).or_default().insert(id);
        }
        if let Some(parent) = held.parent {
            self.parts.entry(parent).or_default().insert(id);
        }
        if let Some((source, _)) = held.source {
            self.followers.entry(source).or_default().insert(id);
        }
        self.held.insert(id, held);
    }

    fn remove(&mut self, id: NodeId) -> Held {
        let held = self.held.remove(&id).expect("the object exists");
        // Objects that swap names can have replaced the entry already.
        if self.places.get(&held.place()) == Some(&id) {
            self.places.remove(&held.place());
        }
        let forget = |index: &mut HashMap<NodeId, BTreeSet<NodeId>>, from: NodeId| {
            if let Some(ids) = index.get_mut(&from) {
                ids.remove(&id);
            }
        };
        if let Some(ids) = held.key(self.schema).and_then(|k| self.keys.get_mut(&k)) {
            ids.remove(&id);
        }
        for target in held.targets() {
            forget(&mut self.users, target);
        }
        if let Some(parent) = held.parent {
            forget(&mut self.parts, parent);
        }
        if let Some((source, _)) = held.source {
            forget(&mut self.followers, source);
        }
        held
    }

    fn change(&mut self, id: NodeId, change: impl FnOnce(&mut Held)) {
        let mut held = self.remove(id);
        change(&mut held);
        self.insert(id, held);
    }

    fn at(&self, id: NodeId) -> ObjectRef {
        let held = &self.held[&id];
        ObjectRef {
            parent: held.parent.map(|parent| Box::new(self.at(parent))),
            kind: held.kind.clone(),
            name: held.name.clone(),
        }
    }

    fn named(index: &HashMap<NodeId, BTreeSet<NodeId>>, id: NodeId) -> Vec<NodeId> {
        index.get(&id).into_iter().flatten().copied().collect()
    }

    /// An object and everything that is part of it.
    fn whole(&self, id: NodeId) -> BTreeSet<NodeId> {
        let mut whole = BTreeSet::from([id]);
        for part in Self::named(&self.parts, id) {
            whole.extend(self.whole(part));
        }
        whole
    }

    /// Objects outside `id` that link to it or to a part of it.
    fn users(&self, id: NodeId) -> BTreeSet<NodeId> {
        let whole = self.whole(id);
        let users = whole.iter().flat_map(|id| Self::named(&self.users, *id));
        users.filter(|user| !whole.contains(user)).collect()
    }

    /// Objects whose name is built from this one's, with their ports.
    fn followers(&self, id: NodeId) -> Vec<(NodeId, Box<str>)> {
        let found = Self::named(&self.followers, id).into_iter();
        found
            .filter_map(|follower| {
                let (_, port) = self.held[&follower].source.as_ref()?;
                Some((follower, port.clone()))
            })
            .collect()
    }

    /// Whether a name is free, and so is each name that is built from it.
    fn can_take(&self, id: NodeId, name: Option<&str>) -> bool {
        let held = &self.held[&id];
        let place = (held.parent, held.kind.clone(), name.map(Into::into));
        let free = !self.places.contains_key(&place);
        free && name.is_none_or(|name| {
            let followers = self.followers(id);
            let mut names = followers
                .iter()
                .map(|(f, port)| (*f, with_port(name, port)));
            names.all(|(follower, name)| self.can_take(follower, Some(&name)))
        })
    }

    fn setting(&self, held: &Held, field: &Arc<str>) -> Setting {
        let links = held.links.iter().filter(|link| link.field == *field);
        let links = links.map(|link| match &link.target {
            Target::Object(id) => Target::Object(self.at(*id)),
            Target::Missing { name, kinds } => Target::Missing {
                name: name.clone(),
                kinds: kinds.clone(),
            },
        });
        Setting {
            value: held.values.get(field).cloned(),
            links: links.collect(),
        }
    }

    /// The fields of `user` that link to anything in `targets`.
    fn links_into(&self, user: NodeId, targets: &BTreeSet<NodeId>) -> Settings {
        let held = &self.held[&user];
        let links = held.links.iter();
        let links = links.filter(|l| matches!(l.target, Target::Object(t) if targets.contains(&t)));
        links
            .map(|link| (link.field.clone(), self.setting(held, &link.field)))
            .collect()
    }

    fn rename(&mut self, id: NodeId, name: &str, can_move: bool) {
        let object = self.at(id);
        if can_move {
            self.settle(id, name);
            let to = self.at(id);
            self.steps.push(Step::Move { object, to });
        } else {
            self.copy(id, name, &BTreeSet::new());
        }
    }

    /// Take a name, together with every name built from it.
    fn settle(&mut self, id: NodeId, name: &str) {
        self.change(id, |held| held.name = Some(name.into()));
        for (follower, port) in self.followers(id) {
            self.settle(follower, &with_port(name, &port));
        }
    }

    /// Copy an object, point every user at the copy, then delete the original.
    fn copy(&mut self, id: NodeId, name: &str, changed: &BTreeSet<NodeId>) {
        let old = self.at(id);
        let (whole, users) = (self.whole(id), self.users(id));
        let followers: BTreeMap<_, _> = self.followers(id).into_iter().collect();
        self.change(id, |held| held.name = Some(name.into()));
        self.steps.push(Step::Create {
            object: self.at(id),
            copy_of: Some(old.clone()),
            settings: self.links_into(id, changed),
        });
        for user in users {
            // The name of a follower contains the old name, so it is copied too.
            if let Some(port) = followers.get(&user) {
                self.copy(user, &with_port(name, port), &BTreeSet::from([id]));
            } else {
                self.steps.push(Step::Change {
                    object: self.at(user),
                    settings: self.links_into(user, &whole),
                });
            }
        }
        self.steps.push(Step::Delete { object: old });
    }
}

struct Planner<'d, 'r> {
    view: &'d View,
    rules: &'r Rules<'r>,
    want: BTreeMap<NodeId, Held>,
    now: Now<'d>,
    todo: BTreeSet<Task>,
}

impl<'d, 'r> Planner<'d, 'r> {
    fn new(draft: &'d Draft, rules: &'r Rules<'r>) -> Result<Self, Blocked> {
        let view = draft.view();
        let same = replacements(draft);
        let known = |id: NodeId| same.get(&id).copied().unwrap_or(id);
        let mut now = Now::new(view.schema());
        for id in view.ids() {
            let node = view.node(id).expect("every position has a node");
            now.insert(id, Held::new(view, id, node, |id| id));
            for link in node.links.iter().filter(|link| link.via == Via::Text) {
                if let Target::Object(target) = link.target {
                    now.named_by.entry(target).or_default().insert(id);
                }
            }
        }
        let mut want = BTreeMap::new();
        for id in draft.ids() {
            let node = draft.node(id).expect("every position has a node");
            want.insert(known(id), Held::new(draft, id, node, known));
        }
        let mut planner = Self {
            view,
            rules,
            want,
            now,
            todo: BTreeSet::new(),
        };
        planner.compare()?;
        Ok(planner)
    }

    /// List what differs, and refuse what no order can achieve.
    fn compare(&mut self) -> Result<(), Blocked> {
        for (&id, want) in &self.want {
            let Some(held) = self.now.held.get(&id) else {
                self.todo.insert(Task::Create(id));
                continue;
            };
            let known = self.now.schema.get(&held.kind);
            if want.name != held.name {
                if want.source.is_none() && !(self.rules.can_move)(&held.kind) {
                    if known.is_some_and(|known| !known.unique.is_empty()) {
                        return Err(Blocked::CannotCoexist(self.now.at(id)));
                    }
                    if self.view.unread_users(&held.kind).is_some() {
                        return Err(Blocked::NotProved(self.now.at(id)));
                    }
                }
                self.todo.insert(Task::Rename(id));
            }
            let fields = held.fields(want).into_iter();
            for field in fields.filter(|field| !held.has_same(want, field)) {
                let known = known.and_then(|known| known.get(field));
                if known.is_some_and(|known| known.fixed) {
                    return Err(Blocked::OnlyAtCreation {
                        object: self.now.at(id),
                        field: field.clone(),
                    });
                }
                self.todo.insert(Task::Update(id));
            }
        }
        for (&id, held) in &self.now.held {
            let goes_with_owner = held.parent.is_some_and(|p| !self.want.contains_key(&p));
            if !self.want.contains_key(&id) && !goes_with_owner {
                self.todo.insert(Task::Delete(id));
            }
        }
        Ok(())
    }

    fn run(&mut self) -> Result<(), Blocked> {
        let mut given_temporary = BTreeSet::new();
        loop {
            let (want, now) = (&self.want, &self.now);
            // A name that is built from another has followed it by now.
            self.todo.retain(|task| match task {
                Task::Rename(id) => now.held[id].name != want[id].name,
                _ => true,
            });
            if self.todo.is_empty() {
                return Ok(());
            }
            let ready = || {
                self.todo
                    .iter()
                    .copied()
                    .filter(|task| self.is_ready(*task))
            };
            let mut best = ready().filter(|task| !self.is_still_named(*task));
            let (safe, any) = (best.next(), ready().next());
            // Text in an object that is about to go can hold up what it names.
            if safe.is_none() && any.is_some() && self.clear_a_link() {
                continue;
            }
            if let Some(task) = safe.or(any) {
                self.todo.remove(&task);
                self.perform(task);
            } else if !self.break_loop(&mut given_temporary)? {
                return Err(self.values_in_loop());
            }
        }
    }

    fn is_ready(&self, task: Task) -> bool {
        match task {
            Task::Rename(id) => {
                let want = &self.want[&id];
                want.source.is_none() && self.now.can_take(id, want.name.as_deref())
            }
            Task::Create(id) => self.fits(id) && self.linked(id),
            Task::Update(id) => self.linked(id) && self.value_is_free(id),
            Task::Delete(id) => self.now.users(id).is_empty(),
        }
    }

    /// Whether text that is about to go, or about to fall out of use, names an
    /// object that should lose its name. BIG-IP would refuse that until then.
    fn is_still_named(&self, task: Task) -> bool {
        let (Task::Rename(id) | Task::Delete(id)) = task else {
            return false;
        };
        let whole = self.now.whole(id);
        let mut owners = whole
            .iter()
            .flat_map(|id| Now::named(&self.now.named_by, *id));
        owners.any(|owner| {
            let drops = |user: &NodeId| {
                let want = self.want.get(user);
                want.is_none_or(|want| !want.targets().any(|target| target == owner))
            };
            self.todo.contains(&Task::Delete(owner)) || self.now.users(owner).iter().any(drops)
        })
    }

    /// The name of a new object. If it is built from another, that one may not
    /// have its own final name yet.
    fn first_name(&self, id: NodeId) -> Option<Box<str>> {
        let want = &self.want[&id];
        match &want.source {
            Some((source, port)) => {
                let source = self.now.held.get(source)?.name.as_deref()?;
                Some(with_port(source, port).into())
            }
            None => want.name.clone(),
        }
    }

    /// Whether a new object could be created, apart from its links.
    fn fits(&self, id: NodeId) -> bool {
        let want = &self.want[&id];
        let mut needs = want.parent.iter().chain(want.source.iter().map(|s| &s.0));
        needs.all(|id| self.now.held.contains_key(id))
            && {
                let place = (want.parent, want.kind.clone(), self.first_name(id));
                !self.now.places.contains_key(&place)
            }
            && self.value_is_free(id)
    }

    fn linked(&self, id: NodeId) -> bool {
        let mut targets = self.want[&id].targets();
        targets.all(|target| target == id || self.now.held.contains_key(&target))
    }

    /// Whether nothing still has a value that it is about to give up and that
    /// only one object can have.
    fn value_is_free(&self, id: NodeId) -> bool {
        let Some(key) = self.want[&id].key(self.now.schema) else {
            return true;
        };
        let mut holders = self.now.keys.get(&key).into_iter().flatten();
        !holders.any(|holder| {
            let keeps = self.want.get(holder).and_then(|h| h.key(self.now.schema));
            *holder != id && keeps.as_ref() != Some(&key)
        })
    }

    fn perform(&mut self, task: Task) {
        match task {
            Task::Rename(id) => {
                let name = self.want[&id].name.clone();
                self.rename(id, &name.expect("only a named object can be renamed"));
            }
            Task::Create(id) => self.create(id),
            Task::Update(id) => self.update(id),
            Task::Delete(id) => {
                let object = self.now.at(id);
                self.now.steps.push(Step::Delete { object });
                for part in self.now.whole(id).into_iter().rev() {
                    self.now.remove(part);
                }
            }
        }
    }

    fn rename(&mut self, id: NodeId, name: &str) {
        let can_move = (self.rules.can_move)(&self.now.held[&id].kind);
        self.now.rename(id, name, can_move);
    }

    /// Create an object, with links only to what exists.
    fn create(&mut self, id: NodeId) {
        let mut held = self.want[&id].clone();
        held.name = self.first_name(id);
        held.links.retain(|link| match link.target {
            Target::Object(target) => target == id || self.now.held.contains_key(&target),
            Target::Missing { .. } => true,
        });
        self.now.insert(id, held.clone());
        let fields = held.fields(&held).into_iter();
        let settings = fields.map(|field| (field.clone(), self.now.setting(&held, field)));
        let step = Step::Create {
            object: self.now.at(id),
            copy_of: None,
            settings: settings.collect(),
        };
        self.now.steps.push(step);
    }

    fn update(&mut self, id: NodeId) {
        let (want, held) = (&self.want[&id], &self.now.held[&id]);
        let fields = held.fields(want).into_iter();
        let settings: Settings = fields
            .filter(|field| !held.has_same(want, field))
            .map(|field| (field.clone(), self.now.setting(want, field)))
            .collect();
        let step = Step::Change {
            object: self.now.at(id),
            settings,
        };
        let (values, links) = (want.values.clone(), want.links.clone());
        self.now.change(id, |held| {
            held.values = values;
            held.links = links;
        });
        self.now.steps.push(step);
    }

    /// Nothing is ready, so what is left waits for itself. Returns whether
    /// there was a way on.
    fn break_loop(&mut self, given: &mut BTreeSet<NodeId>) -> Result<bool, Blocked> {
        // New objects that link to each other: create them, then link them.
        let fits = self.todo.iter().find_map(|task| match task {
            Task::Create(id) => self.fits(*id).then_some(*id),
            _ => None,
        });
        if let Some(id) = fits {
            self.create(id);
            self.todo.remove(&Task::Create(id));
            self.todo.insert(Task::Update(id));
            return Ok(true);
        }
        let waiting: Vec<_> = self
            .todo
            .iter()
            .filter_map(|task| match task {
                Task::Rename(id) => Some(*id),
                _ => None,
            })
            .filter(|id| self.want[id].source.is_none() && !given.contains(id))
            .collect();
        if let Some(&first) = waiting.first() {
            let Some(temporary) = self.rules.temporary else {
                let objects = waiting.iter().map(|id| self.now.at(*id)).collect();
                return Err(Blocked::NeedsTemporaryName(objects));
            };
            let id = self.last_in_line(first, &waiting);
            given.insert(id);
            let name = temporary(self.now.held[&id].name.as_deref().unwrap_or_default());
            self.rename(id, &name);
            return Ok(true);
        }
        Ok(self.clear_a_link())
    }

    /// Deletions that link to each other: clear one link. A link that is part
    /// of a name stays, so look for another one in the loop.
    fn clear_a_link(&mut self) -> bool {
        let deleted = self.todo.iter().find_map(|task| match task {
            Task::Delete(id) => {
                let (whole, users) = (self.now.whole(*id), self.now.users(*id));
                let mut users = users.into_iter().filter(|u| !self.want.contains_key(u));
                users.find_map(|user| {
                    let mut links = self.now.links_into(user, &whole);
                    let kind = self.now.schema.get(&self.now.held[&user].kind);
                    let in_name = kind.and_then(|kind| kind.named_after.as_ref());
                    links.retain(|field, _| Some(field) != in_name);
                    (!links.is_empty()).then_some((user, links))
                })
            }
            _ => None,
        });
        let Some((user, links)) = deleted else {
            return false;
        };
        let cleared = links
            .keys()
            .map(|field| (field.clone(), Setting::default()));
        let step = Step::Change {
            object: self.now.at(user),
            settings: cleared.collect(),
        };
        self.now.change(user, |held| {
            held.links.retain(|link| !links.contains_key(&link.field));
            held.values.retain(|field, _| !links.contains_key(field));
        });
        self.now.steps.push(step);
        true
    }

    /// Follow who has the wanted name until it repeats, so that the object to
    /// move aside is really in the loop.
    fn last_in_line(&self, mut id: NodeId, waiting: &[NodeId]) -> NodeId {
        let mut seen = BTreeSet::new();
        while seen.insert(id) {
            match self.now.places.get(&self.want[&id].place()) {
                Some(holder) if waiting.contains(holder) => id = *holder,
                _ => break,
            }
        }
        id
    }

    fn values_in_loop(&self) -> Blocked {
        let ids = self.todo.iter().map(|task| match task {
            Task::Rename(id) | Task::Create(id) | Task::Update(id) | Task::Delete(id) => *id,
        });
        let name = |id: NodeId| {
            if self.now.held.contains_key(&id) {
                return self.now.at(id);
            }
            let want = &self.want[&id];
            ObjectRef {
                parent: None,
                kind: want.kind.clone(),
                name: want.name.clone(),
            }
        };
        let objects: BTreeSet<_> = ids.map(name).collect();
        Blocked::ValuesInLoop(objects.into_iter().collect())
    }
}

/// New objects that take the place of deleted ones. Changing the existing
/// object keeps its users connected.
fn replacements(draft: &Draft) -> BTreeMap<NodeId, NodeId> {
    let view = draft.view();
    let gone: Vec<_> = {
        let ids = view.ids().into_iter();
        ids.filter(|id| draft.node(*id).is_none()).collect()
    };
    let mut by_name: HashMap<Place, NodeId> = HashMap::new();
    let mut by_source: HashMap<(Option<NodeId>, &Kind, NodeId, &str), NodeId> = HashMap::new();
    for &id in &gone {
        let node = view.node(id).expect("every position has a node");
        // Compare what a built name is built from. Its text may be about to change.
        if let Name::WithPort { object, port } = &node.name {
            by_source.insert((node.parent, &node.kind, *object, port), id);
        } else {
            let name = view.name_of(id).map(Into::into);
            by_name.insert((node.parent, node.kind.clone(), name), id);
        }
    }
    let mut same: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    // An owner is always added before its parts, so parts can match too.
    for id in draft.ids() {
        let Some(node) = draft.node(id).filter(|_| view.node(id).is_none()) else {
            continue;
        };
        let known = |id: NodeId| same.get(&id).copied().unwrap_or(id);
        let parent = node.parent.map(known);
        let old = if let Name::WithPort { object, port } = &node.name {
            by_source.remove(&(parent, &node.kind, known(*object), port))
        } else {
            let name = draft.name_of(id).map(Into::into);
            by_name.remove(&(parent, node.kind.clone(), name))
        };
        if let Some(old) = old {
            same.insert(id, old);
        }
    }
    same
}
