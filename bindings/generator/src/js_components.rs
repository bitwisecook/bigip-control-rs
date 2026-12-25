// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The types of the components of a workload document, for each kind that a
//! document can write. The names are those of the document. Only the compiler of
//! TypeScript reads these files.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::{Path, PathBuf},
};

use bigip_application::native::{
    BridgeFacts, ComponentFacts, EntryName, TableFacts, WordFacts, component, rule_words,
};
use bigip_control_generator::{Access, Interface, Kind, Language, Module};
use bigip_object::{Field, Form, Item, Kind as KindPath, Schema};

use crate::{
    Files,
    js::{HEADER, capital, comment, quote},
};

const JS: Language = Language::JavaScript;
const FOLDER: &str = "_components";
const RULES: &str = "ltm/policy/rules";

pub(crate) fn files(interface: &Interface) -> Files {
    let schema = bigip_adaptor::schema();
    let mut files = Files::new();
    let mut names = Vec::new();
    for module in &interface.modules {
        let mut types = Types {
            interface,
            module,
            schema,
            imports: BTreeSet::new(),
            unions: BTreeMap::new(),
            body: String::new(),
        };
        if let Some(text) = types.file() {
            let name = module.name(JS);
            files.insert(Path::new(FOLDER).join(format!("{name}.d.mts")), text);
            names.push(name);
        }
    }
    files.insert(PathBuf::from(FOLDER).join("index.d.mts"), index(&names));
    files
}

fn index(modules: &[String]) -> String {
    let mut out = String::from(HEADER);
    out.push_str("import type { Scope } from \"../../workload/_values.mjs\";\n");
    for name in modules {
        let _ = writeln!(out, "import type * as ${name} from \"./{name}.mjs\";");
    }
    out.push_str(
        "\n/** What a component of each kind can state. A document can only borrow an object of another kind. */\n\
         export interface Components<S extends Scope> extends\n",
    );
    let parents: Vec<_> = modules
        .iter()
        .map(|name| format!("  ${name}.Components<S>"))
        .collect();
    let _ = writeln!(out, "{} {{}}", parents.join(",\n"));
    out
}

struct Types<'i> {
    interface: &'i Interface,
    module: &'i Module,
    schema: &'i Schema,
    /// The modules of the types that this one names.
    imports: BTreeSet<String>,
    /// Each set of words or kinds that has a name of its own.
    unions: BTreeMap<String, String>,
    body: String,
}

fn union(words: impl IntoIterator<Item = String>) -> String {
    let words: Vec<_> = words.into_iter().collect();
    if words.is_empty() {
        "never".into()
    } else {
        words.join(" | ")
    }
}

fn words(field: &Field) -> Vec<String> {
    field.keywords.iter().map(|word| quote(word)).collect()
}

/// The kinds that a link can lead to. A family has the pattern of its names.
fn kinds<'k>(kinds: impl IntoIterator<Item = &'k KindPath>) -> String {
    let one = |kind: &KindPath| match kind.path().strip_suffix('*') {
        Some(family) => format!("`{family}${{string}}`"),
        None => quote(&kind.path()),
    };
    union(kinds.into_iter().map(one))
}

/// A text that can be one of the known words.
fn text(field: &Field) -> String {
    match words(field) {
        known if known.is_empty() => "string".into(),
        known if field.closed => union(known),
        known => format!("$.Word<{}>", union(known)),
    }
}

/// The type of a value without a reference.
fn scalar(field: &Field) -> String {
    let or_words = |form: &str| union([form.to_owned()].into_iter().chain(words(field)));
    match &field.form {
        Form::Integer => or_words("number"),
        // Also a text such as `2026-12-24T21:42:12Z`.
        Form::Time => "number | string".into(),
        Form::Flag => or_words("boolean"),
        Form::List(Item::Integer) => "readonly number[]".into(),
        Form::List(_) => match text(field) {
            words if words.contains(" | ") && !words.starts_with('$') => {
                format!("readonly ({words})[]")
            }
            words => format!("readonly {words}[]"),
        },
        Form::Link(_) | Form::Links(_) | Form::Monitors(_) | Form::Parts(_) => union(words(field)),
        Form::Text | Form::Network | Form::Target | Form::Address | Form::Endpoint(_) => {
            text(field)
        }
        // `component` leaves out a nested block, because no change of one is possible yet.
        Form::Block(_) | Form::Blocks(_) => "never".into(),
    }
}

