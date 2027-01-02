// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the tmsh driver. tmsh text is one syntax, so this codec and
//! the archive codec read stanzas with the same text reader.
//!
//! A write is one `cli transaction` for each object that the device stores,
//! with a fence: a data group whose name comes from the object and the digest
//! of its baseline, created first in the same transaction. tmsh changes one
//! pool member in place, but the conflict key is still the pool.

use bigip_call::secret::{self, SecretToken};
use bigip_call::{Call, Class, Delivery, Problem};
mod projected;

#[doc(hidden)]
pub use projected::managed_output;
pub use projected::managed_read;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use bigip_conf_tree::objects::{ReadObjects, quote, quote_field, read_objects};
use bigip_conf_tree::tmsh;
use bigip_driver_tmsh::{Listing, TmshDriver, list_folder};
use bigip_object::{Form, Input, Kind, ObjectRef, Observation, Value, unescape};
use bigip_planner::{Change, Operation};
use bigip_secrets::{SecretResolver, zeroize::Zeroizing};
use bigip_transport::{TmshCarrier, TmshRequest};

use crate::codec::blocks::{field_of, is_member};
use crate::port::{
    ChangeSet, Fence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Transactions, Unit,
    expect, fence_name, next_check, operation_name,
};
use crate::{Batch, DeviceIdentity, Native, ReadPlan, Source};

pub(crate) mod connections;
mod counters;
mod device_groups;
pub(crate) mod device_step;
mod failover;
mod file_objects;
mod license;
mod network;
mod network_objects;
mod persistence;
mod services;
pub(crate) mod software;
mod software_boot;
mod traffic_groups;
mod trust;

/// The route of a fenced `cli transaction`.
pub const ROUTE: &str = "route:tmsh-transaction:1";

/// The route of a merge from tmsh input: atomic, without a fence.
pub const MERGE_ROUTE: &str = "route:tmsh-merge:1";

/// The device-wide provisioning command outside a configuration transaction.
pub const PROVISION_ROUTE: &str = "route:tmsh-provision:1";
/// The message ID of "already exists".
const EXISTS: &str = crate::EXISTS_ID;

/// Reads the objects of the plan in configuration text. A read of text has no revision.
///
/// `folder` is the folder of a short name: `/Common` for a saved
/// configuration, and `/` for tmsh output after `cd /`.
#[must_use]
pub fn read_text(text: &str, folder: &str, plan: &ReadPlan, source: &str) -> Batch {
    read_files(
        &[TextFile {
            text,
            folder,
            path: None,
        }],
        plan,
        source,
    )
}

/// One file of configuration text.
#[derive(Clone, Copy, Debug)]
pub struct TextFile<'a> {
    pub text: &'a str,
    /// The folder of a short name in this file, such as `/Tenant` for the
    /// file of the partition `Tenant`.
    pub folder: &'a str,
    /// The path of the file, for the span of each object.
    pub path: Option<&'a str>,
}

/// Reads the objects of the plan in several files of one configuration, in
/// the order that BIG-IP loads them. The definitions of one object are merged
/// where a rule of BIG-IP is known.
#[must_use]
pub fn read_files(files: &[TextFile<'_>], plan: &ReadPlan, source: &str) -> Batch {
    let mut inputs = vec![];
    let mut complete = true;
    let mut problems = vec![];
    for file in files {
        let read = read_objects(file.text, file.folder, crate::schema());
        complete &= read.complete;
        let mut read = match file.path {
            Some(path) => read.in_file(path),
            None => read,
        };
        for input in &mut read.inputs {
            crate::codec::listener::acme_challenge(input);
            text_parts(input, file.folder);
            full_objects(input, file.folder);
            full_persistence(input, file.folder);
            full_proxy(input, file.folder);
            crate::codec::listener::from_tmsh(input, file.folder);
            crate::codec::node::from_tmsh(input);
            crate::codec::ssl::settle(input, file.folder);
            crate::codec::device_file(input);
            crate::codec::script::from_tmsh(input);
            crate::codec::firewall::tmsh_rules(input, file.folder);
            crate::codec::bare_names(input, file.folder);
            // tmsh knows a WAF policy, but not its settings and parts.
            if input.kind.path() == "asm/policy" {
                crate::codec::leave_ungiven(input);
            }
        }
        inputs.extend(read.inputs);
        problems.extend(read.problems.into_iter().map(|mut problem| {
            let mut input = Input::new(problem.kind.clone(), &problem.name);
            crate::codec::bare_names(&mut input, file.folder);
            problem.name = input.name.unwrap_or_default();
            problem
        }));
    }
    // An object is not whole without a definition that the reader left out.
    inputs.retain(|input| {
        !problems
            .iter()
            .any(|p| p.kind == input.kind && input.name.as_ref() == Some(&p.name))
    });
    let mut inputs = tmsh::merge_definitions(inputs, crate::schema());
    inputs.iter_mut().for_each(crate::codec::leave_unstated);
    let read = ReadObjects {
        inputs,
        complete,
        problems,
    };
    let mut batch = Batch {
        inputs: vec![],
        absent: vec![],
        epochs: std::collections::BTreeMap::new(),
        source: source.into(),
        complete: read.complete,
        supplied: false,
        reach: crate::Reach::Kinds,
        activations: std::collections::BTreeMap::new(),
        joined: crate::Joined::default(),
    };
    for input in &read.inputs {
        if crate::in_kinds(&plan.kinds, &input.kind) {
            batch.inputs.push(Native {
                input: input.clone(),
                revision: None,
            });
        }
    }
    for problem in &read.problems {
        let key = ObjectRef::new(problem.kind.clone(), &problem.name);
        if plan.names.contains(&key) || crate::in_kinds(&plan.kinds, &key.kind) {
            let unread = Problem::new(
                Class::Invalid,
                "bigip.read.quotation-mark",
                problem.to_string(),
            );
            batch.joined.unread.names.insert(key, unread);
        }
    }
    for key in &plan.names {
        let name = key.name.as_deref().filter(|name| !name.is_empty());
        let before = batch.inputs.len();
        let found = read
            .inputs
            .iter()
            .filter(|i| i.kind == key.kind && i.name.as_deref() == name);
        batch.inputs.extend(found.map(|input| Native {
            input: input.clone(),
            revision: None,
        }));
        if let Some(problem) = crate::codec::not_in_text(&key.kind) {
            batch.joined.unread.names.insert(key.clone(), problem);
        } else if batch.inputs.len() == before && read.complete {
            batch.absent.push(key.clone());
        }
    }
    batch
}

/// Whether the field has the name of an object, and the catalogue has it as text
/// or not at all, such as the parent of a profile or a monitor. Lab runs on
/// 21.1.0.4 show these without their first slash.
fn is_name(kind: &Kind, field: &str) -> bool {
    match kind.path().as_str() {
        _ if crate::codec::ltm_policy::is_policy(kind) => {
            field == crate::codec::ltm_policy::STRATEGY
        }
        _ if field == "defaults-from" => true,
        "ltm/profile/server-ssl" => field == "log-publisher",
        "ltm/virtual-address" => field == "traffic-group",
        "net/self" => matches!(field, "traffic-group" | "vlan"),
        "net/tunnels/tunnel" => field == "profile",
        "apm/profile/access" => field.ends_with("-group"),
        _ => false,
    }
}

/// Gives each such name its folder. In the root folder, tmsh leaves `/Common` out.
fn full_objects(input: &mut Input, folder: &str) {
    let Input {
        kind, words, lists, ..
    } = input;
    let lists = lists.iter_mut().filter_map(|(field, texts)| {
        let [text] = texts.as_mut_slice() else {
            return None;
        };
        Some((field, text))
    });
    for (field, text) in words.iter_mut().chain(lists) {
        if !matches!(&**text, "" | "none") && !text.starts_with('{') && is_name(kind, field) {
            *text = full_name(text, folder).into();
        }
    }
    if folder.trim_end_matches('/').is_empty() {
        in_common(input);
    }
}

/// The text reader puts the root folder before the name of a link. No object is
/// directly there, so the name is one of `/Common`.
fn in_common(input: &mut Input) {
    let known = crate::schema().get(&input.kind);
    for field in known.into_iter().flat_map(|known| &known.fields) {
        let (Form::Link(kinds), Some(text)) = (&field.form, input.words.get_mut(&field.name[..]))
        else {
            continue;
        };
        let leaf = text.strip_prefix('/').filter(|leaf| !leaf.contains('/'));
        if let Some(leaf) = leaf
            && !crate::codec::in_no_folder(kinds)
        {
            *text = format!("/Common/{leaf}").into();
        }
    }
}

fn full_name(name: &str, folder: &str) -> String {
    let name = tmsh::unquote(name.trim());
    if name.starts_with('/') {
        return name.to_string();
    }
    let folder = match folder.trim_end_matches('/') {
        "" if !name.contains('/') => "/Common",
        folder => folder,
    };
    format!("{folder}/{name}")
}

/// Gives the objects in the explicit proxy of an HTTP profile their full names.
/// The catalogue does not describe the block.
fn full_proxy(input: &mut Input, folder: &str) {
    if input.kind.path() != "ltm/profile/http" {
        return;
    }
    let Some([text]) = input.lists.get_mut("explicit-proxy").map(Vec::as_mut_slice) else {
        return;
    };
    let inside = text.trim().strip_prefix('{');
    let Some(inside) = inside.and_then(|text| text.strip_suffix('}')) else {
        return;
    };
    let settings = tmsh::settings(inside).into_iter().map(|setting| {
        let is_name = matches!(
            &*setting.key,
            "dns-resolver" | "route-domain" | "tunnel-name"
        );
        let value = &*setting.value;
        if is_name && value != "none" && !value.bytes().all(|byte| byte.is_ascii_digit()) {
            format!("{} {}", setting.key, full_name(value, folder))
        } else {
            format!("{} {value}", setting.key)
        }
    });
    *text = format!("{{ {} }}", settings.collect::<Vec<_>>().join(" ")).into();
}

/// Gives the persistence profiles of a virtual server their full names. The
/// catalogue does not describe the list.
fn full_persistence(input: &mut Input, folder: &str) {
    if input.kind.path() != "ltm/virtual" {
        return;
    }
    let full = |text: &str| {
        let inside = text.trim().strip_prefix('{')?.strip_suffix('}')?;
        let (blocks, complete) = tmsh::stanzas(inside);
        let all = blocks.iter().map(|block| {
            let body: Vec<_> = block.body.split_whitespace().collect();
            format!(
                "{} {{ {} }}",
                full_name(&block.header, folder),
                body.join(" ")
            )
        });
        complete.then(|| format!("{{ {} }}", all.collect::<Vec<_>>().join(" ")))
    };
    if let Some(text) = input.words.get_mut("persist")
        && let Some(new) = full(text)
    {
        *text = new.into();
    }
    if let Some([text]) = input.lists.get_mut("persist").map(Vec::as_mut_slice)
        && let Some(new) = full(text)
    {
        *text = new.into();
    }
}

/// Adds a part for each entry that the catalogue has only as text. The text of the field stays.
/// Text that is not complete, or that the source states twice, has no parts.
fn text_parts(input: &mut Input, folder: &str) {
    for (field, kind) in crate::codec::text_entries(&input.kind) {
        read_entries(input, folder, field, &kind);
    }
    crate::codec::dns::drop_copies(input);
    if input.kind.path().starts_with("gtm/") {
        crate::codec::dns::full_names(input, folder);
    }
    // tmsh shows the entries of SNMP without their folder, which REST and a
    // file give.
    if input.kind.path() == "sys/snmp" {
        let names = input.parts.iter_mut().filter_map(|part| part.name.as_mut());
        for name in names.filter(|name| !name.contains('/')) {
            *name = format!("/Common/{name}").into();
        }
    }
}

fn read_entries(input: &mut Input, folder: &str, field: &str, kind: &Kind) {
    let Some([text]) = input.lists.get(field).map(Vec::as_slice) else {
        return;
    };
    let inside = text.trim().strip_prefix('{');
    let Some(inside) = inside.and_then(|text| text.strip_suffix('}')) else {
        return;
    };
    let (blocks, complete) = tmsh::stanzas(inside);
    if !complete {
        return;
    }
    // Without a clear end of a value, the entries stay one text.
    let settings: Option<Vec<_>> = blocks
        .iter()
        .map(|block| tmsh::clear_settings(&block.body))
        .collect();
    let Some(settings) = settings else { return };
    let known = crate::schema().get(kind);
    let entries = blocks.iter().zip(settings).map(|(block, settings)| {
        let name = unescape(tmsh::unquote(block.header.trim()));
        let mut part = if matches!(field, "members" | "policies" | "pools" | "profiles")
            && !name.starts_with('/')
        {
            Input::new(
                kind.clone(),
                &format!("{}/{name}", folder.trim_end_matches('/')),
            )
        } else {
            Input::new(kind.clone(), &name)
        };
        for tmsh::Setting { key, value } in settings {
            let flag = known.and_then(|known| {
                known.fields.iter().find_map(|field| {
                    let (opposite, _) = field.opposite.as_ref()?;
                    let on = *field.tmsh == *key;
                    (on || **opposite == *key).then(|| (field.name.as_ref(), on))
                })
            });
            if let Some((name, on)) = flag {
                part.words.insert(name.into(), on.to_string().into());
            } else if known.is_some_and(|known| known.get(&key).is_some()) {
                let text = if crate::codec::ltm_policy::is_raw(kind, &key) {
                    value
                } else {
                    unescape(tmsh::unquote(&value))
                };
                part.words.insert(key.into(), text.into());
            } else {
                part.lists.entry(key.into()).or_default().push(value.into());
            }
        }
        crate::codec::dns::from_tmsh(&mut part);
        crate::codec::ltm_policy::from_tmsh(&mut part, folder);
        part
    });
    let entries: Vec<_> = entries.collect();
    input.parts.extend(entries);
}

/// The resolver of secret tokens.
struct Secrets(std::sync::Arc<dyn SecretResolver>);

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets")
    }
}

/// The REST interface of the device of a tmsh codec.
struct SameDevice(bigip_driver_rest::RestDriver<std::sync::Arc<dyn bigip_transport::HttpExchange>>);

impl std::fmt::Debug for SameDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SameDevice")
    }
}

/// The tmsh codec over one carrier.
#[derive(Debug)]
pub struct TmshCodec<C> {
    driver: TmshDriver<C>,
    secrets: Option<Secrets>,
    asm: Option<crate::codec::asm::AsmCodec<std::sync::Arc<dyn bigip_transport::HttpExchange>>>,
    shell: Option<crate::codec::zonerunner::Carried>,
    tmui: Option<crate::codec::tmui::TmuiCodec>,
    rest: Option<SameDevice>,
}

/// The shell through tmsh: `run util bash -c`, which gives exit status 0
/// for any script, so the script adds its status as the last line. The
/// script goes as base64, because tmsh changes some quoted forms. The
/// error output goes to the output: the tmsh driver takes any error output
/// as a refusal of tmsh, and a tool of the name server writes warnings there.
struct ViaTmsh<'d, C>(&'d TmshDriver<C>);

impl<C: TmshCarrier> crate::codec::zonerunner::Shell for ViaTmsh<'_, C> {
    fn sh(
        &self,
        call: &Call,
        command: &str,
        input: Option<&str>,
        class: bigip_call::RetryClass,
    ) -> Result<bigip_transport::ShellReply, Problem> {
        use base64::Engine as _;
        const TRAILER: &str = "__bigip_shell_status=";
        let script = format!(
            "exec 2>&1; ( {} ); printf '\\n{TRAILER}%s\\n' \"$?\"\n",
            crate::codec::zonerunner::inline(command, input)
        );
        // tmsh breaks some quoted forms of the shell, such as a command
        // substitution in double quotes, so the script goes as base64.
        let encoded = base64::engine::general_purpose::STANDARD.encode(script);
        let request = TmshRequest {
            command: Some(format!(
                "run util bash -c 'bash <(echo {encoded} | base64 -d) </dev/null'"
            )),
            input: None,
            secret: false,
        };
        let reply = self.0.run(call, &request, class)?;
        let (output, status) = reply
            .stdout
            .rsplit_once(&format!("\n{TRAILER}"))
            .ok_or_else(|| {
                Problem::new(
                    Class::Unavailable,
                    "bigip.zonerunner.status",
                    "the shell status is missing",
                )
                .delivered(Delivery::MaybeDelivered)
            })?;
        Ok(bigip_transport::ShellReply {
            stdout: output.as_bytes().to_vec(),
            stderr: reply.stderr.into_bytes(),
            exit: status.trim().parse().ok(),
        })
    }
}

fn goes_whole(op: &Operation) -> bool {
    op.target.parent.is_none() && op.change == Change::Delete
}

