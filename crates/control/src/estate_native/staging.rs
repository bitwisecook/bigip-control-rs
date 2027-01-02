// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An exact native writer effect and the revision it stages for `ConfigSync`.

use std::collections::{BTreeMap, BTreeSet};

use bigip_adaptor::port::{Fence, Guarantee, Unit};
use bigip_execution::RunState;
use bigip_object::{ObjectRef, Value};
use bigip_orchestrator::estate::{definitions::Digest, qualification::AuthorityStamp};
use bigip_planner::Change;

use crate::{
    Call, Class, Error, Problem,
    baseline::ha::{
        Convergence, Delta, DeltaEntry, GroupAudit, GroupKind, GroupSync, ReviewedPoolBalancing,
    },
    blocking::{Adaptor, Estate, Run},
};

mod existing_pool;
mod listener;
mod waf_draft;
use existing_pool::{ExistingPool, NodeAddresses, node_addresses};
use listener::{DisabledListener, ListenerActivation};
use waf_draft::WafDraft;

/// Output of one verified writer operation, ready for a separate group review.
pub const STAGED_REVISION: &str = "staged-revision";

/// Independently read pending revision and its complete, journal-bound delta.
#[derive(Clone, Debug, serde::Serialize)]
pub struct StagedNativeRevision {
    pub(super) authority: AuthorityStamp,
    pub(super) owner: String,
    pub(super) stage: String,
    pub(super) intent: GroupSync,
    pub(super) delta: Delta,
    pub(super) receipt: Digest,
}

impl StagedNativeRevision {
    /// The new group revision and the predecessor that must still hold.
    #[must_use]
    pub const fn intent(&self) -> &GroupSync {
        &self.intent
    }

    /// The complete native changes, including the original transaction fence.
    #[must_use]
    pub const fn delta(&self) -> &Delta {
        &self.delta
    }

    /// The output digest recorded by the estate session for this stage.
    #[must_use]
    pub const fn receipt(&self) -> Digest {
        self.receipt
    }

    /// Keep a protected copy of the exact pending revision before approving its push.
    ///
    /// # Errors
    /// The revision cannot be encoded.
    pub fn stored(&self) -> Result<serde_json::Value, Problem> {
        serde_json::to_value(self).map_err(|_| stale())
    }

    /// Reopen the original staged material using the receipt in estate history.
    /// The group executor independently requalifies its before-image on dispatch.
    ///
    /// # Errors
    /// The pending revision is malformed or its material differs from the receipt.
    pub fn reopen(
        stored: &serde_json::Value,
        expected: Digest,
        authority: &AuthorityStamp,
    ) -> Result<Self, Problem> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Saved {
            authority: serde_json::Value,
            owner: String,
            stage: String,
            intent: GroupSync,
            delta: Delta,
            receipt: Digest,
        }
        let saved: Saved = serde_json::from_value(stored.clone()).map_err(|_| stale())?;
        if saved.authority != serde_json::to_value(authority).map_err(|_| stale())? {
            return Err(stale());
        }
        let revision = Self {
            authority: authority.clone(),
            owner: saved.owner,
            stage: saved.stage,
            intent: saved.intent,
            delta: saved.delta,
            receipt: saved.receipt,
        };
        if revision.receipt != expected
            || revision.digest()? != expected
            || !revision.delta.matches(&revision.intent)
        {
            return Err(stale());
        }
        Ok(revision)
    }

    pub(super) fn digest(&self) -> Result<Digest, Problem> {
        revision_digest(
            &self.authority,
            &self.stage,
            &self.owner,
            &self.intent,
            &self.delta,
        )
    }
}

pub(super) fn check_disabled_listener_origin(unit: &Unit) -> Result<(), Problem> {
    DisabledListener::from_unit(unit)?.ok_or_else(scope)?;
    Ok(())
}

pub(super) struct GroupBindings<'a> {
    pub nodes: NodeAddresses,
    pub listener_waf: Option<&'a str>,
    pub draft_folder_exists: Option<bool>,
    pub publication: Option<&'a StagedNativeRevision>,
    pub activation: Option<&'a StagedNativeRevision>,
}

