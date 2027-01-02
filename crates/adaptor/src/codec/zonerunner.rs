// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! `ZoneRunner`: the views, zones and records of the DNS module, and the
//! options of its name server, through the shell of the tmsh driver
//! (layers.md "`ZoneRunner` through the tmsh driver").
//!
//! - **Read.** The configuration file of the name server gives the options,
//!   the views with the address of each, and the zones. A transfer of each
//!   zone from the address of its view gives its records.
//! - **Records.** One dynamic update for each zone and view, sent from the
//!   address of the view. Its prerequisites are the fence: each changed set
//!   must still have the records that the preview read.
//! - **Views, zones and options.** The daemon stops, the zone files of new
//!   zones and the new configuration file are written and checked, the file
//!   replaces the old one only if the old one has the digest that the change
//!   read, the name server reads it again, and the daemon starts.
//!
//! A `ZoneRunner` change is a unit of its own, never in a REST or tmsh
//! transaction.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use bigip_call::{Call, Class, Delivery, Problem, RetryClass};
use bigip_object::{FieldState, Input, Kind, ObjectRef, Observation, Presence, Value};
use bigip_planner::{Change, Operation};
use bigip_transport::{ShellCarrier, ShellReply, ShellRequest};
use sha2::{Digest, Sha256};

use crate::port::{ChangeSet, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit};
use crate::{Batch, Native, ReadPlan};

/// The route of a dynamic update of the records of one zone and view.
pub const UPDATE_ROUTE: &str = "route:zonerunner-update:1";
/// The route of an edit of the configuration file of the name server.
pub const CONFIG_ROUTE: &str = "route:zonerunner-config:1";

/// The configuration file of the name server, outside its root folder.
const CONF: &str = "/var/named/config/named.conf";
/// The same file, inside the root folder of the name server.
const CONF_ROOTED: &str = "/config/named.conf";
/// The folder of the zone files.
const ZONES: &str = "/var/named/config/namedb";
/// The address of the name server on the device.
const SERVER: &str = "127.0.0.1";
/// The first words of the access list that the daemon gives each view.
const ACL: &str = "zrd-acl-";
/// The first words of a line that marks the file of an attempt.
const MARK: &str = "# bigip-control attempt ";

/// The records that the name server makes: state, not input.
const MADE: &[&str] = &["SOA", "RRSIG", "NSEC", "NSEC3", "NSEC3PARAM", "TYPE65534"];

/// True for a kind of the `ZoneRunner` part.
#[must_use]
pub fn is_zonerunner(kind: &Kind) -> bool {
    kind.as_str().starts_with("zonerunner ")
}

/// The problem of a source that has nothing of `ZoneRunner`.
pub(crate) fn unreached(kind: &Kind) -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.zonerunner.driver",
        format!("only a tmsh driver of the device gives {}", kind.path()),
    )
}

/// True for a unit of `ZoneRunner`.
#[must_use]
pub fn owns(unit: &Unit) -> bool {
    matches!(unit.route.as_str(), UPDATE_ROUTE | CONFIG_ROUTE)
}

/// Runs one command line in the shell of the device.
pub trait Shell: Send + Sync {
    /// Runs the command, with its input. A read is sent again after a
    /// delivery that failed; a change never.
    ///
    /// # Errors
    /// The problem of the delivery.
    fn sh(
        &self,
        call: &Call,
        command: &str,
        input: Option<&str>,
        class: RetryClass,
    ) -> Result<ShellReply, Problem>;
}

/// A shell through any `ShellCarrier`, such as SSH with a bash login.
pub struct Carried(pub std::sync::Arc<dyn ShellCarrier>);

impl std::fmt::Debug for Carried {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Carried")
    }
}

impl Shell for Carried {
    fn sh(
        &self,
        call: &Call,
        command: &str,
        input: Option<&str>,
        class: RetryClass,
    ) -> Result<ShellReply, Problem> {
        // A command with input is one group, so that each part of it reads
        // the same input.
        let mut request = ShellRequest::new(command);
        if let Some(input) = input {
            request =
                ShellRequest::new(format!("{{ {command}; }}")).input(input.as_bytes().to_vec());
        }
        // A read goes again after a failed delivery, three times at most. A
        // change goes again only when it was not sent.
        let mut tries = 3;
        loop {
            tries -= 1;
            match self.0.run(call, &request).and_then(ShellReply::finished) {
                Err(problem)
                    if tries > 0
                        && (class == RetryClass::Read || problem.delivery == Delivery::NotSent) => {
                }
                other => return other,
            }
        }
    }
}

/// A shell command that puts its input on its standard input, from text in
/// the command line: for a carrier that has no standard input, such as
/// `run util bash -c` through tmsh.
#[must_use]
pub fn inline(command: &str, input: Option<&str>) -> String {
    match input {
        None => command.to_owned(),
        Some(input) => {
            use base64::Engine as _;
            let encoded = base64::engine::general_purpose::STANDARD.encode(input);
            format!("printf %s '{encoded}' | base64 -d | {{ {command}; }}")
        }
    }
}

fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn digest(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn problem(class: Class, code: &str, message: impl Into<String>) -> Problem {
    Problem::new(class, code, message)
}

/// The failure of a command that the shell answered.
fn failed(class: Class, code: &str, what: &str, reply: &ShellReply) -> Problem {
    let mut detail = text(&reply.stderr);
    if detail.trim().is_empty() {
        detail = text(&reply.stdout);
    }
    problem(class, code, format!("{what} failed: {}", detail.trim()))
}

// The configuration file of the name server: statements of words and
// blocks, each ending with `;`.

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Word(String),
    Block(Vec<Stmt>),
}

type Stmt = Vec<Item>;

fn tokens(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c == '#' || (c == '/' && next == Some('/')) {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else if matches!(c, '{' | '}' | ';') {
            out.push(c.to_string());
            i += 1;
        } else if c == '"' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            out.push(chars[start..i.min(chars.len())].iter().collect());
        } else {
            let start = i;
            while i < chars.len()
                && !chars[i].is_whitespace()
                && !matches!(chars[i], '{' | '}' | ';' | '"' | '#')
            {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
        }
    }
    out
}

fn parse(text: &str) -> Result<Vec<Stmt>, Problem> {
    fn block(tokens: &mut std::vec::IntoIter<String>, closing: bool) -> Result<Vec<Stmt>, Problem> {
        let mut out = Vec::new();
        let mut current: Stmt = Vec::new();
        while let Some(token) = tokens.next() {
            match token.as_str() {
                "{" => current.push(Item::Block(block(tokens, true)?)),
                "}" if closing => {
                    if !current.is_empty() {
                        out.push(current);
                    }
                    return Ok(out);
                }
                ";" => {
                    if !current.is_empty() {
                        out.push(std::mem::take(&mut current));
                    }
                }
                "}" => break,
                _ => current.push(Item::Word(token)),
            }
        }
        if closing || !current.is_empty() {
            return Err(problem(
                Class::Invalid,
                "bigip.zonerunner.config",
                "the configuration file of the name server does not parse",
            ));
        }
        Ok(out)
    }
    block(&mut tokens(text).into_iter(), false)
}

fn render(stmts: &[Stmt]) -> String {
    fn one(stmts: &[Stmt], depth: usize, out: &mut String) {
        for stmt in stmts {
            out.push_str(&"    ".repeat(depth));
            let mut first = true;
            for item in stmt {
                if !first {
                    out.push(' ');
                }
                first = false;
                match item {
                    Item::Word(word) => out.push_str(word),
                    Item::Block(inner) => {
                        out.push_str("{\n");
                        one(inner, depth + 1, out);
                        out.push_str(&"    ".repeat(depth));
                        out.push('}');
                    }
                }
            }
            out.push_str(";\n");
            if depth == 0 {
                out.push('\n');
            }
        }
    }
    let mut out = String::new();
    one(stmts, 0, &mut out);
    out
}

