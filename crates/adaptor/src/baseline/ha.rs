// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Evidence from the running `ConfigSync` daemon.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use bigip_call::{Class, Problem};
use bigip_conf_tree::{tmsh, value::ObjectPath};
use serde::{Deserialize, Serialize};

pub use bigip_planner::baseline::device_groups::GroupKind;

pub(crate) const LOCAL_ONLY: &str = "/Common/traffic-group-local-only";

/// The capability tuple for the manual device-group push.
pub const PUSH_ROUTE: &str = "route:tmsh-config-sync:1";
/// The device-group kind in the capability catalogue.
pub const PUSH_KIND: &str = "cm/device-group";
/// The manual push operation in the capability catalogue.
pub const PUSH_OPERATION: &str = "sync";

/// Object evidence required at each receiver's exact predecessor revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PredecessorObject {
    /// The receiving configuration has no object at this native identity.
    Absent,
    /// The receiving configuration has the disabled listener being activated.
    DisabledListener,
}

/// The codec that can send a manual push on a protected management session.
/// The execution coordinator owns peer exclusion, admission and recovery.
pub trait GroupWriter: crate::Source {
    /// Sends the manual push for one group.
    ///
    /// # Errors
    /// Invalid group, or the problem of the driver, including delivery.
    fn push(&self, call: &bigip_call::Call, group: &str) -> Result<(), Problem>;

    /// Reads the selected group's native cache headers for revision-window evidence.
    /// The whole change delta is observed separately.
    ///
    /// # Errors
    /// Invalid group, untrustworthy report or a problem reading the cache.
    fn pending_cache(
        &self,
        _call: &bigip_call::Call,
        _group: &str,
    ) -> Result<Option<CacheStatus>, Problem> {
        Ok(None)
    }

    /// Read all changes pending on this exact connection. A carrier with only
    /// membership and revision diagnostics has no complete delta capability.
    ///
    /// # Errors
    /// Incomplete or untrustworthy delta evidence, or the problem of reading.
    fn pending_delta(
        &self,
        _call: &bigip_call::Call,
        _intent: &GroupSync,
    ) -> Result<Option<Delta>, Problem> {
        Ok(None)
    }

    /// Reads the complete pending delta with exact object evidence from
    /// receivers still at the predecessor. Some native messages use the same
    /// verb for creations and updates.
    /// # Errors
    /// The delta or the predecessor observation is incomplete or untrustworthy.
    fn pending_delta_with_predecessor(
        &self,
        call: &bigip_call::Call,
        intent: &GroupSync,
        _read_predecessor: &mut dyn FnMut(
            &bigip_object::ObjectRef,
            PredecessorObject,
        ) -> Result<bool, Problem>,
    ) -> Result<Option<Delta>, Problem> {
        self.pending_delta(call, intent)
    }
}

/// One change to a sync-visible object, field or entry. `None` represents an
/// absent value. Values are digests of the canonical native state.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct DeltaEntry {
    /// Catalogue kind of the root object.
    pub kind: String,
    /// The full native name of the root object.
    pub object: String,
    /// Native field path, empty for an entire object, including entry keys.
    pub path: Vec<String>,
    /// The effective value before staging.
    pub before: Option<[u8; 32]>,
    /// The effective pending value.
    pub after: Option<[u8; 32]>,
}

/// The balancing algorithms with an exact stock incremental cache mapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewedPoolBalancing {
    RoundRobin,
    LeastConnectionsMember,
}

impl ReviewedPoolBalancing {
    const fn native(self) -> &'static str {
        match self {
            Self::RoundRobin => "round-robin",
            Self::LeastConnectionsMember => "least-connections-member",
        }
    }
}

impl DeltaEntry {
    /// Review the enablement of one previously created disabled HTTPS listener.
    #[must_use]
    pub fn https_listener_enabled(object: impl Into<String>) -> Self {
        use sha2::{Digest, Sha256};

        Self {
            kind: "ltm/virtual".into(),
            object: object.into(),
            path: vec!["enabled".into()],
            before: Some(Sha256::digest(b"disabled").into()),
            after: Some(Sha256::digest(b"enabled").into()),
        }
    }

