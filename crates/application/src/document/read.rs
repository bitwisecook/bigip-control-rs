// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A document as objects: the value of each property in the form of its type,
//! with its default, and with the object that each link leads to. The classes
//! of each language read this.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::{Map, Number, Value as Json};

use super::check::{coerced, is_text, join, property};
use super::{Address, Level, Link, LinkFacts, Schema, Shape, Target, Type};

/// A pointer can lead to another one. More steps than this are a circle.
const STEPS: usize = 8;

/// The objects of a document.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Objects {
    /// The whole document: an object, or a list of them.
    pub root: Value,
    /// Each block. A block comes before the blocks in it, and names are in their
    /// order.
    pub objects: Vec<Object>,
}

/// One block of a document, with its values.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Object {
    /// The JSON pointer of the block.
    pub path: String,
    /// The path for a person, if it is another one. It has `*` in the place of a
    /// name that is a secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// The pointer of the block among the native objects of the document, if it
    /// is another one. A name that is a secret is `hidden-1` there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native: Option<String>,
    /// The ID of the class, as in [`super::Block`]. A block whose class the
    /// types do not have has none.
    pub class: Option<String>,
    /// The path of the block that has this one.
    pub parent: Option<String>,
    /// The value of each property of the class that has one. A property that is
    /// not here is not set, and has no default.
    pub values: Entries,
    /// The names of the properties that the document gives. The others of
    /// `values` are defaults, or errors for what is missing.
    pub given: Vec<String>,
    /// The values with a name that the user gives, such as the objects of a tenant.
    #[serde(skip_serializing_if = "Entries::is_empty")]
    pub others: Entries,
    /// The names in the document that the class does not have.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    /// Each link that leads to the block.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<User>,
}

/// A link that leads to a block.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct User {
    /// The path of the nearest block that has the link.
    pub object: String,
    /// The JSON pointer of the link.
    pub path: String,
}

/// Names with their values, in the order of the names.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Entries(pub Vec<(String, Value)>);

impl Entries {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        let mut own = self.0.iter();
        own.find_map(|(own, value)| (own == name).then_some(value))
    }
}

/// A value in the form of its type.
///
/// In JSON, a flag, a number, a text and a list are themselves. Each other one
/// is an object with its form in `is`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum Value {
    Flag(bool),
    Number(Number),
    Text(String),
    List(Vec<Self>),
    Formed(Form),
}

/// The form of a value that is not a value of JSON.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Form {
    /// JSON `null`, where the types permit it.
    Nothing,
    /// An address, with a route domain and the number of bits of the prefix if
    /// they are there.
    Address { text: String },
    /// A date and a time: the text, and the seconds since 1970 in UTC.
    Time {
        text: String,
        seconds: i64,
        nanoseconds: u32,
    },
    /// Not for a preview, a log or an error.
    Secret { value: Box<Value> },
    /// Names that the user gives, with their values.
    Map { entries: Entries },
    /// A block of the document.
    Object { path: String },
    /// A name, and what it leads to: an object, a device, a word (as text), an
    /// error, or the value at another place of the document.
    Link { name: String, to: Box<Value> },
    /// An object of the device.
    Device {
        /// The full path, such as `/Common/http`, or the ID of an object that
        /// has no path.
        path: String,
        /// The kinds that the object can have. `ltm/monitor/*` is each monitor.
        kinds: Vec<String>,
        /// The address in the REST service, if the document gives one.
        #[serde(skip_serializing_if = "Option::is_none")]
        address: Option<String>,
    },
    /// The source gives no type for the value.
    Json { value: Json },
    /// The document does not give a correct value. The text has no value of it.
    Error { error: Problem, text: String },
}

/// Why a value cannot be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Problem {
    /// The value has another type than the property, or a class that the types
    /// do not have.
    Type,
    /// The property is necessary and is not there.
    Missing,
    /// The link or the pointer leads to nothing.
    NoObject,
}

impl Problem {
    /// The code of the error in each binding.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Type => "bigip.document.type",
            Self::Missing => "bigip.document.missing",
            Self::NoObject => "bigip.document.no-object",
        }
    }
}

impl From<Form> for Value {
    fn from(form: Form) -> Self {
        Self::Formed(form)
    }
}