fn unquote(word: &str) -> &str {
    word.strip_prefix('"')
        .and_then(|w| w.strip_suffix('"'))
        .unwrap_or(word)
}

fn word(text: &str) -> Item {
    Item::Word(text.to_owned())
}

fn quoted(text: &str) -> Item {
    Item::Word(format!("\"{text}\""))
}

fn words(stmt: &Stmt) -> impl Iterator<Item = &str> {
    stmt.iter().filter_map(|item| match item {
        Item::Word(word) => Some(word.as_str()),
        Item::Block(_) => None,
    })
}

fn head(stmt: &Stmt) -> Option<&str> {
    words(stmt).next()
}

fn block_of(stmt: &Stmt) -> Option<&Vec<Stmt>> {
    stmt.iter().find_map(|item| match item {
        Item::Block(inner) => Some(inner),
        Item::Word(_) => None,
    })
}

fn block_of_mut(stmt: &mut Stmt) -> Option<&mut Vec<Stmt>> {
    stmt.iter_mut().find_map(|item| match item {
        Item::Block(inner) => Some(inner),
        Item::Word(_) => None,
    })
}

/// The name of a named statement, such as `view "external" { ... }`.
fn named(stmt: &Stmt, keyword: &str) -> Option<String> {
    let mut all = words(stmt);
    (all.next() == Some(keyword))
        .then(|| all.next().map(|name| unquote(name).to_owned()))
        .flatten()
}

/// The entries of a list statement, such as `match-clients { a; any; }`.
fn entries(block: &[Stmt], keyword: &str) -> Option<Vec<String>> {
    block
        .iter()
        .find(|stmt| head(stmt) == Some(keyword))
        .and_then(block_of)
        .map(|inner| {
            inner
                .iter()
                .map(|entry| {
                    entry
                        .iter()
                        .map(|item| match item {
                            Item::Word(word) => unquote(word).to_owned(),
                            Item::Block(_) => String::new(),
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect()
        })
}

/// One value of a statement, such as `recursion no;`.
fn setting(block: &[Stmt], keyword: &str) -> Option<String> {
    block
        .iter()
        .find(|stmt| head(stmt) == Some(keyword) && block_of(stmt).is_none())
        .map(|stmt| {
            words(stmt)
                .skip(1)
                .map(unquote)
                .collect::<Vec<_>>()
                .join(" ")
        })
}

/// Sets one value of a statement, or removes it when `value` is `None`.
fn set_setting(block: &mut Vec<Stmt>, keyword: &str, value: Option<Vec<Item>>) {
    let at = block.iter().position(|stmt| head(stmt) == Some(keyword));
    match (at, value) {
        (Some(at), Some(value)) => {
            block[at] = std::iter::once(word(keyword)).chain(value).collect();
        }
        (None, Some(value)) => block.push(std::iter::once(word(keyword)).chain(value).collect()),
        (Some(at), None) => {
            block.remove(at);
        }
        (None, None) => {}
    }
}

fn list_items(text: &str) -> Vec<Stmt> {
    text.split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            entry
                .split_whitespace()
                .map(|w| {
                    if w.starts_with(ACL) {
                        quoted(w)
                    } else {
                        word(w)
                    }
                })
                .collect()
        })
        .collect()
}

/// The configuration of the name server, as one read gave it.
#[derive(Clone, Debug)]
struct Conf {
    stmts: Vec<Stmt>,
    digest: String,
}

/// One view, as the configuration gives it.
#[derive(Clone, Debug)]
struct ViewEntry {
    name: String,
    address: Option<String>,
    clients: Vec<String>,
    zones: Vec<ZoneEntry>,
}

#[derive(Clone, Debug)]
struct ZoneEntry {
    name: String,
    kind: String,
    file: Option<String>,
    allow_update: Option<Vec<String>>,
}

impl Conf {
    fn read(text: &str) -> Result<Self, Problem> {
        Ok(Self {
            stmts: parse(text)?,
            digest: digest(text),
        })
    }

    /// The file as the device gives it: the digest that the device computes
    /// on the first line, then the text. A carrier can change the spaces at
    /// the end of a line, so the digest comes from the device.
    fn read_device(output: &str) -> Result<Self, Problem> {
        let (first, text) = output.split_once('\n').unwrap_or((output, ""));
        let mut conf = Self::read(text)?;
        first.trim().clone_into(&mut conf.digest);
        if conf.digest.len() != 64 {
            return Err(problem(
                Class::Unavailable,
                "bigip.zonerunner.read",
                "the digest of the configuration file is missing",
            ));
        }
        Ok(conf)
    }

    fn acls(&self) -> BTreeMap<String, String> {
        self.stmts
            .iter()
            .filter_map(|stmt| {
                let name = named(stmt, "acl")?;
                let first = block_of(stmt)?.first().and_then(head)?;
                Some((name, unquote(first).to_owned()))
            })
            .collect()
    }

    fn options(&self) -> Option<&Vec<Stmt>> {
        self.stmts
            .iter()
            .find(|stmt| head(stmt) == Some("options"))
            .and_then(block_of)
    }

    fn views(&self) -> Vec<ViewEntry> {
        let acls = self.acls();
        self.stmts
            .iter()
            .filter_map(|stmt| {
                let name = named(stmt, "view")?;
                let block = block_of(stmt)?;
                let clients = entries(block, "match-clients").unwrap_or_default();
                let own = clients.iter().find(|c| c.starts_with(ACL));
                let address = own.and_then(|acl| acls.get(acl)).cloned();
                let zones = block
                    .iter()
                    .filter_map(|zone| {
                        let name = named(zone, "zone")?;
                        let inner = block_of(zone)?;
                        Some(ZoneEntry {
                            name,
                            kind: setting(inner, "type").unwrap_or_else(|| "master".into()),
                            file: setting(inner, "file"),
                            allow_update: entries(inner, "allow-update"),
                        })
                    })
                    .collect();
                Some(ViewEntry {
                    name,
                    address,
                    clients: clients
                        .into_iter()
                        .filter(|c| !c.starts_with(ACL))
                        .collect(),
                    zones,
                })
            })
            .collect()
    }

    fn view(&self, name: &str) -> Option<ViewEntry> {
        self.views().into_iter().find(|v| v.name == name)
    }

    fn view_stmt_mut(&mut self, name: &str) -> Option<&mut Stmt> {
        self.stmts
            .iter_mut()
            .find(|stmt| named(stmt, "view").as_deref() == Some(name))
    }
}

// The names of the objects.

/// The parts of a `ZoneRunner` name, after `/Common/`.
fn parts(key: &ObjectRef) -> Vec<&str> {
    let name = key.name.as_deref().unwrap_or_default();
    let name = name.strip_prefix("/Common/").unwrap_or(name);
    // An owner name ends with a dot, and the type follows it.
    let mut out = Vec::new();
    let mut rest = name;
    while let Some(at) = rest.find('/') {
        out.push(&rest[..at]);
        rest = &rest[at + 1..];
    }
    out.push(rest);
    out
}

fn options_ref() -> ObjectRef {
    ObjectRef::new(Kind::new("zonerunner/options"), "/Common/options")
}

fn view_ref(view: &str) -> ObjectRef {
    ObjectRef::new(Kind::new("zonerunner/view"), &format!("/Common/{view}"))
}

fn zone_ref(view: &str, zone: &str) -> ObjectRef {
    ObjectRef::new(
        Kind::new("zonerunner/zone"),
        &format!("/Common/{view}/{zone}"),
    )
}

fn record_ref(view: &str, zone: &str, owner: &str, kind: &str) -> ObjectRef {
    ObjectRef::new(
        Kind::new("zonerunner/record"),
        &format!("/Common/{view}/{zone}/{owner}/{kind}"),
    )
}

fn kind_of(key: &ObjectRef) -> &str {
    key.kind
        .as_str()
        .strip_prefix("zonerunner ")
        .unwrap_or_default()
}

/// The view and zone of a zone or a record set.
fn zone_of(key: &ObjectRef) -> Option<(String, String)> {
    let p = parts(key);
    match kind_of(key) {
        "zone" | "record" if p.len() >= 2 => Some((p[0].to_owned(), p[1].to_owned())),
        _ => None,
    }
}

// The records of a zone.

/// One record set: its TTL and the data of each record, sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RecordSet {
    ttl: i64,
    data: Vec<String>,
}

/// The record sets of one zone, by owner name and type.
type Sets = BTreeMap<(String, String), RecordSet>;

/// The records of a zone, by owner name and type, from the answer of a
/// zone transfer.
fn records(answer: &str) -> BTreeMap<(String, String), RecordSet> {
    let mut out: BTreeMap<(String, String), RecordSet> = BTreeMap::new();
    for line in answer.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let mut rest = line;
        let mut fields = Vec::new();
        for _ in 0..4 {
            rest = rest.trim_start();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            fields.push(&rest[..end]);
            rest = &rest[end..];
        }
        let [owner, ttl, _class, kind] = fields[..] else {
            continue;
        };
        let set = out.entry((owner.to_owned(), kind.to_owned())).or_default();
        set.ttl = ttl.parse().unwrap_or_default();
        set.data.push(rest.trim().to_owned());
    }
    for set in out.values_mut() {
        set.data.sort();
        set.data.dedup();
    }
    out
}