    /// Review the creation of a new, empty pool with standard native defaults
    /// and an explicit description and balancing mode. The digest covers this
    /// specific creation shape. Member, monitor or other settings require
    /// their own qualified delta representation.
    #[must_use]
    pub fn empty_pool_created(
        object: impl Into<String>,
        description: &str,
        balancing: ReviewedPoolBalancing,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-empty-pool-v1");
        material.update(Sha256::digest(description.as_bytes()));
        material.update(Sha256::digest(balancing.native().as_bytes()));
        Self {
            kind: "ltm/pool".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review one new pool with a single static IPv4 member and an explicit
    /// monitor. The native cache reader checks the other pool and member
    /// settings against the qualified defaults. A newly generated node has
    /// its own delta entry.
    #[must_use]
    pub fn single_member_pool_created(
        object: impl Into<String>,
        description: &str,
        balancing: ReviewedPoolBalancing,
        monitor: &str,
        node: &str,
        address: std::net::Ipv4Addr,
        port: u16,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-single-member-pool-v1");
        for field in [description, balancing.native(), monitor, node] {
            material.update(Sha256::digest(field.as_bytes()));
        }
        material.update(address.octets());
        material.update(port.to_be_bytes());
        Self {
            kind: "ltm/pool".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review a static IPv4 node with the qualified native defaults. This
    /// applies to both an explicit node creation and a node generated by
    /// the creation of a pool member.
    #[must_use]
    pub fn static_ipv4_node_created(
        object: impl Into<String>,
        address: std::net::Ipv4Addr,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-generated-ipv4-node-v1");
        material.update(address.octets());
        Self {
            kind: "ltm/node".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review a new pool whose members reference already configured named
    /// nodes. Each member binds the node name, service port and IPv4 address.
    /// The order of member records in the device cache is immaterial.
    #[must_use]
    pub fn existing_nodes_pool_created<'a>(
        object: impl Into<String>,
        description: &str,
        balancing: ReviewedPoolBalancing,
        monitor: &str,
        members: impl IntoIterator<Item = (&'a str, u16, std::net::Ipv4Addr)>,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut members: Vec<_> = members.into_iter().collect();
        members.sort_unstable();
        let mut material = Sha256::new();
        material.update(b"estate-reviewed-existing-nodes-pool-v1");
        for field in [description, balancing.native(), monitor] {
            material.update(Sha256::digest(field.as_bytes()));
        }
        for (node, port, address) in members {
            material.update(Sha256::digest(node.as_bytes()));
            material.update(port.to_be_bytes());
            material.update(address.octets());
        }
        Self {
            kind: "ltm/pool".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review the one-record string data group written as the native fence of
    /// an atomic pool create. The receipt binds the journal's exact run and
    /// winning attempt. The cache reader qualifies the group's other fields.
    #[must_use]
    pub fn transaction_fence_created(object: impl Into<String>, run: &str, attempt: &str) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-native-fence-v1");
        material.update(Sha256::digest(attempt.as_bytes()));
        material.update(Sha256::digest(run.as_bytes()));
        Self {
            kind: "ltm/data-group/internal".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review one new HTTP monitor inherited from the standard HTTP template.
    /// The interval and timeout are explicit seconds. The stock creation
    /// proof requires unchanged default parameters and no credentials.
    #[must_use]
    pub fn default_http_monitor_created(
        object: impl Into<String>,
        interval: u32,
        timeout: u32,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-default-http-monitor-v1");
        material.update(interval.to_be_bytes());
        material.update(timeout.to_be_bytes());
        Self {
            kind: "ltm/monitor/http".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review one new credential-free HTTP monitor with a fixed GET request
    /// and a successful HTTP status matcher. Both native strings and timings
    /// must match the pending revision.
    #[must_use]
    pub fn http_request_monitor_created(
        object: impl Into<String>,
        interval: u32,
        timeout: u32,
        send: &str,
        recv: &str,
    ) -> Option<Self> {
        use sha2::{Digest, Sha256};

        let request = send
            .strip_prefix("GET ")?
            .strip_suffix(r"\r\nConnection: close\r\n\r\n")?;
        let (path, host) = request.split_once(r" HTTP/1.1\r\nHost: ")?;
        let path = path.strip_prefix('/')?;
        let status = recv.strip_prefix(r"^HTTP/1\.[01] 2")?.strip_suffix(' ')?;
        let allowed = |text: &str, punctuation: &[u8]| {
            text.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || punctuation.contains(&byte))
        };
        if path.len() > 255
            || !allowed(path, b"._~/%-")
            || host.is_empty()
            || host.len() > 253
            || !allowed(host, b".-")
            || status.len() != 2
            || !status.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let mut material = Sha256::new();
        material.update(b"estate-reviewed-http-request-monitor-v1");
        material.update(interval.to_be_bytes());
        material.update(timeout.to_be_bytes());
        material.update(Sha256::digest(send.as_bytes()));
        material.update(Sha256::digest(recv.as_bytes()));
        Some(Self {
            kind: "ltm/monitor/http".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        })
    }

    /// Review a client SSL profile with the qualified `/Common/clientssl`
    /// parent, explicit cipher group and one certificate and key. The
    /// protected delta reader verifies the option mask, inherited settings
    /// and absence of a chain passphrase before accepting this creation.
    #[must_use]
    pub fn client_ssl_profile_created(
        object: impl Into<String>,
        cipher_group: &str,
        chain_name: &str,
        certificate: &str,
        key: &str,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-client-ssl-profile-v1");
        for field in [cipher_group, chain_name, certificate, key] {
            material.update(Sha256::digest(field.as_bytes()));
        }
        Self {
            kind: "ltm/profile/client-ssl".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review a first-match LTM policy draft with one catch-all WAF action.
    #[must_use]
    pub fn waf_policy_draft_created(object: impl Into<String>, rule: &str, waf: &str) -> Self {
        Self::waf_policy(object.into(), rule, waf, b"estate-reviewed-waf-draft-v1")
    }

    /// Review the exact draft consumed by an LTM policy publication.
    #[must_use]
    pub fn waf_policy_draft_removed(object: impl Into<String>, rule: &str, waf: &str) -> Self {
        let mut draft = Self::waf_policy_draft_created(object, rule, waf);
        draft.before = draft.after.take();
        draft
    }

    /// Review the published first-match policy that enables the WAF policy.
    #[must_use]
    pub fn waf_policy_published(object: impl Into<String>, rule: &str, waf: &str) -> Self {
        Self::waf_policy(
            object.into(),
            rule,
            waf,
            b"estate-reviewed-waf-published-v1",
        )
    }

    fn waf_policy(object: String, rule: &str, waf: &str, domain: &[u8]) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(domain);
        material.update(Sha256::digest(rule.as_bytes()));
        material.update(Sha256::digest(waf.as_bytes()));
        Self {
            kind: "ltm/policy".into(),
            object,
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review the draft folder with inherited group membership and a local
    /// traffic group. Its creation requires an independent predecessor read.
    #[must_use]
    pub fn policy_draft_folder_created(object: impl Into<String>, group: &str) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-policy-draft-folder-v1");
        material.update(group.as_bytes());
        Self {
            kind: "sys/folder".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review one disabled TCP 443 listener, its pool, its LTM policy,
    /// its client SSL profile and the ASM profile created by that policy.
    #[must_use]
    pub fn disabled_https_listener_created(
        object: impl Into<String>,
        address: std::net::Ipv4Addr,
        pool: &str,
        policy: &str,
        client_ssl: &str,
        asm_profile: &str,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-disabled-https-listener-v1");
        material.update(address.octets());
        for reference in [pool, policy, client_ssl, asm_profile] {
            material.update(Sha256::digest(reference.as_bytes()));
        }
        Self {
            kind: "ltm/virtual".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review the floating address that BIG-IP creates for a disabled listener.
    /// This qualified shape answers ARP and has route advertisement disabled.
    #[must_use]
    pub fn floating_listener_address_created(
        object: impl Into<String>,
        address: std::net::Ipv4Addr,
        traffic_group: &str,
    ) -> Self {
        use sha2::{Digest, Sha256};

        let mut material = Sha256::new();
        material.update(b"estate-reviewed-floating-listener-address-v1");
        material.update(address.octets());
        material.update(Sha256::digest(traffic_group.as_bytes()));
        Self {
            kind: "ltm/virtual-address".into(),
            object: object.into(),
            path: Vec::new(),
            before: None,
            after: Some(material.finalize().into()),
        }
    }

    /// Review the transition from a disabled listener to an enabled listener.
    #[must_use]
    pub fn listener_enabled(object: impl Into<String>) -> Self {
        Self::native_field(
            "ltm/virtual",
            object.into(),
            "enabled",
            "disabled",
            "enabled",
        )
    }

    /// The reviewed change between two explicitly set pool descriptions.
    /// Each value is the SHA-256 digest of its UTF-8 bytes.
    #[must_use]
    pub fn pool_description(object: impl Into<String>, before: &str, after: &str) -> Self {
        Self::native_field("ltm/pool", object.into(), "description", before, after)
    }

    /// The reviewed change between two qualified pool balancing algorithms.
    /// Values are the SHA-256 digests of the canonical native algorithm names.
    #[must_use]
    pub fn pool_balancing(
        object: impl Into<String>,
        before: ReviewedPoolBalancing,
        after: ReviewedPoolBalancing,
    ) -> Self {
        Self::native_field(
            "ltm/pool",
            object.into(),
            "load-balancing-mode",
            before.native(),
            after.native(),
        )
    }

    /// The reviewed change to an explicitly configured HTTP monitor timeout.
    /// Values are the SHA-256 digests of the canonical decimal seconds.
    #[must_use]
    pub fn http_monitor_timeout(object: impl Into<String>, before: u32, after: u32) -> Self {
        Self::native_field(
            "ltm/monitor/http",
            object.into(),
            "timeout",
            &before.to_string(),
            &after.to_string(),
        )
    }

    fn native_field(kind: &str, object: String, field: &str, before: &str, after: &str) -> Self {
        use sha2::{Digest, Sha256};

        Self {
            kind: kind.into(),
            object,
            path: vec![field.into()],
            before: Some(Sha256::digest(before.as_bytes()).into()),
            after: Some(Sha256::digest(after.as_bytes()).into()),
        }
    }
}

/// The delta read under the selected writer's protection, associated with
/// the same predecessor and pending commit as the reviewed push.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Delta {
    /// Full device group path.
    pub group: String,
    /// Management authority of the staged commit.
    pub writer: String,
    /// The common predecessor of the pending revision.
    pub previous: Revision,
    /// The actual pending revision read with the delta.
    pub pending: Revision,
    /// Whether all synchronisable configuration was covered.
    pub complete: bool,
    /// All changes the push would send to the receiving peers.
    pub entries: BTreeSet<DeltaEntry>,
}

impl Delta {
    /// Whether this complete observation corresponds to the exact reviewed
    /// group, writer and predecessor with a single value at every path.
    #[must_use]
    pub fn matches(&self, intent: &GroupSync) -> bool {
        let mut keys = BTreeSet::new();
        self.complete
            && self.group == intent.target.group
            && self.writer == intent.writer
            && self.previous == intent.previous
            && self.pending == intent.target.expected
            && !self.entries.is_empty()
            && self.entries.iter().all(|change| {
                !change.kind.is_empty()
                    && change.object.starts_with('/')
                    && change.before != change.after
                    && change.path.iter().all(|part| !part.is_empty())
                    && keys.insert((&change.kind, &change.object, &change.path))
            })
    }
}

/// The `ConfigSync` revision tuple. The native timestamp is opaque.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Revision {
    /// Full path of the device that made the change.
    pub originator: String,
    /// Commit identifier in that originator's sequence.
    pub id: u64,
    /// Device data identifier reported with this commit.
    pub device_data_id: u64,
    /// Native `ConfigSync` timestamp.
    pub timestamp: u64,
}

impl Revision {
    pub(crate) fn known(&self) -> bool {
        full_name(&self.originator) && self.id != 0 && self.timestamp != 0
    }
}

/// A commit as shown by the native incremental cache. `GroupStatus` also
/// supplies the independent device data identifier.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CacheRevision {
    pub originator: String,
    pub id: u64,
    pub timestamp: u64,
}

impl CacheRevision {
    fn matches(&self, revision: &Revision) -> bool {
        self.originator == revision.originator
            && self.id == revision.id
            && self.timestamp == revision.timestamp
    }

    fn known(&self) -> bool {
        full_name(&self.originator) && self.id != 0 && self.timestamp != 0
    }
}

/// The two commit headers associated with a transaction in the cache.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CacheTransaction {
    pub previous: Option<CacheRevision>,
    pub pending: CacheRevision,
}

/// Redacted native transaction headers for exactly one group. Message
/// payloads stay on the appliance.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CacheStatus {
    pub group: String,
    pub messages: usize,
    pub transactions: Vec<CacheTransaction>,
}

impl CacheStatus {
    /// The contiguous native cache suffix from the reviewed predecessor to
    /// the exact pending revision. Verify the group status independently before
    /// using this diagnostic. A reviewed push also needs complete change
    /// evidence and must account for native full-load fallback.
    #[must_use]
    pub fn window(&self, previous: &Revision, pending: &Revision) -> Option<&[CacheTransaction]> {
        let start = self.transactions.iter().position(|entry| {
            entry
                .previous
                .as_ref()
                .is_some_and(|mark| mark.matches(previous))
        })?;
        let suffix = &self.transactions[start..];
        (suffix.last()?.pending.matches(pending)
            && suffix
                .windows(2)
                .all(|adjacent| adjacent[1].previous.as_ref() == Some(&adjacent[0].pending)))
        .then_some(suffix)
    }
}

pub(crate) fn decode_cache(group: &str, data: &[u8]) -> Result<CacheStatus, Problem> {
    let report: CacheStatus = serde_json::from_slice(data).map_err(|_| incomplete())?;
    let mut commits = BTreeSet::new();
    if report.group != group
        || report.transactions.iter().any(|entry| {
            !entry.pending.known()
                || !commits.insert(&entry.pending)
                || entry
                    .previous
                    .as_ref()
                    .is_some_and(|prior| !prior.known() || prior == &entry.pending)
        })
    {
        return Err(incomplete());
    }
    Ok(report)
}

/// One management endpoint's view of a selected `ConfigSync` group.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct GroupStatus {
    /// Full path of the selected group.
    pub group: String,
    /// The endpoint's own device name from running configuration.
    pub local: String,
    /// Whether this group automatically propagates configuration changes.
    pub auto_sync: Option<bool>,
    /// Whether the group is configured to request a full load for every sync.
    pub full_load_on_sync: Option<bool>,
    /// The configured kind of group.
    pub kind: Option<GroupKind>,
    /// Commit reported for each member. An uninitialised commit is unknown.
    pub members: BTreeMap<String, Option<Revision>>,
}

/// One protected management endpoint's traffic-group membership and state.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TrafficStatus {
    /// Full path of the traffic group.
    pub group: String,
    /// Full device paths and the failover daemon's reported states.
    pub members: BTreeMap<String, String>,
}

impl TrafficStatus {
    /// The active member when it is unique and all other members report standby.
    #[must_use]
    pub fn active(&self) -> Option<&str> {
        let mut active = None;
        for (name, state) in &self.members {
            match state.as_str() {
                "active" if active.is_none() => active = Some(name.as_str()),
                "standby" => {}
                _ => return None,
            }
        }
        active
    }
}

/// The state of each device in each traffic group of one report.
pub(crate) fn traffic_groups(
    text: &str,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, Problem> {
    let report = tmsh::show::field_fmt(text);
    if !report.complete || report.sections.is_empty() {
        return Err(incomplete());
    }
    let mut groups: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for section in report.sections {
        let field = |key| {
            let mut matching = section.fields.iter().filter(|field| field.path == key);
            let value = matching.next()?.value.as_str();
            matching.next().is_none().then_some(value)
        };
        // This group never moves, and it can have a row without a device.
        if field("traffic-group").map(full_path).as_deref() == Some(LOCAL_ONLY) {
            continue;
        }
        let (Some(name), Some(state), Some(group)) = (
            field("device-name"),
            field("failover-state"),
            field("traffic-group"),
        ) else {
            return Err(incomplete());
        };
        let (name, group) = (full_path(name), full_path(group));
        let header = tmsh::words(&section.header);
        let [module, kind, object] = header.as_slice() else {
            return Err(incomplete());
        };
        let (header_group, header_device) = object.split_once(':').ok_or_else(incomplete)?;
        if module != "cm"
            || kind != "traffic-group"
            || full_path(header_group) != group
            || full_path(header_device) != name
            || !full_name(&name)
            || groups
                .entry(group)
                .or_default()
                .insert(name, state.to_owned())
                .is_some()
        {
            return Err(incomplete());
        }
    }
    Ok(groups)
}

pub(crate) fn traffic_status(group: &str, text: &str) -> Result<TrafficStatus, Problem> {
    let mut groups = traffic_groups(text)?;
    match (groups.remove(group), groups.is_empty()) {
        (Some(members), true) => Ok(TrafficStatus {
            group: group.into(),
            members,
        }),
        _ => Err(incomplete()),
    }
}

/// A reviewed group and its expected management authorities.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct GroupAudit {
    /// The full device-group path.
    pub group: String,
    /// Management authority to full CM device name.
    pub peers: BTreeMap<String, String>,
    /// The exact commit to find on all peers.
    pub expected: Revision,
}

/// Evidence collected across the expected group members.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Convergence {
    /// The expected commit.
    pub expected: Revision,
    /// Reports keyed by independent management authority.
    pub peers: BTreeMap<String, GroupStatus>,
    /// Whether every endpoint reported the expected identity, membership and commit.
    pub converged: bool,
}

impl GroupAudit {
    /// Reads each expected member once through its own management authority.
    /// A matching observation is evidence at read time. It does not fence
    /// subsequent changes or prove persistence or the serving member.
    ///
    /// # Errors
    /// An invalid audit request or a problem reading any of the authorities.
    pub fn inspect<E: From<Problem>>(
        &self,
        mut read: impl FnMut(&str, &str) -> Result<GroupStatus, E>,
    ) -> Result<Convergence, E> {
        let names = self.validate()?;
        let mut converged = true;
        let mut peers = BTreeMap::new();
        for (authority, local) in &self.peers {
            let status = read(authority, &self.group)?;
            converged &= status.matches(&self.group, local, &names)
                && status
                    .members
                    .values()
                    .all(|revision| revision.as_ref() == Some(&self.expected));
            peers.insert(authority.clone(), status);
        }
        Ok(Convergence {
            expected: self.expected.clone(),
            peers,
            converged,
        })
    }

    fn validate(&self) -> Result<BTreeSet<&str>, Problem> {
        validate_group(&self.group)?;
        let names: BTreeSet<_> = self.peers.values().map(String::as_str).collect();
        if names.len() < 2
            || names.len() != self.peers.len()
            || self.peers.keys().any(String::is_empty)
            || names.iter().any(|name| !full_name(name))
            || !self.expected.known()
            || !names.contains(self.expected.originator.as_str())
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "a group audit needs distinct peer identities and a known member revision",
            ));
        }

        Ok(names)
    }
}

impl GroupStatus {
    fn matches(&self, group: &str, local: &str, names: &BTreeSet<&str>) -> bool {
        self.group == group
            && self.local == local
            && self
                .members
                .keys()
                .map(String::as_str)
                .eq(names.iter().copied())
    }
}

/// A manual push of one reviewed writer revision to its whole group.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct GroupSync {
    /// The management authority that owns the new revision.
    pub writer: String,
    /// The revision previously verified on all peers before staging.
    pub previous: Revision,
    /// The group, all peer authorities and the desired writer revision.
    pub target: GroupAudit,
}

/// A reason a peer's preview cannot permit submission.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SyncBlocker {
    /// The management endpoint or configured group membership is unexpected.
    Membership,
    /// Manual sync with the reviewed load policy cannot be established.
    GroupPolicy,
    /// A revision is unknown, unreviewed, stale, or already advancing.
    Revision,
}

/// The peer evidence and effects of a reviewed manual push.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SyncPreview {
    /// The reviewed intent, including its whole-group scope.
    pub intent: GroupSync,
    /// The fresh peer observations.
    pub evidence: Convergence,
    /// Peer authorities that cannot establish an expected precondition.
    pub blocked: BTreeMap<String, SyncBlocker>,
    /// A ready request requires sync of all synchronisable configuration in
    /// the device group. The receiving peers can save their configuration.
    pub receiving_peers_can_save: bool,
}

impl SyncPreview {
    /// Whether the observed preconditions permit preparing the push.
    #[must_use]
    pub fn ready(&self) -> bool {
        !self.evidence.converged && self.blocked.is_empty()
    }
}

impl GroupSync {
    /// Inspects the required precondition on each expected member. Every
    /// endpoint must see the writer at the desired revision and every
    /// other peer at the reviewed prior revision. In particular, a peer
    /// with its own local changes rejects the push.
    ///
    /// The readback is point-in-time evidence. A caller that sends a push
    /// must keep the group under exclusion and revalidate before submission.
    ///
    /// # Errors
    /// Invalid topology or revision, or the problem of reading a peer.
    pub fn preview<E: From<Problem>>(
        &self,
        read: impl FnMut(&str, &str) -> Result<GroupStatus, E>,
    ) -> Result<SyncPreview, E> {
        self.preview_with_delta(None, read)
    }

    /// Preview a complete exact delta. A native revision counter can restart
    /// after a group configuration change. The reviewed send still requires
    /// the protected cache to prove the exact predecessor and complete delta.
    /// # Errors
    /// An incomplete or different delta, invalid topology or revision, or the
    /// problem of reading a peer.
    pub fn preview_for_delta<E: From<Problem>>(
        &self,
        delta: &Delta,
        read: impl FnMut(&str, &str) -> Result<GroupStatus, E>,
    ) -> Result<SyncPreview, E> {
        self.preview_with_delta(Some(delta), read)
    }

    fn preview_with_delta<E: From<Problem>>(
        &self,
        reviewed: Option<&Delta>,
        read: impl FnMut(&str, &str) -> Result<GroupStatus, E>,
    ) -> Result<SyncPreview, E> {
        let names = self.target.validate()?;
        let expected = &self.target.expected;
        if self.target.peers.get(&self.writer) != Some(&expected.originator)
            || !self.previous.known()
            || !names.contains(self.previous.originator.as_str())
            || self.previous == *expected
            || reviewed.is_some_and(|delta| !delta.matches(self))
            || (self.previous.originator == expected.originator
                && self.previous.device_data_id == expected.device_data_id
                && self.previous.id >= expected.id
                && (reviewed.is_none() || self.previous.timestamp >= expected.timestamp))
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "a sync needs a reviewed predecessor and a new revision from its designated writer",
            )
            .into());
        }