/// Where a value is: its path, and the path for a person.
#[derive(Clone, Default)]
struct Place {
    path: String,
    shown: String,
}

impl Place {
    fn below(&self, name: &str) -> Self {
        Self {
            path: join(&self.path, name),
            shown: join(&self.shown, name),
        }
    }

    /// An object whose name is a secret.
    fn hidden(&self, name: &str) -> Self {
        Self {
            path: join(&self.path, name),
            shown: join(&self.shown, "*"),
        }
    }

    fn error(&self, error: Problem, what: &str) -> Value {
        let shown = if self.shown.is_empty() {
            "the document"
        } else {
            &self.shown
        };
        let text = format!("{shown}: {what}");
        Form::Error { error, text }.into()
    }
}

struct Reader<'a> {
    schema: &'a Schema,
    document: &'a Json,
    /// The ID of the class of each block.
    classes: HashMap<String, String>,
    links: HashMap<String, Link>,
    /// The text of each value of a wrong type, by the path for a person.
    wrong: HashMap<String, String>,
    objects: Vec<Object>,
    /// The number of blocks whose name is a secret.
    hidden: usize,
}

impl Schema {
    /// The objects of a document.
    #[must_use]
    pub fn objects(&self, document: &Json) -> Objects {
        self.objects_as(&self.root, document)
    }

    /// The same for a document of another type, such as [`Schema::root_of`].
    #[must_use]
    pub fn objects_as(&self, root: &Shape, document: &Json) -> Objects {
        let findings = self.check_as(root, document);
        let wrong = findings.iter().filter(|one| one.level() == Level::Error);
        let blocks = self.outline_as(root, document).into_iter();
        let links = self.links_as(root, document);
        let by_path = links.iter().map(|link| (link.path.clone(), link.clone()));
        let mut reader = Reader {
            classes: blocks.map(|block| (block.path, block.class)).collect(),
            links: by_path.collect(),
            wrong: wrong
                .map(|one| (one.path.clone(), one.to_string()))
                .collect(),
            ..Reader::new(self, document)
        };
        let place = Place::default();
        let root = match document {
            Json::Object(map) if !reader.classes.contains_key("") => {
                reader.unknown(map, &place, None)
            }
            _ => reader.value(root, document, &place, None),
        };
        let mut objects = reader.objects;
        users(&links, &mut objects);
        Objects { root, objects }
    }

    /// The value that a program reads for a property that the document does not
    /// have. A default that has a block gives none.
    #[must_use]
    pub fn default_of(&self, shape: &Shape) -> Option<Value> {
        Reader::new(self, &Json::Null).default(shape, shape.default.as_ref()?)
    }
}

/// Adds each link to the block that it leads to.
fn users(links: &[Link], objects: &mut [Object]) {
    let positions: HashMap<String, usize> = objects
        .iter()
        .enumerate()
        .map(|(at, object)| (object.path.clone(), at))
        .collect();
    for link in links {
        let Target::Document { path, .. } = &link.target else {
            continue;
        };
        let above = |path: &String| path.rfind('/').map(|at| path[..at].to_owned());
        let mut owners = std::iter::successors(Some(link.path.clone()), above);
        let owner = owners.find(|path| positions.contains_key(path));
        if let (Some(at), Some(object)) = (positions.get(path), owner) {
            objects[*at].used_by.push(User {
                object,
                path: link.path.clone(),
            });
        }
    }
}

fn device(name: &str, kinds: &[String]) -> Value {
    /// The kinds whose objects are in no partition.
    const BARE: [&str; 4] = [
        "auth/partition",
        "auth/user",
        "net/interface",
        "sys/provision",
    ];
    let is_address = ["https://", "http://", "/mgmt/"]
        .iter()
        .any(|start| name.starts_with(start));
    let path = if is_address {
        let path = name.split(['?', '#']).next().unwrap_or_default();
        let last = path.rsplit('/').next().unwrap_or_default();
        last.replace('~', "/")
    } else if name.starts_with('/') || kinds.iter().any(|kind| BARE.contains(&kind.as_str())) {
        name.to_owned()
    } else {
        format!("/Common/{name}")
    };
    Form::Device {
        path,
        kinds: kinds.to_vec(),
        address: is_address.then(|| name.to_owned()),
    }
    .into()
}