impl GroupBindings<'_> {
    fn listener_activation(
        &self,
        unit: &Unit,
        baseline: &GroupAudit,
    ) -> Result<Option<ListenerActivation>, Problem> {
        self.activation
            .map(|previous| {
                let binding = ListenerActivation::from_unit(unit)?;
                if &previous.intent.target != baseline
                    || self.listener_waf.is_some()
                    || !self.nodes.is_empty()
                    || self.publication.is_some()
                    || self.draft_folder_exists.is_some()
                    || previous.delta.entries.len() != 3
                    || !previous.delta.entries.iter().any(|entry| {
                        entry.kind == "ltm/virtual"
                            && Some(entry.object.as_str()) == unit.key.name.as_deref()
                            && entry.path.is_empty()
                            && entry.before.is_none()
                            && entry.after.is_some()
                    })
                    || !previous
                        .delta
                        .entries
                        .iter()
                        .any(|entry| entry.kind == "ltm/virtual-address")
                    || !previous
                        .delta
                        .entries
                        .iter()
                        .any(|entry| entry.kind == "ltm/data-group/internal")
                {
                    return Err(scope());
                }
                Ok(binding)
            })
            .transpose()
    }
}

#[derive(Debug)]
pub(super) struct GroupStage {
    baseline: GroupAudit,
    changes: BTreeSet<DeltaEntry>,
    listener: Option<(DisabledListener, String)>,
    activation: Option<ListenerActivation>,
    draft: Option<(WafDraft, bool)>,
    publication: Option<WafDraft>,
    fence: String,
    partition: String,
    nodes: NodeAddresses,
}

impl GroupStage {
    pub(super) fn from_review(
        baseline: GroupAudit,
        selected: &AuthorityStamp,
        units: &[Unit],
        bindings: GroupBindings<'_>,
    ) -> Result<Self, Problem> {
        let [unit] = units else { return Err(scope()) };
        let activation = bindings.listener_activation(unit, &baseline)?;
        let GroupBindings {
            nodes,
            listener_waf,
            draft_folder_exists,
            publication,
            ..
        } = bindings;
        let Fence::Group(fence) = unit.fence_form() else {
            return Err(scope());
        };
        let Some(object) = unit.key.name.as_deref() else {
            return Err(scope());
        };
        let partition = unit.partition();
        let folder = format!("/{partition}");
        if unit.guarantee != Guarantee::AtomicFenced
            || !unit.joined.is_empty()
            || !unit.guard.is_empty()
            || baseline.peers.keys().ne(selected.layout.members.iter())
            || baseline.peers.get(&selected.layout.writer) != Some(&baseline.expected.originator)
            || object.rsplit_once('/').map(|(folder, _)| folder) != Some(folder.as_str())
        {
            return Err(scope());
        }
        let listener = if activation.is_some() {
            None
        } else {
            match (DisabledListener::from_unit(unit)?, listener_waf) {
                (Some(listener), Some(waf)) if nodes.is_empty() => Some((listener, waf.to_owned())),
                (None, None) => None,
                _ => return Err(scope()),
            }
        };
        let draft = if publication.is_some() {
            if draft_folder_exists.is_some() || listener.is_some() || !nodes.is_empty() {
                return Err(scope());
            }
            None
        } else {
            match (WafDraft::from_unit(unit)?, draft_folder_exists) {
                (Some(draft), Some(exists)) if listener.is_none() && nodes.is_empty() => {
                    Some((draft, exists))
                }
                (None, None) => None,
                _ => return Err(scope()),
            }
        };
        let publication = publication
            .map(|previous| {
                let draft = WafDraft::from_publication(unit)?;
                let original = draft.delta(true, &baseline.group)?;
                if previous.intent.target != baseline
                    || original
                        .iter()
                        .any(|entry| !previous.delta.entries.contains(entry))
                    || !previous
                        .delta
                        .entries
                        .iter()
                        .any(|entry| entry.kind == "ltm/data-group/internal")
                {
                    return Err(scope());
                }
                Ok(draft)
            })
            .transpose()?;
        let changes = if let Some((listener, waf)) = &listener {
            listener.delta(waf)?.into()
        } else if let Some(activation) = &activation {
            [activation.delta()?].into()
        } else if let Some((draft, exists)) = &draft {
            draft.delta(*exists, &baseline.group)?.into_iter().collect()
        } else if let Some(draft) = &publication {
            draft.publication_delta()?.into()
        } else {
            let change = match ExistingPool::from_unit(unit)? {
                Some(pool) => pool.delta(&nodes)?,
                None if nodes.is_empty() => single_create(unit, object)?,
                None => return Err(scope()),
            };
            [change].into()
        };
        Ok(Self {
            baseline,
            changes,
            listener,
            activation,
            draft,
            publication,
            fence: format!("/{partition}/{fence}"),
            partition: partition.into(),
            nodes,
        })
    }