impl<C: TmshCarrier> TmshCodec<C> {
    fn submit_merge(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
        stanza: &str,
    ) -> Outcome {
        let receipt = Receipt::Merge {
            objects: vec![unit.key.clone()],
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            };
        }
        let sent = self.driver.merge(call, stanza);
        match sent.map_err(crate::port::commit_error) {
            Ok(_) => self.acknowledged(call, unit, "", attempt),
            Err(cause) if cause.delivery == Delivery::NotSent => Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            },
            // A merge has no fence: the readback tells whether it applied.
            Err(cause) if cause.delivery == Delivery::MaybeDelivered => Outcome::InDoubt {
                next_check: next_check(),
                receipt: Some(receipt),
                cause,
            },
            Err(problem) => match crate::audit::untouched(self, call, unit) {
                Ok(true) => Outcome::Refused {
                    step: None,
                    problem,
                },
                Ok(false) => {
                    let unfenced = crate::audit::Settled::Unfenced;
                    crate::audit::audit(self, call, unit, attempt, unfenced)
                }
                Err(cause) => Outcome::InDoubt {
                    next_check: next_check(),
                    receipt: Some(receipt),
                    cause: cause.caused_by(problem),
                },
            },
        }
    }

    fn read_named(
        &self,
        call: &Call,
        key: &ObjectRef,
        last: bool,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        if key.kind.path() == bigip_planner::baseline::network::KIND {
            return self.read_network_into(call, key, batch);
        }
        if bigip_planner::baseline::step::is_step(&key.kind) {
            return self.read_step_into(call, key, batch);
        }
        if key.kind.path() == bigip_planner::baseline::software::KIND {
            return self.read_software_into(call, key, batch);
        }
        if key.kind.path() == bigip_planner::baseline::software_boot::KIND {
            return self.read_software_boot_into(call, key, batch);
        }
        if crate::codec::is_service_kind(&key.kind)
            && let Some(problem) = crate::codec::not_in_text(&key.kind)
        {
            batch.joined.unread.names.insert(key.clone(), problem);
            return Ok(());
        }
        let provisioning = key.kind.path() == bigip_planner::baseline::PROVISION;
        let kind = key.kind.as_str();
        let listing = match key.name.as_deref() {
            Some("") => self.driver.list(call, kind, "").map(|text| Listing {
                text,
                folder: list_folder(kind).into(),
            }),
            Some(name) => self
                .driver
                .list(call, kind, &quote(name))
                .map(Listing::from),
            None => self.driver.list_all(call, kind),
        };
        match listing {
            Ok(listing) => {
                let one = read_text(
                    &listing.text,
                    &listing.folder,
                    &ReadPlan {
                        names: vec![key.clone()],
                        ..ReadPlan::default()
                    },
                    "tmsh",
                );
                batch.complete &= one.complete;
                let epoch = if provisioning || last {
                    None
                } else {
                    Some(self.epoch(call, key)?)
                };
                batch
                    .inputs
                    .extend(one.inputs.into_iter().map(|native| crate::Native {
                        revision: epoch,
                        ..native
                    }));
                for absent in one.absent {
                    if let Some(epoch) = epoch {
                        batch.epochs.insert(absent.clone(), epoch);
                    }
                    batch.absent.push(absent);
                }
            }
            Err(problem) if problem.class == Class::NotFound => {
                if key.kind.path() == "net/route" {
                    self.covers_folder_of(call, key.name.as_deref().unwrap_or_default())?;
                }
                if !provisioning && !last {
                    batch.epochs.insert(key.clone(), self.epoch(call, key)?);
                }
                batch.absent.push(key.clone());
            }
            Err(problem) if is_no_kind(&key.kind, &problem) => {
                let unread = &mut batch.joined.unread.names;
                unread.insert(key.clone(), no_kind(&key.kind, problem));
            }
            Err(problem) => return Err(problem),
        }
        Ok(())
    }

    /// Checks that the account can read the folder of an object, so that a
    /// not-found shows its absence. Every role reads `/Common`.
    ///
    /// # Errors
    /// Incomplete evidence when the folder was not read.
    fn covers_folder_of(&self, call: &Call, name: &str) -> Result<(), Problem> {
        let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
        if folder == "/Common" {
            return Ok(());
        }
        if self.reads_folder(call, folder)? {
            return Ok(());
        }
        Err(Problem::new(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            format!("the account did not read the folder of {name}, so the object can exist"),
        ))
    }

    /// Whether the account reads the folder. A folder that it does not see and
    /// a folder that is absent have the same answer.
    fn reads_folder(&self, call: &Call, folder: &str) -> Result<bool, Problem> {
        let text = match self.driver.list(call, "sys folder", &quote(folder)) {
            Ok(text) => text,
            Err(problem)
                if matches!(
                    problem.class,
                    Class::NotFound | Class::Refused | Class::Denied
                ) =>
            {
                return Ok(false);
            }
            Err(problem) => return Err(problem),
        };
        let (stanzas, complete) = tmsh::stanzas(&text);
        Ok(complete && stanzas.iter().any(|stanza| is_folder(stanza, folder)))
    }

    /// The copies that the data group of generations of a copy names.
    fn generations(&self, call: &Call, copy: &ObjectRef) -> Result<Vec<String>, Problem> {
        let (partition, group) = crate::copy::generation_place(copy);
        let request = TmshRequest {
            command: Some(format!(
                "list ltm data-group internal {} records",
                quote(&format!("/{partition}/{group}"))
            )),
            input: None,
            secret: false,
        };
        match self
            .driver
            .run(call, &request, crate::steps::TMSH_READ.class)
        {
            // Each record is `name { data <copy> }`.
            Ok(reply) => Ok(records(&reply.stdout)
                .into_iter()
                .map(|(_, data)| data)
                .filter(|data| !data.is_empty())
                .collect()),
            Err(problem) if problem.class == Class::NotFound => Ok(vec![]),
            Err(problem) => Err(problem),
        }
    }

    /// After the release window: removes each copy of the logical WAF
    /// policy of a copy unit that the record of generations no longer
    /// names.
    fn remove_old_copies(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        let keep = self.generations(call, &unit.key)?;
        if keep.is_empty() {
            return Ok(());
        }
        let logical = crate::copy::logical(&unit.key);
        let logical = logical.name.as_deref().unwrap_or_default();
        self.asm_or_refuse()?
            .remove_old_copies(call, logical, &keep)
    }

    /// The stage of a copy, for a unit of a copy route. A copy of a WAF
    /// policy goes through the WAF service; a copy of an access profile
    /// needs iControl REST.
    fn stage(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Option<Outcome> {
        let not_sent = |cause: Problem| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        match unit.route.as_str() {
            crate::copy::access::ACCESS_COPY_ROUTE => Some(not_sent(Problem::new(
                Class::Unsupported,
                "bigip.copy.driver",
                "a copy of an access profile goes through iControl REST",
            ))),
            crate::copy::WAF_COPY_ROUTE => Some(match self.asm_or_refuse() {
                Ok(waf) => waf.stage_copy(call, unit, attempt, recorder),
                Err(cause) => not_sent(cause),
            }),
            _ => None,
        }
    }

    /// A codec over the carrier.
    pub fn new(carrier: C) -> Self {
        Self {
            driver: TmshDriver::new(carrier).with_classifier(crate::classify),
            secrets: None,
            asm: None,
            shell: None,
            tmui: None,
            rest: None,
        }
    }

    /// The codec with the REST interface of the same device. Through tmsh, an
    /// account of one partition gets an empty list of devices, so a device
    /// step then reads over REST which device this is.
    #[must_use]
    pub fn with_rest(
        mut self,
        exchange: std::sync::Arc<dyn bigip_transport::HttpExchange>,
    ) -> Self {
        let driver = bigip_driver_rest::RestDriver::new(exchange);
        self.rest = Some(SameDevice(driver.with_classifier(crate::classify)));
        self
    }

    /// The codec with the tmui driver of the same device, for the items that
    /// only the Configuration utility writes. Without one, a change to such
    /// an item is refused.
    #[must_use]
    pub fn with_tmui(mut self, tmui: crate::codec::tmui::TmuiCodec) -> Self {
        self.tmui = Some(tmui);
        self
    }

    /// The request limit of the web server in front of the GUI, in seconds.
    fn request_limit(&self, call: &Call) -> Result<u64, Problem> {
        let reply = self.driver.run(
            call,
            &TmshRequest {
                command: Some("list sys httpd request-timeout".into()),
                input: None,
                secret: false,
            },
            crate::steps::TMSH_READ.class,
        )?;
        request_timeout(&reply.stdout).ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.tmui.limit",
                "sys httpd has no request timeout",
            )
        })
    }

    /// The codec with a shell of the same device for `ZoneRunner`, such as SSH
    /// with a bash login. Without one, `ZoneRunner` goes through `run util
    /// bash -c`.
    #[must_use]
    pub fn with_shell(
        mut self,
        carrier: std::sync::Arc<dyn bigip_transport::ShellCarrier>,
    ) -> Self {
        self.shell = Some(crate::codec::zonerunner::Carried(carrier));
        self
    }

    /// Runs `f` with the `ZoneRunner` codec over the shell of this driver.
    fn zonerunner<R>(&self, f: impl FnOnce(&crate::codec::zonerunner::ZoneRunner<'_>) -> R) -> R {
        if let Some(shell) = &self.shell {
            f(&crate::codec::zonerunner::ZoneRunner::new(shell))
        } else {
            let shell = ViaTmsh(&self.driver);
            f(&crate::codec::zonerunner::ZoneRunner::new(&shell))
        }
    }

    /// The codec with a carrier of the `/mgmt/tm/asm` routes of the same
    /// device, such as asm over shell, for WAF policies and their parts. tmsh shows few of their
    /// fields and has no bulk task.
    #[must_use]
    pub fn with_asm(mut self, carrier: std::sync::Arc<dyn bigip_transport::HttpExchange>) -> Self {
        self.asm = Some(crate::codec::asm::AsmCodec::new(carrier));
        self
    }

    /// The codec with the resolver of the secret tokens in a change. A value
    /// goes only in the input of tmsh, over a carrier that protects it.
    #[must_use]
    pub fn with_secrets(mut self, resolver: std::sync::Arc<dyn SecretResolver>) -> Self {
        self.secrets = Some(Secrets(resolver));
        self
    }

    fn asm_or_refuse(
        &self,
    ) -> Result<
        &crate::codec::asm::AsmCodec<std::sync::Arc<dyn bigip_transport::HttpExchange>>,
        Problem,
    > {
        self.asm.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.waf.carrier",
                "this tmsh driver has no carrier for the /mgmt/tm/asm routes, so it cannot write a WAF policy",
            )
        })
    }
}

fn lx_kind(kind: &Kind) -> bool {
    matches!(
        kind.path().as_str(),
        bigip_planner::baseline::extensions::KIND | bigip_application::iapps_lx::KIND
    )
}