        let evidence = self.target.inspect(read)?;
        let kind = evidence.peers[&self.writer].kind;
        let blocked = if evidence.converged {
            BTreeMap::new()
        } else {
            evidence
                .peers
                .iter()
                .filter_map(|(authority, status)| {
                    let reason = if !status.matches(
                        &self.target.group,
                        &self.target.peers[authority],
                        &names,
                    ) {
                        SyncBlocker::Membership
                    } else if status.auto_sync != Some(false)
                        || status.full_load_on_sync != Some(false)
                        || kind.is_none()
                        || status.kind != kind
                    {
                        SyncBlocker::GroupPolicy
                    } else if !status.members.iter().all(|(name, reported)| {
                        let required = if name == &expected.originator {
                            expected
                        } else {
                            &self.previous
                        };
                        reported.as_ref() == Some(required)
                    }) {
                        SyncBlocker::Revision
                    } else {
                        return None;
                    };
                    Some((authority.clone(), reason))
                })
                .collect()
        };
        Ok(SyncPreview {
            intent: self.clone(),
            receiving_peers_can_save: !evidence.converged,
            evidence,
            blocked,
        })
    }
}

pub(crate) fn full_name(name: &str) -> bool {
    ObjectPath::parse_qualified(name).is_ok()
}

pub(crate) fn validate_group(group: &str) -> Result<(), Problem> {
    if !full_name(group) {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.key.invalid",
            "expected the full path of a ConfigSync group",
        ));
    }
    Ok(())
}