    pub(super) fn read_pool_nodes(
        call: &Call,
        adaptor: &Adaptor,
        selected: &AuthorityStamp,
        units: &[Unit],
    ) -> Result<NodeAddresses, Error> {
        let [unit] = units else {
            return Err(scope().into());
        };
        let Some(pool) = ExistingPool::from_unit(unit)? else {
            return Ok(BTreeMap::new());
        };
        let mut expected = None;
        for member in &selected.layout.members {
            let observed =
                node_addresses(&call.fresh(), &adaptor.device(member)?, pool.node_names())?;
            if expected
                .as_ref()
                .is_some_and(|expected| expected != &observed)
            {
                return Err(baseline_changed(
                    member,
                    "the group peers disagree on the named nodes",
                )
                .into());
            }
            expected = Some(observed);
        }
        expected.ok_or_else(|| scope().into())
    }

    pub(super) fn read_listener_waf(
        call: &Call,
        adaptor: &Adaptor,
        selected: &AuthorityStamp,
        units: &[Unit],
    ) -> Result<Option<String>, Error> {
        let [unit] = units else {
            return Err(scope().into());
        };
        let Some(listener) = DisabledListener::from_unit(unit)? else {
            return Ok(None);
        };
        let mut expected = None;
        for authority in &selected.layout.members {
            let observed = listener.waf(call, &adaptor.device(authority)?)?;
            if expected
                .as_ref()
                .is_some_and(|expected| expected != &observed)
            {
                return Err(baseline_changed(
                    authority,
                    "the group peers disagree on the published WAF policy",
                )
                .into());
            }
            expected = Some(observed);
        }
        Ok(Some(expected.ok_or_else(scope)?))
    }

    pub(super) fn read_draft_folder(
        call: &Call,
        adaptor: &Adaptor,
        selected: &AuthorityStamp,
        units: &[Unit],
        group: &str,
    ) -> Result<Option<bool>, Error> {
        let [unit] = units else {
            return Err(scope().into());
        };
        let Some(draft) = WafDraft::from_unit(unit)? else {
            return Ok(None);
        };
        let mut expected = None;
        for authority in &selected.layout.members {
            let exists = draft.folder_exists(call, &adaptor.device(authority)?, group)?;
            if expected.is_some_and(|expected| expected != exists) {
                return Err(baseline_changed(
                    authority,
                    "the group peers disagree on the draft folder",
                )
                .into());
            }
            expected = Some(exists);
        }
        Ok(Some(expected.ok_or_else(scope)?))
    }

    pub(super) fn hidden_changes(&self) -> Result<Vec<ObjectRef>, Problem> {
        if let Some((listener, waf)) = &self.listener {
            return Ok(listener.hidden_changes(waf)?.into());
        }
        if let Some(draft) = &self.publication {
            return Ok(draft.consumed().into());
        }
        Ok(self
            .draft
            .as_ref()
            .and_then(|(draft, exists)| (!exists).then(|| draft.folder().clone()))
            .into_iter()
            .collect())
    }

    pub(super) fn waf_reference(&self) -> Option<ObjectRef> {
        self.listener
            .as_ref()
            .map(|(_, waf)| ObjectRef::new("asm/policy", waf))
            .or_else(|| self.draft.as_ref().map(|(draft, _)| draft.waf().clone()))
            .or_else(|| self.publication.as_ref().map(|draft| draft.waf().clone()))
    }

    pub(super) fn node_references(&self) -> impl Iterator<Item = ObjectRef> {
        self.nodes
            .keys()
            .map(|name| ObjectRef::new("ltm/node", name))
    }