impl<C: TmshCarrier> crate::baseline::ha::GroupWriter for TmshCodec<C> {
    fn push(&self, call: &Call, group: &str) -> Result<(), Problem> {
        crate::baseline::ha::validate_group(group)?;
        if !self.driver.carrier().protects_replies() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.connection.carrier",
                "a ConfigSync push requires protected device replies",
            ));
        }
        let reply = self.driver.run(
            call,
            &TmshRequest {
                command: Some(format!("run /cm config-sync to-group {}", quote(group))),
                input: None,
                secret: false,
            },
            bigip_call::RetryClass::Once,
        )?;
        if reply.exit != Some(0) || !reply.stdout.trim().is_empty() {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.commit.unknown",
                "the ConfigSync command did not return its expected acknowledgement",
            )
            .delivered(Delivery::MaybeDelivered));
        }
        Ok(())
    }

    fn pending_cache(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::CacheStatus>, Problem> {
        use crate::baseline::ha;
        use crate::codec::zonerunner::Shell as _;
        use base64::Engine as _;

        ha::validate_group(group)?;
        if !self.driver.carrier().protects_replies() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.connection.carrier",
                "the ConfigSync cache requires protected device replies",
            ));
        }
        let tmsh = format!(
            "show /cm device-group {} incremental-config-sync-cache",
            quote(group)
        );
        let encoded = base64::engine::general_purpose::STANDARD.encode(tmsh);
        let command = format!("/usr/bin/python -Es - {encoded}");
        let reply = ViaTmsh(&self.driver).sh(
            call,
            &command,
            Some(include_str!("tmsh/ha-cache.py")),
            crate::steps::TMSH_READ.class,
        )?;
        if reply.exit != Some(0) || !reply.stderr.is_empty() {
            return Err(ha::incomplete());
        }
        ha::decode_cache(group, &reply.stdout).map(Some)
    }

    fn pending_delta(
        &self,
        call: &Call,
        intent: &crate::baseline::ha::GroupSync,
    ) -> Result<Option<crate::baseline::ha::Delta>, Problem> {
        self.pending_delta_with_predecessor(call, intent, &mut |_, _| Ok(false))
    }

    fn pending_delta_with_predecessor(
        &self,
        call: &Call,
        intent: &crate::baseline::ha::GroupSync,
        read_predecessor: &mut dyn FnMut(
            &ObjectRef,
            crate::baseline::ha::PredecessorObject,
        ) -> Result<bool, Problem>,
    ) -> Result<Option<crate::baseline::ha::Delta>, Problem> {
        use crate::baseline::ha;
        use crate::codec::zonerunner::Shell as _;
        use base64::Engine as _;

        let group = &intent.target.group;
        ha::validate_group(group)?;
        let before = self.config_sync_group(call, group)?;
        let Some(status) = &before else {
            return Ok(None);
        };
        let expected = &intent.target.expected;
        if !matches!(
            status.kind,
            Some(ha::GroupKind::SyncOnly | ha::GroupKind::SyncFailover)
        ) || status.auto_sync != Some(false)
            || status.full_load_on_sync != Some(false)
            || status.local != expected.originator
            || intent.previous.originator != expected.originator
            || intent.previous.device_data_id != expected.device_data_id
            || status.members.get(&status.local).and_then(Option::as_ref) != Some(expected)
        {
            return Ok(None);
        }
        let identity = self.identity(call)?;
        if identity.version != "21.1.0.4" || identity.build != "0.0.3" {
            return Ok(None);
        }
        let encode = |query: &str| base64::engine::general_purpose::STANDARD.encode(query);
        let cache = encode(&format!(
            "show /cm device-group {} incremental-config-sync-cache",
            quote(group)
        ));
        let policy = encode(&format!(
            "list /cm device-group {} asm-sync type network-failover",
            quote(group)
        ));
        let reviewed = serde_json::to_string(intent).map_err(|_| ha::incomplete())?;
        let command = format!(
            "/usr/bin/python3 -Es - {cache} {} {policy}",
            encode(&reviewed)
        );
        let reply = ViaTmsh(&self.driver).sh(
            call,
            &command,
            Some(include_str!("tmsh/ha-cache.py")),
            crate::steps::TMSH_READ.class,
        )?;
        if reply.exit != Some(0) || !reply.stderr.is_empty() {
            return Err(ha::incomplete());
        }
        let delta = decode_pending_native_delta(&reply.stdout, intent)?;
        if let Some(delta) = &delta {
            for entry in &delta.entries {
                let expected = match (entry.kind.as_str(), entry.before.is_none()) {
                    (
                        "ltm/profile/client-ssl"
                        | "sys/folder"
                        | "ltm/virtual"
                        | "ltm/virtual-address",
                        true,
                    ) => Some(ha::PredecessorObject::Absent),
                    ("ltm/policy", true) => {
                        let parent = entry.object.rsplit_once('/').map(|(folder, _)| folder);
                        let folder_is_created = delta.entries.iter().any(|other| {
                            other.kind == "sys/folder"
                                && other.before.is_none()
                                && Some(other.object.as_str()) == parent
                        });
                        (!folder_is_created).then_some(ha::PredecessorObject::Absent)
                    }
                    ("ltm/virtual", false) if entry.path.as_slice() == ["enabled"] => {
                        Some(ha::PredecessorObject::DisabledListener)
                    }
                    _ => None,
                };
                if let Some(expected) = expected
                    && !read_predecessor(
                        &ObjectRef::new(entry.kind.as_str(), &entry.object),
                        expected,
                    )?
                {
                    return Err(ha::incomplete());
                }
            }
        }
        if delta.is_some() && self.config_sync_group(call, group)? != before {
            return Err(ha::incomplete());
        }
        Ok(delta)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeChanges {
    kind: NativeKind,
    object: String,
    changes: Vec<NativeChange>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeChange {
    field: NativeField,
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    before: Option<[u8; 32]>,
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    after: Option<[u8; 32]>,
}

#[derive(Clone, Copy, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum NativeField {
    Enabled,
    DisabledListener,
    FloatingAddress,
    DraftFolder,
    WafDraft,
    WafPublished,
    ClientSslProfile,
    DefaultHttpMonitor,
    Description,
    EmptyPool,
    ExistingNodesPool,
    HttpRequestMonitor,
    LoadBalancingMode,
    SingleMemberPool,
    StaticIpv4Node,
    Timeout,
    TransactionFence,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum NativeKind {
    ListenerActivation,
    DisabledListener,
    FloatingAddress,
    DraftFolder,
    WafDraft,
    WafPublished,
    ClientSsl,
    Fence,
    Pool,
    Monitor,
    Node,
}

fn fenced_single_creation(evidence: &[NativeChanges]) -> bool {
    evidence.len() == 2
        && evidence.iter().any(|root| root.kind == NativeKind::Fence)
        && evidence.iter().any(|root| {
            matches!(
                root.kind,
                NativeKind::Pool | NativeKind::Monitor | NativeKind::Node | NativeKind::ClientSsl
            )
        })
        && evidence
            .iter()
            .all(|root| root.changes.len() == 1 && root.changes[0].before.is_none())
}

fn waf_draft_creation(evidence: &[NativeChanges]) -> bool {
    let [draft, rest @ ..] = evidence else {
        return false;
    };
    let Some((folder, _)) = draft.object.rsplit_once('/') else {
        return false;
    };
    let Some(partition) = folder.strip_suffix("/Drafts") else {
        return false;
    };
    if draft.kind != NativeKind::WafDraft
        || !matches!(draft.changes.as_slice(),
            [change] if change.field == NativeField::WafDraft && change.before.is_none())
    {
        return false;
    }
    let new_folder = |root: &NativeChanges| {
        root.kind == NativeKind::DraftFolder
            && root.object == folder
            && matches!(root.changes.as_slice(),
                [change] if change.field == NativeField::DraftFolder && change.before.is_none())
    };
    let new_fence = |root: &NativeChanges| {
        root.kind == NativeKind::Fence
            && root.object.rsplit_once('/').map(|(folder, _)| folder) == Some(partition)
            && matches!(root.changes.as_slice(),
                [change] if change.field == NativeField::TransactionFence && change.before.is_none())
    };
    match rest {
        [root] => new_folder(root) || new_fence(root),
        [folder, fence] => new_folder(folder) && new_fence(fence),
        _ => false,
    }
}

fn waf_publication(evidence: &[NativeChanges]) -> bool {
    let [draft, published, rest @ ..] = evidence else {
        return false;
    };
    let scoped_fence = match rest {
        [] => true,
        [fence] => {
            fence.kind == NativeKind::Fence
                && published.object.rsplit_once('/').map(|(folder, _)| folder)
                    == fence.object.rsplit_once('/').map(|(folder, _)| folder)
                && matches!(fence.changes.as_slice(),
                    [change] if change.field == NativeField::TransactionFence && change.before.is_none())
        }
        _ => false,
    };
    scoped_fence
        && draft.kind == NativeKind::WafDraft
        && published.kind == NativeKind::WafPublished
        && draft
            .object
            .split_once("/Drafts/")
            .is_some_and(|(folder, leaf)| published.object == format!("{folder}/{leaf}"))
        && matches!(draft.changes.as_slice(),
            [change] if change.field == NativeField::WafDraft && change.before.is_some())
        && matches!(published.changes.as_slice(),
            [change] if change.field == NativeField::WafPublished && change.before.is_none())
}

fn listener_activation(evidence: &[NativeChanges]) -> bool {
    let [listener, rest @ ..] = evidence else {
        return false;
    };
    let expected = crate::baseline::ha::DeltaEntry::https_listener_enabled(&listener.object);
    if listener.kind != NativeKind::ListenerActivation
        || !matches!(listener.changes.as_slice(), [change]
            if change.field == NativeField::Enabled
                && change.before == expected.before && change.after == expected.after)
    {
        return false;
    }
    match rest {
        [] => true,
        [fence] => {
            let key = ObjectRef::new("ltm/virtual", &listener.object);
            let prefix = crate::port::fence_prefix(&key);
            fence.kind == NativeKind::Fence
                && fence.object.rsplit_once('/').is_some_and(|(folder, name)| {
                    listener.object.rsplit_once('/').map(|(folder, _)| folder) == Some(folder)
                        && name.strip_prefix(&prefix).is_some_and(|epoch| {
                            epoch.len() == 16
                                && epoch
                                    .bytes()
                                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                        })
                })
                && matches!(fence.changes.as_slice(),
                    [change] if change.field == NativeField::TransactionFence && change.before.is_none())
        }
        _ => false,
    }
}

fn disabled_listener_creation(evidence: &[NativeChanges]) -> bool {
    let [listener, address, rest @ ..] = evidence else {
        return false;
    };
    let scoped_fence = match rest {
        [] => true,
        [fence] => {
            fence.kind == NativeKind::Fence
                && listener.object.rsplit_once('/').map(|(folder, _)| folder)
                    == fence.object.rsplit_once('/').map(|(folder, _)| folder)
                && matches!(fence.changes.as_slice(),
                    [change] if change.field == NativeField::TransactionFence && change.before.is_none())
        }
        _ => false,
    };
    scoped_fence
        && listener.kind == NativeKind::DisabledListener
        && address.kind == NativeKind::FloatingAddress
        && address.object.rsplit_once('/').is_some_and(|(folder, ip)| {
            ip.parse::<std::net::Ipv4Addr>().is_ok()
                && listener.object.rsplit_once('/').map(|(folder, _)| folder) == Some(folder)
        })
        && matches!(listener.changes.as_slice(),
            [change] if change.field == NativeField::DisabledListener && change.before.is_none())
        && matches!(address.changes.as_slice(),
            [change] if change.field == NativeField::FloatingAddress && change.before.is_none())
}

fn pending_delta_in_scope(
    intent: &crate::baseline::ha::GroupSync,
    entries: std::collections::BTreeSet<crate::baseline::ha::DeltaEntry>,
) -> Result<crate::baseline::ha::Delta, Problem> {
    use crate::baseline::ha;

    let delta = ha::Delta {
        group: intent.target.group.clone(),
        writer: intent.writer.clone(),
        previous: intent.previous.clone(),
        pending: intent.target.expected.clone(),
        complete: true,
        entries,
    };
    if !delta.matches(intent) {
        return Err(ha::incomplete());
    }
    Ok(delta)
}

fn implicit_member_pool_creation(evidence: &[NativeChanges]) -> bool {
    let creates = |kind, field| {
        evidence.iter().any(|root| {
            root.kind == kind
                && matches!(root.changes.as_slice(), [change] if change.field == field && change.before.is_none())
        })
    };
    creates(NativeKind::Pool, NativeField::SingleMemberPool)
        && creates(NativeKind::Node, NativeField::StaticIpv4Node)
}

fn native_delta_records(bytes: &[u8]) -> Result<Option<Vec<NativeChanges>>, Problem> {
    use crate::baseline::ha;

    let evidence: Option<Vec<NativeChanges>> =
        serde_json::from_slice(bytes).map_err(|_| ha::incomplete())?;
    if evidence
        .as_ref()
        .is_some_and(|records| !matches!(records.len(), 1..=3))
    {
        return Err(ha::incomplete());
    }
    Ok(evidence)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NativeDeltaShape {
    Ordinary,
    Fenced,
    PoolAndNode,
    WafDraft,
    WafPublication,
    DisabledListener,
    ListenerActivation,
}

impl NativeDeltaShape {
    fn for_records(evidence: &[NativeChanges]) -> Self {
        if fenced_single_creation(evidence) {
            Self::Fenced
        } else if implicit_member_pool_creation(evidence) {
            Self::PoolAndNode
        } else if waf_draft_creation(evidence) {
            Self::WafDraft
        } else if waf_publication(evidence) {
            Self::WafPublication
        } else if disabled_listener_creation(evidence) {
            Self::DisabledListener
        } else if listener_activation(evidence) {
            Self::ListenerActivation
        } else {
            Self::Ordinary
        }
    }
}

fn native_delta_subject(
    kind: NativeKind,
    change: &NativeChange,
    single_create: bool,
    shape: NativeDeltaShape,
) -> Result<(&'static str, Vec<String>), Problem> {
    use crate::baseline::ha;

    Ok(match (kind, change.field, change.before) {
        (NativeKind::DisabledListener, NativeField::DisabledListener, None)
            if shape == NativeDeltaShape::DisabledListener =>
        {
            ("ltm/virtual", Vec::new())
        }
        (NativeKind::FloatingAddress, NativeField::FloatingAddress, None)
            if shape == NativeDeltaShape::DisabledListener =>
        {
            ("ltm/virtual-address", Vec::new())
        }
        (NativeKind::WafDraft, NativeField::WafDraft, Some(_))
        | (NativeKind::WafPublished, NativeField::WafPublished, None)
            if shape == NativeDeltaShape::WafPublication =>
        {
            ("ltm/policy", Vec::new())
        }
        (NativeKind::WafDraft, NativeField::WafDraft, None)
            if shape == NativeDeltaShape::WafDraft =>
        {
            ("ltm/policy", Vec::new())
        }
        (NativeKind::DraftFolder, NativeField::DraftFolder, None)
            if shape == NativeDeltaShape::WafDraft =>
        {
            ("sys/folder", Vec::new())
        }
        (NativeKind::ListenerActivation, NativeField::Enabled, Some(_))
            if shape == NativeDeltaShape::ListenerActivation =>
        {
            ("ltm/virtual", vec!["enabled".into()])
        }
        (NativeKind::Pool, NativeField::Description, Some(_)) => {
            ("ltm/pool", vec!["description".into()])
        }
        (NativeKind::Pool, NativeField::LoadBalancingMode, Some(_)) => {
            ("ltm/pool", vec!["load-balancing-mode".into()])
        }
        (NativeKind::Monitor, NativeField::Timeout, Some(_)) => {
            ("ltm/monitor/http", vec!["timeout".into()])
        }
        (NativeKind::ClientSsl, NativeField::ClientSslProfile, None)
            if single_create || shape == NativeDeltaShape::Fenced =>
        {
            ("ltm/profile/client-ssl", Vec::new())
        }
        (
            NativeKind::Monitor,
            NativeField::DefaultHttpMonitor | NativeField::HttpRequestMonitor,
            None,
        ) if single_create || shape == NativeDeltaShape::Fenced => ("ltm/monitor/http", Vec::new()),
        (NativeKind::Pool, NativeField::EmptyPool | NativeField::ExistingNodesPool, None)
            if single_create || shape == NativeDeltaShape::Fenced =>
        {
            ("ltm/pool", Vec::new())
        }
        (NativeKind::Pool, NativeField::SingleMemberPool, None)
            if shape == NativeDeltaShape::PoolAndNode =>
        {
            ("ltm/pool", Vec::new())
        }
        (NativeKind::Node, NativeField::StaticIpv4Node, None)
            if shape == NativeDeltaShape::PoolAndNode
                || single_create
                || shape == NativeDeltaShape::Fenced =>
        {
            ("ltm/node", Vec::new())
        }
        (NativeKind::Fence, NativeField::TransactionFence, None)
            if matches!(
                shape,
                NativeDeltaShape::Fenced
                    | NativeDeltaShape::DisabledListener
                    | NativeDeltaShape::WafDraft
                    | NativeDeltaShape::WafPublication
                    | NativeDeltaShape::ListenerActivation
            ) =>
        {
            ("ltm/data-group/internal", Vec::new())
        }
        _ => return Err(ha::incomplete()),
    })
}

fn decode_pending_native_delta(
    bytes: &[u8],
    intent: &crate::baseline::ha::GroupSync,
) -> Result<Option<crate::baseline::ha::Delta>, Problem> {
    use std::collections::BTreeSet;

    use crate::baseline::ha;

    let Some(evidence) = native_delta_records(bytes)? else {
        return Ok(None);
    };
    let mut roots = BTreeSet::new();
    let mut entries = BTreeSet::new();
    let one_root = evidence.len() == 1;
    let shape = NativeDeltaShape::for_records(&evidence);
    if evidence.len() == 3
        && !matches!(
            shape,
            NativeDeltaShape::DisabledListener
                | NativeDeltaShape::WafDraft
                | NativeDeltaShape::WafPublication
        )
    {
        return Err(ha::incomplete());
    }
    for root in evidence {
        if !ha::full_name(&root.object)
            || root.changes.is_empty()
            || !roots.insert((root.kind, root.object.clone()))
        {
            return Err(ha::incomplete());
        }
        let single_create = one_root && root.changes.len() == 1;
        for change in root.changes {
            let removed =
                shape == NativeDeltaShape::WafPublication && root.kind == NativeKind::WafDraft;
            if removed != change.after.is_none() {
                return Err(ha::incomplete());
            }
            let (kind, path) = native_delta_subject(root.kind, &change, single_create, shape)?;
            if !entries.insert(ha::DeltaEntry {
                kind: kind.into(),
                object: root.object.clone(),
                path,
                before: change.before,
                after: change.after,
            }) {
                return Err(ha::incomplete());
            }
        }
    }
    pending_delta_in_scope(intent, entries).map(Some)
}

/// Whether a stanza is the folder. tmsh gives its name relative to `/`.
fn is_folder(stanza: &tmsh::Stanza, folder: &str) -> bool {
    matches!(tmsh::words(&stanza.header).as_slice(), [module, kind, found]
        if module == "sys" && kind == "folder"
            && found.trim_start_matches('/') == folder.trim_start_matches('/'))
}

impl<C: TmshCarrier> Source for TmshCodec<C> {
    // It has no revisions to compare.
    fn settled(&self) -> bool {
        true
    }

    fn sees_partition(&self, call: &Call, partition: &str) -> Result<bool, Problem> {
        self.reads_folder(call, &format!("/{partition}"))
    }

    fn folder_owner(&self, call: &Call, folder: &str) -> Result<Option<Box<str>>, Problem> {
        let text = match self.driver.list(call, "sys folder", &quote(folder)) {
            Ok(text) => text,
            Err(problem) if problem.class == Class::NotFound => return Ok(None),
            Err(problem) => return Err(problem),
        };
        let (stanzas, complete) = tmsh::stanzas(&text);
        let Some(stanza) = stanzas
            .iter()
            .find(|stanza| complete && is_folder(stanza, folder))
        else {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                format!("the read of the folder {folder} is not complete"),
            ));
        };
        Ok(tmsh::settings(&stanza.body)
            .iter()
            .find(|setting| setting.key == "app-service")
            .map(|setting| tmsh::unquote(setting.value.trim()))
            .filter(|owner| !matches!(*owner, "" | "none"))
            .map(|owner| format!("/{}", owner.trim_start_matches('/')).into()))
    }

    fn persistence_count(
        &self,
        call: &Call,
        query: &crate::stats::persistence::PersistenceQuery,
    ) -> Result<Option<crate::stats::persistence::PersistenceCount>, Problem> {
        self.read_persistence_count(call, query).map(Some)
    }

    fn traffic_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::TrafficStatus>, Problem> {
        if !self.driver.carrier().protects_replies() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.connection.carrier",
                "traffic-group evidence requires protected device replies",
            ));
        }
        crate::baseline::ha::validate_group(group)?;
        let reply = self.driver.run(
            call,
            &TmshRequest {
                command: Some(format!(
                    "cd / ; show cm traffic-group {} field-fmt",
                    quote(group)
                )),
                input: None,
                secret: false,
            },
            crate::steps::TMSH_READ.class,
        )?;
        crate::baseline::ha::traffic_status(group, &reply.stdout).map(Some)
    }

    fn config_sync_writer(&self) -> Option<&dyn crate::baseline::ha::GroupWriter> {
        self.driver.carrier().protects_replies().then_some(self)
    }

    fn config_sync_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::GroupStatus>, Problem> {
        use crate::baseline::ha;
        use crate::codec::zonerunner::Shell as _;

        if !self.driver.carrier().protects_replies() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.connection.carrier",
                "ConfigSync evidence requires protected device replies",
            ));
        }
        let reply = ViaTmsh(&self.driver).sh(
            call,
            "/usr/bin/python -Es -",
            Some(include_str!("tmsh/ha.py")),
            crate::steps::TMSH_READ.class,
        )?;
        if reply.exit != Some(0) || !reply.stderr.is_empty() {
            return Err(ha::incomplete());
        }
        ha::decode(group, &reply.stdout).map(Some)
    }

    fn license_status(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::LicenseStatus>, Problem> {
        use crate::baseline::license;

        if !self.driver.carrier().protects_replies() {
            return Err(license::needs_protected_reply());
        }
        match self.driver.run(
            call,
            &TmshRequest {
                command: Some("show /sys license field-fmt".into()),
                input: None,
                secret: false,
            },
            crate::steps::TMSH_READ.class,
        ) {
            Ok(reply) => Ok(Some(license::from_tmsh(&reply.stdout))),
            Err(error) if license::not_loaded(&error) => {
                Ok(Some(crate::baseline::LicenseStatus::default()))
            }
            Err(error) => Err(license::read_error(&error)),
        }
    }

    fn service_states(
        &self,
        call: &Call,
        services: &[crate::baseline::services::Service],
    ) -> Result<Option<crate::baseline::services::Report>, Problem> {
        self.read_services(call, services).map(Some)
    }

    fn read_statistics(
        &self,
        call: &Call,
        view: &crate::View,
        kind: &Kind,
    ) -> Result<Option<crate::stats::Joined>, Problem> {
        use crate::stats::{self, Driver, Reading};
        let route = Driver::Tmsh;
        if !stats::supports(route, kind) {
            return Ok(None);
        }
        stats::read_tmsh(call, &self.driver, view, kind, &Reading::live(route)).map(Some)
    }

    fn baseline_readiness(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::Readiness>, Problem> {
        let show = |command: &str| {
            self.driver.run(
                call,
                &TmshRequest {
                    command: Some(command.into()),
                    input: None,
                    secret: false,
                },
                crate::steps::TMSH_READ.class,
            )
        };
        let mcp = tmsh::show::pretty(&show("show /sys mcp-state")?.stdout);
        let ready = tmsh::show::field_fmt(&show("show /sys ready field-fmt")?.stdout);
        let flag = |name| match ready.field(name).filter(|_| ready.complete) {
            Some("yes") => Some(true),
            Some("no") => Some(false),
            _ => None,
        };
        Ok(Some(crate::baseline::Readiness {
            mcp_phase: mcp
                .field("Running Phase")
                .filter(|phase| !phase.is_empty())
                .map(str::to_owned),
            config: flag("config-ready"),
            license: flag("license-ready"),
            provision: flag("provision-ready"),
        }))
    }

    fn waf_sync_groups(
        &self,
        call: &Call,
    ) -> Result<Option<std::collections::BTreeSet<String>>, Problem> {
        let command = device_groups::GROUPS;
        let listed = self.command(call, command, crate::steps::TMSH_READ.class)?;
        device_groups::waf_sync(&listed).map(Some)
    }

    /// A list without `all-properties` has only these fields.
    fn own_fields(
        &self,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Option<std::collections::BTreeSet<Box<str>>>, Problem> {
        let name = quote(key.name.as_deref().unwrap_or_default());
        let command = format!("cd / ; list {} {name}", key.kind.as_str());
        let listed = self.command(call, &command, crate::steps::TMSH_READ.class)?;
        let body = listed
            .split_once('{')
            .and_then(|(_, body)| body.rsplit_once('}'));
        let settings = tmsh::settings(body.map_or("", |(body, _)| body));
        let names = settings.iter().map(|setting| &*setting.key);
        Ok(Some(crate::codec::catalogue_names(
            &key.kind,
            names,
            |field| &field.tmsh,
        )))
    }

    fn hardware(&self, call: &Call) -> Result<Option<String>, Problem> {
        let devices = self.software_read(call, software::MEMBERS)?.stdout;
        // tmsh gives an account of one partition an empty list without an error.
        if devices.trim().is_empty() {
            let reply = self.software_read(call, software::HARDWARE)?;
            return Ok(software::hardware_member(&reply.stdout));
        }
        Ok(software::local_member(&devices))
    }

    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        let reply = self.driver.run(
            call,
            &TmshRequest {
                command: Some("show sys version".into()),
                input: None,
                secret: false,
            },
            crate::steps::TMSH_READ.class,
        )?;
        let show = bigip_conf_tree::tmsh::show::pretty(&reply.stdout);
        let field = |name: &str| {
            show.field(&format!("Main Package.{name}"))
                .unwrap_or_default()
                .to_owned()
        };
        Ok(DeviceIdentity {
            version: field("Version"),
            build: field("Build"),
        })
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        if plan.names.iter().any(|key| lx_kind(&key.kind)) || plan.kinds.iter().any(lx_kind) {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "iApps LX requires an iControl REST source",
            ));
        }
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            epochs: std::collections::BTreeMap::new(),
            source: "tmsh".into(),
            complete: true,
            // `list` gives the objects that BIG-IP supplies too.
            supplied: true,
            reach: crate::Reach::Kinds,
            activations: std::collections::BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        // ZoneRunner comes from the shell.
        self.zonerunner(|zr| zr.read_into(call, plan, &mut batch))
            .map_err(|problem| problem.operation("adaptor.load"))?;
        // The items that only the GUI writes come from the tmui driver, where
        // the driver has one.
        if let Some(tmui) = &self.tmui {
            tmui.read_into(call, plan, &mut batch)
                .map_err(|problem| problem.operation("adaptor.load"))?;
        } else {
            crate::codec::tmui::leave_unread(plan, &mut batch.joined.unread);
        }
        // WAF policies come from the WAF service where the driver has one.
        let (waf_names, names): (Vec<&ObjectRef>, Vec<&ObjectRef>) = plan
            .names
            .iter()
            .filter(|key| {
                !crate::codec::zonerunner::is_zonerunner(&key.kind)
                    && !crate::codec::tmui::is_tmui(&key.kind)
            })
            .partition(|key| self.asm.is_some() && crate::codec::asm::is_waf(&key.kind));
        if let Some(waf) = &self.asm {
            for key in waf_names {
                waf.read_into(call, key, &mut batch)
                    .map_err(|problem| problem.operation("adaptor.load"))?;
            }
        }
        for key in names {
            self.read_named(call, key, plan.last, &mut batch)
                .map_err(|problem| problem.operation("adaptor.load"))?;
        }
        for kind in plan
            .kinds
            .iter()
            .filter(|k| !k.as_str().starts_with("zonerunner ") && !crate::codec::tmui::is_tmui(k))
        {
            if let Some(waf) = self
                .asm
                .as_ref()
                .filter(|_| crate::codec::asm::is_waf(kind))
            {
                waf.read_all(call, kind, &mut batch)
                    .map_err(|problem| problem.operation("adaptor.load"))?;
                continue;
            }
            // tmsh lists a family, such as `ltm monitor`, as nothing: each
            // kind in it is listed alone.
            let kinds: Vec<Kind> = match kind.as_str().strip_suffix(" *") {
                Some(stem) => crate::schema()
                    .kinds()
                    .map(|known| known.kind.clone())
                    .filter(|k| !crate::codec::is_runtime(k))
                    .filter(|k| {
                        crate::in_kinds(&std::collections::BTreeSet::from([kind.clone()]), k)
                    })
                    .filter(|k| {
                        k.as_str()
                            .strip_prefix(stem)
                            .is_some_and(|r| !r.trim().contains(' '))
                    })
                    .collect(),
                None => vec![kind.clone()],
            };
            for one in kinds {
                let listing = match self.driver.list_all(call, one.as_str()) {
                    Err(problem) if one == *kind && is_no_kind(kind, &problem) => {
                        let unread = &mut batch.joined.unread.kinds;
                        unread.insert(one, no_kind(kind, problem));
                        continue;
                    }
                    listing => listing.map_err(|problem| problem.operation("adaptor.load"))?,
                };
                let plan = ReadPlan {
                    kinds: std::collections::BTreeSet::from([kind.clone()]),
                    ..ReadPlan::default()
                };
                let all = read_text(&listing.text, &listing.folder, &plan, "tmsh");
                batch.complete &= all.complete;
                batch.inputs.extend(all.inputs);
            }
        }
        self.activations(call, &mut batch);
        crate::codec::firewall::activations(self, call, &mut batch);
        Ok(batch)
    }
}

impl<C: TmshCarrier> crate::codec::firewall::Compiler for TmshCodec<C> {
    fn source(&self) -> &'static str {
        "tmsh"
    }

    fn state(&self, call: &Call) -> Result<crate::codec::firewall::State, Problem> {
        let text = self.firewall_state(call)?;
        crate::codec::firewall::State::read(crate::codec::firewall::labelled(&text, "pccd-status"))
    }

    fn is_missing(&self, call: &Call, problem: &Problem) -> bool {
        // An account without the right to the firewall can get the same error, so
        // the level of the module decides. tmsh leaves out the level `none`.
        is_no_kind(&Kind::new("security/firewall/current-state"), problem)
            && self
                .command(
                    call,
                    "list sys provision afm",
                    crate::steps::TMSH_READ.class,
                )
                .is_ok_and(|text| {
                    let words: Vec<&str> = text.split_whitespace().collect();
                    words.starts_with(&["sys", "provision", "afm", "{"])
                        && words
                            .iter()
                            .position(|word| *word == "level")
                            .is_none_or(|at| words.get(at + 1) == Some(&"none"))
                })
    }

    fn on_demand(
        &self,
        call: &Call,
        phase: crate::codec::firewall::Phase,
    ) -> Result<bool, Problem> {
        // `list` of the mode prints an empty block for the default.
        let text = self.firewall_state(call)?;
        crate::codec::firewall::mode(crate::codec::firewall::labelled(&text, phase.name()))
    }

    fn start(&self, call: &Call, step: &Step) -> Result<(), Problem> {
        let Step::Tmsh { command } = step else {
            return Err(crate::codec::firewall::unreadable("a tmsh step"));
        };
        self.command(call, command, crate::steps::FIREWALL_RUN.class)
            .map(|_| ())
    }
}