/// The SOA record of a zone without its serial, and its name servers.
fn apex(
    zone: &str,
    sets: &BTreeMap<(String, String), RecordSet>,
) -> (Option<String>, Option<String>) {
    let soa = sets
        .get(&(zone.to_owned(), "SOA".to_owned()))
        .and_then(|set| set.data.first())
        .map(|data| {
            data.split_whitespace()
                .enumerate()
                .filter(|(i, _)| *i != 2)
                .map(|(_, w)| w)
                .collect::<Vec<_>>()
                .join(" ")
        });
    let servers = sets
        .get(&(zone.to_owned(), "NS".to_owned()))
        .map(|set| set.data.join(" "));
    (soa, servers)
}

/// The `ZoneRunner` codec over one shell.
pub struct ZoneRunner<'s> {
    shell: &'s dyn Shell,
}

impl std::fmt::Debug for ZoneRunner<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ZoneRunner")
    }
}

impl<'s> ZoneRunner<'s> {
    /// The codec over the shell.
    #[must_use]
    pub fn new(shell: &'s dyn Shell) -> Self {
        Self { shell }
    }

    fn read_conf(&self, call: &Call) -> Result<Option<Conf>, Problem> {
        let reply = self.shell.sh(
            call,
            &format!(
                "if [ -e {CONF} ]; then sha256sum < {CONF} | cut -c1-64; cat {CONF}; else echo __bigip_none__; fi"
            ),
            None,
            RetryClass::Read,
        )?;
        let text = text(&reply.stdout);
        if text.trim() == "__bigip_none__" {
            return Ok(None);
        }
        Conf::read_device(&text).map(Some)
    }

    /// The records of each zone, from a transfer from the address of its
    /// view, in one command.
    fn transfers(
        &self,
        call: &Call,
        zones: &[(String, String, String)],
    ) -> Result<BTreeMap<(String, String), Sets>, Problem> {
        let mut out = BTreeMap::new();
        if zones.is_empty() {
            return Ok(out);
        }
        let mut script = String::new();
        for (view, zone, address) in zones {
            let _ = write!(
                script,
                "echo {}; dig +noall +answer +onesoa -b {address} @{SERVER} {} axfr; ",
                quote(&format!("@@@ {view} {zone}")),
                quote(zone)
            );
        }
        let reply = self.shell.sh(call, &script, None, RetryClass::Read)?;
        let output = text(&reply.stdout);
        let mut current: Option<(String, String)> = None;
        let mut answer = String::new();
        let mut flush = |current: &Option<(String, String)>, answer: &mut String| {
            // An empty answer is a failed transfer: a zone has its SOA.
            if let Some(key) = current.as_ref().filter(|_| !answer.trim().is_empty()) {
                out.insert(key.clone(), records(answer));
            }
            answer.clear();
        };
        for line in output.lines() {
            if let Some(rest) = line.strip_prefix("@@@ ") {
                flush(&current, &mut answer);
                let (view, zone) = rest.split_once(' ').unwrap_or((rest, ""));
                current = Some((view.to_owned(), zone.to_owned()));
            } else if line.contains("Transfer failed") {
                // A zone that the name server did not load gives no
                // records: its sets are unknown, not absent.
                answer.clear();
                current = None;
            } else {
                answer.push_str(line);
                answer.push('\n');
            }
        }
        flush(&current, &mut answer);
        Ok(out)
    }

    /// Reads the objects of the plan into the batch.
    ///
    /// # Errors
    /// The problem of the shell, or of a file that does not parse.
    pub fn read_into(
        &self,
        call: &Call,
        plan: &ReadPlan,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        let names: Vec<&ObjectRef> = plan
            .names
            .iter()
            .filter(|k| is_zonerunner(&k.kind))
            .collect();
        let kinds: BTreeSet<&str> = plan
            .kinds
            .iter()
            .filter(|k| is_zonerunner(k) || k.as_str() == "zonerunner *")
            .map(|k| k.as_str().strip_prefix("zonerunner ").unwrap_or("*"))
            .collect();
        if names.is_empty() && kinds.is_empty() {
            return Ok(());
        }
        let Some(conf) = self.read_conf(call)? else {
            // Without the DNS module, ZoneRunner has nothing.
            batch.absent.extend(names.into_iter().cloned());
            return Ok(());
        };
        let views = conf.views();
        let all = |kind: &str| kinds.contains(kind) || kinds.contains("*");
        // The zones whose records the read needs: a transfer each.
        let mut wanted: BTreeSet<(String, String)> = BTreeSet::new();
        for view in &views {
            for zone in &view.zones {
                if all("zone") || all("record") {
                    wanted.insert((view.name.clone(), zone.name.clone()));
                }
            }
        }
        wanted.extend(names.iter().filter_map(|k| zone_of(k)));
        let transfers: Vec<(String, String, String)> = wanted
            .iter()
            .filter_map(|(v, z)| {
                let view = views.iter().find(|x| &x.name == v)?;
                view.zones.iter().find(|x| &x.name == z)?;
                Some((v.clone(), z.clone(), view.address.clone()?))
            })
            .collect();
        let sets = self.transfers(call, &transfers)?;
        let revision = u64::from_str_radix(&conf.digest[..15], 16).ok();
        let mut found: Vec<Input> = Vec::new();
        found.push(options_input(&conf));
        for view in &views {
            found.push(view_input(view));
            for zone in &view.zones {
                let records = sets.get(&(view.name.clone(), zone.name.clone()));
                found.push(zone_input(view, zone, records));
                for ((owner, kind), set) in records.into_iter().flatten() {
                    if MADE.contains(&kind.as_str()) {
                        continue;
                    }
                    found.push(
                        Input::new(
                            Kind::new("zonerunner/record"),
                            record_ref(&view.name, &zone.name, owner, kind)
                                .name
                                .as_deref()
                                .unwrap_or_default(),
                        )
                        .word("ttl", &set.ttl.to_string())
                        .word("data", &set.data.join("\n")),
                    );
                }
            }
        }
        let native = |input: Input| Native {
            revision: (!is_record(&input.kind)).then_some(revision).flatten(),
            input,
        };
        for input in &found {
            let kind = input
                .kind
                .as_str()
                .strip_prefix("zonerunner ")
                .unwrap_or_default();
            if all(kind) {
                batch.inputs.push(native(input.clone()));
            }
        }
        for key in names {
            // A set of a zone that gave no records is unknown.
            let unknown = kind_of(key) == "record"
                && zone_of(key).is_some_and(|zone| {
                    transfers
                        .iter()
                        .any(|(v, z, _)| (v, z) == (&zone.0, &zone.1))
                        && !sets.contains_key(&zone)
                });
            match found
                .iter()
                .find(|i| i.kind == key.kind && i.name.as_deref() == key.name.as_deref())
            {
                Some(_) if all(kind_of(key)) => {}
                Some(input) => batch.inputs.push(native(input.clone())),
                None if unknown => {}
                None => batch.absent.push(key.clone()),
            }
        }
        Ok(())
    }
}