    pub(super) fn check_baseline(
        &self,
        call: &Call,
        adaptor: &Adaptor,
        writer: &str,
    ) -> Result<Convergence, Error> {
        let device = adaptor.device(writer)?;
        let identity = device.identity(&call.fresh())?;
        if identity.version != "21.1.0.4" || identity.build != "0.0.3" {
            return Err(scope().into());
        }
        let estate = Estate::new(adaptor.clone(), vec![]);
        estate.qualify_group_writer(call, writer, &self.baseline)?;
        let group = ObjectRef::new("cm/device-group", &self.baseline.group);
        let folder = ObjectRef::new("sys/folder", &format!("/{}", self.partition));
        let evidence = self
            .baseline
            .inspect(|authority, name| -> Result<_, Error> {
                let member = adaptor.device(authority)?;
                let read =
                    member.config_sync_objects(&call.fresh(), group.clone(), folder.clone())?;
                let config = read.observation(&group).ok_or_else(|| {
                    baseline_changed(authority, "the group configuration is absent")
                })?;
                let assignment = read.observation(&folder).ok_or_else(|| {
                    baseline_changed(authority, "the partition configuration is absent")
                })?;
                let status = member.config_sync_group(&call.fresh(), name)?;
                if self.listener.is_some() || self.activation.is_some() {
                    if status.kind != Some(GroupKind::SyncFailover) {
                        return Err(baseline_changed(
                            authority,
                            "the listener requires a failover group",
                        )
                        .into());
                    }
                    listener::check_assignment(call, &member, assignment, name)?;
                } else if !policy_flag(assignment.field("inherited-devicegroup").value(), false)
                    || !group_assignment(assignment.field("device-group").value(), name)
                {
                    return Err(baseline_changed(
                        authority,
                        "the partition does not prove its exact group assignment",
                    )
                    .into());
                }
                if (self.draft.is_some() || self.publication.is_some())
                    && status.kind != Some(GroupKind::SyncOnly)
                {
                    return Err(baseline_changed(
                        authority,
                        "the draft stage requires its qualified sync-only group",
                    )
                    .into());
                }
                if !policy_flag(config.field("asm-sync").value(), false) {
                    return Err(baseline_changed(
                        authority,
                        "the group does not prove that ASM synchronization is disabled",
                    )
                    .into());
                }
                if status.auto_sync != Some(false)
                    || status.full_load_on_sync != Some(false)
                    || !matches!(
                        status.kind,
                        Some(GroupKind::SyncOnly | GroupKind::SyncFailover)
                    )
                    || status.kind == Some(GroupKind::SyncFailover)
                        && !policy_flag(config.field("network-failover").value(), true)
                {
                    return Err(baseline_changed(
                        authority,
                        "the group does not prove its manual incremental synchronization policy",
                    )
                    .into());
                }
                Ok(status)
            })?;
        if !evidence.converged {
            return Err(baseline_changed(
                writer,
                "the group peers do not agree on the reviewed predecessor",
            )
            .into());
        }
        if evidence
            .peers
            .values()
            .any(|peer| peer.kind != evidence.peers[writer].kind)
        {
            return Err(baseline_changed(
                writer,
                "the group peers disagree on the synchronization policy",
            )
            .into());
        }
        self.check_references(call, adaptor)?;
        Ok(evidence)
    }