pub(crate) fn incomplete() -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.incomplete-baseline",
        "the ConfigSync diagnostic did not report complete member evidence",
    )
}

#[derive(Deserialize)]
struct Report {
    devices: String,
    groups: String,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    group: String,
    device: String,
    revision: Option<Revision>,
}

fn full_path(name: &str) -> String {
    if name.starts_with('/') {
        name.into()
    } else {
        format!("/{name}")
    }
}

struct Configured {
    members: BTreeSet<String>,
    auto_sync: Option<bool>,
    full_load_on_sync: Option<bool>,
    kind: Option<GroupKind>,
}

fn configured_group(text: &str, group: &str) -> Result<Configured, Problem> {
    let (stanzas, complete) = tmsh::stanzas(text);
    if !complete {
        return Err(incomplete());
    }
    let mut matched = None;
    for stanza in stanzas {
        let header = tmsh::words(&stanza.header);
        let [module, kind, name] = header.as_slice() else {
            return Err(incomplete());
        };
        if module != "cm" || kind != "device-group" {
            return Err(incomplete());
        }
        if full_path(name) == group && matched.replace(stanza.body).is_some() {
            return Err(incomplete());
        }
    }
    let mut settings = BTreeMap::new();
    for setting in tmsh::settings(&matched.ok_or_else(incomplete)?) {
        if settings.insert(setting.key, setting.value).is_some() {
            return Err(incomplete());
        }
    }
    let body = settings
        .get("devices")
        .and_then(|devices| devices.trim().strip_prefix('{'))
        .and_then(|value| value.strip_suffix('}'))
        .ok_or_else(incomplete)?;
    let (stanzas, complete) = tmsh::stanzas(body);
    if !complete {
        return Err(incomplete());
    }
    let mut members = BTreeSet::new();
    for stanza in stanzas {
        let words = tmsh::words(&stanza.header);
        let [name] = words.as_slice() else {
            return Err(incomplete());
        };
        let name = full_path(name);
        if !full_name(&name) || !members.insert(name) {
            return Err(incomplete());
        }
    }
    Ok(Configured {
        members,
        auto_sync: match settings.get("auto-sync").map(String::as_str) {
            Some("enabled") => Some(true),
            Some("disabled") => Some(false),
            _ => None,
        },
        full_load_on_sync: match settings.get("full-load-on-sync").map(String::as_str) {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        },
        kind: match settings.get("type").map(String::as_str) {
            Some("sync-only") => Some(GroupKind::SyncOnly),
            Some("sync-failover") => Some(GroupKind::SyncFailover),
            _ => None,
        },
    })
}