fn is_record(kind: &Kind) -> bool {
    kind.as_str() == "zonerunner record"
}

fn options_input(conf: &Conf) -> Input {
    let mut input = Input::new(
        Kind::new("zonerunner/options"),
        options_ref().name.as_deref().unwrap_or_default(),
    );
    if let Some(options) = conf.options() {
        for field in [
            "recursion",
            "version",
            "max-journal-size",
            "check-integrity",
        ] {
            if let Some(value) = setting(options, field) {
                input = input.word(field, &value);
            }
        }
    }
    input
}

fn view_input(view: &ViewEntry) -> Input {
    let mut input = Input::new(
        Kind::new("zonerunner/view"),
        view_ref(&view.name).name.as_deref().unwrap_or_default(),
    );
    if !view.clients.is_empty() {
        input = input.word("match-clients", &view.clients.join("; "));
    }
    if let Some(address) = &view.address {
        input = input.word("address", address);
    }
    input
}

fn zone_input(
    view: &ViewEntry,
    zone: &ZoneEntry,
    records: Option<&BTreeMap<(String, String), RecordSet>>,
) -> Input {
    let mut input = Input::new(
        Kind::new("zonerunner/zone"),
        zone_ref(&view.name, &zone.name)
            .name
            .as_deref()
            .unwrap_or_default(),
    )
    .word("type", &zone.kind);
    if let Some(file) = &zone.file {
        input = input.word("file", file);
    }
    if let Some(allow) = &zone.allow_update {
        input = input.word("allow-update", &allow.join("; "));
    }
    if let Some(records) = records {
        let (soa, servers) = apex(&zone.name, records);
        if let Some(soa) = soa {
            input = input.word("soa", &soa);
        }
        if let Some(servers) = servers {
            input = input.word("name-servers", &servers);
        }
    }
    input
}

// The units.

fn baseline<'c>(change: &'c ChangeSet, key: &ObjectRef) -> Option<&'c Observation> {
    change.baselines.iter().find(|o| &o.key == key)
}

fn need(op: &Operation, route: &str) -> Need {
    Need {
        kind: op.target.kind.path(),
        operation: crate::port::operation_name(op).into(),
        route: route.into(),
    }
}

fn unit(key: &ObjectRef, route: &str, ops: Vec<Operation>, digest: String) -> Unit {
    let mut needs: Vec<Need> = ops.iter().map(|op| need(op, route)).collect();
    needs.sort();
    needs.dedup();
    Unit {
        key: key.clone(),
        route: route.into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: None,
        baseline_digest: digest,
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![],
        footprint: vec![key.to_string()],
        expect: ops.iter().map(crate::port::expect).collect(),
        needs,
        operations: ops,
    }
}

/// A known text value of a field.
fn known(object: Option<&Observation>, field: &str) -> Option<String> {
    object
        .filter(|o| o.presence == Presence::Present)
        .and_then(|o| o.field(field).value().map(ToString::to_string))
}

/// The facts of an object that a fence compares: its presence and the text
/// of each field.
fn facts(object: Option<&Observation>) -> String {
    match object {
        Some(o) if o.presence == Presence::Present => {
            let mut out = String::from("present");
            for (name, state) in &o.fields {
                if let FieldState::Known { value, .. } = state {
                    let _ = write!(out, "|{name}={value}");
                }
            }
            out
        }
        _ => "absent".into(),
    }
}

/// The record set that the change leaves, or `None` for no set.
fn desired(base: Option<&Observation>, ops: &[&Operation]) -> Result<Option<RecordSet>, Problem> {
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut present = base.is_some_and(|o| o.presence == Presence::Present);
    for field in ["ttl", "data"] {
        if let Some(value) = known(base, field) {
            fields.insert(field.into(), value);
        }
    }
    for op in ops {
        match (&op.change, op.field.as_deref()) {
            (Change::Delete, _) => {
                present = false;
                fields.clear();
            }
            (Change::Create(values), _) => {
                present = true;
                fields = values
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
            }
            (Change::Set(value), Some(field)) => {
                fields.insert(field.into(), value.to_string());
            }
            _ => {
                return Err(problem(
                    Class::Unsupported,
                    "bigip.zonerunner.change",
                    format!(
                        "a record set takes a create, a delete or a new ttl or data, not {}",
                        crate::port::operation_name(op)
                    ),
                ));
            }
        }
    }
    if !present {
        return Ok(None);
    }
    let data: Vec<String> = fields.get("data").map_or_else(Vec::new, |d| {
        d.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(Into::into)
            .collect()
    });
    if data.is_empty() {
        return Err(problem(
            Class::Invalid,
            "bigip.zonerunner.change",
            "a record set needs data",
        ));
    }
    let ttl = fields
        .get("ttl")
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| {
            problem(
                Class::Invalid,
                "bigip.zonerunner.change",
                "a record set needs a ttl",
            )
        })?;
    Ok(Some(RecordSet { ttl, data }))
}

/// The lines of one dynamic update for the record sets of one zone: the
/// prerequisites from the baseline, then the change. The server and the
/// address of the view come before them when the update goes.
fn update(
    zone: &str,
    sets: &[(&ObjectRef, Option<&Observation>, Option<RecordSet>)],
) -> Result<String, Problem> {
    let mut out = format!("zone {zone}\n");
    for (key, base, _) in sets {
        let p = parts(key);
        let (owner, kind) = (p[2], p[3]);
        match base.map(|o| &o.presence) {
            Some(Presence::Present) => {
                let data = known(*base, "data").unwrap_or_default();
                for line in data.lines().filter(|l| !l.trim().is_empty()) {
                    let _ = writeln!(out, "prereq yxrrset {owner} IN {kind} {}", line.trim());
                }
            }
            Some(Presence::Absent) => {
                let _ = writeln!(out, "prereq nxrrset {owner} IN {kind}");
            }
            _ => {
                return Err(problem(
                    Class::Invalid,
                    "bigip.zonerunner.baseline",
                    format!("{key} has no baseline: load it first"),
                ));
            }
        }
    }
    for (key, _, set) in sets {
        let p = parts(key);
        let (owner, kind) = (p[2], p[3]);
        let _ = writeln!(out, "update delete {owner} IN {kind}");
        for data in set.iter().flat_map(|s| &s.data) {
            let ttl = set.as_ref().map_or(0, |s| s.ttl);
            let _ = writeln!(out, "update add {owner} {ttl} IN {kind} {data}");
        }
    }
    out.push_str("send\n");
    Ok(out)
}