    fn check_references(&self, call: &Call, adaptor: &Adaptor) -> Result<(), Error> {
        if let Some((listener, expected)) = &self.listener {
            for authority in self.baseline.peers.keys() {
                if listener.waf(call, &adaptor.device(authority)?)? != *expected {
                    return Err(baseline_changed(
                        authority,
                        "the listener's reviewed WAF policy changed",
                    )
                    .into());
                }
            }
        }
        if let Some(activation) = &self.activation {
            for authority in self.baseline.peers.keys() {
                activation.check_disabled(call, &adaptor.device(authority)?)?;
            }
        }
        if let Some((draft, expected)) = &self.draft {
            for authority in self.baseline.peers.keys() {
                if draft.folder_exists(call, &adaptor.device(authority)?, &self.baseline.group)?
                    != *expected
                {
                    return Err(baseline_changed(
                        authority,
                        "the draft folder changed after review",
                    )
                    .into());
                }
            }
        }
        if let Some(draft) = &self.publication {
            for authority in self.baseline.peers.keys() {
                draft.check_publication(call, &adaptor.device(authority)?, &self.baseline.group)?;
            }
        }
        if !self.nodes.is_empty() {
            for authority in self.baseline.peers.keys() {
                let device = adaptor.device(authority)?;
                let observed = node_addresses(
                    &call.fresh(),
                    &device,
                    self.nodes.keys().map(String::as_str),
                )?;
                if observed != self.nodes {
                    return Err(baseline_changed(
                        authority,
                        "a reviewed pool node address changed",
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    pub(super) fn inspect(
        &self,
        call: &Call,
        adaptor: &Adaptor,
        review: &super::ReviewedNativeStage,
        run: &Run,
    ) -> Result<StagedNativeRevision, Error> {
        let record = run.record()?;
        let winner = record.winner.as_deref().ok_or_else(stale)?;
        let stage = &review.stage;
        let writer = &stage.authority.layout.writer;
        if record.state != RunState::Committed
            || record.authority != *writer
            || !record.exact_fences
            || record.cause.is_some()
            || record.typed_intent.as_deref() != review.stored["preview"]["typed_intent"].as_str()
            || record.units.as_slice()
                != review.stored["preview"]["units"]
                    .as_array()
                    .ok_or_else(stale)?
                    .as_slice()
        {
            return Err(stale().into());
        }
        let device = adaptor.device(writer)?;
        let observed = device.config_sync_group(&call.fresh(), &self.baseline.group)?;
        let member = self.baseline.peers.get(writer).ok_or_else(stale)?;
        let pending = observed
            .members
            .get(member)
            .cloned()
            .flatten()
            .ok_or_else(stale)?;
        let intent = GroupSync {
            writer: writer.clone(),
            previous: self.baseline.expected.clone(),
            target: GroupAudit {
                expected: pending.clone(),
                ..self.baseline.clone()
            },
        };
        let fence = DeltaEntry::transaction_fence_created(&self.fence, &record.id, winner);
        let mut entries = self.changes.clone();
        entries.insert(fence);
        let delta = Delta {
            group: self.baseline.group.clone(),
            writer: writer.clone(),
            previous: self.baseline.expected.clone(),
            pending,
            complete: true,
            entries,
        };
        Estate::new(adaptor.clone(), vec![]).qualify_reviewed_config_sync(call, &intent, &delta)?;
        let receipt = revision_digest(
            &stage.authority,
            &stage.name,
            stage.workload.owner(),
            &intent,
            &delta,
        )?;
        Ok(StagedNativeRevision {
            authority: stage.authority.clone(),
            owner: stage.workload.owner().into(),
            stage: stage.name.clone(),
            intent,
            delta,
            receipt,
        })
    }
}

fn single_create(unit: &Unit, object: &str) -> Result<DeltaEntry, Problem> {
    let [operation] = unit.operations.as_slice() else {
        return Err(scope());
    };
    let Change::Create(fields) = &operation.change else {
        return Err(scope());
    };
    if unit.route != "route:rest-object:1"
        || unit.key != operation.target
        || operation.field.is_some()
    {
        return Err(scope());
    }
    match unit.key.kind.path().as_str() {
        "ltm/pool" => empty_pool(object, fields),
        "ltm/monitor/http" => http_monitor(object, fields),
        "ltm/node" => static_node(object, fields),
        "ltm/profile/client-ssl" => client_ssl_profile(object, fields),
        _ => Err(scope()),
    }
}

fn empty_pool(object: &str, fields: &BTreeMap<Box<str>, Value>) -> Result<DeltaEntry, Problem> {
    let Some(Value::Text(description)) = fields.get("description") else {
        return Err(scope());
    };
    if fields.len() != 2 || description.is_empty() {
        return Err(scope());
    }
    let balancing = match fields.get("load-balancing-mode") {
        Some(Value::Text(mode)) if mode.as_ref() == "round-robin" => {
            ReviewedPoolBalancing::RoundRobin
        }
        Some(Value::Text(mode)) if mode.as_ref() == "least-connections-member" => {
            ReviewedPoolBalancing::LeastConnectionsMember
        }
        _ => return Err(scope()),
    };
    Ok(DeltaEntry::empty_pool_created(
        object,
        description,
        balancing,
    ))
}

fn http_monitor(object: &str, fields: &BTreeMap<Box<str>, Value>) -> Result<DeltaEntry, Problem> {
    let seconds = |name| match fields.get(name) {
        Some(Value::Integer(number)) if (1..=4_294_967).contains(number) => {
            u32::try_from(*number).map_err(|_| scope())
        }
        _ => Err(scope()),
    };
    let interval = seconds("interval")?;
    let timeout = seconds("timeout")?;
    let standard_parent = fields.get("defaults-from") == Some(&Value::from("/Common/http"));
    let standard_fields = 2 + usize::from(standard_parent);
    if fields.len() == standard_fields {
        return Ok(DeltaEntry::default_http_monitor_created(
            object, interval, timeout,
        ));
    }
    match (fields.get("send"), fields.get("recv")) {
        (Some(Value::Text(send)), Some(Value::Text(recv)))
            if fields.len() == standard_fields + 2 =>
        {
            DeltaEntry::http_request_monitor_created(object, interval, timeout, send, recv)
                .ok_or_else(scope)
        }
        _ => Err(scope()),
    }
}

fn static_node(object: &str, fields: &BTreeMap<Box<str>, Value>) -> Result<DeltaEntry, Problem> {
    let Some(Value::Address(address)) = fields.get("address") else {
        return Err(scope());
    };
    let std::net::IpAddr::V4(ip) = address.ip else {
        return Err(scope());
    };
    if fields.len() != 1 || address.route_domain.is_some() {
        return Err(scope());
    }
    Ok(DeltaEntry::static_ipv4_node_created(object, ip))
}

fn client_ssl_profile(
    object: &str,
    fields: &BTreeMap<Box<str>, Value>,
) -> Result<DeltaEntry, Problem> {
    let field = |name| match fields.get(name) {
        Some(Value::Text(text)) => Ok(text.as_ref()),
        _ => Err(scope()),
    };
    if fields.len() != 7
        || field("defaults-from")? != "/Common/clientssl"
        || field("ciphers")? != "none"
        || field("peer-cert-mode")? != "ignore"
        || field("options")? != "{ dont-insert-empty-fragments no-ssl no-tlsv1.1 no-tlsv1 }"
    {
        return Err(scope());
    }
    let cipher_group = field("cipher-group")?;
    let certificate = field("cert")?;
    let key = field("key")?;
    if [cipher_group, certificate, key]
        .into_iter()
        .any(|name| !rooted_native_name(name))
    {
        return Err(scope());
    }
    Ok(DeltaEntry::client_ssl_profile_created(
        object,
        cipher_group,
        "default",
        certificate,
        key,
    ))
}

fn rooted_native_name(name: &str) -> bool {
    name.strip_prefix('/')
        .and_then(|path| path.split_once('/'))
        .is_some_and(|(folder, rest)| {
            std::iter::once(folder).chain(rest.split('/')).all(|part| {
                !part.is_empty()
                    && !matches!(part, "." | "..")
                    && part.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')
                    })
            })
        })
}

fn revision_digest(
    authority: &AuthorityStamp,
    stage: &str,
    owner: &str,
    intent: &GroupSync,
    delta: &Delta,
) -> Result<Digest, Problem> {
    Digest::of(
        "estate.staged-native-revision",
        &(authority, stage, owner, intent, delta),
    )
    .map_err(|_| stale())
}

fn group_assignment(value: Option<&Value>, group: &str) -> bool {
    let Some(Value::Text(name)) = value else {
        return false;
    };
    // BIG-IP keeps device groups under /Common and can report an assigned
    // group on a top-level folder by its short name.
    name.as_ref() == group
        || name.as_ref() == group.trim_start_matches('/')
        || group
            .strip_prefix("/Common/")
            .is_some_and(|short| !short.contains('/') && name.as_ref() == short)
}

fn policy_flag(value: Option<&Value>, enabled: bool) -> bool {
    match value {
        Some(Value::Flag(flag)) => *flag == enabled,
        Some(Value::Text(word)) => match word.as_ref() {
            "enabled" | "true" => enabled,
            "disabled" | "false" => !enabled,
            _ => false,
        },
        _ => false,
    }
}

fn scope() -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.qualify.capability",
        "the stock writer stage requires a fenced pool, HTTP monitor, static IPv4 node, client SSL profile, disabled listener or WAF routing draft with qualified fields and references",
    )
}

fn stale() -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.changed",
        "the exact native writer or group revision could not be established",
    )
}