impl<C: TmshCarrier> TmshCodec<C> {
    fn firewall_state(&self, call: &Call) -> Result<String, Problem> {
        let command = "show security firewall current-state field-fmt";
        self.command(call, command, crate::steps::TMSH_READ.class)
    }

    fn command(
        &self,
        call: &Call,
        command: &str,
        class: bigip_call::RetryClass,
    ) -> Result<String, Problem> {
        let request = TmshRequest {
            command: Some(command.to_owned()),
            input: None,
            secret: false,
        };
        Ok(self.driver.run(call, &request, class)?.stdout)
    }
}

impl<C: TmshCarrier> TmshCodec<C> {
    /// Adds the activation of each owner of an apply cycle in the batch. A
    /// marker that `show` gives is read with one `show` for each owner; a
    /// `show` that fails leaves the marker unknown.
    fn activations(&self, call: &Call, batch: &mut Batch) {
        for native in &batch.inputs {
            let input = &native.input;
            let Some(cycle) = crate::cycle::owned_by(&input.kind) else {
                continue;
            };
            let key = ObjectRef::new(
                input.kind.clone(),
                input.name.as_deref().unwrap_or_default(),
            );
            // The WAF service gave its own marker.
            if batch.activations.contains_key(&key) {
                continue;
            }
            let show = cycle
                .markers
                .get("tmsh")
                .is_some_and(|m| m.starts_with("show:"))
                .then(|| {
                    let name = quote(key.name.as_deref().unwrap_or_default());
                    let request = TmshRequest {
                        command: Some(format!("cd / ; show {} {name}", input.kind.as_str())),
                        input: None,
                        secret: false,
                    };
                    self.driver
                        .run(call, &request, crate::steps::TMSH_READ.class)
                        .ok()
                        .map(|reply| reply.stdout)
                })
                .flatten();
            if let Some(activation) =
                crate::cycle::tmsh_activation(&key, &input.words, show.as_deref())
            {
                batch.activations.insert(key, activation);
            }
        }
    }
}

fn no_zone(key: &ObjectRef, name: &str) -> Problem {
    unsupported(
        key,
        format!(
            "tmsh takes {name} in the time zone of the device, which the SDK does not know: use the REST route"
        ),
    )
}

fn unsupported(key: &ObjectRef, message: String) -> Problem {
    Problem::new(Class::Unsupported, "bigip.units.field", message).target(key.to_string())
}

fn field<'s>(kind: &Kind, name: &str) -> Option<&'s bigip_object::Field> {
    crate::schema().get(kind)?.get(name)
}

/// The native name of a field in configuration text.
fn tmsh_name(kind: &Kind, name: &str) -> String {
    field(kind, name).map_or_else(|| name.to_owned(), |f| f.tmsh.to_string())
}

/// The tmsh text of a value. A value with a line break needs staging by
/// digest first, because a script body cannot go in a `cli transaction`.
fn tmsh_value(kind: &Kind, key: &ObjectRef, name: &str, value: &Value) -> Result<String, Problem> {
    if name == crate::CODE {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.units.content",
            "code is a body in braces, which the tmsh codec does not write yet",
        )
        .target(key.to_string()));
    }
    Ok(match &*crate::codec::writable(kind, name, value) {
        // tmsh takes the local time of the device, and does not give the zone.
        Value::Integer(_) | Value::Text(_)
            if field(kind, name).is_some_and(|f| f.form == Form::Time) =>
        {
            return Err(no_zone(key, name));
        }
        Value::Integer(n) => n.to_string(),
        Value::Flag(_) => {
            return Err(unsupported(
                key,
                format!("{name} is a flag, which the tmsh codec does not write yet"),
            ));
        }
        Value::List(items) if items.is_empty() => "none".into(),
        Value::List(items) => {
            let words: Vec<String> = items
                .iter()
                .map(|i| quote(&i.to_string()).into_owned())
                .collect();
            format!("{{ {} }}", words.join(" "))
        }
        Value::Text(text) if text.contains('\n') => {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.units.staging",
                format!("{name} has more than one line: it needs staging by digest first"),
            )
            .target(key.to_string()));
        }
        other => quote_field(kind.as_str(), name, &other.to_string()).into_owned(),
    })
}

/// The tmsh text of a change of one field.
fn tmsh_change(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
) -> Result<String, Problem> {
    match change {
        Change::Set(value) => tmsh_value(kind, key, name, value),
        Change::Clear => {
            let known = field(kind, name)
                .ok_or_else(|| unsupported(key, format!("the catalogue does not know {name}")))?;
            match (&known.form, known.omitted.as_deref()) {
                (Form::Time, _) => Err(no_zone(key, name)),
                (Form::Links(_), _) | (Form::List(_), None) => Ok("none".into()),
                (Form::List(_), Some(text)) => tmsh_value(kind, key, name, &known.form.read(text)),
                (_, Some(text)) => Ok(quote_field(kind.as_str(), name, text).into_owned()),
                _ if known.keywords.iter().any(|k| &**k == "none")
                    || crate::codec::clears_with_none(kind, name) =>
                {
                    Ok("none".into())
                }
                _ => Err(unsupported(
                    key,
                    format!("the catalogue has no default for {name}"),
                )),
            }
        }
        Change::Null => match field(kind, name) {
            Some(known) if known.keywords.iter().any(|k| &**k == "none") => Ok("none".into()),
            _ => Err(unsupported(key, format!("{name} has no null"))),
        },
        Change::Secret(_) => Err(Problem::new(
            Class::Unsupported,
            "bigip.units.secret",
            "the tmsh codec does not write a secret yet: use the REST route",
        )
        .target(key.to_string())),
        Change::Irreversible => Err(Problem::new(
            Class::Invalid,
            "bigip.units.irreversible",
            format!("{key} {name} has no earlier value to write"),
        )),
        Change::Create(_) | Change::Delete => Err(Problem::new(
            Class::Invalid,
            "bigip.units.field",
            "a create or a delete is not a change of a field",
        )),
    }
}

/// The word of a flag with two keywords, such as `vlans-enabled` and
/// `vlans-disabled`, or of a flag that only a create sets, such as `ip-forward`.
/// None of them takes a value.
fn flag_word(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
) -> Option<Result<String, Problem>> {
    let known = field(kind, name)?;
    if known.fixed && *change == Change::Set(Value::Flag(true)) {
        return Some(Ok(known.tmsh.to_string()));
    }
    let (opposite, _) = known.opposite.as_ref()?;
    let on = match change {
        Change::Set(Value::Flag(on)) => *on,
        Change::Clear => known.omitted.as_deref() != Some("false"),
        _ => {
            return Some(Err(unsupported(
                key,
                format!("{name} takes only true or false"),
            )));
        }
    };
    Some(Ok(if on { &known.tmsh } else { opposite }.to_string()))
}

/// The setting that a change of one field of a new or an old object writes: its
/// name and its text.
pub(super) fn tmsh_setting(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
    new: bool,
) -> Result<String, Problem> {
    if let Some(setting) = crate::codec::listener::tmsh_setting(kind, key, name, change, new) {
        return setting;
    }
    if let Some(word) = flag_word(kind, key, name, change) {
        return word;
    }
    if let Some(setting) = crate::codec::blocks::tmsh_setting(kind, name, change) {
        return Ok(setting);
    }
    let value = tmsh_change(kind, key, name, change)?;
    Ok(crate::codec::node::tmsh_setting(kind, name, &value)
        .unwrap_or_else(|| format!("{} {value}", tmsh_name(kind, name))))
}

/// True when a value needs a merge: a script body, or text with a line break.
fn needs_merge(name: &str, value: &Value) -> bool {
    name == crate::CODE || matches!(value, Value::Text(text) if text.contains('\n'))
}

/// The merge text of the operations on one object, when one of them has a
/// script body or a line break. A merge stanza replaces the object, so the
/// codec merges only a create of the whole object or the whole code of a
/// kind with code.
///
/// # Errors
/// `unsupported` for a line break in a change of one field of an object
/// that exists, and for a part in the same draft.
fn merge_stanza(object: &Observation, ops: &[&Operation]) -> Result<Option<String>, Problem> {
    let key = &object.key;
    // The lines of a rule of an LTM policy go in one tmsh line.
    let rule = |op: &Operation| op.target.kind.path() == bigip_planner::policy_text::RULE;
    let wants =
        ops.iter()
            .filter(|op| !rule(op))
            .any(|op| match (&op.change, op.field.as_deref()) {
                (Change::Create(fields), _) => fields.iter().any(|(n, v)| needs_merge(n, v)),
                (Change::Set(value), Some(name)) => needs_merge(name, value),
                _ => false,
            });
    if !wants {
        return Ok(None);
    }
    let path_needed = |what: &str| {
        Problem::new(
            Class::Unsupported,
            "bigip.content.path",
            format!("{what}: the tmsh codec merges only a whole object or a whole script body"),
        )
        .target(key.to_string())
    };
    if ops.iter().any(|op| op.target.parent.is_some()) {
        return Err(path_needed(
            "a part changes with a value of more than one line",
        ));
    }
    let mut fields: std::collections::BTreeMap<&str, &Value> = std::collections::BTreeMap::new();
    for op in ops {
        match (&op.change, op.field.as_deref()) {
            (Change::Create(created), _) => {
                fields.extend(created.iter().map(|(n, v)| (&**n, v)));
            }
            (Change::Set(value), Some(name)) if name == crate::CODE => {
                fields.insert(crate::CODE, value);
            }
            _ => return Err(path_needed("a line break in a change of one field")),
        }
    }
    let kind = &key.kind;
    let code = fields.remove(crate::CODE);
    let created = ops.iter().any(|op| matches!(op.change, Change::Create(_)));
    if !created && !fields.is_empty() {
        return Err(path_needed("other fields change with the code"));
    }
    let mut stanza = format!(
        "{} {} {{\n",
        kind.as_str(),
        quote(key.name.as_deref().unwrap_or_default())
    );
    let mut options = String::new();
    let mut name_options = Vec::new();
    for (name, value) in fields {
        let change = Change::Set(value.clone());
        if let Some(setting) = crate::codec::listener::tmsh_setting(kind, key, name, &change, true)
        {
            // A file has a list without the verb of a command.
            let setting = setting?.replacen(" add {", " {", 1);
            let _ = writeln!(options, "    {setting}");
            continue;
        }
        if let Some(word) = flag_word(kind, key, name, &change) {
            let _ = writeln!(options, "    {}", word?);
            continue;
        }
        if let Some(option) =
            crate::codec::node::tmsh_setting(kind, name, &tmsh_change(kind, key, name, &change)?)
        {
            name_options.push(option);
            continue;
        }
        let text = match value {
            Value::Text(text) => quote_field(kind.as_str(), name, text).into_owned(),
            other => tmsh_value(kind, key, name, other)?,
        };
        let _ = writeln!(options, "    {} {text}", tmsh_name(kind, name));
    }
    for option in crate::codec::node::joined(kind, name_options) {
        let _ = writeln!(options, "    {option}");
    }
    let mut body = String::new();
    if let Some(code) = code {
        let Value::Text(text) = code else {
            return Err(path_needed("the code is not text"));
        };
        body.push_str(text.trim_end_matches('\n'));
        body.push('\n');
    }
    // tmsh writes the options of a script after its code, and those of an
    // iRule before it.
    let parts = if crate::codec::script::is_script(kind) {
        [body, options]
    } else {
        [options, body]
    };
    stanza.extend(parts);
    stanza.push_str("}\n");
    Ok(Some(stanza))
}

/// The steps of the operations on one object: the plain commands, then one
/// command for each secret field. tmsh writes the whole line of a command
/// that it cannot read to its logs, so no other setting shares the line. The
/// one exception is a new object that must have the secret, because tmsh
/// refuses its create without one. A new entry of SNMP has its secret too,
/// because the lab showed only this form.
fn object_steps(object: &Observation, ops: &[&Operation]) -> Result<Vec<Step>, Problem> {
    let (secret, plain): (Vec<&Operation>, Vec<&Operation>) = ops
        .iter()
        .copied()
        .partition(|op| matches!(op.change, Change::Secret(_)));
    let (mut with_secret, plain): (Vec<&Operation>, Vec<&Operation>) =
        plain.into_iter().partition(|op| {
            crate::codec::snmp::is_entry(&op.target.kind)
                && matches!(op.change, Change::Create(_))
                && secret.iter().any(|secret| secret.target == op.target)
        });
    let key = &object.key;
    let mut steps: Vec<Step> = commands(object, &plain)?
        .into_iter()
        .map(|command| Step::Tmsh { command })
        .collect();
    let subject = subject(key);
    for op in secret {
        let (Change::Secret(token), Some(name)) = (&op.change, op.field.as_deref()) else {
            continue;
        };
        let kind = &op.target.kind;
        // tmsh logs the value of an option that it does not know.
        let known = field(kind, name).ok_or_else(|| {
            unsupported(
                key,
                format!("the catalogue does not know {name}, so tmsh gets no secret for it"),
            )
        })?;
        let mut step = (format!("modify {subject}"), String::new());
        if op.target.parent.is_some() {
            let is_snmp = crate::codec::snmp::is_entry(kind);
            if !is_snmp && !crate::codec::ssl::is_entry(kind) {
                return Err(unsupported(
                    key,
                    format!("no tmsh command writes a secret of {}", kind.path()),
                ));
            }
            // The first secret of a new entry goes with its other settings.
            let new = with_secret.iter().position(|new| new.target == op.target);
            let mut verb = "modify";
            if let Some(new) = new.map(|at| with_secret.remove(at)) {
                crate::codec::snmp::check(new)?;
                verb = "add";
                step.1 = entry_settings(new)?.join(" ");
            }
            let path = kind.path();
            let word = path.rsplit('/').next().unwrap_or_default();
            let entry = quote(op.target.name.as_deref().unwrap_or_default());
            let _ = write!(step.0, " {word} {verb} {{ {entry} {{");
        } else if crate::new_secrets::needs(&kind.path(), name)
            && let Some(at) = steps.iter().position(
                |step| matches!(step, Step::Tmsh { command } if command.starts_with("create ")),
            )
            && let Step::Tmsh { command } = steps.remove(at)
        {
            let head = format!("create {subject}");
            let settings = command
                .strip_prefix(&head)
                .and_then(|rest| rest.strip_prefix(" { ")?.strip_suffix(" }"))
                .unwrap_or_default();
            step = (head, settings.trim().to_owned());
        }
        steps.push(Step::TmshSecret {
            command: step.0,
            settings: step.1,
            option: known.tmsh.to_string(),
            token: token.clone(),
        });
    }
    // The create of the object comes before the changes of it.
    steps.sort_by_key(|step| !step_command(step).starts_with("create "));
    Ok(steps)
}

/// The command of a tmsh step.
fn step_command(step: &Step) -> &str {
    match step {
        Step::Tmsh { command } | Step::TmshSecret { command, .. } => command,
        _ => "",
    }
}

/// The words of an object after the verb. A setting such as `sys ntp` has no name.
fn subject(key: &ObjectRef) -> String {
    let component = key.kind.as_str();
    match key.name.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => format!("{component} {}", quote(name)),
        None => component.to_owned(),
    }
}

/// The commands of the operations on one object.
fn commands(object: &Observation, ops: &[&Operation]) -> Result<Vec<String>, Problem> {
    let key = &object.key;
    let kind = &key.kind;
    let subject = subject(key);
    // tmsh reads a `?` in this name as a wildcard, also in quotation marks.
    let wildcard = ops.iter().find(|op| {
        let name = op.target.name.as_deref().unwrap_or_default();
        op.target.kind.as_str() == "ltm data-group internal records" && name.contains('?')
    });
    if let Some(op) = wildcard {
        return Err(unsupported(
            key,
            format!("tmsh takes no `?` in the name of {}: use REST", op.target),
        ));
    }
    crate::codec::blocks::check(key, ops)?;
    let (members, ops): (Vec<&Operation>, Vec<&Operation>) =
        ops.iter().copied().partition(|op| is_member(op));
    let (parts, own): (Vec<&Operation>, Vec<&Operation>) =
        ops.into_iter().partition(|op| op.target.parent.is_some());
    if own.iter().any(|op| op.change == Change::Delete) {
        if own.len() > 1 || parts.iter().any(|op| op.change != Change::Delete) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.units.delete",
                format!("{key} is deleted and changed in one draft"),
            ));
        }
        return Ok(vec![format!("delete {subject}")]);
    }
    let mut settings = Vec::new();
    let mut verb = "modify";
    let created = own.iter().any(|op| matches!(op.change, Change::Create(_)));
    for op in &own {
        match (&op.change, op.field.as_deref()) {
            (Change::Create(fields), _) => {
                verb = "create";
                for (field_name, value) in fields {
                    let change = Change::Set(value.clone());
                    settings.push(tmsh_setting(kind, key, field_name, &change, true)?);
                }
            }
            (change, Some(field_name)) => {
                settings.push(tmsh_setting(kind, key, field_name, change, created)?);
            }
            (_, None) => {}
        }
    }
    let mut blocks: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for op in &members {
        if let (Some(block), Some(name)) = (field_of(&op.target), op.field.as_deref()) {
            let setting = tmsh_setting(&op.target.kind, key, name, &op.change, false)?;
            blocks.entry(&block.tmsh).or_default().push(setting);
        }
    }
    let blocks = blocks.into_iter();
    settings.extend(blocks.map(|(block, all)| format!("{block} {{ {} }}", all.join(" "))));
    let mut settings = crate::codec::node::joined(kind, settings);
    let mut entries = entry_clauses(object, &parts)?;
    if verb == "create" {
        settings.append(&mut entries);
    }
    let mut out = Vec::new();
    if verb == "create" || !settings.is_empty() {
        out.push(format!("{verb} {subject} {{ {} }}", settings.join(" ")));
    }
    out.extend(
        entries
            .into_iter()
            .map(|clause| format!("modify {subject} {clause}")),
    );
    Ok(out)
}