/// Divides the `ZoneRunner` operations of a change set into units: one unit
/// for the edit of the configuration file, then one for the records of each
/// zone and view. Pure.
///
/// # Errors
/// `invalid` or `unsupported` for a change that no route carries.
pub fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let mut by_owner: BTreeMap<ObjectRef, Vec<Operation>> = BTreeMap::new();
    let mut order: Vec<ObjectRef> = Vec::new();
    for op in &change.operations {
        let owner = op.owner().clone();
        if !order.contains(&owner) {
            order.push(owner.clone());
        }
        by_owner.entry(owner).or_default().push(op.clone());
    }
    // The zones and views that the edit deletes: their records go with
    // them.
    let gone: BTreeSet<ObjectRef> = change
        .operations
        .iter()
        .filter(|op| matches!(op.change, Change::Delete))
        .map(|op| op.owner().clone())
        .collect();
    let deleted = |key: &ObjectRef| {
        let p = parts(key);
        gone.contains(&view_ref(p[0]))
            || (p.len() >= 2 && kind_of(key) == "record" && gone.contains(&zone_ref(p[0], p[1])))
    };
    let mut config: Vec<Unit> = Vec::new();
    let mut zones: BTreeMap<(String, String), Vec<ObjectRef>> = BTreeMap::new();
    for key in &order {
        let ops = by_owner.remove(key).unwrap_or_default();
        if kind_of(key) == "record" && !deleted(key) {
            let (view, zone) = zone_of(key).ok_or_else(|| {
                problem(
                    Class::Invalid,
                    "bigip.zonerunner.name",
                    format!("{key} is not /Common/<view>/<zone>/<owner>/<type>"),
                )
            })?;
            if parts(key).len() != 4 {
                return Err(problem(
                    Class::Invalid,
                    "bigip.zonerunner.name",
                    format!("{key} is not /Common/<view>/<zone>/<owner>/<type>"),
                ));
            }
            zones.entry((view, zone)).or_default().push(key.clone());
            by_owner.insert(key.clone(), ops);
            continue;
        }
        let digest = facts(baseline(change, key));
        config.push(unit(key, CONFIG_ROUTE, ops, digest));
    }
    let mut out = Vec::new();
    if let Some(mut first) = (!config.is_empty()).then(|| config.remove(0)) {
        first.steps = vec![
            Step::Shell {
                command: "bigstart stop zrd".into(),
                input: None,
            },
            Step::Shell {
                command: format!("named-checkconf -z -t /var/named <new {CONF_ROOTED}>"),
                input: None,
            },
            Step::Shell {
                command: format!("mv <new {CONF}> {CONF}"),
                input: None,
            },
            Step::Shell {
                command: "rndc reconfig".into(),
                input: None,
            },
            Step::Shell {
                command: "bigstart start zrd".into(),
                input: None,
            },
        ];
        first.joined = config;
        out.push(first);
    }
    for ((_, zone), keys) in zones {
        let mut each = Vec::new();
        let mut sets = Vec::new();
        for key in &keys {
            let ops = by_owner.remove(key).unwrap_or_default();
            let base = baseline(change, key);
            let set = desired(base, &ops.iter().collect::<Vec<_>>())?;
            sets.push((key, base, set));
            each.push(unit(key, UPDATE_ROUTE, ops, String::new()));
        }
        let body = update(&zone, &sets)?;
        let mut first = each.remove(0);
        first.steps = vec![Step::Shell {
            command: "nsupdate".into(),
            input: Some(body),
        }];
        first.joined = each;
        out.push(first);
    }
    Ok(out)
}

// The writes.

fn not_sent(cause: Problem) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    }
}

fn in_doubt(receipt: Receipt, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        receipt: Some(receipt),
        next_check: bigip_call::clock::wall_time() + std::time::Duration::from_secs(5),
        cause,
    }
}