/// The name of a property beside the path of a link that is a block, such as
/// `tagDataGroupIsExternal` for `isExternal` of `tagDataGroup`.
#[must_use]
pub fn beside(link: &str, name: &str) -> String {
    let mut letters = name.chars();
    let first = letters.next().map(|one| one.to_ascii_uppercase());
    let first = first.map_or_else(String::new, String::from);
    format!("{link}{first}{}", letters.as_str())
}

/// The seconds since 1970 and the nanoseconds of a time in the form of RFC 3339.
fn seconds(text: &str) -> Option<(i64, u32)> {
    let number = |from: usize, to: usize| -> Option<i64> {
        let digits = text.get(from..to)?;
        let is_number = digits.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| digits.parse().ok())?
    };
    let sign = |at: usize, signs: &str| text.get(at..=at).is_some_and(|one| signs.contains(one));
    let marks = sign(4, "-") && sign(7, "-") && sign(10, "Tt ") && sign(13, ":") && sign(16, ":");
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + i64::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !marks || !(1..=days).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let rest = text.get(19..)?;
    let (fraction, zone) = match rest.strip_prefix('.') {
        Some(rest) => rest.split_at(rest.bytes().take_while(u8::is_ascii_digit).count()),
        None => ("0", rest),
    };
    let fraction: String = fraction
        .chars()
        .chain("000000000".chars())
        .take(9)
        .collect();
    let at = text.len() - zone.len();
    let offset = match zone.get(..1)? {
        "Z" | "z" if zone.len() == 1 => 0,
        sign @ ("+" | "-") if zone.len() == 6 && zone.get(3..4) == Some(":") => {
            let minutes = number(at + 1, at + 3)? * 60 + number(at + 4, at + 6)?;
            if sign == "+" { minutes } else { -minutes }
        }
        _ => return None,
    };
    // The days from 1970, with a year that starts in March.
    let year = if month > 2 { year } else { year - 1 };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days =
        year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + of_year
            - 719_468;
    let seconds = days * 86_400 + hour * 3600 + (minute - offset) * 60 + second;
    Some((seconds, fraction.parse().ok()?))
}

impl<'a> Reader<'a> {
    fn new(schema: &'a Schema, document: &'a Json) -> Self {
        Self {
            schema,
            document,
            classes: HashMap::new(),
            links: HashMap::new(),
            wrong: HashMap::new(),
            objects: Vec::new(),
            hidden: 0,
        }
    }

    fn value(
        &mut self,
        shape: &'a Shape,
        value: &'a Json,
        place: &Place,
        above: Option<&str>,
    ) -> Value {
        if let Some(text) = self.wrong.get(&place.shown) {
            let (error, text) = (Problem::Type, text.clone());
            return Form::Error { error, text }.into();
        }
        let Some(mut one) = self.one(shape, value) else {
            return Form::Json {
                value: value.clone(),
            }
            .into();
        };
        let secret = shape.secret || one.secret;
        let (mut value, mut place) = (value, place.clone());
        if one.link.is_none()
            && let Some(text) = value.as_str()
            && text.starts_with('/')
            && self.schema.names.pointer
        {
            // Without a pointer to a value, a text is only a text.
            let is_plain = is_text(one.sort) || one.sort == Type::Any;
            match self.pointed(text, &place, is_plain) {
                Some((found, path)) => {
                    place = Place {
                        shown: path.clone(),
                        path,
                    };
                    value = found;
                    one = self.one(shape, value).unwrap_or(one);
                }
                None if is_plain => {}
                None => {
                    let what = "the pointer leads to no value of the document";
                    return place.error(Problem::NoObject, what);
                }
            }
        }
        let value = self.formed(one, value, &place, above);
        match value {
            Value::Formed(Form::Error { .. } | Form::Nothing) => value,
            value if secret => Form::Secret {
                value: Box::new(value),
            }
            .into(),
            value => value,
        }
    }