/// The word of the collection, the verb, and each entry with its settings.
type Clause = (String, &'static str, Vec<(String, Vec<String>)>);

/// The clauses that change the entries of an object, such as
/// `members add { NAME { ratio 2 } }`. A delete comes first, because a new
/// entry can take the place of an old one.
fn entry_clauses(object: &Observation, parts: &[&Operation]) -> Result<Vec<String>, Problem> {
    let owner = &object.key;
    let mut clauses: Vec<Clause> = Vec::new();
    for op in bigip_planner::parts::by_place(parts) {
        let kind = &op.target.kind;
        let name = op.target.name.as_deref().unwrap_or_default();
        let (verb, settings) = match (&op.change, op.field.as_deref()) {
            (Change::Create(_), _) => {
                let settings = entry_settings(op)?;
                // The entry of the parent goes away with the first own one.
                let verb =
                    if crate::codec::ssl::inherits(object) && crate::codec::ssl::is_entry(kind) {
                        "replace-all-with"
                    } else {
                        "add"
                    };
                (verb, settings)
            }
            (Change::Delete, _) => ("delete", vec![]),
            (change, field) => {
                if !object.parts.values().any(|part| part.key == op.target) {
                    return Err(Problem::new(
                        Class::Invalid,
                        "bigip.units.member",
                        format!("{name} is not in the baseline"),
                    )
                    .target(owner.to_string()));
                }
                let field = field.unwrap_or_default();
                (
                    "modify",
                    vec![entry_setting(kind, owner, field, change, false)?],
                )
            }
        };
        let path = kind.path();
        crate::codec::firewall::check_entry(op)?;
        crate::codec::snmp::check(op)?;
        let supported = path == crate::MEMBER
            || crate::codec::firewall::is_rule(kind)
            || crate::codec::snmp::is_entry(kind)
            || crate::codec::text_entries(&owner.kind).any(|(_, part)| part == *kind);
        if !supported {
            return Err(unsupported(
                owner,
                format!("no tmsh route changes an entry of {path}"),
            ));
        }
        let word = path.rsplit('/').next().unwrap_or_default();
        let at = clauses
            .iter()
            .position(|(w, v, _)| w == word && *v == verb)
            .unwrap_or_else(|| {
                clauses.push((word.to_owned(), verb, vec![]));
                clauses.len() - 1
            });
        let entries = &mut clauses[at].2;
        match entries.iter_mut().find(|(entry, _)| entry == name) {
            Some((_, all)) => all.extend(settings),
            None => entries.push((name.to_owned(), settings)),
        }
    }
    clauses.sort_by_key(|(_, verb, _)| match *verb {
        "delete" => 0,
        "modify" => 1,
        _ => 2,
    });
    Ok(clauses
        .into_iter()
        .map(|(word, verb, entries)| {
            let entries: Vec<String> = entries
                .iter()
                .map(|(name, settings)| match verb {
                    "delete" => quote(name).into_owned(),
                    _ if settings.is_empty() => format!("{} {{ }}", quote(name)),
                    _ => format!("{} {{ {} }}", quote(name), settings.join(" ")),
                })
                .collect();
            format!("{word} {verb} {{ {} }}", entries.join(" "))
        })
        .collect())
}

/// The settings of a new entry.
fn entry_settings(op: &Operation) -> Result<Vec<String>, Problem> {
    let kind = &op.target.kind;
    let Change::Create(fields) = &op.change else {
        return Ok(vec![]);
    };
    let settings = fields
        .iter()
        .filter(|(field, value)| !crate::codec::ssl::needless(kind, field, value))
        .map(|(field, value)| {
            entry_setting(kind, &op.target, field, &Change::Set(value.clone()), true)
        })
        .collect::<Result<_, _>>()?;
    Ok(crate::codec::node::joined(kind, settings))
}

/// One setting of an entry. A flag with two keywords is one of them.
fn entry_setting(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
    new: bool,
) -> Result<String, Problem> {
    if let Some(setting) = crate::codec::dns::tmsh_setting(kind, key, name, change, new) {
        return setting;
    }
    if let Some(setting) = crate::codec::ltm_policy::tmsh_setting(kind, key, name, change, new) {
        return setting;
    }
    if let Some(word) = flag_word(kind, key, name, change) {
        return word;
    }
    let value = tmsh_change(kind, key, name, change)?;
    if let Some(setting) = crate::codec::firewall::tmsh_setting(kind, name, &value) {
        return Ok(setting);
    }
    Ok(crate::codec::node::tmsh_setting(kind, name, &value)
        .unwrap_or_else(|| format!("{} {value}", tmsh_name(kind, name))))
}

fn provisioning_step(op: &Operation) -> Option<Step> {
    let (module, level) = bigip_planner::baseline::provisioning(op)?;
    Some(Step::Tmsh {
        command: format!("modify /sys provision {module} level {}", level.as_str()),
    })
}

fn checked_provision_command(unit: &Unit) -> Option<String> {
    let [op] = unit.operations.as_slice() else {
        return None;
    };
    let step = provisioning_step(op)?;
    if unit.key != op.target || unit.steps.as_slice() != std::slice::from_ref(&step) {
        return None;
    }
    let Step::Tmsh { command } = step else {
        return None;
    };
    Some(command)
}

fn provision_unit(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let [op] = change.operations.as_slice() else {
        return Err(provisioning_unsupported());
    };
    let step = provisioning_step(op).ok_or_else(provisioning_unsupported)?;
    let object = change
        .baselines
        .iter()
        .find(|object| object.key == op.target)
        .ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.units.baseline",
                format!("{} has no provisioning baseline", op.target),
            )
        })?;
    Ok(vec![Unit {
        key: op.target.clone(),
        route: PROVISION_ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: object.provenance.revision,
        baseline_digest: crate::port::baseline_digest(object),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![step],
        footprint: vec!["device.provisioning".into()],
        expect: vec![expect(op)],
        needs: vec![Need {
            kind: bigip_planner::baseline::PROVISION.into(),
            operation: "set-field".into(),
            route: PROVISION_ROUTE.into(),
        }],
        operations: vec![op.clone()],
    }])
}

fn provisioning_unsupported() -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.units.driver",
        "the provisioning route changes the level of one module by itself",
    )
}

/// The units of a change through tmsh: one for each object that the device
/// stores, with a fence.
///
/// # Errors
/// `invalid` for an operation on an object without a baseline, and
/// `unsupported` for a change that the tmsh codec does not write.
pub fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    if change
        .operations
        .iter()
        .any(|op| op.target.kind.path() == bigip_planner::baseline::PROVISION)
    {
        return provision_unit(change);
    }
    let mut owners: Vec<&ObjectRef> = Vec::new();
    for op in &change.operations {
        if !owners.contains(&op.owner()) {
            owners.push(op.owner());
        }
    }
    let mut out = Vec::new();
    for owner in owners {
        let object = change
            .baselines
            .iter()
            .find(|o| &o.key == owner)
            .ok_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.units.baseline",
                    format!("{owner} has no baseline"),
                )
            })?;
        let ops: Vec<&Operation> = change
            .operations
            .iter()
            .filter(|op| op.owner() == owner)
            .collect();
        let merge = merge_stanza(object, &ops)?;
        let route = if merge.is_some() { MERGE_ROUTE } else { ROUTE };
        let steps = match merge {
            Some(stanza) => vec![Step::TmshMerge { stanza }],
            None => object_steps(object, &ops)?,
        };
        // The delete of an object takes its parts with it, in one command.
        let whole = ops.iter().any(|op| goes_whole(op));
        let mut needs: Vec<Need> = ops
            .iter()
            .filter(|op| !whole || goes_whole(op))
            .map(|op| Need {
                kind: crate::codec::recorded_kind(op),
                operation: operation_name(op).into(),
                route: route.into(),
            })
            .collect();
        needs.sort();
        needs.dedup();
        let name = owner.name.as_deref().unwrap_or_default();
        let footprint = ops
            .iter()
            .map(|op| match (&op.field, &op.target.parent) {
                _ if is_member(op) => crate::codec::blocks::footprint(op).unwrap_or_default(),
                (field, Some(_)) => {
                    let kind = op.target.kind.path();
                    let word = kind.rsplit('/').next().unwrap_or_default();
                    let entry = op.target.name.as_deref().unwrap_or_default();
                    let field = field.as_deref().map(|f| format!(".{f}"));
                    format!("{name}.{word}.{entry}{}", field.unwrap_or_default())
                }
                (Some(f), None) => format!("{name}.{f}"),
                (None, None) => name.to_owned(),
            })
            .collect();
        let digest = crate::port::baseline_digest(object);
        let merged = route == MERGE_ROUTE;
        out.push(Unit {
            key: owner.clone(),
            route: route.into(),
            driver: None,
            guarantee: if merged {
                Guarantee::Atomic
            } else {
                Guarantee::AtomicFenced
            },
            baseline: object.provenance.revision,
            fence: if merged {
                String::new()
            } else {
                fence_name(owner, &digest)
            },
            guard: vec![],
            joined: vec![],
            baseline_digest: digest,
            additional_baseline: None,
            steps,
            footprint,
            expect: ops.iter().map(|op| expect(op)).collect(),
            needs,
            operations: ops.into_iter().cloned().collect(),
        });
    }
    Ok(out)
}

impl<C: TmshCarrier> TmshCodec<C> {
    /// The epoch of a key: tmsh gives no revision, so the names of the fences
    /// of the key stand for it. A unit that returns an object to an earlier
    /// state still gets a new fence, because the commit before it added one.
    fn epoch(&self, call: &Call, key: &ObjectRef) -> Result<u64, Problem> {
        let partition = crate::lock::first_folder(key);
        let pattern = format!("/{partition}/{}*", crate::port::fence_prefix(key));
        let text = match self.driver.list(call, "ltm data-group internal", &pattern) {
            Ok(text) => text,
            Err(problem) if problem.class == Class::NotFound => String::new(),
            Err(problem) => return Err(problem.operation("adaptor.load")),
        };
        let mut names: Vec<String> = tmsh::stanzas(&text)
            .0
            .iter()
            .filter_map(|stanza| {
                let words = tmsh::words(&stanza.header);
                (words.len() == 4 && words[..3] == ["ltm", "data-group", "internal"])
                    .then(|| words[3].clone())
            })
            .collect();
        // The records of the fences of roles that cannot make data groups.
        let shared = format!("/{partition}/{}", crate::port::FENCE_GROUP);
        match self.driver.list(call, "ltm data-group internal", &shared) {
            Ok(text) => names.extend(record_names(&text)),
            Err(problem) if problem.class == Class::NotFound => {}
            Err(problem) => return Err(problem.operation("adaptor.load")),
        }
        let prefix = crate::port::fence_prefix(key);
        Ok(crate::port::fence_epoch(
            names
                .iter()
                .map(String::as_str)
                .filter(|name| name.rsplit('/').next().unwrap_or(name).starts_with(&prefix)),
        ))
    }

    /// The path of the data group of the fence: its own, or the group of
    /// the provider that holds its record.
    fn fence_name(unit: &Unit) -> String {
        let group = match unit.fence_form() {
            Fence::Record { group, .. } => group,
            Fence::Group(name) => name,
            Fence::None => "",
        };
        format!("/{}/{group}", unit.partition())
    }

    /// True when the device has this data group.
    fn group_exists(&self, call: &Call, partition: &str, name: &str) -> Result<bool, Problem> {
        let name = format!("/{partition}/{name}");
        match self
            .driver
            .list(call, "ltm data-group internal", &quote(&name))
        {
            Ok(text) => Ok(!text.trim().is_empty()),
            Err(problem) if problem.class == Class::NotFound => Ok(false),
            Err(problem) => Err(problem),
        }
    }

    /// The lines of the `cli transaction` of a unit: the guard, then for
    /// this unit and each joined unit its fence and its changes. This is
    /// where a secret token gets its value.
    fn transaction_lines(
        &self,
        unit: &Unit,
        run: &str,
        attempt: &str,
    ) -> Result<Zeroizing<Vec<String>>, Problem> {
        let mut lines = Zeroizing::new(Vec::new());
        let tmsh = |key: &ObjectRef, step: &Step| match step {
            Step::Tmsh { command } => Ok(command.clone()),
            Step::TmshSecret {
                command,
                settings,
                option,
                token,
            } => self.secret_line(key, (command, settings), option, token),
            _ => Err(Problem::new(
                Class::Invalid,
                "bigip.units.step",
                "a cli transaction carries only tmsh steps",
            )),
        };
        for step in &unit.guard {
            lines.push(tmsh(&unit.key, step)?);
        }
        for one in unit.each() {
            lines.extend(Self::fence_line(one, run, attempt));
            for step in &one.steps {
                lines.push(tmsh(&one.key, step)?);
            }
        }
        Ok(lines)
    }

    /// The command that sets a secret field, with the value of its token.
    fn secret_line(
        &self,
        key: &ObjectRef,
        (command, settings): (&str, &str),
        option: &str,
        token: &SecretToken,
    ) -> Result<String, Problem> {
        let refuse = |reason: &str, message: String| {
            secret::problem(reason, message).delivered(Delivery::NotSent)
        };
        let resolver = self.resolver()?;
        let value = bigip_secrets::resolve(resolver, token)
            .map_err(|error| refuse(error.reason(), error.to_string()))?;
        let text = value
            .reveal_text()
            .ok()
            // tmsh reads `none` as no value, and ends a command at a line
            // break, also in quotes.
            .filter(|text| *text != "none" && !text.chars().any(char::is_control))
            .ok_or_else(|| {
                refuse(
                    "invalid_value",
                    format!("tmsh cannot take the value for {token} on one line"),
                )
            })?;
        super::exact::check(key, option, token, text)?;
        let text = Zeroizing::new(quote(text).into_owned());
        Ok(crate::port::secret_command(
            command,
            settings,
            option,
            text.as_str(),
        ))
    }

    fn resolver(&self) -> Result<&dyn SecretResolver, Problem> {
        self.secrets
            .as_ref()
            .map(|secrets| &*secrets.0)
            .ok_or_else(|| {
                secret::problem("no_resolver", "the tmsh driver has no secret resolver")
                    .delivered(Delivery::NotSent)
            })
    }

    /// Checks that tmsh takes the option of each secret of the unit, before
    /// a value exists: the option goes without a value. tmsh would write the
    /// value of an option that it refuses, by the build or by the role, to
    /// its logs. Only the answer that the value is missing lets the secret go.
    /// The outcome is the end of the attempt.
    fn check_secret_options(&self, call: &Call, unit: &Unit) -> Result<bool, Box<Outcome>> {
        let not_sent = |cause: Problem| {
            Box::new(Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: cause.delivered(Delivery::NotSent),
            })
        };
        let mut found = false;
        for step in unit.each().flat_map(|one| &one.steps) {
            let Step::TmshSecret {
                command,
                settings,
                option,
                ..
            } = step
            else {
                continue;
            };
            if !found {
                self.carries_secrets().map_err(not_sent)?;
            }
            // After the first check, an earlier option had a clear answer, so
            // it changed nothing.
            found = true;
            if !settings.is_empty() {
                self.check_settings(call, unit, (command, settings), option)
                    .map_err(not_sent)?;
            }
            let request = TmshRequest {
                command: Some(format!("{command} {option}")),
                input: None,
                secret: false,
            };
            let answer = self
                .driver
                .run(call, &request, crate::steps::TMSH_READ.class);
            let problem = match answer {
                Err(problem) if asks_for_a_value(&problem) => continue,
                Err(problem) if problem.delivery == Delivery::NotSent => {
                    return Err(not_sent(problem));
                }
                Err(problem) if problem.delivery == Delivery::Answered => {
                    return Err(not_sent(
                        secret::problem(
                            "not_allowed",
                            format!("tmsh does not say that it takes {option} here, so the secret was not sent"),
                        )
                        .target(unit.key.to_string())
                        .native(*problem.native),
                    ));
                }
                // The device took a `modify` of the field with no value, or
                // possibly did. It is outside the fence, so nothing proves
                // that the field is as it was.
                Ok(_) => format!("tmsh accepted {option} without a value"),
                Err(_) => format!("the answer to {option} without a value was lost"),
            };
            return Err(Box::new(Outcome::Refused {
                step: None,
                problem: secret::problem(
                    "refused",
                    format!("{problem}, so the check may have changed the field; the secret was not sent"),
                )
                .target(unit.key.to_string())
                .delivered(Delivery::MaybeDelivered),
            }));
        }
        Ok(found)
    }

    /// Checks that tmsh takes the other settings of a create that has a secret.
    /// tmsh does not name an option that it does not know when the secret has no
    /// value, and it would log the line with the value. So the create goes
    /// without the secret, in a transaction that is never submitted: tmsh must
    /// take it, or say that only the secret is missing.
    fn check_settings(
        &self,
        call: &Call,
        unit: &Unit,
        (command, settings): (&str, &str),
        option: &str,
    ) -> Result<(), Problem> {
        let line = if command.ends_with('{') {
            format!("{command} {settings} }} }}")
        } else {
            format!("{command} {{ {settings} }}")
        };
        let folder = format!("/{}", unit.partition());
        let Err(problem) = self.driver.rehearse(call, &folder, &[line], false) else {
            return Ok(());
        };
        let missing = format!("a value must be provided for \"{option}\"");
        let text = problem.native.text.as_deref().unwrap_or_default();
        if problem.delivery == Delivery::Answered && text.contains(&missing) {
            return Ok(());
        }
        Err(problem)
    }

    /// The line that makes the fence, if the unit has one.
    fn fence_line(unit: &Unit, run: &str, attempt: &str) -> Option<String> {
        match unit.fence_form() {
            Fence::None => None,
            Fence::Group(_) => Some(format!(
                "create ltm data-group internal {} type string records add {{ {} {{ data {} }} }}",
                quote(&Self::fence_name(unit)),
                quote(attempt),
                quote(run)
            )),
            // A record that exists makes the transaction fail, as a data
            // group that exists does.
            Fence::Record { record, .. } => Some(format!(
                "modify ltm data-group internal {} records add {{ {record} {{ data {} }} }}",
                quote(&Self::fence_name(unit)),
                crate::port::fence_record_data(attempt, run)
            )),
        }
    }

    /// Reads the fence in a new session: the attempt and the run in its
    /// record.
    fn read_fence(&self, call: &Call, unit: &Unit) -> Result<Option<(String, String)>, Problem> {
        let form = unit.fence_form();
        if form == Fence::None {
            return Ok(None);
        }
        let name = Self::fence_name(unit);
        let text = match self
            .driver
            .list(call, "ltm data-group internal", &quote(&name))
        {
            Ok(text) => text,
            Err(problem) if problem.class == Class::NotFound => return Ok(None),
            Err(problem) => return Err(problem),
        };
        Ok(match form {
            Fence::Record { record, .. } => named_record_data(&text, record)
                .and_then(|data| crate::port::read_fence_record_data(&data)),
            _ => fence_record(&text),
        })
    }

    /// The outcome of tmsh input that ended with no sign of a failure. tmsh
    /// gives exit status 0 for any input, so the content decides for a merge,
    /// and the fence for a transaction whose change the readback does not
    /// show.
    fn acknowledged(&self, call: &Call, unit: &Unit, run: &str, attempt: &str) -> Outcome {
        let outcome = crate::port::verify(self, call, unit, attempt);
        let Outcome::Committed { readback, .. } = &outcome else {
            return outcome;
        };
        if unit.fence_form() == Fence::None {
            let unfenced = crate::audit::Settled::Unfenced;
            return unit
                .each()
                .map(|one| crate::audit::audit(self, call, one, attempt, unfenced.clone()))
                .find(|audited| !matches!(audited, Outcome::Committed { .. }))
                .unwrap_or(outcome);
        }
        if readback.drift.is_empty() {
            return outcome;
        }
        match self.read_fence(call, unit) {
            Ok(Some((winner, winner_run))) if winner == attempt || winner_run == run => outcome,
            Ok(Some((winner, _))) => Outcome::LostRace { winner },
            fence => Outcome::InDoubt {
                next_check: next_check(),
                receipt: Some(Receipt::Tmsh { submit_sent: true }),
                cause: fence.err().unwrap_or_else(|| {
                    Problem::new(
                        Class::Unavailable,
                        "bigip.commit.unknown",
                        "tmsh reported no failure, and the device shows neither the change nor its fence",
                    )
                    .delivered(Delivery::MaybeDelivered)
                }),
            },
        }
    }

    fn by_fence(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        cause: Problem,
    ) -> Outcome {
        self.fenced(call, unit, run, attempt)
            .unwrap_or_else(|| in_doubt(cause))
    }

    /// The outcome of a refusal by tmsh. A `submit` commits the lines that
    /// tmsh took, also after it refused another, so the device tells whether
    /// nothing changed.
    fn after_refusal(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        cause: Problem,
    ) -> Outcome {
        if let Some(outcome) = self.fenced(call, unit, run, attempt) {
            return outcome;
        }
        match crate::audit::untouched(self, call, unit) {
            Ok(true) => Outcome::Refused {
                step: None,
                problem: cause,
            },
            Ok(false) => in_doubt(cause.delivered(Delivery::MaybeDelivered)),
            Err(problem) => in_doubt(problem.caused_by(cause)),
        }
    }

    /// The outcome that the fences of a unit and its joined units show, or
    /// `None` when the device has none of them.
    fn fenced(&self, call: &Call, unit: &Unit, run: &str, attempt: &str) -> Option<Outcome> {
        for one in unit.each() {
            match self.read_fence(call, one) {
                Ok(Some((winner, winner_run))) if winner == attempt || winner_run == run => {
                    // tmsh shows no generation, so a field that does not show
                    // the after-image cannot be told apart from a later write.
                    return Some(crate::audit::fenced(self, call, unit, attempt, &winner));
                }
                Ok(Some((winner, _))) => return Some(Outcome::LostRace { winner }),
                Ok(None) => {}
                Err(problem) => return Some(in_doubt(problem)),
            }
        }
        None
    }
}