fn baseline_changed(authority: &str, message: &str) -> Problem {
    Problem::new(Class::Stale, "bigip.preview.changed", message).device(authority)
}

#[cfg(test)]
#[test]
fn a_short_group_name_only_binds_the_exact_common_group() {
    let short = Value::from("proof");
    assert!(group_assignment(Some(&short), "/Common/proof"));
    assert!(!group_assignment(Some(&short), "/Other/proof"));
    assert!(!group_assignment(None, "/Common/proof"));
    assert!(!policy_flag(Some(&Value::from("unknown")), false));
}

#[cfg(test)]
#[test]
fn a_default_monitor_stage_checks_the_exact_parent_and_fields() {
    let path = "/P/probe";
    let mut fields = [
        ("interval".into(), Value::Integer(5)),
        ("timeout".into(), Value::Integer(19)),
        ("defaults-from".into(), Value::from("/Common/http")),
    ]
    .into();
    assert_eq!(
        http_monitor(path, &fields).unwrap(),
        DeltaEntry::default_http_monitor_created(path, 5, 19)
    );
    fields.insert("recv".into(), Value::from("custom"));
    assert!(http_monitor(path, &fields).is_err());
    fields.remove("recv");
    fields.insert("defaults-from".into(), Value::from("/P/custom"));
    assert!(http_monitor(path, &fields).is_err());
}