    /// The type of a value, which is one of the types of a choice.
    fn one(&self, shape: &'a Shape, value: &Json) -> Option<&'a Shape> {
        if shape.sort == Type::Choice {
            let one = self.schema.chosen(shape.of.shapes(), value)?;
            return self.one(one, value);
        }
        Some(shape)
    }

    fn formed(
        &mut self,
        shape: &'a Shape,
        value: &'a Json,
        place: &Place,
        above: Option<&str>,
    ) -> Value {
        if let Some(link) = &shape.link {
            return self.link(link, value, place);
        }
        let each = shape.of.shapes().first();
        match (shape.sort, value) {
            (Type::Block, Json::Object(map)) if shape.native.is_none() => {
                if self.class(shape, map, place).is_none() {
                    let what = "the word that selects the class is not known";
                    return place.error(Problem::Type, what);
                }
                self.object(shape, map, place, above)
            }
            (Type::List, Json::Array(values)) => {
                let Some(each) = each else {
                    return Form::Json {
                        value: value.clone(),
                    }
                    .into();
                };
                let values = values.iter().enumerate();
                let values = values.map(|(at, value)| {
                    self.value(each, value, &place.below(&at.to_string()), above)
                });
                Value::List(values.collect())
            }
            (Type::Map, Json::Object(map)) => {
                let Some(each) = each else {
                    return Form::Json {
                        value: value.clone(),
                    }
                    .into();
                };
                let entries = map.iter().map(|(name, value)| {
                    let value = self.value(each, value, &place.below(name), above);
                    (name.clone(), value)
                });
                let entries = Entries(entries.collect());
                Form::Map { entries }.into()
            }
            _ => self.scalar(shape, value, place),
        }
    }

    fn scalar(&self, shape: &Shape, value: &Json, place: &Place) -> Value {
        let coerces = self.schema.coerces;
        match (shape.sort, value) {
            (Type::Time, Json::String(text)) => match seconds(text) {
                Some((seconds, nanoseconds)) => Form::Time {
                    text: text.clone(),
                    seconds,
                    nanoseconds,
                }
                .into(),
                None => place.error(Problem::Type, "expected time"),
            },
            // The engine takes an empty text in the place of no address.
            (Type::Address, Json::String(text)) if text.is_empty() => Form::Nothing.into(),
            (Type::Address, Json::String(text)) if let Ok(address) = text.parse::<Address>() => {
                let text = address.to_string();
                Form::Address { text }.into()
            }
            (Type::Integer | Type::Number | Type::Flag, Json::String(text))
                if coerces && coerced(shape.sort, text) =>
            {
                match serde_json::from_str(text) {
                    Ok(Json::Bool(flag)) => Value::Flag(flag),
                    Ok(Json::Number(number)) => Value::Number(number),
                    // A number with a sign or a zero before it, such as `+1`.
                    _ => number(text).map_or_else(|| Value::Text(text.clone()), Value::Number),
                }
            }
            (sort, Json::Number(_) | Json::Bool(_)) if coerces && is_text(sort) => {
                Value::Text(value.to_string())
            }
            (_, Json::String(text)) => Value::Text(text.clone()),
            (_, Json::Bool(flag)) => Value::Flag(*flag),
            (_, Json::Number(number)) => Value::Number(number.clone()),
            (Type::Nothing, Json::Null) => Form::Nothing.into(),
            _ => Form::Json {
                value: value.clone(),
            }
            .into(),
        }
    }

    /// The value that a pointer leads to, from the declaration that has it. A
    /// pointer to an object is a name, so a text does not follow it.
    fn pointed(&self, text: &str, place: &Place, plain: bool) -> Option<(&'a Json, String)> {
        let mut found = None;
        let mut text = text;
        for _ in 0..STEPS {
            let above = |path: &&str| path.rfind('/').map(|at| &place.path[..at]);
            let own = std::iter::successors(Some(place.path.as_str()), above);
            let mut own = own.filter_map(|path| {
                let base = self.document.pointer(path)?;
                (base.get("class")?.as_str()? == "Device").then_some(())?;
                Some((base.pointer(text)?, format!("{path}{text}")))
            });
            let Some((value, path)) = own.next() else {
                break;
            };
            if plain && (value.is_object() || value.is_array()) {
                break;
            }
            found = Some((value, path));
            match value.as_str().filter(|text| text.starts_with('/')) {
                Some(next) => text = next,
                None => return found,
            }
        }
        // A pointer to a pointer that leads to nothing has no value.
        found.filter(|_| plain)
    }

    fn link(&self, facts: &LinkFacts, value: &Json, place: &Place) -> Value {
        let own = match value {
            Json::String(_) | Json::Number(_) => self.links.get(&place.path),
            _ => facts.by.iter().find_map(|by| {
                let path = join(&place.path, by.property()?);
                self.links.get(&path)
            }),
        };
        let Some(link) = own else {
            return place.error(Problem::Type, "the value names no object");
        };
        let to = match &link.target {
            Target::Word => Value::Text(link.name.clone()),
            Target::Device { kinds, .. } => device(&link.name, kinds),
            Target::Missing => {
                place.error(Problem::NoObject, "the document does not have the object")
            }
            Target::Document {
                expected: false, ..
            } => place.error(
                Problem::Type,
                "the object has another class than the link can lead to",
            ),
            Target::Document { path, .. } if self.classes.contains_key(path) => {
                Form::Object { path: path.clone() }.into()
            }
            Target::Document { path, .. } => match self.document.pointer(path) {
                Some(Json::String(text)) => Value::Text(text.clone()),
                Some(Json::Bool(flag)) => Value::Flag(*flag),
                Some(Json::Number(number)) => Value::Number(number.clone()),
                value => Form::Json {
                    value: value.cloned().unwrap_or_default(),
                }
                .into(),
            },
        };
        Form::Link {
            name: link.name.clone(),
            to: Box::new(to),
        }
        .into()
    }

    /// The value that the engine uses for a property that is not there. A
    /// default with a block in it has none, because no document has that block.
    fn default(&self, shape: &'a Shape, value: &'a Json) -> Option<Value> {
        let shape = self.one(shape, value)?;
        if let Some(link) = &shape.link {
            let name = match value {
                Json::Object(map) => map.get("bigip")?.as_str()?,
                value => value.as_str()?,
            };
            let to = if link.words.iter().any(|word| word == name) {
                Value::Text(name.to_owned())
            } else if link.kinds.is_empty() {
                return None;
            } else {
                device(name, &link.kinds)
            };
            let (name, to) = (name.to_owned(), Box::new(to));
            return Some(Form::Link { name, to }.into());
        }
        let each = shape.of.shapes().first();
        match value {
            Json::Array(values) => {
                let values = values.iter().map(|value| self.default(each?, value));
                values.collect::<Option<_>>().map(Value::List)
            }
            Json::Object(map) if map.is_empty() && shape.sort == Type::Map => {
                let entries = Entries::default();
                Some(Form::Map { entries }.into())
            }
            Json::Object(_) | Json::Null => None,
            value => Some(self.scalar(shape, value, &Place::default())),
        }
    }

    /// The ID of the class of a block. A class that only its variants complete
    /// is not the class of a block whose word selects none of them.
    fn class(&self, shape: &Shape, map: &Map<String, Json>, place: &Place) -> Option<String> {
        let id = self.classes.get(&place.path)?;
        let blocks = self.schema.blocks(shape, map);
        let open = blocks.iter().filter_map(|block| block.variants.as_ref());
        let mut open = open.filter(|variants| {
            let word = Schema::word(&blocks, &variants.by, map);
            word.is_none_or(|word| !variants.of.contains_key(word))
        });
        let is_abstract = open.any(|variants| {
            property(&blocks, &variants.by).is_some_and(|by| {
                let mut words = by.words.iter();
                by.closed
                    && !by.words.is_empty()
                    && words.all(|word| variants.of.contains_key(word))
            })
        });
        (!is_abstract).then(|| id.clone())
    }

    fn empty(&mut self, place: &Place, class: Option<String>, parent: Option<&str>) -> usize {
        self.objects.push(Object {
            path: place.path.clone(),
            shown: (place.shown != place.path).then(|| place.shown.clone()),
            native: None,
            class,
            parent: parent.map(str::to_owned),
            values: Entries::default(),
            given: Vec::new(),
            others: Entries::default(),
            unknown: Vec::new(),
            used_by: Vec::new(),
        });
        self.objects.len() - 1
    }

    fn unknown(&mut self, map: &Map<String, Json>, place: &Place, above: Option<&str>) -> Value {
        let at = self.empty(place, None, above);
        self.objects[at].unknown = map.keys().cloned().collect();
        let path = place.path.clone();
        Form::Object { path }.into()
    }

    fn object(
        &mut self,
        shape: &'a Shape,
        map: &'a Map<String, Json>,
        place: &Place,
        above: Option<&str>,
    ) -> Value {
        let class = self.class(shape, map, place);
        let at = self.empty(place, class, above);
        let schema = self.schema;
        let blocks = schema.blocks(shape, map);
        let own = Some(place.path.as_str());
        let mut names: BTreeMap<&'a str, Option<&'a str>> = BTreeMap::new();
        for block in &blocks {
            for name in block.properties.keys() {
                names.entry(name).or_default();
            }
            for (name, old) in &block.aliases {
                names.insert(name, Some(old));
            }
        }
        let (mut values, mut given) = (Vec::new(), Vec::new());
        for (name, old) in &names {
            let Some(shape) = property(&blocks, name) else {
                continue;
            };
            let used = match old {
                Some(old) if !map.contains_key(*name) => old,
                _ => name,
            };
            let value = match (map.get(*used), &shape.default) {
                (Some(value), _) => {
                    given.push((*name).to_owned());
                    let place = place.below(used);
                    if let (Some(_), Json::Object(value)) = (&shape.link, value) {
                        for (inner, shape) in &shape.properties {
                            let own = match (value.get(inner), &shape.default) {
                                (Some(own), _) => {
                                    Some(self.value(shape, own, &place.below(inner), None))
                                }
                                (None, Some(default)) => self.default(shape, default),
                                (None, None) => None,
                            };
                            values.extend(own.map(|own| (beside(name, inner), own)));
                        }
                    }
                    Some(self.value(shape, value, &place, own))
                }
                (None, Some(default)) => self.default(shape, default),
                (None, None) => {
                    let mut required = blocks.iter().flat_map(|block| &block.required);
                    let is_required = required.any(|one| one == name);
                    is_required
                        .then(|| place.error(Problem::Missing, &format!("{name} is missing")))
                }
            };
            values.extend(value.map(|value| ((*name).to_owned(), value)));
        }
        let shape = blocks.iter().find_map(|block| block.others.as_deref());
        let (mut others, mut unknown) = (Vec::new(), Vec::new());
        for (name, value) in map {
            if names.contains_key(name.as_str()) || names.values().any(|old| *old == Some(name)) {
                continue;
            }
            let value = match (shape, value) {
                (Some(shape), Json::Object(map))
                    if shape.sort == Type::Block && shape.link.is_none() =>
                {
                    let class = self.schema.class_of(shape, map);
                    let class = class.and_then(|name| self.schema.classes.get(name));
                    let is_hidden = class.is_some_and(|class| class.secret_name);
                    let below = if is_hidden {
                        place.hidden(name)
                    } else {
                        place.below(name)
                    };
                    let next = self.objects.len();
                    let value = if self.class(shape, map, &below).is_some() {
                        self.object(shape, map, &below, own)
                    } else {
                        self.unknown(map, &below, own)
                    };
                    if is_hidden {
                        self.hidden += 1;
                        let name = format!("hidden-{}", self.hidden);
                        self.objects[next].native = Some(join(&place.path, &name));
                    }
                    value
                }
                (Some(shape), value) if shape.sort != Type::Block => {
                    self.value(shape, value, &place.below(name), own)
                }
                _ => {
                    unknown.push(name.clone());
                    continue;
                }
            };
            others.push((name.clone(), value));
        }
        let object = &mut self.objects[at];
        object.values = Entries(values);
        object.given = given;
        object.others = Entries(others);
        object.unknown = unknown;
        let path = place.path.clone();
        Form::Object { path }.into()
    }
}

fn number(text: &str) -> Option<Number> {
    let whole = text.parse::<i64>().ok().map(Number::from);
    whole.or_else(|| Number::from_f64(text.parse().ok()?))
}

#[cfg(test)]
mod tests;