fn in_doubt(cause: Problem) -> Outcome {
    Outcome::InDoubt {
        next_check: next_check(),
        receipt: Some(Receipt::Tmsh { submit_sent: true }),
        cause,
    }
}

/// Refuses a merge into an object that exists: it changes the object
/// without a fence. Content stages as a new object, named by its digest, and
/// a fenced unit then changes the references to it.
///
/// # Errors
/// `unsupported` for a merge with an operation other than a create.
pub fn check_merge(unit: &Unit) -> Result<(), Problem> {
    let merged = unit
        .steps
        .iter()
        .any(|step| matches!(step, Step::TmshMerge { .. }));
    let creates = unit
        .operations
        .iter()
        .all(|op| matches!(op.change, Change::Create(_)));
    if merged && !creates {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.content.unfenced-merge",
            "a merge into an object that exists changes it without a fence: \
             stage the content as a new object and change the references to it",
        )
        .target(unit.key.to_string()));
    }
    Ok(())
}

/// Whether tmsh does not take a word of the component itself, such as for a module
/// that is not provisioned. That says nothing about an object.
fn is_no_kind(kind: &Kind, problem: &Problem) -> bool {
    problem.code == "bigip.tmsh.error"
        && problem.class == Class::Refused
        && problem.native.message_id.is_none()
        && problem.native.text.as_deref().is_some_and(|text| {
            text.contains("unexpected argument")
                && text
                    .split('"')
                    .skip(1)
                    .step_by(2)
                    .any(|word| kind.as_str().split(' ').any(|part| part == word))
        })
}

fn no_kind(kind: &Kind, reply: Problem) -> Problem {
    Problem {
        class: Class::Unsupported,
        code: "bigip.tmsh.no-kind".into(),
        message: format!(
            "tmsh on this device does not have {}, because of its version, its modules or the role of the account",
            kind.path()
        ),
        ..reply
    }
}

/// True when the answer to an option without its value says that the value is
/// missing. Any other text is a refusal: tmsh logs the value of an option
/// that it does not take, so an unclear answer sends nothing.
fn asks_for_a_value(problem: &Problem) -> bool {
    problem.delivery == Delivery::Answered
        && problem.native.message_id.is_none()
        && problem.native.text.as_deref().is_some_and(|text| {
            let text = text.to_lowercase();
            text.contains("syntax error")
                && ["missing", "required", "requires"]
                    .iter()
                    .any(|word| text.contains(word))
                && !text.contains("unexpected argument")
        })
}

/// The records of the data groups in tmsh text, in order: the name and the
/// data of each record. A record without data has empty data.
fn records(text: &str) -> Vec<(String, String)> {
    let inner = |value: &str| {
        let value = value.trim();
        let value = value.strip_prefix('{').unwrap_or(value);
        value.strip_suffix('}').unwrap_or(value).to_owned()
    };
    tmsh::stanzas(text)
        .0
        .iter()
        .flat_map(|stanza| tmsh::settings(&stanza.body))
        .filter(|setting| setting.key == "records")
        .flat_map(|setting| tmsh::settings(&inner(&setting.value)))
        .map(|record| {
            let data = tmsh::settings(&inner(&record.value))
                .into_iter()
                .find(|setting| setting.key == "data")
                .map_or_else(String::new, |setting| {
                    tmsh::unquote(&setting.value).to_owned()
                });
            (tmsh::unquote(&record.key).to_owned(), data)
        })
        .collect()
}

/// The names of the records of a data group in tmsh text.
fn record_names(text: &str) -> Vec<String> {
    records(text).into_iter().map(|(name, _)| name).collect()
}

/// The data of one named record of a data group in tmsh text.
fn named_record_data(text: &str, record: &str) -> Option<String> {
    records(text)
        .into_iter()
        .find(|(name, _)| name == record)
        .map(|(_, data)| data)
}

/// The first record of a data group in tmsh text: its name and its data.
fn fence_record(text: &str) -> Option<(String, String)> {
    records(text).into_iter().next()
}

impl<C: TmshCarrier> TmshCodec<C> {
    fn provision_ready(&self, call: &Call) -> Result<crate::baseline::Readiness, Problem> {
        self.baseline_readiness(call)?
            .filter(|state| {
                state.mcp_phase.as_deref() == Some("running") && state.provision == Some(true)
            })
            .ok_or_else(|| {
                Problem::new(
                    Class::Unavailable,
                    "bigip.commit.unknown",
                    "the device has not reported readiness for provisioning",
                )
            })
    }

    fn provision_submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        if let Some(refused) = crate::port::unguarded(unit) {
            return refused;
        }
        let Some(command) = checked_provision_command(unit) else {
            return not_sent(provisioning_unsupported());
        };
        if let Err(cause) = self.provision_ready(call) {
            return not_sent(cause);
        }
        let current = match crate::read_codec(
            call,
            "provisioning",
            self,
            &crate::Read::keys([unit.key.clone()]),
        ) {
            Ok(current) => current,
            Err(cause) => return not_sent(cause),
        };
        if current
            .observation(&unit.key)
            .is_none_or(|object| crate::port::baseline_digest(object) != unit.baseline_digest)
        {
            return Outcome::NotCommitted {
                proof: Proof::Stale,
                cause: Problem::new(
                    Class::Stale,
                    "bigip.preview.changed",
                    "the provisioning baseline changed before submission",
                )
                .target(unit.key.to_string()),
            };
        }
        let sent = Receipt::Provisioning {
            sent: true,
            acknowledged: false,
        };
        if let Err(cause) = recorder.receipt(attempt, &sent) {
            return not_sent(cause);
        }
        let request = TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        };
        match self
            .driver
            .run(call, &request, bigip_call::RetryClass::Once)
        {
            Err(cause) if cause.delivery == Delivery::NotSent => return not_sent(cause),
            Err(cause) => return provision_pending(Some(&sent), cause),
            Ok(_) => {}
        }
        let acknowledged = Receipt::Provisioning {
            sent: true,
            acknowledged: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &acknowledged) {
            return provision_pending(Some(&sent), cause);
        }
        // The device restarts services after a module change, so its reads can
        // also fail for a time.
        let settled = crate::task::wait(
            call,
            crate::task::LIMIT,
            |outcome: &Outcome| matches!(outcome, Outcome::InDoubt { .. }),
            || Ok(self.provision_resolve(call, unit, attempt, Some(&acknowledged))),
        );
        settled.unwrap_or_else(|cause| provision_pending(Some(&acknowledged), cause))
    }

    fn provision_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let acknowledged = match receipt {
            Some(Receipt::Provisioning {
                sent: true,
                acknowledged,
            }) => *acknowledged,
            Some(Receipt::Single {
                step: 1,
                sent: true,
            }) => false,
            _ => return provision_pending(receipt, provisioning_unsupported()),
        };
        if checked_provision_command(unit).is_none() {
            return provision_pending(receipt, provisioning_unsupported());
        }
        let readback =
            match crate::audit::audit(self, call, unit, attempt, crate::audit::Settled::Unfenced) {
                Outcome::Committed { readback, .. } => readback,
                Outcome::InDoubt { cause, .. } => return provision_pending(receipt, cause),
                _ => return provision_pending(receipt, provisioning_unsupported()),
            };
        match self.provision_ready(call) {
            Ok(ready) if ready.configuration_ready() && acknowledged => Outcome::Committed {
                attempt: attempt.into(),
                readback,
            },
            Ok(ready) if ready.configuration_ready() => Outcome::Satisfied { readback },
            Ok(_) => provision_pending(
                receipt,
                Problem::new(
                    Class::Unavailable,
                    "bigip.commit.unknown",
                    "the module level matches but configuration readiness has not returned",
                ),
            ),
            Err(cause) => provision_pending(receipt, cause),
        }
    }
}

fn provision_pending(receipt: Option<&Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        next_check: next_check(),
        receipt: receipt.cloned(),
        cause: cause.delivered(Delivery::MaybeDelivered),
    }
}

impl<C: TmshCarrier> Transactions for TmshCodec<C> {
    fn lock(
        &self,
        call: &Call,
        op: crate::lock::LockOp<'_>,
        key: &ObjectRef,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        let lines: Vec<String> = crate::lock::changes(op, key, token, expiry)?
            .iter()
            .filter_map(|change| match change.tmsh() {
                Step::Tmsh { command } => Some(command),
                _ => None,
            })
            .collect();
        self.driver
            .transaction(call, &format!("/{}", crate::lock::partition(key)), &lines)
            .map(drop)
            .map_err(|cause| crate::lock::refusal(op, key, cause).operation("adaptor.lock"))
    }

    fn holds(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<bool, Problem> {
        crate::lock::check_token(token)?;
        let name = format!(
            "/{}/{}",
            crate::lock::partition(key),
            crate::lock::held_group(key, token)
        );
        match self.driver.list(call, "ltm data-group internal", &name) {
            Ok(_) => Ok(true),
            Err(problem)
                if problem.class == Class::NotFound
                    || problem.native.message_id.as_deref() == Some(crate::MISSING_ID) =>
            {
                Ok(false)
            }
            Err(problem) => Err(problem),
        }
    }

    fn holder(&self, call: &Call, key: &ObjectRef) -> Result<Option<crate::lock::Holder>, Problem> {
        let name = format!(
            "/{}/{}",
            crate::lock::partition(key),
            crate::lock::lock_group(key)
        );
        match self.driver.list(call, "ltm data-group internal", &name) {
            Ok(text) => Ok(crate::lock::holder(&records(&text))),
            Err(problem)
                if problem.class == Class::NotFound
                    || problem.native.message_id.as_deref() == Some(crate::MISSING_ID) =>
            {
                Ok(None)
            }
            Err(problem) => Err(problem),
        }
    }

    fn release_steps(&self, held: &[(ObjectRef, String)]) -> Result<Vec<Step>, Problem> {
        let mut steps = Vec::new();
        for (key, token) in held {
            steps.extend(
                crate::lock::release(key, token)?
                    .iter()
                    .map(crate::lock::GroupChange::tmsh),
            );
        }
        Ok(steps)
    }

    fn tmsh(&self) -> bool {
        true
    }

    /// The carrier protects the input of tmsh, and the codec has a resolver.
    fn carries_secrets(&self) -> Result<(), Problem> {
        self.driver.protects_input()?;
        self.resolver().map(drop)
    }

    fn owns(&self, unit: &Unit) -> bool {
        let tmsh = [
            ROUTE,
            MERGE_ROUTE,
            PROVISION_ROUTE,
            bigip_planner::baseline::software::ROUTE,
            bigip_planner::baseline::software_boot::ROUTE,
            bigip_planner::baseline::network::ROUTE,
            crate::copy::GENERATION_ROUTE,
            crate::codec::firewall::ROUTE,
        ];
        let waf = [crate::codec::asm::ROUTE, crate::copy::WAF_COPY_ROUTE];
        let route = unit.route.as_str();
        bigip_planner::baseline::step::is_route(route)
            || (tmsh.contains(&route) && !unit.steps.iter().any(|s| matches!(s, Step::Rest { .. })))
            || (waf.contains(&route) && self.asm.is_some())
            || crate::codec::zonerunner::owns(unit)
            || (crate::codec::tmui::owns(unit) && self.tmui.is_some())
    }

    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::software_boot::KIND)
        {
            return self.software_boot_units(change);
        }
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::network::KIND)
        {
            return network::units(change);
        }
        if change
            .operations
            .iter()
            .any(|op| bigip_planner::baseline::step::is_step(&op.target.kind))
        {
            return device_step::units(change);
        }
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::software::KIND)
        {
            return software::units(change);
        }
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::PROVISION)
        {
            return provision_unit(change);
        }
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::onboarding::KIND)
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "Declarative Onboarding requires an iControl REST source",
            ));
        }
        if change
            .operations
            .iter()
            .any(|op| crate::codec::iapps::is_iapp_kind(&op.target.kind))
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "classic iApps engines require an iControl REST source",
            ));
        }
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::extensions::KIND)
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "iApps LX package management requires an iControl REST source",
            ));
        }
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_application::iapps_lx::KIND)
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "iApps LX workload changes require an iControl REST source",
            ));
        }
        let (tmui, rest) =
            crate::codec::rest::split_by(change, |key| crate::codec::tmui::is_tmui(&key.kind));
        if self.tmui.is_none() {
            crate::codec::tmui::refuse(&tmui)?;
        }
        let (zonerunner, rest) = crate::codec::rest::split_by(&rest, |key| {
            crate::codec::zonerunner::is_zonerunner(&key.kind)
        });
        let (waf, rest) =
            crate::codec::rest::split_by(&rest, |key| crate::codec::asm::is_waf(&key.kind));
        let mut out = units(&rest)?;
        if !zonerunner.operations.is_empty() {
            out.extend(crate::codec::zonerunner::units(&zonerunner)?);
        }
        out.extend(crate::codec::tmui::units(&tmui)?);
        if !waf.operations.is_empty() {
            self.asm_or_refuse()?;
            out.extend(crate::codec::asm::units(&waf)?);
        }
        Ok(out)
    }

    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        if unit.route == PROVISION_ROUTE {
            return self.provision_submit(call, unit, attempt, recorder);
        }
        if unit.route == bigip_planner::baseline::software_boot::ROUTE {
            return self.submit_software_boot(call, unit, attempt, recorder);
        }
        if unit.route == bigip_planner::baseline::software::ROUTE {
            return self.submit_software(call, unit, attempt, recorder);
        }
        if unit.route == bigip_planner::baseline::network::ROUTE {
            return self.submit_network(call, unit, attempt, recorder);
        }
        if bigip_planner::baseline::step::is_route(&unit.route) {
            return self.submit_step(call, unit, attempt, recorder);
        }
        if unit.route == crate::codec::firewall::ROUTE {
            return crate::codec::firewall::submit(self, call, unit, attempt, recorder);
        }
        if crate::codec::zonerunner::owns(unit) {
            return self.zonerunner(|zr| zr.submit(call, unit, attempt, recorder, self));
        }
        if let (true, Some(tmui)) = (crate::codec::tmui::owns(unit), &self.tmui) {
            return tmui.submit(call, unit, attempt, recorder, self);
        }
        let merge = matches!(unit.steps.as_slice(), [Step::TmshMerge { .. }]);
        if let Some(refused) =
            crate::port::unguarded(unit).filter(|_| merge || unit.route == crate::codec::asm::ROUTE)
        {
            return refused;
        }
        if let Some(staged) = self.stage(call, unit, attempt, recorder) {
            return staged;
        }
        if unit.route == crate::codec::asm::ROUTE {
            return match self.asm_or_refuse() {
                Ok(waf) => waf.submit(call, unit, attempt, recorder, self),
                Err(cause) => Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause,
                },
            };
        }
        if let [Step::TmshMerge { stanza }] = unit.steps.as_slice() {
            return self.submit_merge(call, unit, attempt, recorder, stanza);
        }
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        let secret = match self.check_secret_options(call, unit) {
            Ok(secret) => secret,
            Err(outcome) => return *outcome,
        };
        let lines = match crate::copy::with_generations(unit, |partition, name| {
            self.group_exists(call, partition, name)
        })
        .and_then(|resolved| self.transaction_lines(&resolved, run, attempt))
        {
            Ok(lines) => lines,
            Err(cause) => return not_sent(cause),
        };
        let folder = format!("/{}", unit.partition());
        let rehearsed = self.driver.rehearse(call, &folder, &lines, secret);
        drop(lines);
        let rehearsed = match rehearsed {
            Ok(rehearsed) => rehearsed,
            Err(cause) if cause.delivery == Delivery::NotSent => return not_sent(cause),
            Err(cause) if cause.native.message_id.as_deref() == Some(EXISTS) => {
                return self.after_refusal(call, unit, run, attempt, cause);
            }
            Err(problem) => {
                return Outcome::Refused {
                    step: None,
                    problem,
                };
            }
        };
        // The input goes as one piece, so the `submit` line is possibly sent
        // as soon as any of it is.
        let receipt = Receipt::Tmsh { submit_sent: true };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return not_sent(cause);
        }
        match self
            .driver
            .commit(call, rehearsed)
            .map_err(crate::port::commit_error)
        {
            Ok(_) => self.acknowledged(call, unit, run, attempt),
            Err(cause) if cause.delivery == Delivery::NotSent => not_sent(cause),
            Err(cause) if cause.delivery == Delivery::MaybeDelivered => {
                self.by_fence(call, unit, run, attempt, cause)
            }
            Err(cause) => self.after_refusal(call, unit, run, attempt, cause),
        }
    }

    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        if unit.route == bigip_planner::baseline::software_boot::ROUTE {
            return self.resolve_software_boot(call, unit, attempt, receipt);
        }
        if unit.route == bigip_planner::baseline::software::ROUTE {
            return self.resolve_software(call, unit, attempt, receipt);
        }
        if unit.route == bigip_planner::baseline::network::ROUTE {
            return self.resolve_network(call, unit, attempt, receipt);
        }
        if bigip_planner::baseline::step::is_route(&unit.route) {
            return self.resolve_step(call, unit, attempt, receipt);
        }
        if unit.route == crate::codec::firewall::ROUTE {
            return crate::codec::firewall::resolve(self, call, unit, attempt, receipt);
        }
        if crate::codec::zonerunner::owns(unit) {
            return self.zonerunner(|zr| zr.resolve(call, unit, attempt, self));
        }
        if let (true, Some(tmui)) = (crate::codec::tmui::owns(unit), &self.tmui) {
            return tmui.resolve(call, unit, attempt, receipt, self, &|call| {
                self.request_limit(call)
            });
        }
        if unit.route == crate::codec::asm::ROUTE
            && let Some(waf) = &self.asm
        {
            return waf.resolve(call, unit, attempt, receipt, self);
        }
        if unit.route == crate::copy::WAF_COPY_ROUTE
            && let Some(waf) = &self.asm
        {
            return waf.resolve_copy(
                call,
                unit.key.name.as_deref().unwrap_or_default(),
                attempt,
                receipt,
            );
        }
        if !receipt.is_some_and(Receipt::sent) {
            return crate::audit::audit(
                self,
                call,
                unit,
                attempt,
                crate::audit::Settled::NotCommitted(
                    Proof::NotSent,
                    Problem::new(
                        Class::Unavailable,
                        "bigip.attempt.not-sent",
                        "the submit line was not sent",
                    ),
                ),
            );
        }
        if unit.route == PROVISION_ROUTE {
            return self.provision_resolve(call, unit, attempt, receipt);
        }
        if matches!(receipt, Some(Receipt::Merge { .. })) || unit.route == MERGE_ROUTE {
            // A merge has no fence: the readback alone tells whether it
            // applied.
            return crate::audit::audit(self, call, unit, attempt, crate::audit::Settled::Unfenced);
        }
        let lost = Problem::new(
            Class::Unavailable,
            "bigip.commit.unknown",
            "the submit line was possibly delivered",
        )
        .delivered(Delivery::MaybeDelivered);
        self.by_fence(call, unit, run, attempt, lost)
    }

    fn fence_epoch(&self, call: &Call, key: &ObjectRef) -> Result<Option<u64>, Problem> {
        if bigip_planner::baseline::step::is_step(&key.kind) {
            return Ok(None);
        }
        if matches!(
            key.kind.path().as_str(),
            bigip_planner::baseline::PROVISION
                | bigip_planner::baseline::software::KIND
                | bigip_planner::baseline::software_boot::KIND
                | bigip_planner::baseline::network::KIND
        ) {
            return Ok(None);
        }
        self.epoch(call, key).map(Some)
    }

    fn revoke(&self, call: &Call, unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem> {
        if bigip_planner::baseline::step::is_route(&unit.route)
            && receipt.is_some_and(Receipt::sent)
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "a device step cannot be revoked by this route",
            ));
        }
        if unit.route == bigip_planner::baseline::network::ROUTE
            && receipt.is_some_and(Receipt::sent)
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "an appliance DNS or NTP change cannot be revoked by this route",
            ));
        }
        if crate::codec::zonerunner::owns(unit) {
            return self.zonerunner(|zr| zr.revoke(call, unit));
        }
        if matches!(
            unit.route.as_str(),
            bigip_planner::baseline::software::ROUTE
                | bigip_planner::baseline::software_boot::ROUTE
        ) && receipt.is_some_and(Receipt::sent)
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "an appliance software install or reboot cannot be revoked by this route",
            ));
        }
        if unit.route == PROVISION_ROUTE && receipt.is_some_and(Receipt::sent) {
            return Err(provisioning_unsupported());
        }
        // A `cli transaction` whose session closed before `submit` is gone.
        Ok(())
    }

    fn unstage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        let name = unit.key.name.as_deref().unwrap_or_default();
        let command = if unit.route == crate::copy::WAF_COPY_ROUTE {
            if self.generations(call, &unit.key)?.iter().any(|g| g == name) {
                return Ok(());
            }
            return self.asm_or_refuse()?.remove_copy(call, name);
        } else if let Some(draft) = crate::copy::made_draft(unit) {
            format!(
                "delete {} {}",
                draft.kind.as_str(),
                quote(draft.name.as_deref().unwrap_or_default())
            )
        } else {
            return Ok(());
        };
        let request = TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        };
        match self
            .driver
            .run(call, &request, crate::steps::TMSH_RELEASE.class)
        {
            Err(problem) if problem.class != Class::NotFound => Err(problem),
            _ => Ok(()),
        }
    }

    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        // ZoneRunner has no fence to remove: its fence is a prerequisite or
        // a digest.
        if crate::codec::zonerunner::owns(unit) || crate::codec::tmui::owns(unit) {
            return Ok(());
        }
        // The old copies go after the window. A copy that stays is one that
        // no traffic uses, so the release goes on.
        if unit.route == crate::copy::WAF_COPY_ROUTE {
            let _ = self.remove_old_copies(call, unit);
        }
        if unit.route == crate::codec::asm::ROUTE {
            return self.asm_or_refuse()?.release(call, unit);
        }
        if unit.fence.is_empty() {
            return Ok(());
        }
        let command = match unit.fence_form() {
            Fence::Record { record, .. } => format!(
                "modify ltm data-group internal {} records delete {{ {record} }}",
                quote(&Self::fence_name(unit))
            ),
            _ => format!(
                "delete ltm data-group internal {}",
                quote(&Self::fence_name(unit))
            ),
        };
        let request = TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        };
        match self
            .driver
            .run(call, &request, crate::steps::TMSH_RELEASE.class)
        {
            Err(problem) if problem.class != Class::NotFound => Err(problem),
            _ => Ok(()),
        }
    }
}