pub(crate) fn decode(group: &str, bytes: &[u8]) -> Result<GroupStatus, Problem> {
    let report: Report = serde_json::from_slice(bytes).map_err(|_| incomplete())?;
    let (stanzas, complete) = tmsh::stanzas(&report.devices);
    if !complete {
        return Err(incomplete());
    }
    let mut local = None;
    for stanza in stanzas {
        let header = tmsh::words(&stanza.header);
        let [module, kind, name] = header.as_slice() else {
            return Err(incomplete());
        };
        if module != "cm" || kind != "device" {
            return Err(incomplete());
        }
        let name = full_path(name);
        let settings = tmsh::settings(&stanza.body);
        let [setting] = settings.as_slice() else {
            return Err(incomplete());
        };
        if !full_name(&name) || setting.key != "self-device" {
            return Err(incomplete());
        }
        match setting.value.as_str() {
            "true" if local.is_none() => local = Some(name),
            "false" => {}
            _ => return Err(incomplete()),
        }
    }

    let local = local.ok_or_else(incomplete)?;
    let mut members = BTreeMap::new();
    for row in report.rows.into_iter().filter(|row| row.group == group) {
        if !full_name(&row.device) {
            return Err(incomplete());
        }
        let revision = row.revision.filter(Revision::known);
        match members.entry(row.device) {
            Entry::Vacant(slot) => {
                slot.insert(revision);
            }
            // The diagnostic can return copies of one member from both peers.
            Entry::Occupied(slot) if slot.get() == &revision => {}
            Entry::Occupied(_) => return Err(incomplete()),
        }
    }
    let configured = configured_group(&report.groups, group)?;
    if !members.contains_key(&local) || !members.keys().eq(configured.members.iter()) {
        return Err(incomplete());
    }
    Ok(GroupStatus {
        group: group.into(),
        local,
        auto_sync: configured.auto_sync,
        full_load_on_sync: configured.full_load_on_sync,
        kind: configured.kind,
        members,
    })
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    const GROUP: &str = "/Common/control-ha";

    fn observed(id: u64) -> Revision {
        Revision {
            originator: "/Common/device".into(),
            id,
            device_data_id: 0,
            timestamp: 100 + id,
        }
    }

    fn headers() -> CacheStatus {
        let revision = |id| CacheRevision {
            originator: "/Common/device".into(),
            id,
            timestamp: 100 + id,
        };
        CacheStatus {
            group: GROUP.into(),
            messages: 3,
            transactions: vec![
                CacheTransaction {
                    previous: None,
                    pending: revision(1),
                },
                CacheTransaction {
                    previous: Some(revision(1)),
                    pending: revision(8),
                },
                CacheTransaction {
                    previous: Some(revision(8)),
                    pending: revision(64),
                },
            ],
        }
    }

    #[test]
    fn cache_window_needs_the_exact_predecessor_and_unchanged_pending_tail() {
        let mut cache = headers();
        assert_eq!(cache.window(&observed(1), &observed(64)).unwrap().len(), 2);
        assert!(cache.window(&observed(1), &observed(8)).is_none());
        assert!(cache.window(&observed(7), &observed(64)).is_none());
        cache.transactions.remove(1);
        assert!(cache.window(&observed(1), &observed(64)).is_none());
    }

    #[test]
    fn cache_headers_refuse_foreign_groups_and_duplicate_commits() {
        let mut cache = headers();
        let data = serde_json::to_vec(&cache).unwrap();
        assert_eq!(decode_cache(GROUP, &data).unwrap(), cache);
        assert!(decode_cache("/Common/foreign", &data).is_err());
        cache.transactions.push(cache.transactions[2].clone());
        assert!(decode_cache(GROUP, &serde_json::to_vec(&cache).unwrap()).is_err());
    }
}