#[cfg(test)]
#[test]
fn a_request_monitor_requires_the_complete_credential_free_shape() {
    let path = "/P/probe";
    let send = r"GET /health HTTP/1.1\r\nHost: shop.estate.test\r\nConnection: close\r\n\r\n";
    let recv = r"^HTTP/1\.[01] 200 ";
    let mut fields = [
        ("interval".into(), Value::Integer(5)),
        ("timeout".into(), Value::Integer(19)),
        ("defaults-from".into(), Value::from("/Common/http")),
        ("send".into(), Value::from(send)),
        ("recv".into(), Value::from(recv)),
    ]
    .into();
    let original = http_monitor(path, &fields).unwrap();
    assert_eq!(
        original,
        DeltaEntry::http_request_monitor_created(path, 5, 19, send, recv).unwrap()
    );
    fields.insert("recv".into(), Value::from(r"^HTTP/1\.[01] 201 "));
    assert_ne!(original, http_monitor(path, &fields).unwrap());
    fields.insert("username".into(), Value::from("unexpected"));
    assert!(http_monitor(path, &fields).is_err());
    fields.remove("username");
    fields.insert("send".into(), Value::from(r"GET /health HTTP/1.1\r\nHost: shop.estate.test\r\nAuthorization: opaque\r\nConnection: close\r\n\r\n"));
    assert!(http_monitor(path, &fields).is_err());
}

#[cfg(test)]
#[test]
fn a_static_node_stage_requires_only_an_unqualified_ipv4_address() {
    let node = "/P/origin";
    let mut fields = BTreeMap::new();
    for outside in ["192.0.2.49%1", "2001:db8::49"] {
        fields.insert("address".into(), Value::Address(outside.parse().unwrap()));
        assert!(static_node(node, &fields).is_err());
    }
    let ip = "192.0.2.49";
    fields.insert("address".into(), Value::Address(ip.parse().unwrap()));
    assert_eq!(
        static_node(node, &fields).unwrap(),
        DeltaEntry::static_ipv4_node_created(node, ip.parse().unwrap())
    );
    fields.insert(
        "description".into(),
        Value::from("additional configuration"),
    );
    assert!(static_node(node, &fields).is_err());
}

#[cfg(test)]
#[test]
fn a_client_ssl_stage_binds_both_identity_references_and_the_exact_policy() {
    let path = "/P/web";
    let mut fields = [
        ("defaults-from".into(), Value::from("/Common/clientssl")),
        ("ciphers".into(), Value::from("none")),
        ("cipher-group".into(), Value::from("/Common/f5-default")),
        ("peer-cert-mode".into(), Value::from("ignore")),
        ("cert".into(), Value::from("/Common/web.crt")),
        ("key".into(), Value::from("/Common/web.key")),
        (
            "options".into(),
            Value::from("{ dont-insert-empty-fragments no-ssl no-tlsv1.1 no-tlsv1 }"),
        ),
    ]
    .into();
    let expected = client_ssl_profile(path, &fields).unwrap();
    fields.insert("key".into(), Value::from("/Common/other.key"));
    assert_ne!(client_ssl_profile(path, &fields).unwrap(), expected);
    fields.insert("key".into(), Value::from("/Common/../web.key"));
    assert!(client_ssl_profile(path, &fields).is_err());
    fields.insert("key".into(), Value::from("/Common/web.key"));
    fields.insert("options".into(), Value::from("no-tlsv1"));
    assert!(client_ssl_profile(path, &fields).is_err());
}