/// The value of `request-timeout` in a `list sys httpd` reply.
fn request_timeout(text: &str) -> Option<u64> {
    tmsh::stanzas(text)
        .0
        .iter()
        .flat_map(|stanza| tmsh::settings(&stanza.body))
        .find(|setting| setting.key == "request-timeout")?
        .value
        .parse()
        .ok()
}

#[cfg(test)]
#[test]
fn the_request_limit_of_the_gui_comes_from_sys_httpd() {
    assert_eq!(
        request_timeout("sys httpd {\n    request-timeout 300\n}\n"),
        Some(300)
    );
    assert_eq!(request_timeout("sys httpd { }\n"), None);
}

#[cfg(test)]
fn pending_create_intent() -> crate::baseline::ha::GroupSync {
    use crate::baseline::ha::{GroupAudit, GroupSync, Revision};
    let revision = |id| Revision {
        originator: "/Common/writer".into(),
        id,
        device_data_id: 0,
        timestamp: 100 + id,
    };
    GroupSync {
        writer: "a".into(),
        previous: revision(1),
        target: GroupAudit {
            group: "/Common/proof".into(),
            peers: [
                ("a".into(), "/Common/writer".into()),
                ("b".into(), "/Common/receiver".into()),
            ]
            .into(),
            expected: revision(2),
        },
    }
}

#[cfg(test)]
#[test]
fn stock_created_pool_requires_one_whole_object_change() {
    use crate::baseline::ha::{DeltaEntry, ReviewedPoolBalancing};
    use serde_json::json;

    let intent = pending_create_intent();
    let expected = DeltaEntry::empty_pool_created(
        "/Test/new_pool",
        "reviewed",
        ReviewedPoolBalancing::RoundRobin,
    );
    let mut wire = json!([{
        "kind": "pool",
        "object": expected.object,
        "changes": [{"field": "empty-pool", "before": null, "after": expected.after}]
    }]);
    let read = |value: &serde_json::Value| {
        decode_pending_native_delta(&serde_json::to_vec(value).unwrap(), &intent)
    };
    let delta = read(&wire).unwrap().unwrap();
    assert_eq!(delta.entries, [expected.clone()].into());
    let fence = DeltaEntry::transaction_fence_created(
        "/Test/bigip_fence_12fefe012345_0123456789abcdef",
        "run-0000000000000001",
        "run-0000000000000001.1",
    );
    let fence_wire = json!({
        "kind": "fence",
        "object": fence.object,
        "changes": [{"field": "transaction-fence", "before": null, "after": fence.after}]
    });
    assert!(read(&json!([fence_wire.clone()])).is_err());
    let mut fenced = json!([wire[0], fence_wire]);
    assert_eq!(
        read(&fenced).unwrap().unwrap().entries,
        [expected, fence.clone()].into()
    );
    let monitor = DeltaEntry::default_http_monitor_created("/Test/probe", 5, 19);
    let fenced_monitor = json!([{
        "kind": "monitor", "object": monitor.object,
        "changes": [{"field": "default-http-monitor", "before": null, "after": monitor.after}]
    }, fenced[1]]);
    assert_eq!(
        read(&fenced_monitor).unwrap().unwrap().entries,
        [monitor, fence.clone()].into()
    );
    let request = DeltaEntry::http_request_monitor_created(
        "/Test/request",
        5,
        19,
        r"GET /health HTTP/1.1\r\nHost: shop.estate.test\r\nConnection: close\r\n\r\n",
        r"^HTTP/1\.[01] 200 ",
    )
    .unwrap();
    let fenced_request = json!([{
        "kind": "monitor", "object": request.object,
        "changes": [{"field": "http-request-monitor", "before": null, "after": request.after}]
    }, fenced[1]]);
    assert_eq!(
        read(&fenced_request).unwrap().unwrap().entries,
        [request, fence].into()
    );
    fenced[1]["changes"][0]["before"] = json!(vec![0; 32]);
    assert!(read(&fenced).is_err());
    wire[0]["changes"][0]["before"] = json!(vec![0; 32]);
    assert!(read(&wire).is_err());
    wire[0]["changes"][0]["before"] = json!(null);
    wire[0]["changes"].as_array_mut().unwrap().push(json!({
        "field": "description",
        "before": vec![0; 32],
        "after": vec![1; 32],
    }));
    assert!(read(&wire).is_err());
}

#[cfg(test)]
#[test]
fn a_created_client_ssl_profile_has_one_complete_change() {
    use crate::baseline::ha::DeltaEntry;
    use serde_json::json;

    let profile = DeltaEntry::client_ssl_profile_created(
        "/Test/new_profile",
        "/Common/f5-default",
        "estate",
        "/Common/default.crt",
        "/Common/default.key",
    );
    let fence = DeltaEntry::transaction_fence_created(
        "/Test/bigip_fence_12fefe012345_0123456789abcdef",
        "run-0000000000000001",
        "run-0000000000000001.1",
    );
    let mut wire = json!([
        {"kind": "client-ssl", "object": profile.object,
         "changes": [{"field": "client-ssl-profile", "before": null, "after": profile.after}]},
        {"kind": "fence", "object": fence.object,
         "changes": [{"field": "transaction-fence", "before": null, "after": fence.after}]}
    ]);
    let intent = pending_create_intent();
    let read = |value: &serde_json::Value| {
        decode_pending_native_delta(&serde_json::to_vec(value).unwrap(), &intent)
    };
    assert_eq!(
        read(&json!([wire[0]])).unwrap().unwrap().entries,
        [profile.clone()].into()
    );
    assert_eq!(
        read(&wire).unwrap().unwrap().entries,
        [profile, fence].into()
    );
    wire[0]["changes"][0]["before"] = json!(vec![1; 32]);
    assert!(read(&wire).is_err());
}

#[cfg(test)]
#[test]
fn the_client_ssl_conditional_create_requires_receiver_absence() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use bigip_transport::TmshReply;
    use serde_json::json;

    use crate::baseline::ha::{DeltaEntry, GroupWriter};

    struct Observed {
        group: serde_json::Value,
        delta: serde_json::Value,
    }

    impl TmshCarrier for Observed {
        fn protects_replies(&self) -> bool {
            true
        }

        fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
            let command = request.command.as_deref().unwrap();
            let stdout = if command == "show sys version" {
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into()
            } else {
                let script = command
                    .strip_prefix("run util bash -c 'bash <(echo ")
                    .unwrap()
                    .split_once(" |")
                    .unwrap()
                    .0;
                let script = String::from_utf8(STANDARD.decode(script).unwrap()).unwrap();
                let reply = if script.contains("/usr/bin/python3 -Es -") {
                    &self.delta
                } else {
                    assert!(script.contains("/usr/bin/python -Es -"));
                    &self.group
                };
                format!("{reply}\n__bigip_shell_status=0\n")
            };
            Ok(TmshReply {
                stdout,
                exit: Some(0),
                ..TmshReply::default()
            })
        }
    }

    let intent = pending_create_intent();
    let profile = DeltaEntry::client_ssl_profile_created(
        "/Test/new_profile",
        "/Common/f5-default",
        "estate",
        "/Common/default.crt",
        "/Common/default.key",
    );
    let codec = TmshCodec::new(Observed {
        group: json!({
            "groups": "cm device-group /Common/proof {\n auto-sync disabled\n full-load-on-sync false\n type sync-only\n devices {\n /Common/writer { }\n /Common/receiver { }\n }\n}",
            "devices": "cm device /Common/writer {\n self-device true\n}\ncm device /Common/receiver {\n self-device false\n}\n",
            "rows": [
                {"group": "/Common/proof", "device": "/Common/writer", "revision": intent.target.expected},
                {"group": "/Common/proof", "device": "/Common/receiver", "revision": intent.previous},
            ]
        }),
        delta: json!([{
            "kind": "client-ssl",
            "object": profile.object,
            "changes": [{"field": "client-ssl-profile", "before": null, "after": profile.after}]
        }]),
    });
    let call = Call::new();
    assert!(codec.pending_delta(&call, &intent).is_err());
    let mut observed = None;
    let pending = codec
        .pending_delta_with_predecessor(&call, &intent, &mut |object, expected| {
            assert_eq!(expected, crate::baseline::ha::PredecessorObject::Absent);
            assert!(observed.replace(object.clone()).is_none());
            Ok(true)
        })
        .unwrap()
        .unwrap();
    assert_eq!(
        observed,
        Some(ObjectRef::new("ltm/profile/client-ssl", &profile.object))
    );
    assert_eq!(pending.entries, [profile].into());
}

#[cfg(test)]
#[test]
fn the_first_waf_draft_includes_its_implicitly_created_folder() {
    use crate::baseline::ha::DeltaEntry;
    use serde_json::json;

    let intent = pending_create_intent();
    let draft =
        DeltaEntry::waf_policy_draft_created("/Test/Drafts/shop", "protect", "/Common/shop-waf");
    let folder = DeltaEntry::policy_draft_folder_created("/Test/Drafts", &intent.target.group);
    let mut wire = json!([
        {"kind": "waf-draft", "object": draft.object,
         "changes": [{"field": "waf-draft", "before": null, "after": draft.after}]},
        {"kind": "draft-folder", "object": folder.object,
         "changes": [{"field": "draft-folder", "before": null, "after": folder.after}]}
    ]);
    let read = |value: &serde_json::Value| {
        decode_pending_native_delta(&serde_json::to_vec(value).unwrap(), &intent)
    };
    assert_eq!(
        read(&wire).unwrap().unwrap().entries,
        [draft.clone(), folder.clone()].into()
    );
    let fence = DeltaEntry::transaction_fence_created(
        "/Test/bigip_fence_aaaaaaaaaaaa_bbbbbbbbbbbbbbbb",
        "run-0000000000000001",
        "run-0000000000000001.1",
    );
    let receipt = json!({"kind": "fence", "object": fence.object,
        "changes": [{"field": "transaction-fence", "before": null, "after": fence.after}]});
    assert_eq!(
        read(&json!([wire[0], receipt])).unwrap().unwrap().entries,
        [draft.clone(), fence.clone()].into(),
    );
    assert_eq!(
        read(&json!([wire[0], wire[1], receipt]))
            .unwrap()
            .unwrap()
            .entries,
        [draft, folder, fence].into(),
    );
    let mut foreign_receipt = receipt;
    foreign_receipt["object"] = json!("/Other/bigip_fence_aaaaaaaaaaaa_bbbbbbbbbbbbbbbb");
    assert!(read(&json!([wire[0], foreign_receipt])).is_err());
    assert!(read(&json!([wire[0]])).is_err());
    wire[1]["object"] = json!("/Other/Drafts");
    assert!(read(&wire).is_err());
}

#[cfg(test)]
#[test]
fn waf_publication_pairs_the_exact_draft_removal_with_the_created_policy() {
    use crate::baseline::ha::DeltaEntry;
    use serde_json::json;

    let intent = pending_create_intent();
    let draft =
        DeltaEntry::waf_policy_draft_removed("/Test/Drafts/shop", "protect", "/Common/shop-waf");
    let policy = DeltaEntry::waf_policy_published("/Test/shop", "protect", "/Common/shop-waf");
    let mut wire = json!([
        {"kind": "waf-draft", "object": draft.object,
         "changes": [{"field": "waf-draft", "before": draft.before, "after": null}]},
        {"kind": "waf-published", "object": policy.object,
         "changes": [{"field": "waf-published", "before": null, "after": policy.after}]}
    ]);
    let read = |value: &serde_json::Value| {
        decode_pending_native_delta(&serde_json::to_vec(value).unwrap(), &intent)
    };
    assert_eq!(
        read(&wire).unwrap().unwrap().entries,
        [draft.clone(), policy.clone()].into()
    );
    let fence = DeltaEntry::transaction_fence_created(
        "/Test/bigip_fence_aaaaaaaaaaaa_bbbbbbbbbbbbbbbb",
        "run-0000000000000001",
        "run-0000000000000001.1",
    );
    let mut fenced = json!([wire[0], wire[1], {"kind": "fence", "object": fence.object,
        "changes": [{"field": "transaction-fence", "before": null, "after": fence.after}]}]);
    assert_eq!(
        read(&fenced).unwrap().unwrap().entries,
        [draft, policy, fence].into(),
    );
    assert!(read(&json!([fenced[1], fenced[2]])).is_err());
    fenced[2]["object"] = json!("/Other/bigip_fence_aaaaaaaaaaaa_bbbbbbbbbbbbbbbb");
    assert!(read(&fenced).is_err());
    assert!(read(&json!([wire[1]])).is_err());
    wire[0]["changes"][0]
        .as_object_mut()
        .unwrap()
        .remove("after");
    assert!(read(&wire).is_err());
}

#[cfg(test)]
#[test]
fn a_disabled_listener_requires_the_generated_floating_address() {
    use crate::baseline::ha::DeltaEntry;
    use serde_json::json;

    let intent = pending_create_intent();
    let ip = "192.0.2.65".parse().unwrap();
    let listener = DeltaEntry::disabled_https_listener_created(
        "/Test/new_listener",
        ip,
        "/Test/pool",
        "/Test/routing",
        "/Test/tls",
        "/Test/ASM_waf",
    );
    let address = DeltaEntry::floating_listener_address_created(
        "/Test/192.0.2.65",
        ip,
        "/Common/traffic-group-1",
    );
    let mut wire = json!([
        {"kind": "disabled-listener", "object": listener.object,
         "changes": [{"field": "disabled-listener", "before": null, "after": listener.after}]},
        {"kind": "floating-address", "object": address.object,
         "changes": [{"field": "floating-address", "before": null, "after": address.after}]}
    ]);
    let read = |value: &serde_json::Value| {
        decode_pending_native_delta(&serde_json::to_vec(value).unwrap(), &intent)
    };
    assert_eq!(
        read(&wire).unwrap().unwrap().entries,
        [listener.clone(), address.clone()].into()
    );
    let fence = DeltaEntry::transaction_fence_created(
        "/Test/bigip_fence_aaaaaaaaaaaa_bbbbbbbbbbbbbbbb",
        "run-0000000000000001",
        "run-0000000000000001.1",
    );
    let mut fenced = json!([wire[0], wire[1], {"kind": "fence", "object": fence.object,
        "changes": [{"field": "transaction-fence", "before": null, "after": fence.after}]}]);
    assert_eq!(
        read(&fenced).unwrap().unwrap().entries,
        [listener, address, fence].into()
    );
    assert!(read(&json!([fenced[0], fenced[2]])).is_err());
    fenced[2]["object"] = json!("/Foreign/bigip_fence_aaaaaaaaaaaa_bbbbbbbbbbbbbbbb");
    assert!(read(&fenced).is_err());
    assert!(read(&json!([wire[0]])).is_err());
    wire[1]["object"] = json!("/Foreign/192.0.2.65");
    assert!(read(&wire).is_err());
}

#[cfg(test)]
#[test]
fn a_fenced_listener_activation_carries_only_enablement_and_its_fence() {
    use crate::baseline::ha::DeltaEntry;
    use serde_json::json;

    let intent = pending_create_intent();
    let listener = DeltaEntry::https_listener_enabled("/Test/shop");
    let key = ObjectRef::new("ltm/virtual", &listener.object);
    let name = crate::port::fence_name(&key, "disabled-listener");
    let fence = DeltaEntry::transaction_fence_created(
        format!("/Test/{name}"),
        "run-0000000000000001",
        "run-0000000000000001.1",
    );
    let mut wire = json!([
        {"kind": "listener-activation", "object": listener.object,
         "changes": [{"field": "enabled", "before": listener.before, "after": listener.after}]},
        {"kind": "fence", "object": fence.object,
         "changes": [{"field": "transaction-fence", "before": null, "after": fence.after}]}
    ]);
    let read = |value: &serde_json::Value| {
        decode_pending_native_delta(&serde_json::to_vec(value).unwrap(), &intent)
    };
    assert_eq!(
        read(&json!([wire[0]])).unwrap().unwrap().entries,
        [listener.clone()].into(),
    );
    assert_eq!(
        read(&wire).unwrap().unwrap().entries,
        [listener, fence].into(),
    );
    let mut changed = wire.clone();
    changed[0]["changes"][0]["after"] = changed[0]["changes"][0]["before"].clone();
    assert!(read(&changed).is_err());
    wire[1]["object"] = json!(format!("/Foreign/{name}"));
    assert!(read(&wire).is_err());
    wire[1]["object"] = json!("/Test/bigip_fence_aaaaaaaaaaaa_bbbbbbbbbbbbbbbb");
    assert!(read(&wire).is_err());
}