/// Letters, digits and dashes of an attempt, for a file name.
fn safe(attempt: &str) -> String {
    attempt
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

/// The file that the change of a unit goes from: the new configuration
/// file beside the old one, or the dynamic update. A revoke removes it, so
/// that an old attempt cannot send it. Each attempt of a unit has the same.
fn pending(unit: &Unit) -> String {
    let mut hash = Sha256::new();
    hash.update(unit.key.to_string());
    hash.update(&unit.route);
    for step in unit.each().flat_map(|u| &u.steps) {
        hash.update(step.native());
    }
    let id = &hex::encode(hash.finalize())[..16];
    if unit.route == UPDATE_ROUTE {
        format!("/var/tmp/bigip-zonerunner-{id}.nsupdate")
    } else {
        format!("{CONF}.bigip-{id}")
    }
}

/// A zone file that an edit wrote.
struct ZoneFile {
    name: String,
    digest: String,
    /// No file had this name before the edit.
    new: bool,
}

impl ZoneRunner<'_> {
    /// Sends the unit one time. It records the receipt before the step that
    /// changes the device.
    pub fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
        source: &dyn crate::Source,
    ) -> Outcome {
        match unit.route.as_str() {
            UPDATE_ROUTE => self.submit_update(call, unit, attempt, recorder, source),
            _ => self.submit_config(call, unit, attempt, recorder, source),
        }
    }

    fn submit_update(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
        source: &dyn crate::Source,
    ) -> Outcome {
        let Some(Step::Shell {
            input: Some(body), ..
        }) = unit.steps.first()
        else {
            return not_sent(problem(
                Class::Invalid,
                "bigip.zonerunner.change",
                "the unit has no dynamic update",
            ));
        };
        let view = parts(&unit.key)[0].to_owned();
        let address = match self.read_conf(call) {
            Ok(conf) => conf.and_then(|c| c.view(&view)).and_then(|v| v.address),
            Err(cause) => return not_sent(cause),
        };
        let Some(address) = address else {
            return not_sent(problem(
                Class::NotFound,
                "bigip.zonerunner.view",
                format!("the view {view} has no address of its own"),
            ));
        };
        let script = format!("server {SERVER}\nlocal {address}\n{body}");
        let receipt = Receipt::Single {
            step: 0,
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return not_sent(cause);
        }
        // The update goes from a file that a revoke removes.
        let file = pending(unit);
        let command =
            format!("f={file}; cat > \"$f\" && nsupdate \"$f\"; rc=$?; rm -f \"$f\"; exit $rc");
        match self
            .shell
            .sh(call, &command, Some(&script), RetryClass::Once)
        {
            Ok(reply) if reply.exit == Some(0) => crate::port::verify(source, call, unit, attempt),
            Ok(reply) => {
                let detail = text(&reply.stderr) + &text(&reply.stdout);
                let failed_prereq = ["NXRRSET", "YXRRSET", "NXDOMAIN", "YXDOMAIN"]
                    .iter()
                    .any(|code| detail.contains(&format!("update failed: {code}")));
                if failed_prereq {
                    Outcome::NotCommitted {
                        proof: Proof::Stale,
                        cause: problem(
                            Class::Stale,
                            "bigip.zonerunner.prerequisite",
                            "a record set changed after the preview, so the name server changed nothing",
                        ),
                    }
                } else {
                    Outcome::Refused {
                        step: Some(0),
                        problem: failed(
                            Class::Refused,
                            "bigip.zonerunner.update",
                            "the dynamic update",
                            &reply,
                        ),
                    }
                }
            }
            Err(cause) if cause.delivery == Delivery::NotSent => not_sent(cause),
            Err(cause) => in_doubt(receipt, cause),
        }
    }

    /// Runs a command that changes nothing that a second run would change.
    fn daemon(&self, call: &Call, command: &str) -> Result<(), Problem> {
        let reply = self.shell.sh(call, command, None, RetryClass::Idempotent)?;
        if reply.exit.is_some_and(|code| code != 0) {
            return Err(failed(
                Class::Refused,
                "bigip.zonerunner.daemon",
                command,
                &reply,
            ));
        }
        Ok(())
    }

    fn submit_config(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
        source: &dyn crate::Source,
    ) -> Outcome {
        // The daemon stops first, so that it does not write the file.
        if let Err(cause) = self.daemon(call, "bigstart stop zrd") {
            return not_sent(cause);
        }
        let outcome = self.edit(call, unit, attempt, recorder);
        match outcome {
            Ok(()) => {
                if let Err(cause) = self.daemon(call, "bigstart start zrd") {
                    return in_doubt(
                        Receipt::Single {
                            step: 4,
                            sent: true,
                        },
                        cause,
                    );
                }
                crate::port::verify(source, call, unit, attempt)
            }
            // The resolve starts the daemon after it finds what the
            // replacement did.
            Err(outcome) if matches!(*outcome, Outcome::InDoubt { .. }) => *outcome,
            Err(outcome) => {
                // The old file stays: the daemon starts again with it.
                let _ = self.daemon(call, "bigstart start zrd");
                *outcome
            }
        }
    }

    /// The edit of the file, with the daemon stopped: the fence, the new
    /// files, then the replacement.
    fn edit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Result<(), Box<Outcome>> {
        let conf = self.fence(call, unit)?;
        let mut written = Vec::new();
        self.stage(call, unit, attempt, &conf, &mut written)
            .and_then(|removed| self.replace(call, unit, attempt, recorder, &conf, &removed))
            .map_err(|outcome| Box::new(self.without_files(call, *outcome, &written)))
    }

    /// Removes the zone files of an edit that the device refused. A file goes
    /// only if this edit made it, it still has the content of this edit, and the
    /// configuration does not name it. The error names each other file.
    fn without_files(&self, call: &Call, mut outcome: Outcome, written: &[ZoneFile]) -> Outcome {
        let (cause, answered) = match &mut outcome {
            Outcome::Refused { problem, .. } => (problem, true),
            Outcome::NotCommitted { proof, cause } => (cause, *proof == Proof::Stale),
            _ => return outcome,
        };
        for file in written {
            let path = quote(&format!("{ZONES}/{}", file.name));
            let remove = format!(
                "[ \"$(sha256sum < {path} | cut -c1-64)\" = {} ] && rm -f {path}; ",
                file.digest
            );
            let command = format!(
                "grep -qF {name} {CONF} || {{ {remove}test ! -e {path} || echo __bigip_left__; }}",
                name = quote(&format!("\"{}\"", file.name)),
                remove = if file.new { &*remove } else { "" },
            );
            let gone = answered
                && self
                    .shell
                    .sh(call, &command, None, RetryClass::Idempotent)
                    .is_ok_and(|reply| {
                        reply.exit == Some(0) && !text(&reply.stdout).contains("__bigip_left__")
                    });
            if !gone {
                let _ = write!(
                    cause.message,
                    "; the zone file {ZONES}/{} can still be on the device: remove it if no zone uses it",
                    file.name
                );
            }
        }
        outcome
    }

    /// Reads the file, and checks that each object still has the facts
    /// that the preview read.
    fn fence(&self, call: &Call, unit: &Unit) -> Result<Conf, Box<Outcome>> {
        let refused = |cause| Box::new(not_sent(cause));
        let conf = match self.read_conf(call) {
            Ok(Some(conf)) => conf,
            Ok(None) => {
                return Err(refused(problem(
                    Class::Unsupported,
                    "bigip.zonerunner.module",
                    "the device has no ZoneRunner configuration: provision the DNS module",
                )));
            }
            Err(cause) => return Err(refused(cause)),
        };
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            epochs: BTreeMap::new(),
            source: "zonerunner".into(),
            complete: true,
            supplied: true,
            reach: crate::Reach::Kinds,
            activations: BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        let keys: Vec<ObjectRef> = unit.each().map(|u| u.key.clone()).collect();
        let plan = ReadPlan {
            names: keys.clone(),
            ..ReadPlan::default()
        };
        self.read_into(call, &plan, &mut batch).map_err(refused)?;
        let view = crate::read_codec(call, "fence", &Fixed(batch), &crate::Read::keys(keys))
            .map_err(refused)?;
        for one in unit.each() {
            if facts(view.observation(&one.key)) != one.baseline_digest {
                return Err(Box::new(Outcome::NotCommitted {
                    proof: Proof::Stale,
                    cause: problem(
                        Class::Stale,
                        "bigip.zonerunner.changed",
                        format!("{} changed after the preview", one.key),
                    ),
                }));
            }
        }
        Ok(conf)
    }

    /// Writes the zone files of new zones, and the new file beside the old
    /// one, and checks them. It gives the zone files of deleted zones.
    fn stage(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        conf: &Conf,
        written: &mut Vec<ZoneFile>,
    ) -> Result<Vec<String>, Box<Outcome>> {
        let refused = |cause| Box::new(not_sent(cause));
        let mut next = conf.clone();
        let mut files: Vec<(String, String)> = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        for op in unit.each().flat_map(|one| &one.operations) {
            apply(&mut next, op, &mut files, &mut removed).map_err(refused)?;
        }
        let new_text = format!("{MARK}{}\n{}", safe(attempt), render(&next.stmts));
        for (name, content) in &files {
            let path = format!("{ZONES}/{name}");
            let command = format!(
                "test ! -e {p} || echo __bigip_there__; cat > {p} && chown named:named {p}",
                p = quote(&path)
            );
            let reply = self
                .shell
                .sh(call, &command, Some(content), RetryClass::Idempotent);
            let there = |reply: &ShellReply| text(&reply.stdout).contains("__bigip_there__");
            written.push(ZoneFile {
                name: name.clone(),
                digest: digest(content),
                new: reply.as_ref().is_ok_and(|reply| !there(reply)),
            });
            match reply {
                Ok(reply) if reply.exit == Some(0) => {}
                Ok(reply) => {
                    return Err(refused(failed(
                        Class::Refused,
                        "bigip.zonerunner.file",
                        "the zone file",
                        &reply,
                    )));
                }
                Err(cause) => return Err(refused(cause)),
            }
        }
        // The check loads each zone too, so that a zone that the name
        // server would not load is refused before the replacement.
        let file = pending(unit);
        let rooted = file.trim_start_matches("/var/named");
        let command = format!(
            "cat > {f} && chown named:named {f} && named-checkconf -z -t /var/named {r} || {{ rc=$?; rm -f {f}; exit $rc; }}",
            f = quote(&file),
            r = quote(rooted)
        );
        match self
            .shell
            .sh(call, &command, Some(&new_text), RetryClass::Idempotent)
        {
            Ok(reply) if reply.exit == Some(0) => Ok(removed),
            Ok(reply) => Err(Box::new(Outcome::Refused {
                step: Some(1),
                problem: failed(
                    Class::Refused,
                    "bigip.zonerunner.config",
                    "named-checkconf",
                    &reply,
                ),
            })),
            Err(cause) => Err(refused(cause)),
        }
    }

    /// The commit: the new file replaces the old one only if the old one
    /// still has the digest that this edit read. Then the name server reads
    /// it, and the files of deleted zones go.
    fn replace(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
        conf: &Conf,
        removed: &[String],
    ) -> Result<(), Box<Outcome>> {
        let receipt = Receipt::Single {
            step: 2,
            sent: true,
        };
        recorder
            .receipt(attempt, &receipt)
            .map_err(|cause| Box::new(not_sent(cause)))?;
        let file = pending(unit);
        let command = format!(
            "[ \"$(sha256sum < {CONF} | cut -c1-64)\" = {d} ] && mv {f} {CONF} || {{ rm -f {f}; echo __bigip_stale__; exit 3; }}",
            d = conf.digest,
            f = quote(&file)
        );
        match self.shell.sh(call, &command, None, RetryClass::Once) {
            Ok(reply) if reply.exit == Some(0) => {}
            Ok(reply) if text(&reply.stdout).contains("__bigip_stale__") => {
                return Err(Box::new(Outcome::NotCommitted {
                    proof: Proof::Stale,
                    cause: problem(
                        Class::Stale,
                        "bigip.zonerunner.changed",
                        "the configuration file of the name server changed during the edit",
                    ),
                }));
            }
            Ok(reply) => {
                return Err(Box::new(Outcome::Refused {
                    step: Some(2),
                    problem: failed(
                        Class::Refused,
                        "bigip.zonerunner.config",
                        "the replacement of the file",
                        &reply,
                    ),
                }));
            }
            Err(cause) if cause.delivery == Delivery::NotSent => {
                return Err(Box::new(not_sent(cause)));
            }
            Err(cause) => return Err(Box::new(in_doubt(receipt, cause))),
        }
        if let Err(cause) = self.daemon(call, "rndc reconfig") {
            return Err(Box::new(in_doubt(
                Receipt::Single {
                    step: 3,
                    sent: true,
                },
                cause,
            )));
        }
        // The zone files of deleted zones, with their journals.
        if !removed.is_empty() {
            let paths: Vec<String> = removed
                .iter()
                .flat_map(|name| {
                    let path = format!("{ZONES}/{name}");
                    [quote(&path), quote(&format!("{path}.jnl"))]
                })
                .collect();
            let _ = self.daemon(call, &format!("rm -f {}", paths.join(" ")));
        }
        Ok(())
    }

    /// Finds the outcome of an attempt. It never sends a change, but it
    /// starts the daemon if the daemon is stopped.
    pub fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        source: &dyn crate::Source,
    ) -> Outcome {
        let pending = pending(unit);
        // A file of the attempt that is still there can still go. The
        // pattern of `pgrep` does not match its own command line.
        let running = format!("[{}]{}", &pending[..1], &pending[1..]);
        let still = format!(
            "test -e {p} && echo __bigip_pending__; pgrep -f {r} >/dev/null && echo __bigip_pending__; head -1 {CONF}; bigstart status zrd",
            p = quote(&pending),
            r = quote(&running)
        );
        let reply = match self.shell.sh(call, &still, None, RetryClass::Read) {
            Ok(reply) => text(&reply.stdout),
            Err(cause) => {
                return Outcome::InDoubt {
                    receipt: None,
                    next_check: bigip_call::clock::wall_time() + std::time::Duration::from_secs(5),
                    cause,
                };
            }
        };
        // The file of this attempt replaced the old one: the daemon has not
        // written it again yet.
        let written = reply.contains(&format!("{MARK}{}", safe(attempt)));
        if unit.route == CONFIG_ROUTE {
            // The daemon starts before the readback, and the name server
            // reads the file again if this attempt wrote it.
            if written {
                let _ = self.daemon(call, "rndc reconfig");
            }
            if !reply.contains(" run ") {
                let _ = self.daemon(call, "bigstart start zrd");
            }
        }
        let outcome = crate::port::verify(source, call, unit, attempt);
        if written {
            return outcome;
        }
        match outcome {
            Outcome::Committed { readback, .. } if readback.drift.is_empty() => {
                crate::audit::settle(source, call, unit, attempt, readback)
            }
            Outcome::Committed { readback, .. } if reply.contains("__bigip_pending__") => {
                Outcome::InDoubt {
                    receipt: None,
                    next_check: bigip_call::clock::wall_time() + std::time::Duration::from_secs(5),
                    cause: problem(
                        Class::Unavailable,
                        "bigip.zonerunner.pending",
                        format!(
                            "the change of the attempt can still go: {} differs",
                            readback.drift.join(", ")
                        ),
                    ),
                }
            }
            Outcome::Committed { .. } => Outcome::NotCommitted {
                proof: Proof::Revoked,
                cause: problem(
                    Class::Unavailable,
                    "bigip.zonerunner.lost",
                    "the change of the attempt did not take effect, and nothing of it is left to go",
                ),
            },
            other => other,
        }
    }

    /// Makes sure that the old attempt cannot commit: it removes the file
    /// that the attempt would send, and stops the update that reads it.
    ///
    /// # Errors
    /// The problem of the shell.
    pub fn revoke(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        let pending = pending(unit);
        self.daemon(
            call,
            &format!(
                "rm -f {p}; pkill -f {r}; true",
                p = quote(&pending),
                r = quote(&format!("[{}]{}", &pending[..1], &pending[1..]))
            ),
        )
    }
}