impl Types<'_> {
    fn file(&mut self) -> Option<String> {
        let mut table = String::new();
        for kind in self
            .module
            .kinds
            .iter()
            .filter(|kind| kind.part_of.is_none())
        {
            let path = KindPath::new(&kind.id);
            let Some(facts) = component(self.schema, &path) else {
                continue;
            };
            let has_fields = !facts.fields.is_empty() || !facts.tables.is_empty() || facts.code;
            if !has_fields && kind.access != Access::Manage {
                continue;
            }
            self.component(&mut table, kind, &facts);
        }
        if table.is_empty() {
            return None;
        }
        let name = &self.module.name;
        let mut out = String::from(HEADER);
        out.push_str(&comment(&format!(
            "The fields and the links of the components of the module `{name}` in a workload document."
        )));
        out.push_str("\nimport type * as $ from \"../../workload/_values.mjs\";\n");
        for import in &self.imports {
            let _ = writeln!(out, "import type * as ${import} from \"./{import}.mjs\";");
        }
        for (name, members) in &self.unions {
            let _ = write!(out, "\ntype {name} = {members};\n");
        }
        out.push_str(&self.body);
        let _ = write!(
            out,
            "\n/** What a component of each kind of the module can state. */\n\
             export interface Components<S extends $.Scope> {{\n{table}}}\n"
        );
        Some(out)
    }

    /// The type of a part, which can be in the file of another module.
    fn part(&mut self, path: &KindPath) -> String {
        let id = path.path();
        let kind = self
            .interface
            .kind(&id)
            .unwrap_or_else(|| panic!("{id} has no class"));
        let name = format!("{}Entry", kind.class(JS));
        if kind.module == self.module.name {
            return name;
        }
        let module = bigip_control_generator::module_name(JS, &kind.module);
        self.imports.insert(module.clone());
        format!("${module}.{name}")
    }

    /// The kinds of a link. A long list has a name.
    fn target(&mut self, owner: &str, field: &Field) -> String {
        let targets = field.form.targets();
        let list = kinds(targets);
        if targets.len() <= 3 {
            return list;
        }
        if let Some((name, _)) = self.unions.iter().find(|(_, members)| **members == list) {
            return name.clone();
        }
        let name = format!(
            "{owner}{}Kind",
            capital(&bigip_control_generator::field_name(JS, &field.name))
        );
        self.unions.insert(name.clone(), list);
        name
    }

    fn value(&mut self, kind: &Kind, field: &Field) -> String {
        if bigip_call::secret::is_secret(&kind.id, &field.name) {
            return "$.Secret".into();
        }
        let owner = kind.class(JS);
        let mut link = |form: &str| {
            let target = self.target(&owner, field);
            match words(field) {
                words if words.is_empty() => format!("$.{form}<S, {target}>"),
                words => format!("$.{form}<S, {target}, {}>", union(words)),
            }
        };
        match &field.form {
            Form::Links(kinds)
                if kinds
                    .iter()
                    .any(|kind| kind.path() == "ltm/snat-translation") =>
            {
                link("Addresses")
            }
            Form::Link(_) => link("Link"),
            Form::Links(kinds) | Form::Monitors(kinds) => {
                // A path tells the kind of an object only if there is one.
                match kinds.as_slice() {
                    [kind] if !kind.path().ends_with('*') => link("Links"),
                    _ => link("Refs"),
                }
            }
            _ => format!("$.Value<S, {}>", scalar(field)),
        }
    }

    fn doc(&self, kind: &str, field: &str) -> String {
        let kind = self.interface.kind(kind);
        let field = kind.and_then(|kind| kind.fields.iter().find(|one| *one.id == *field));
        field.map_or_else(String::new, |field| comment(&field.doc()))
    }

    fn component(&mut self, table: &mut String, kind: &Kind, facts: &ComponentFacts<'_>) {
        let class = kind.class(JS);
        let mut spec = String::new();
        for field in &facts.fields {
            let value = self.value(kind, field);
            let doc = self.doc(&kind.id, &field.name);
            let _ = writeln!(spec, "{doc}readonly {}?: {value};", quote(&field.name));
        }
        if facts.code {
            spec.push_str(
                "/** The source of the iRule. Give it here or in `document`. */\nreadonly \"code\"?: string;\n",
            );
        }
        for entries in &facts.tables {
            let value = self.entries(entries);
            let doc = self.doc(&kind.id, entries.name);
            let _ = writeln!(spec, "{doc}readonly {}?: {value};", quote(entries.name));
        }
        if !facts.tables.is_empty() {
            spec.push_str(
                "/** The entries that the document does not list stay. */\nreadonly \"unlisted\"?: \"preserve\";\n",
            );
        }
        let id = &kind.id;
        let _ = write!(
            self.body,
            "\n/** The fields of a component of the kind `{id}`. */\n\
             export type {class}Spec<S extends $.Scope = $.Scope> = {{\n{spec}}};\n"
        );
        let mut uses = String::new();
        for slot in &facts.slots {
            let target = self.target(&class, slot);
            let form = match slot.form {
                Form::Link(_) => "NameOf",
                _ => "Names",
            };
            let _ = writeln!(
                uses,
                "readonly {}?: $.{form}<S, {target}>;",
                quote(&slot.name)
            );
        }
        let mut members = format!("spec: {class}Spec<S>;");
        if !uses.is_empty() {
            let _ = write!(
                self.body,
                "\n/** The components that a component of the kind `{id}` uses. */\n\
                 export type {class}Uses<S extends $.Scope = $.Scope> = {{\n{uses}}};\n"
            );
            let _ = write!(members, " uses: {class}Uses<S>;");
        }
        if facts.code {
            members.push_str(" document: \"irule\";");
        }
        if let Some(bridge) = &facts.bridge {
            let bridge = self.bridge(bridge);
            let _ = write!(members, " bridge: {bridge};");
        }
        let _ = writeln!(table, "  {}: {{ {members} }};", quote(id));
    }

    fn bridge(&mut self, bridge: &BridgeFacts) -> String {
        let ends = format!("S, {}, {}", kinds([&bridge.to]), kinds([&bridge.through]));
        let entry = self.part(&bridge.through);
        match &bridge.member {
            Some(member) => format!("$.ServerBridge<{ends}, {entry}, {}>", self.part(member)),
            None => format!("$.RuleBridge<{ends}, {entry}<S>>"),
        }
    }

    /// The type of a map of entries, and the type of one entry.
    fn entries(&mut self, table: &TableFacts<'_>) -> String {
        if table.name == "records" {
            return "$.Records".into();
        }
        let name = self.part(&table.kind);
        let id = table.kind.path();
        let mut fields = String::new();
        for field in &table.fields {
            // An entry takes no reference, so a link has only its words.
            let value = match (&*id, &*field.name) {
                (RULES, "conditions" | "actions") => {
                    let one = self.rule_items(&field.name);
                    format!("readonly {one}<S>[]")
                }
                (RULES, "ordinal") => {
                    let doc =
                        "/** The place of the rule. Each rule needs one that no other rule has. */";
                    let _ = writeln!(fields, "{doc}\nreadonly \"ordinal\": number;");
                    continue;
                }
                ("gtm/server/devices", "addresses") => "string | readonly string[]".into(),
                (kind, name) if bigip_call::secret::is_secret(kind, name) => continue,
                _ => match (scalar(field), &field.form) {
                    (value, _) if value == "never" => continue,
                    (_, Form::List(_)) => "string | null".into(),
                    (value, _) => format!("{value} | null"),
                },
            };
            let doc = self.doc(&id, &field.name);
            let _ = writeln!(fields, "{doc}readonly {}?: {value};", quote(&field.name));
        }
        let is_rule = id == RULES;
        let scope = if is_rule {
            "<S extends $.Scope = $.Scope>"
        } else {
            ""
        };
        let head = format!("\n/** One entry of `{}`. */\n", table.name);
        let _ = if fields.is_empty() {
            writeln!(
                self.body,
                "{head}export type {name} = Readonly<Record<string, never>>;"
            )
        } else {
            write!(
                self.body,
                "{head}export type {name}{scope} = {{\n{fields}}};\n"
            )
        };
        let key = match table.entry {
            EntryName::Text => "string",
            EntryName::Path => "$.Path",
            EntryName::Pair => "`/${string}:${string}`",
        };
        if is_rule {
            format!("{{ readonly [name: {key}]: {name}<S> }}")
        } else {
            format!("{{ readonly [name: {key}]: {name} | null }}")
        }
    }

    /// The type of a condition or an action: one line in the words of tmsh, or a
    /// map from its type to its other words.
    fn rule_items(&mut self, field: &str) -> String {
        let name = format!("Rule{}", capital(field.trim_end_matches('s')));
        let words = rule_words(self.schema, field);
        let mut out = String::new();
        for (word, facts) in &words {
            let value = match facts {
                WordFacts::Alone => "true".into(),
                WordFacts::Value => "string | number".into(),
                WordFacts::Number => "number".into(),
                WordFacts::Values => "string | number | readonly (string | number)[]".into(),
                WordFacts::Object(list) => {
                    let list: Vec<_> = list.iter().map(|kind| KindPath::new(kind)).collect();
                    format!("$.Ref<S, {}> | $.Path", kinds(&list))
                }
            };
            let _ = writeln!(out, "readonly {}?: {value};", quote(word));
        }
        let types = words.iter().filter(|(_, facts)| *facts == WordFacts::Alone);
        let types = union(types.map(|(word, _)| quote(word)));
        let one = &field[..field.len() - 1];
        let _ = write!(
            self.body,
            "\n/** The words of a {one} of a rule. */\n\
             export type {name}Words<S extends $.Scope = $.Scope> = {{\n{out}}};\n\
             \n/** One {one} of a rule: a line in the words of tmsh, or a map from its type to its other words. */\n\
             export type {name}<S extends $.Scope = $.Scope> =\n  \
             string | {{ readonly [Type in {types}]?: {name}Words<S> | null }};\n"
        );
        name
    }
}