#[cfg(test)]
#[test]
fn a_created_pool_cannot_hide_its_generated_node() {
    use crate::baseline::ha::{DeltaEntry, ReviewedPoolBalancing as Balancing};
    use serde_json::json;

    let address = "192.0.2.47".parse().unwrap();
    let node = DeltaEntry::static_ipv4_node_created("/Test/192.0.2.47", address);
    let pool = DeltaEntry::single_member_pool_created(
        "/Test/web",
        "reviewed",
        Balancing::RoundRobin,
        "/Test/http",
        &node.object,
        address,
        8080,
    );
    let wire = json!([
        {"kind": "pool", "object": pool.object,
         "changes": [{"field": "single-member-pool", "before": null, "after": pool.after}]},
        {"kind": "node", "object": node.object,
         "changes": [{"field": "static-ipv4-node", "before": null, "after": node.after}]}
    ]);
    let intent = pending_create_intent();
    let read = |value: &serde_json::Value| {
        decode_pending_native_delta(&serde_json::to_vec(value).unwrap(), &intent)
    };
    assert_eq!(read(&wire).unwrap().unwrap().entries, [pool, node].into());
    assert!(read(&json!([wire[0]])).is_err());
    assert_eq!(
        read(&json!([wire[1]])).unwrap().unwrap().entries,
        [DeltaEntry::static_ipv4_node_created(
            "/Test/192.0.2.47",
            address
        )]
        .into()
    );
    assert!(read(&json!([wire[0], wire[1], wire[1]])).is_err());
}

#[cfg(test)]
mod write_tests {
    use std::collections::BTreeMap;

    use bigip_object::{FieldState, Provenance};

    use super::*;

    fn pool() -> Observation {
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let provenance = Provenance {
            source: "tmsh".into(),
            revision: None,
            complete: true,
        };
        let mut pool = Observation::present("east-a", key.clone(), provenance.clone());
        let member = key.part("ltm/pool/members", "/P/web1:8443");
        let mut part = Observation::present("east-a", member, provenance);
        part.fields.insert("ratio".into(), FieldState::explicit(2));
        pool.parts.insert("/P/web1:8443".into(), part);
        pool
    }

    #[test]
    fn a_member_edit_is_one_command_in_a_fenced_transaction() {
        let pool = pool();
        let member = pool.key.clone().part("ltm/pool/members", "/P/web1:8443");
        let change = ChangeSet {
            baselines: vec![pool.clone()],
            operations: vec![Operation {
                target: member,
                field: Some("ratio".into()),
                change: Change::Set(Value::Integer(5)),
                inverse: Change::Set(Value::Integer(2)),
            }],
        };
        let units = units(&change).unwrap();
        assert_eq!(units.len(), 1);
        assert_eq!(
            units[0].steps,
            vec![Step::Tmsh {
                command: "modify ltm pool /P/checkout members modify { /P/web1:8443 { ratio 5 } }"
                    .into()
            }]
        );
        assert_eq!(units[0].needs[0].operation, "set-member-field");
        assert_eq!(units[0].key, pool.key);
    }

    #[test]
    fn a_time_goes_in_utc_over_rest_and_not_over_tmsh() {
        let known = crate::schema().kinds();
        let times = known.flat_map(|kind| {
            let times = kind.fields.iter().filter(|f| f.form == Form::Time);
            times.map(|field| (&kind.kind, &*field.name))
        });
        let mut checked = 0;
        for (kind, name) in times {
            let key = ObjectRef::new(kind.clone(), "/P/one");
            let change = Change::Set(Value::Integer(1_798_148_532));
            let sent = crate::codec::rest::rest_change(kind, &key, name, &change).unwrap();
            assert_eq!(sent, "2026-12-24T21:42:12Z", "{key} {name}");
            let refused = tmsh_change(kind, &key, name, &change).unwrap_err();
            assert_eq!(refused.code, "bigip.units.field", "{key} {name}");
            let text = Change::Set(Value::from("2026-12-24T21:42:12Z"));
            let refused = tmsh_change(kind, &key, name, &text).unwrap_err();
            assert_eq!(refused.code, "bigip.units.field", "{key} {name}");
            let old = Change::Set(Value::Integer(0));
            for (change, sent) in [(&Change::Clear, name == "first-occurrence"), (&old, false)] {
                let rest = crate::codec::rest::rest_change(kind, &key, name, change);
                assert_eq!(rest.is_ok_and(|text| text == "epoch"), sent, "{key} {name}");
                assert!(
                    tmsh_change(kind, &key, name, change).is_err(),
                    "{key} {name}"
                );
            }
            checked += 1;
        }
        assert!(checked > 50, "{checked}");
    }

    #[test]
    fn a_create_and_a_multi_line_value() {
        let key = ObjectRef::new("ltm/rule", "/P/redirect");
        let absent = Observation {
            presence: bigip_object::Presence::Absent,
            ..Observation::present(
                "east-a",
                key.clone(),
                Provenance {
                    source: "tmsh".into(),
                    revision: None,
                    complete: true,
                },
            )
        };
        let create = |source: &str| ChangeSet {
            baselines: vec![absent.clone()],
            operations: vec![Operation {
                target: key.clone(),
                field: None,
                change: Change::Create(BTreeMap::from([(
                    crate::CODE.into(),
                    Value::Text(source.into()),
                )])),
                inverse: Change::Delete,
            }],
        };
        // A script body of one line is still a script body.
        let one = units(&create("when HTTP_REQUEST { HTTP::redirect / }")).unwrap();
        assert!(matches!(&one[0].steps[0], Step::TmshMerge { .. }));
        // A script body goes as a merge from input, atomic without a fence.
        let merged = units(&create("when HTTP_REQUEST {\n    log local0. hit\n}")).unwrap();
        assert_eq!(merged[0].route, MERGE_ROUTE);
        assert_eq!(merged[0].guarantee, Guarantee::Atomic);
        assert_eq!(merged[0].fence, "");
        assert_eq!(merged[0].needs[0].route, MERGE_ROUTE);
        assert_eq!(
            merged[0].steps,
            vec![Step::TmshMerge {
                stanza: "ltm rule /P/redirect {\nwhen HTTP_REQUEST {\n    log local0. hit\n}\n}\n"
                    .into()
            }]
        );
        // A merge that makes a new object stages it.
        assert!(check_merge(&merged[0]).is_ok());
    }

    /// The stored forms are from 21.1.0.4, through tmsh and REST.
    #[test]
    fn text_with_escapes_is_the_same_after_a_write_on_each_carrier() {
        let read = |kind: &Kind, tmsh: &str, rest: &str, field: &str| {
            let text = format!("{} /P/x {{\n    {field} \"{tmsh}\"\n}}\n", kind.as_str());
            let from_tmsh = read_objects(&text, "/", crate::schema()).inputs.remove(0);
            let reply = serde_json::json!({"fullPath": "/P/x", (field): rest});
            let from_rest = crate::codec::rest::read_object(kind, &reply, crate::schema()).unwrap();
            [from_tmsh, from_rest].map(|input| input.words[field].to_string())
        };
        let monitor = Kind::new("ltm/monitor/http");
        let pool = Kind::new("ltm/pool");
        for (kind, field, value, sent, stored) in [
            (&monitor, "send", r"GET /\r\n", r"GET /\r\n", r"GET /\r\n"),
            (
                &monitor,
                "send",
                r"GET /\\r\\n",
                r"GET /\\r\\n",
                r"GET /\\r\\n",
            ),
            (&monitor, "recv", r"a\?b c", r"a\?b c", r"a\?b c"),
            (&pool, "description", r"a \d+", r"a \d+", r"a \\d+"),
            (&pool, "description", r"a \\d+", r"a \\\\d+", r"a \\\\d+"),
            (&pool, "description", "a b?", "a b?", r"a b\?"),
            (&pool, "description", r"a b\?", r"a b\\?", r"a b\\\?"),
        ] {
            let key = ObjectRef::new(kind.as_str(), "/P/x");
            let set = Change::Set(Value::Text(value.into()));
            assert_eq!(
                tmsh_change(kind, &key, field, &set).unwrap(),
                format!("\"{sent}\"")
            );
            let body = crate::codec::rest::rest_change(kind, &key, field, &set).unwrap();
            assert_eq!(body, serde_json::json!(sent));
            assert_eq!(read(kind, stored, stored, field), [value, value], "{value}");
        }
    }

    #[test]
    fn the_data_of_a_record_is_read_without_its_escapes() {
        let text = "ltm data-group internal /P/d {\n    records {\n        k {\n            data a\\\\d\\?\n        }\n    }\n    type string\n}\n";
        let mut input = read_objects(text, "/", crate::schema()).inputs.remove(0);
        text_parts(&mut input, "/");
        assert_eq!(&*input.parts[0].words["data"], r"a\d?");
    }

    /// tmsh that answers each command with this error.
    struct Refusing(&'static str);

    impl TmshCarrier for Refusing {
        fn run(&self, _: &Call, _: &TmshRequest) -> Result<bigip_transport::TmshReply, Problem> {
            Ok(bigip_transport::TmshReply {
                stderr: self.0.into(),
                exit: Some(1),
                ..Default::default()
            })
        }
    }

    #[test]
    fn a_component_that_tmsh_does_not_take_leaves_the_object_unread() {
        let key = ObjectRef::new("security/firewall/policy", "/P/fw");
        let kind = ReadPlan {
            kinds: std::collections::BTreeSet::from([key.kind.clone()]),
            ..ReadPlan::default()
        };
        let one = ReadPlan {
            names: vec![key.clone()],
            last: true,
            ..ReadPlan::default()
        };
        let read = |text, plan: &ReadPlan| TmshCodec::new(Refusing(text)).read(&Call::new(), plan);
        for text in [
            "Syntax Error: unexpected argument \"firewall\"",
            "Syntax Error: \"policy\" unexpected argument",
        ] {
            let named = read(text, &one).unwrap();
            assert!(named.absent.is_empty() && named.inputs.is_empty());
            let listed = read(text, &kind).unwrap();
            for problem in [
                &named.joined.unread.names[&key],
                &listed.joined.unread.kinds[&key.kind],
            ] {
                assert_eq!(problem.code, "bigip.tmsh.no-kind");
                assert_eq!(problem.native.text.as_deref(), Some(text));
            }
        }
        for text in [
            "Syntax Error: unexpected argument \"/P/fw\"",
            "01070822:3: Access Denied: \"policy\" unexpected argument",
        ] {
            assert_eq!(read(text, &one).err().unwrap().code, "bigip.tmsh.error");
            assert_eq!(read(text, &kind).err().unwrap().code, "bigip.tmsh.error");
        }
    }

    type Store = fn(&str) -> Option<String>;

    /// tmsh that fails each merge, and then holds what `store` gives.
    struct FailedMerge {
        failure: Result<bigip_transport::TmshReply, Problem>,
        store: Store,
        rule: std::sync::Mutex<Option<String>>,
        merges: std::sync::atomic::AtomicUsize,
    }

    impl TmshCarrier for &FailedMerge {
        fn run(
            &self,
            _: &Call,
            request: &TmshRequest,
        ) -> Result<bigip_transport::TmshReply, Problem> {
            let mut rule = self.rule.lock().unwrap();
            if let Some(input) = &request.input {
                let (_, stanza) = input.split_once("from-terminal\n").unwrap();
                self.merges
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                *rule = (self.store)(stanza);
                return self.failure.clone();
            }
            let found = rule.is_some();
            let command = request.command.as_deref().unwrap_or_default();
            let name = command
                .split_whitespace()
                .find(|word| word.starts_with("/P"));
            Ok(bigip_transport::TmshReply {
                stdout: rule.clone().unwrap_or_default(),
                stderr: if found {
                    String::new()
                } else {
                    let name = name.unwrap();
                    format!("01020036:3: The requested object ({name}) was not found.")
                },
                exit: Some(i32::from(!found)),
            })
        }
    }

    struct Receipts(std::sync::Mutex<Option<Receipt>>);
    impl Recorder for Receipts {
        fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
            *self.0.lock().unwrap() = Some(receipt.clone());
            Ok(())
        }
    }

    fn created_rule() -> Unit {
        let key = ObjectRef::new("ltm/rule", "/P/redirect");
        let provenance = Provenance {
            source: "tmsh".into(),
            revision: None,
            complete: true,
        };
        let mut absent = Observation::present("east-a", key.clone(), provenance);
        absent.presence = bigip_object::Presence::Absent;
        let source = Value::Text("when HTTP_REQUEST {\n    log local0. hit\n}".into());
        let change = ChangeSet {
            baselines: vec![absent],
            operations: vec![Operation {
                target: key,
                field: None,
                change: Change::Create(BTreeMap::from([(crate::CODE.into(), source)])),
                inverse: Change::Delete,
            }],
        };
        units(&change).unwrap().remove(0)
    }

    /// The device applies it, applies nothing, or another writer makes a
    /// rule with the same name.
    const STORES: [(Store, bool); 4] = [
        (|stanza| Some(stanza.to_owned()), true),
        // As the device stores it, without the blanks at the line ends.
        (|stanza| Some(stanza.replace("{\n", "{  \n\n")), true),
        (|_| None, false),
        (|stanza| Some(stanza.replace("hit", "other")), false),
    ];

    #[test]
    fn a_refused_merge_is_refused_only_when_the_device_has_no_change() {
        let (unit, call) = (created_rule(), Call::new());
        for (store, committed) in STORES {
            let device = FailedMerge {
                failure: Ok(bigip_transport::TmshReply {
                    stderr: "Syntax Error: the merge is not valid".into(),
                    exit: Some(0),
                    ..bigip_transport::TmshReply::default()
                }),
                store,
                rule: std::sync::Mutex::default(),
                merges: std::sync::atomic::AtomicUsize::default(),
            };
            let receipts = Receipts(std::sync::Mutex::default());
            let sent = TmshCodec::new(&device).submit(&call, &unit, "run", "attempt", &receipts);
            match sent {
                Outcome::Committed { .. } => assert!(committed),
                Outcome::InDoubt { .. } => {
                    assert!(!committed && device.rule.lock().unwrap().is_some());
                }
                Outcome::Refused { .. } => assert!(device.rule.lock().unwrap().is_none()),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_merge_without_a_result_is_settled_by_the_content_of_the_readback() {
        let (unit, call) = (created_rule(), Call::new());
        let lost = bigip_transport::lost_reply("the connection closed before the reply");
        let failed =
            bigip_driver_rest::native_error(500, b"internal error", bigip_call::RetryClass::Once);
        let failures = [
            (failed.code.clone(), Err(failed)),
            (lost.code.clone(), Err(lost.clone())),
            // A cut connection: no output and no exit status.
            (lost.code, Ok(bigip_transport::TmshReply::default())),
        ];
        // An exit status of 0 is no proof, so the content decides at once.
        for (store, committed) in STORES {
            let device = FailedMerge {
                failure: Ok(bigip_transport::TmshReply {
                    exit: Some(0),
                    ..bigip_transport::TmshReply::default()
                }),
                store,
                rule: std::sync::Mutex::default(),
                merges: std::sync::atomic::AtomicUsize::default(),
            };
            let receipts = Receipts(std::sync::Mutex::default());
            let sent = TmshCodec::new(&device).submit(&call, &unit, "run", "attempt", &receipts);
            match sent {
                Outcome::Committed { .. } => assert!(committed),
                Outcome::InDoubt { cause, .. } => {
                    assert!(!committed);
                    assert_eq!(cause.code, "bigip.audit.in-doubt");
                }
                other => panic!("{other:?}"),
            }
        }
        for ((store, committed), (code, failure)) in STORES
            .into_iter()
            .flat_map(|store| failures.clone().map(|failure| (store, failure)))
        {
            let device = FailedMerge {
                failure,
                store,
                rule: std::sync::Mutex::default(),
                merges: std::sync::atomic::AtomicUsize::default(),
            };
            let codec = TmshCodec::new(&device);
            let receipts = Receipts(std::sync::Mutex::default());
            let sent = codec.submit(&call, &unit, "run", "attempt", &receipts);
            let Outcome::InDoubt { cause, .. } = sent else {
                panic!("{code} does not prove a refusal: {sent:?}");
            };
            assert_eq!(cause.code, code);
            assert_eq!(cause.delivery, Delivery::MaybeDelivered);
            let receipt = receipts.0.lock().unwrap().clone();
            match codec.resolve(&call, &unit, "run", "attempt", receipt.as_ref()) {
                Outcome::Committed { readback, .. } => {
                    assert!(committed);
                    let verdict = readback.audit.unwrap().verdict;
                    assert_eq!(verdict, crate::audit::Verdict::ReadbackOnly);
                }
                Outcome::InDoubt { cause, .. } => {
                    assert!(!committed);
                    assert_eq!(cause.code, "bigip.audit.in-doubt");
                    assert!(cause.message.contains("/P/redirect"), "{}", cause.message);
                }
                other => panic!("{code}: {other:?}"),
            }
            assert_eq!(device.merges.load(std::sync::atomic::Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn a_merge_into_an_object_that_exists_is_refused() {
        let key = ObjectRef::new("ltm/rule", "/P/redirect");
        let present = Observation::present(
            "east-a",
            key.clone(),
            Provenance {
                source: "tmsh".into(),
                revision: None,
                complete: true,
            },
        );
        let change = ChangeSet {
            baselines: vec![present],
            operations: vec![Operation {
                target: key.clone(),
                field: Some(crate::CODE.into()),
                change: Change::Set(Value::Text(
                    "when HTTP_REQUEST {\n    log local0. hit\n}".into(),
                )),
                inverse: Change::Clear,
            }],
        };
        let units = units(&change).unwrap();
        assert!(matches!(&units[0].steps[0], Step::TmshMerge { .. }));
        let refused = check_merge(&units[0]).unwrap_err();
        assert_eq!(refused.code, "bigip.content.unfenced-merge");
        assert_eq!(refused.class, Class::Unsupported);
    }

    #[test]
    fn the_records_of_the_group_of_the_provider_are_read_by_name() {
        let text = "ltm data-group internal /P/bigip_fences {\n    records {\n        bigip_fence_a_1 {\n            data 61.72\n        }\n        bigip_fence_b_2 {\n            data 62.73\n        }\n    }\n    type string\n}\n";
        assert_eq!(record_names(text), ["bigip_fence_a_1", "bigip_fence_b_2"]);
        assert_eq!(
            named_record_data(text, "bigip_fence_b_2").as_deref(),
            Some("62.73")
        );
        assert_eq!(named_record_data(text, "bigip_fence_c_3"), None);
        assert_eq!(
            record_names("ltm data-group internal /P/x {\n    type string\n}"),
            Vec::<String>::new()
        );

        // The reader of the conf crates also reads records on one line and
        // quoted names, which the word scan before it did not.
        let line = "ltm data-group internal /P/x { records { \"a-1\" { data \"6.7\" } b { } } }";
        assert_eq!(record_names(line), ["a-1", "b"]);
        assert_eq!(named_record_data(line, "a-1").as_deref(), Some("6.7"));
    }

    #[test]
    fn the_fence_record_names_the_attempt_and_the_run() {
        let text = "ltm data-group internal P/bigip_fence_1 {\n    records {\n        attempt-1 {\n            data run-9\n        }\n    }\n    type string\n}\n";
        assert_eq!(
            fence_record(text),
            Some(("attempt-1".into(), "run-9".into()))
        );
        assert_eq!(
            fence_record("ltm data-group internal P/x {\n    records { }\n}"),
            None
        );
    }
}