/// A source that gives one batch.
struct Fixed(Batch);

impl crate::Source for Fixed {
    fn identity(&self, _call: &Call) -> Result<crate::DeviceIdentity, Problem> {
        Err(problem(
            Class::Unsupported,
            "bigip.zonerunner.identity",
            "a fixed batch has no identity",
        ))
    }

    fn read(&self, _call: &Call, _plan: &ReadPlan) -> Result<Batch, Problem> {
        Ok(self.0.clone())
    }
}

/// The next free address of a view, and its access list.
fn next_view_address(conf: &Conf) -> (String, String) {
    let used: BTreeSet<u32> = conf
        .acls()
        .keys()
        .filter_map(|name| name.rsplit('-').next()?.parse().ok())
        .collect();
    let n = (0..=255).find(|n| !used.contains(n)).unwrap_or(255);
    (format!("{ACL}000-{n:03}"), format!("127.10.0.{n}"))
}

fn list_value(value: &Value) -> Vec<Stmt> {
    list_items(&value.to_string())
}

fn flag(value: &Value) -> String {
    match value {
        Value::Flag(true) => "yes".into(),
        Value::Flag(false) => "no".into(),
        other => match other.to_string().as_str() {
            "true" | "enabled" => "yes".into(),
            "false" | "disabled" => "no".into(),
            text => text.into(),
        },
    }
}

fn option_items(field: &str, value: &Value) -> Vec<Item> {
    match field {
        "recursion" | "check-integrity" => vec![word(&flag(value))],
        "version" => vec![quoted(&value.to_string())],
        _ => vec![word(&value.to_string())],
    }
}

/// The new zone file of a zone.
fn zone_file(zone: &str, fields: &BTreeMap<Box<str>, Value>) -> Result<String, Problem> {
    let soa = fields.get("soa").map(ToString::to_string).ok_or_else(|| {
        problem(
            Class::Invalid,
            "bigip.zonerunner.change",
            "a new zone needs its soa",
        )
    })?;
    let servers = fields
        .get("name-servers")
        .map_or_else(String::new, ToString::to_string);
    let soa: Vec<&str> = soa.split_whitespace().collect();
    if soa.len() != 6 || servers.split_whitespace().next().is_none() {
        return Err(problem(
            Class::Invalid,
            "bigip.zonerunner.change",
            "a new zone needs an soa of six words and at least one name server",
        ));
    }
    let mut out = format!(
        "$TTL {ttl}\n{zone} IN SOA {} {} 1 {} {} {} {}\n",
        soa[0],
        soa[1],
        soa[2],
        soa[3],
        soa[4],
        soa[5],
        ttl = soa[5]
    );
    for server in servers.split_whitespace() {
        let _ = writeln!(out, "{zone} IN NS {server}");
    }
    Ok(out)
}

/// The problem of an operation that `ZoneRunner` does not carry.
fn unsupported(op: &Operation) -> Problem {
    problem(
        Class::Unsupported,
        "bigip.zonerunner.change",
        format!(
            "{}: ZoneRunner has no {} here",
            op.target,
            crate::port::operation_name(op)
        ),
    )
}

/// The block of the options.
fn options_mut(conf: &mut Conf) -> Option<&mut Vec<Stmt>> {
    conf.stmts
        .iter_mut()
        .find(|s| head(s) == Some("options"))
        .and_then(block_of_mut)
}

/// The addresses that the name server listens on.
fn listen_on(conf: &mut Conf) -> Option<&mut Vec<Stmt>> {
    options_mut(conf)
        .and_then(|o| o.iter_mut().find(|s| head(s) == Some("listen-on")))
        .and_then(block_of_mut)
}

/// Applies one operation of a view, a zone or the options to the
/// configuration. A new zone adds its file to `files`, and a deleted zone
/// adds its file to `removed`.
fn apply(
    conf: &mut Conf,
    op: &Operation,
    files: &mut Vec<(String, String)>,
    removed: &mut Vec<String>,
) -> Result<(), Problem> {
    match kind_of(&op.target) {
        "options" => apply_options(conf, op),
        "view" => apply_view(conf, op, removed),
        "zone" => apply_zone(conf, op, files, removed),
        // A record set goes with its zone or view.
        "record" if matches!(op.change, Change::Delete) => Ok(()),
        _ => Err(unsupported(op)),
    }
}

fn apply_options(conf: &mut Conf, op: &Operation) -> Result<(), Problem> {
    match (&op.change, op.field.as_deref()) {
        (Change::Set(value), Some(field)) => {
            let options = options_mut(conf).ok_or_else(|| unsupported(op))?;
            set_setting(options, field, Some(option_items(field, value)));
        }
        (Change::Clear, Some(field)) => {
            if let Some(options) = options_mut(conf) {
                set_setting(options, field, None);
            }
        }
        _ => return Err(unsupported(op)),
    }
    Ok(())
}

fn apply_view(conf: &mut Conf, op: &Operation, removed: &mut Vec<String>) -> Result<(), Problem> {
    let p = parts(&op.target);
    match (&op.change, op.field.as_deref()) {
        (Change::Create(fields), _) => {
            let (acl, address) = next_view_address(conf);
            let mut clients = vec![vec![quoted(&acl)]];
            if let Some(value) = fields.get("match-clients") {
                clients.extend(list_value(value));
            }
            let view = vec![
                word("view"),
                quoted(p[0]),
                Item::Block(vec![vec![word("match-clients"), Item::Block(clients)]]),
            ];
            let acl_stmt = vec![
                word("acl"),
                quoted(&acl),
                Item::Block(vec![vec![word(&address)]]),
            ];
            // A new view goes before the first view, so that a view that
            // matches any client does not hide it.
            let first_view = conf
                .stmts
                .iter()
                .position(|s| head(s) == Some("view"))
                .unwrap_or(conf.stmts.len());
            conf.stmts.insert(first_view, view);
            conf.stmts.insert(first_view, acl_stmt);
            // The name server listens on the address of the view.
            if let Some(listen) = listen_on(conf) {
                listen.push(vec![quoted(&acl)]);
            }
        }
        (Change::Delete, None) => {
            let view = conf.view(p[0]).ok_or_else(|| unsupported(op))?;
            removed.extend(view.zones.iter().filter_map(|z| z.file.clone()));
            let acl = conf
                .acls()
                .into_iter()
                .find(|(_, a)| Some(a) == view.address.as_ref())
                .map(|(name, _)| name);
            conf.stmts
                .retain(|s| named(s, "view").as_deref() != Some(p[0]));
            if let Some(acl) = acl {
                conf.stmts
                    .retain(|s| named(s, "acl").as_deref() != Some(&acl));
                if let Some(listen) = listen_on(conf) {
                    listen.retain(|e| e.first() != Some(&quoted(&acl)));
                }
            }
        }
        (Change::Set(_) | Change::Clear, Some("match-clients")) => {
            let keep = conf
                .view(p[0])
                .ok_or_else(|| unsupported(op))?
                .address
                .and_then(|a| conf.acls().into_iter().find(|(_, x)| *x == a))
                .map(|(name, _)| name);
            let stmt = conf.view_stmt_mut(p[0]).ok_or_else(|| unsupported(op))?;
            let block = block_of_mut(stmt).ok_or_else(|| unsupported(op))?;
            let mut clients: Vec<Stmt> = keep.iter().map(|a| vec![quoted(a)]).collect();
            if let Change::Set(value) = &op.change {
                clients.extend(list_value(value));
            }
            set_setting(block, "match-clients", Some(vec![Item::Block(clients)]));
        }
        _ => return Err(unsupported(op)),
    }
    Ok(())
}

fn apply_zone(
    conf: &mut Conf,
    op: &Operation,
    files: &mut Vec<(String, String)>,
    removed: &mut Vec<String>,
) -> Result<(), Problem> {
    let p = parts(&op.target);
    if p.len() != 2 {
        return Err(unsupported(op));
    }
    match (&op.change, op.field.as_deref()) {
        (Change::Create(fields), _) => {
            let file = format!("db.{}.{}", p[0], p[1]);
            files.push((file.clone(), zone_file(p[1], fields)?));
            let allow = fields
                .get("allow-update")
                .map_or_else(|| vec![vec![word("localhost")]], list_value);
            let inner = vec![
                vec![word("type"), word("master")],
                vec![word("file"), quoted(&file)],
                vec![word("allow-update"), Item::Block(allow)],
            ];
            let stmt = conf.view_stmt_mut(p[0]).ok_or_else(|| {
                problem(
                    Class::NotFound,
                    "bigip.zonerunner.view",
                    format!("the view {} does not exist", p[0]),
                )
            })?;
            block_of_mut(stmt)
                .ok_or_else(|| unsupported(op))?
                .push(vec![word("zone"), quoted(p[1]), Item::Block(inner)]);
        }
        (Change::Delete, None) => {
            // A zone of a view that the same edit deletes goes with it.
            let Some(view) = conf.view(p[0]) else {
                return Ok(());
            };
            if let Some(zone) = view.zones.iter().find(|z| z.name == p[1]) {
                removed.extend(zone.file.clone());
            }
            let stmt = conf.view_stmt_mut(p[0]).ok_or_else(|| unsupported(op))?;
            block_of_mut(stmt)
                .ok_or_else(|| unsupported(op))?
                .retain(|s| named(s, "zone").as_deref() != Some(p[1]));
        }
        (Change::Set(_) | Change::Clear, Some("allow-update")) => {
            let stmt = conf.view_stmt_mut(p[0]).ok_or_else(|| unsupported(op))?;
            let zone = block_of_mut(stmt)
                .ok_or_else(|| unsupported(op))?
                .iter_mut()
                .find(|s| named(s, "zone").as_deref() == Some(p[1]))
                .and_then(block_of_mut)
                .ok_or_else(|| unsupported(op))?;
            let value = match &op.change {
                Change::Set(value) => Some(vec![Item::Block(list_value(value))]),
                _ => None,
            };
            set_setting(zone, "allow-update", value);
        }
        _ => return Err(unsupported(op)),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
