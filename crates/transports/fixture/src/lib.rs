// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A simulated BIG-IP behind [`HttpExchange`] and [`TmshCarrier`], for tests.
//!
//! It keeps pools, members, data groups and REST transactions, with one
//! generation counter for the device, as 21.1.0.4 does. A transaction is
//! atomic: a create of a data group that exists fails the whole transaction.
//! A fault can drop the reply of one exchange after the device applied it, or
//! refuse an exchange before it is sent.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use bigip_call::{Call, Problem};
use bigip_conf_tree::{objects, tmsh};
use bigip_transport::{
    HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest, lost_reply, not_sent,
};
use serde_json::{Value, json};

pub mod access;
pub mod firewall;
pub mod gtm;
mod members;
mod plain;
mod policy;
mod traffic;
pub mod waf;

/// The base MAC of the device.
pub const BASE_MAC: &str = "00:00:5e:00:53:01";

/// The question of tmsh for the base MAC.
pub const LIST_DEVICES: &str = "list /cm device recursive self-device base-mac";

/// The REST form of [`list_devices`].
fn local_device() -> HttpReply {
    let device = json!({"selfDevice": "true", "baseMac": BASE_MAC});
    reply(200, &json!({ "items": [device] }))
}

/// The answer to [`LIST_DEVICES`] of a device with this base MAC.
#[must_use]
pub fn list_devices(base_mac: &str) -> String {
    format!("cm device /Common/fixture {{\n    base-mac {base_mac}\n    self-device true\n}}\n")
}

/// One pool member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its ratio.
    pub ratio: i64,
    /// `user-enabled` or `user-disabled`.
    pub session: String,
    /// The generation of its last change.
    pub generation: u64,
    /// Its other REST properties, such as `description`. A write of the member
    /// list removes each one that the list does not have, as BIG-IP does.
    pub other: serde_json::Map<String, Value>,
}

/// The REST properties of a member in a write that have no field of their own.
fn other_properties(body: &Value) -> serde_json::Map<String, Value> {
    let own = ["name", "partition", "ratio", "session"];
    let all = body.as_object().into_iter().flatten();
    let mut other = all
        .filter(|(word, _)| !own.contains(&word.as_str()))
        .map(|(word, value)| (word.clone(), value.clone()))
        .collect();
    plain::name_no_monitor(&mut other);
    other
}

/// The address, the state and the connections of a virtual server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    /// The address and the port.
    pub destination: String,
    /// False for a virtual server that takes no new connection.
    pub enabled: bool,
    /// The connections now, one for each row of its statistics.
    pub connections: Vec<u64>,
}

/// One pool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pool {
    /// The members by full name, such as `/P/web1:8443`.
    pub members: BTreeMap<String, Member>,
    /// The configured load balancing method.
    pub mode: String,
    /// The generation of its last change.
    pub generation: u64,
    /// True for a pool with a monitor. The device then gives the session of an
    /// enabled member as `monitor-enabled`.
    pub monitored: bool,
    /// The monitor rule that a create gave.
    pub monitor: Option<String>,
    /// The other options that a write gave, with their REST names.
    pub options: serde_json::Map<String, Value>,
}

impl Pool {
    fn shown_session<'a>(&self, member: &'a Member) -> &'a str {
        match &*member.session {
            "user-enabled" if self.monitored => "monitor-enabled",
            session => session,
        }
    }

    fn add_member(
        &mut self,
        pool: &str,
        body: &Value,
        generation: u64,
    ) -> Result<(), (u16, String)> {
        let name = body["name"].as_str().unwrap_or_default().to_owned();
        if self.members.contains_key(&name) {
            return Err((
                409,
                format!(
                    "01020066:3: The requested Pool Member ({pool} {name}) already exists in partition P."
                ),
            ));
        }
        let member = Member {
            ratio: body["ratio"].as_i64().unwrap_or(1),
            session: body["session"].as_str().unwrap_or("user-enabled").into(),
            generation,
            other: other_properties(body),
        };
        self.members.insert(name, member);
        Ok(())
    }

    fn remove_member(&mut self, name: &str) -> Result<(), (u16, String)> {
        self.members.remove(name).map(|_| ()).ok_or_else(|| {
            (
                404,
                format!("01020036:3: The requested pool member ({name}) was not found."),
            )
        })
    }

    fn replace_members(
        &mut self,
        pool_name: &str,
        body: &Value,
        generation: u64,
    ) -> Result<(), (u16, String)> {
        let items = body["members"]
            .as_array()
            .ok_or((400, "members must be a list".to_owned()))?;
        let mut members = BTreeMap::new();
        for item in items {
            let name = item["name"].as_str().unwrap_or_default();
            let full = if name.starts_with('/') {
                name.to_owned()
            } else {
                format!("{}/{name}", pool_name.rsplit_once('/').unwrap().0)
            };
            let session = item["session"].as_str().map_or_else(
                || {
                    self.members
                        .get(&full)
                        .map_or("user-enabled".into(), |m| m.session.clone())
                },
                str::to_owned,
            );
            members.insert(
                full,
                Member {
                    ratio: item["ratio"].as_i64().unwrap_or(1),
                    session,
                    generation,
                    other: other_properties(item),
                },
            );
        }
        self.members = members;
        Ok(())
    }
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            members: BTreeMap::new(),
            mode: "round-robin".into(),
            generation: 0,
            monitored: false,
            monitor: None,
            options: serde_json::Map::new(),
        }
    }
}

/// One HTTP monitor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    /// Its interval.
    pub interval: i64,
    /// The clear text of the password that the device last got, with a
    /// backslash before each double quote and backslash. A read shows
    /// it only as `$M$` text, as BIG-IP does.
    pub password: Option<String>,
    /// The generation of its last change.
    pub generation: u64,
}

/// Where a fault stops an exchange (errors.md "Tests": the transport
/// closes, delays or loses each exchange at each point).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Point {
    /// The connection fails before the request: not sent.
    BeforeSend,
    /// The connection closes after the request and before the device
    /// applies it: maybe delivered, and not applied.
    AfterSend,
    /// The device applies the request, and the reply is lost: maybe
    /// delivered, and applied.
    AfterApply,
    /// The device applies the request, and the reply comes after this
    /// delay. If the deadline of the call comes first, no reply comes.
    Delay(std::time::Duration),
    /// The device answers with this HTTP status and message, and applies
    /// nothing. tmsh has no status, so it gives the message as an error. Without
    /// a message the body is empty, as for a REST service that starts.
    Reply(u16, &'static str),
    /// The device applies the request, and answers with this HTTP status and
    /// message. For tmsh, this is a failure of the REST utility that runs it.
    ReplyAfterApply(u16, &'static str),
}

/// The generations after a [`restore`](Device::restore) of the device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Generations {
    /// Those of the archive, so a number can come back with other content.
    Archived,
    /// One new generation for each pool, data group and monitor, later than
    /// each one before.
    New,
}

/// A fault for one exchange, matched by method and a part of the path. The path
/// `publish` is the publish of a draft.
#[derive(Clone, Debug)]
pub struct Fault {
    /// The method.
    pub method: String,
    /// A part of the path.
    pub path: String,
    /// Where the fault stops the exchange.
    pub point: Point,
}

/// A queued command: method, path and body.
type Command = (String, String, Value);

/// What a read shows for a password that is set.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Shown {
    /// `$M$` text.
    #[default]
    Encrypted,
    /// The value, as for a field that the device does not encrypt.
    Clear,
    /// `****`, as BIG-IP shows to a role that cannot see the field.
    Masked,
}

/// What tmsh does with an option that has no value.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Bare {
    /// It says that the value is missing.
    #[default]
    Missing,
    /// It does not take the option, as for a role that cannot write it.
    Unexpected,
    /// It accepts the command and clears the field.
    Clears,
}

/// The state of the device.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// The generation counter of the device.
    pub generation: u64,
    /// Pools by full name.
    pub pools: BTreeMap<String, Pool>,
    /// The addresses that DNS gives for a domain name.
    pub dns: BTreeMap<String, Vec<String>>,
    /// Internal data groups: name to records.
    pub data_groups: BTreeMap<String, (BTreeMap<String, String>, u64)>,
    /// The internal data groups of type `ip`. Each other one has the type `string`.
    pub address_groups: BTreeSet<String>,
    /// HTTP monitors by full name.
    pub monitors: BTreeMap<String, Monitor>,
    /// True if the exchange says that it protects secrets.
    pub verified: bool,
    /// The `asm-sync` of the device group of a pair. Without a pair, the device has
    /// only its trust group.
    pub asm_sync: Option<&'static str>,
    /// What a read shows for a password.
    pub shown: Shown,
    /// True if the device refuses a password, and repeats it in its message.
    pub refuse_passwords: bool,
    /// What tmsh does with the option `password` without a value.
    pub bare_password: Bare,
    transactions: BTreeMap<u64, (String, Vec<Command>)>,
    next_transaction: u64,
    faults: Vec<Fault>,
    /// Every request in order: method and path.
    pub log: Vec<(String, String)>,
    /// The number of commits that the device applied.
    pub commits: u32,
    /// The partitions that the account does not see. Each object in one reads
    /// as absent.
    pub hidden: BTreeSet<String>,
    /// Users by name: the login shell, and the role in each partition.
    pub users: BTreeMap<String, (String, BTreeMap<String, String>)>,
    /// The WAF policies, by the identifier of the service.
    pub waf: waf::Policies,
    /// WAF bulk tasks by ID, as the service shows them.
    pub bulk_tasks: BTreeMap<String, Value>,
    next_task: u64,
    /// The active generation of each access profile, by full name.
    pub access: BTreeMap<String, u64>,
    /// The number of access applies that the device ran.
    pub applies: u32,
    /// Access policies, their items, and the marker of each profile.
    pub access_objects: access::Objects,
    /// LTM policies and their drafts by full path, in the REST form with
    /// the rules and their actions expanded.
    pub ltm_policies: BTreeMap<String, Value>,
    /// The LTM policy drafts that the open transaction made. It cannot publish
    /// one with `true`. `None` outside a transaction.
    drafts_written: Option<BTreeMap<String, bool>>,
    /// The profiles of each virtual server, by full name.
    pub virtuals: BTreeMap<String, Vec<String>>,
    /// The side of each profile of a virtual server that is not on both sides.
    pub contexts: BTreeMap<(String, String), String>,
    /// The listeners of the virtual servers that have one.
    pub listeners: BTreeMap<String, Listener>,
    /// More fields of the virtual servers, in the REST form.
    pub virtual_fields: BTreeMap<String, serde_json::Map<String, Value>>,
    /// The objects of the DNS module, by kind and full path.
    pub gtm: gtm::Objects,
    /// The names in REST of the own fields of a profile, by full path. A read
    /// without the other fields shows only these.
    pub own: BTreeMap<String, Vec<String>>,
    /// The firewall policies and their compiler.
    pub firewall: firewall::Firewall,
    /// The reply to a GET of each of these paths, without its query, in
    /// place of the one that the state gives.
    pub replies: BTreeMap<String, Value>,
}

/// The answer for a SNAT pool that is not in [`State::replies`].
fn no_snat_pool(route: &str) -> HttpReply {
    let name = path_name(route.trim_start_matches("/mgmt/tm/ltm/snatpool/"));
    let text = format!("01020036:3: The requested SNAT pool ({name}) was not found.");
    error(404, &text)
}

/// The REST form of one access object, by its name and the generation.
type AccessJson = fn(&access::Objects, &str, u64) -> Option<Value>;

/// A simulated device. Clones share the state.
#[derive(Clone, Debug, Default)]
pub struct Device(Arc<Mutex<State>>);

impl Device {
    /// Adds a user with a login shell and one role in a partition, such as
    /// `all-partitions`.
    pub fn add_user(&self, name: &str, shell: &str, partition: &str, role: &str) {
        self.state().users.insert(
            name.into(),
            (
                shell.into(),
                BTreeMap::from([(partition.into(), role.into())]),
            ),
        );
    }

    /// A device with one pool in a partition.
    #[must_use]
    pub fn with_pool(pool: &str, members: &[(&str, i64)]) -> Self {
        let device = Self::default();
        {
            let mut state = device.state();
            state.generation = 100;
            let members = members
                .iter()
                .map(|(name, ratio)| {
                    (
                        (*name).to_owned(),
                        Member {
                            ratio: *ratio,
                            session: "user-enabled".into(),
                            generation: 100,
                            other: serde_json::Map::new(),
                        },
                    )
                })
                .collect();
            state.pools.insert(
                pool.into(),
                Pool {
                    members,
                    generation: 100,
                    ..Pool::default()
                },
            );
            state.next_transaction = 1_700_000_000;
        }
        device
    }

    /// The state, locked.
    ///
    /// # Panics
    /// If the lock is poisoned.
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// The configuration now, as an archive for [`restore`](Self::restore).
    #[must_use]
    pub fn archive(&self) -> State {
        self.state().clone()
    }

    /// Restores the configuration of an archive, as `load sys ucs` does. The
    /// fences of the archive come back with it, the later ones go, and an open
    /// transaction ends. The log and the number of commits go on.
    pub fn restore(&self, archive: &State, generations: Generations) {
        let mut state = self.state();
        let mut back = archive.clone();
        back.transactions.clear();
        back.drafts_written = None;
        back.next_transaction = state.next_transaction;
        back.log = std::mem::take(&mut state.log);
        back.commits = state.commits;
        back.faults = std::mem::take(&mut state.faults);
        if generations == Generations::New {
            let new = state.generation.max(back.generation) + 1;
            back.generation = new;
            for pool in back.pools.values_mut() {
                pool.generation = new;
                for member in pool.members.values_mut() {
                    member.generation = new;
                }
            }
            for (_, generation) in back.data_groups.values_mut() {
                *generation = new;
            }
            for monitor in back.monitors.values_mut() {
                monitor.generation = new;
            }
        }
        *state = back;
    }

    /// Adds a fault: after the device applies the request when
    /// `lose_reply`, and before the request goes out if not.
    pub fn fault(&self, method: &str, path: &str, lose_reply: bool) {
        let point = if lose_reply {
            Point::AfterApply
        } else {
            Point::BeforeSend
        };
        self.fault_at(method, path, point);
    }

    /// Adds a fault at a point of the exchange.
    pub fn fault_at(&self, method: &str, path: &str, point: Point) {
        self.state().faults.push(Fault {
            method: method.into(),
            path: path.into(),
            point,
        });
    }

    /// Removes every fault that has not fired.
    pub fn clear_faults(&self) {
        self.state().faults.clear();
    }

    /// Adds an HTTP monitor, with no password.
    pub fn add_monitor(&self, name: &str, interval: i64) {
        let mut state = self.state();
        let generation = state.generation;
        state.monitors.insert(
            name.into(),
            Monitor {
                interval,
                password: None,
                generation,
            },
        );
    }

    /// The device as if the transport verified it, so a secret can go
    /// through it.
    #[must_use]
    pub fn verified(self) -> Self {
        self.state().verified = true;
        self
    }

    /// The ratio of a member.
    #[must_use]
    pub fn ratio(&self, pool: &str, member: &str) -> Option<i64> {
        self.state()
            .pools
            .get(pool)?
            .members
            .get(member)
            .map(|m| m.ratio)
    }

    /// Adds a WAF policy with no parts, by its ID, in /Common.
    pub fn add_waf_policy(&self, id: &str) {
        self.add_waf_policy_at(id, &format!("/Common/{id}"), &json!({}));
    }

    /// Adds a WAF policy with a full path and fields, by its ID.
    pub fn add_waf_policy_at(&self, id: &str, full_path: &str, fields: &Value) {
        let fields = fields.as_object().cloned().unwrap_or_default();
        self.state().waf.add(id, full_path, fields);
    }

    /// The names of the URLs of a WAF policy.
    #[must_use]
    pub fn waf_urls(&self, id: &str) -> Vec<String> {
        self.state().waf.url_names(id)
    }

    /// Adds a published LTM policy whose rules each enable a WAF policy:
    /// rule, action and WAF policy.
    pub fn add_ltm_policy(&self, full_path: &str, rules: &[(&str, &str, &str)]) {
        let mut state = self.state();
        let generation = state.generation;
        let mut by_rule: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        for (rule, action, waf) in rules {
            by_rule.entry(rule).or_default().push(
                json!({"name": action, "asm": true, "enable": true, "policy": waf, "generation": generation}),
            );
        }
        let items: Vec<Value> = by_rule
            .into_iter()
            .enumerate()
            .map(|(ordinal, (rule, actions))| {
                json!({"name": rule, "ordinal": ordinal, "generation": generation,
                       "actionsReference": {"items": actions}})
            })
            .collect();
        let policy = ltm_policy_json(full_path, generation, &json!({"items": items}));
        state.ltm_policies.insert(full_path.into(), policy);
    }

    /// The WAF policy that an action of an LTM policy enables.
    #[must_use]
    pub fn ltm_policy_waf(&self, full_path: &str, rule: &str, action: &str) -> Option<String> {
        let state = self.state();
        let policy = state.ltm_policies.get(full_path)?;
        let rule = policy["rulesReference"]["items"]
            .as_array()?
            .iter()
            .find(|r| r["name"] == rule)?;
        let action = rule["actionsReference"]["items"]
            .as_array()?
            .iter()
            .find(|a| a["name"] == action)?;
        action["policy"].as_str().map(str::to_owned)
    }

    /// Adds an access profile with its active generation.
    pub fn add_access_profile(&self, name: &str, active: u64) {
        self.state().access.insert(name.into(), active);
    }

    /// Adds a firewall policy that is in effect. Each rule accepts the
    /// addresses of one list, as (rule, list).
    pub fn add_firewall_policy(&self, name: &str, rules: &[(&str, &str)]) {
        let rules = rules.iter().map(|(rule, list)| {
            let facts = firewall::Rule {
                action: "accept".into(),
                lists: vec![(*list).into()],
                description: None,
            };
            ((*rule).to_owned(), facts)
        });
        let rules: BTreeMap<_, _> = rules.collect();
        let firewall = &mut self.state().firewall;
        firewall.stored.insert(name.into(), rules.clone());
        firewall.enforced.insert(name.into(), rules);
    }

    /// The address lists in effect for a rule of a firewall policy.
    #[must_use]
    pub fn enforced_lists(&self, policy: &str, rule: &str) -> Vec<String> {
        let state = self.state();
        let rules = state.firewall.enforced.get(policy);
        let rule = rules.and_then(|rules| rules.get(rule));
        rule.map_or_else(Vec::new, |rule| rule.lists.clone())
    }

    /// Adds a virtual server with these profiles.
    pub fn add_virtual(&self, name: &str, profiles: &[&str]) {
        let profiles = profiles.iter().map(|p| (*p).to_owned()).collect();
        self.state().virtuals.insert(name.into(), profiles);
    }

    /// Adds a virtual server that is enabled, with a destination such as
    /// `192.0.2.10:443`.
    pub fn add_listener(&self, name: &str, destination: &str) {
        self.add_virtual(name, &["/Common/tcp"]);
        self.state().listeners.insert(
            name.into(),
            Listener {
                destination: destination.into(),
                enabled: true,
                connections: vec![0],
            },
        );
    }

    /// Puts an LTM policy and the web security profile on a virtual server.
    pub fn protect_virtual(&self, name: &str, policy: &str) {
        let mut state = self.state();
        let profiles = state.virtuals.entry(name.into()).or_default();
        for needed in ["/Common/http", "/Common/websecurity"] {
            if !profiles.iter().any(|one| one == needed) {
                profiles.push(needed.into());
            }
        }
        let (partition, short) = policy[1..].split_once('/').expect("a full name");
        let item = json!({"name": short, "partition": partition, "fullPath": policy});
        let policies = json!({"link": "x", "isSubcollection": true, "items": [item]});
        let fields = state.virtual_fields.entry(name.into()).or_default();
        fields.insert("policiesReference".into(), policies);
    }

    /// Adds an object of one of [`gtm::KINDS`], with the values that the device
    /// gives to a new one for each field that is left out.
    pub fn add_object(&self, kind: &str, name: &str, fields: &serde_json::Value) {
        let mut object = gtm::object(kind, name, 100, fields);
        plain::defaults(kind, &mut object);
        let mut state = self.state();
        let all = state.gtm.entry(kind.into()).or_default();
        all.insert(name.into(), object);
    }

    /// Adds a wide IP of type A with global availability and pools of type
    /// A in this order, each enabled or disabled. Each pool is added if it
    /// is missing.
    pub fn add_wide_ip(&self, name: &str, pools: &[(&str, bool)]) {
        let mut state = self.state();
        state.generation += 1;
        let generation = state.generation;
        for (pool, enabled) in pools {
            let mut object = gtm::object(
                "gtm/pool/a",
                pool,
                generation,
                &json!({"loadBalancingMode": "round-robin"}),
            );
            if !enabled && let Some(object) = object.as_object_mut() {
                object.remove("enabled");
                object.insert("disabled".into(), json!(true));
            }
            state
                .gtm
                .entry("gtm/pool/a".into())
                .or_default()
                .entry((*pool).into())
                .or_insert(object);
        }
        let pools: Vec<Value> = pools
            .iter()
            .enumerate()
            .map(|(order, (pool, _))| {
                let rest = pool.trim_start_matches('/');
                let (partition, name) = rest.split_once('/').unwrap_or(("Common", rest));
                json!({"name": name, "partition": partition, "order": order, "ratio": 1})
            })
            .collect();
        let wide_ip = gtm::object(
            "gtm/wideip/a",
            name,
            generation,
            &json!({"poolLbMode": "global-availability", "pools": pools}),
        );
        state
            .gtm
            .entry("gtm/wideip/a".into())
            .or_default()
            .insert(name.into(), wide_ip);
    }

    /// True when the GTM pool of type A is enabled.
    #[must_use]
    pub fn gtm_pool_enabled(&self, name: &str) -> bool {
        self.state()
            .gtm
            .get("gtm/pool/a")
            .and_then(|o| o.get(name))
            .is_some_and(|p| p["enabled"] == json!(true))
    }

    /// The pools of a wide IP of type A, in the order of their `order`.
    #[must_use]
    pub fn wide_ip_pools(&self, name: &str) -> Vec<String> {
        let state = self.state();
        let mut pools: Vec<(i64, String)> = state
            .gtm
            .get("gtm/wideip/a")
            .and_then(|o| o.get(name))
            .and_then(|w| w["pools"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .map(|p| {
                (
                    p["order"].as_i64().unwrap_or_default(),
                    format!(
                        "/{}/{}",
                        p["partition"].as_str().unwrap_or("Common"),
                        p["name"].as_str().unwrap_or_default()
                    ),
                )
            })
            .collect();
        pools.sort();
        pools.into_iter().map(|(_, pool)| pool).collect()
    }

    /// The profiles of a virtual server.
    #[must_use]
    pub fn virtual_profiles(&self, name: &str) -> Vec<String> {
        self.state().virtuals.get(name).cloned().unwrap_or_default()
    }

    /// Gives the customization of an access profile content of its own.
    pub fn customize_access_profile(&self, profile: &str) {
        self.state()
            .access_objects
            .customized
            .insert(profile.into());
    }

    /// Gives an access profile a policy with items, each with its caption.
    pub fn add_access_policy(&self, profile: &str, policy: &str, items: &[(&str, &str)]) {
        let mut state = self.state();
        let objects = &mut state.access_objects;
        objects.profiles.insert(profile.into(), policy.into());
        objects.policies.insert(
            policy.into(),
            items.iter().map(|(name, _)| (*name).to_owned()).collect(),
        );
        for (name, caption) in items {
            objects.items.insert((*name).into(), (*caption).into());
        }
    }

    /// Changes the caption of an access policy item as another writer would.
    pub fn operator_caption(&self, item: &str, caption: &str) {
        let mut state = self.state();
        state.generation += 1;
        assert!(state.access_objects.set_caption(item, caption));
    }

    /// Applies an access profile as another writer would.
    pub fn operator_apply(&self, name: &str) {
        let mut state = self.state();
        *state.access.get_mut(name).unwrap() += 1;
        state.applies += 1;
        state.access_objects.unapplied.remove(name);
    }

    /// Changes a member as another writer would, outside any fence.
    pub fn operator_edit(
        &self,
        pool: &str,
        member: &str,
        ratio: Option<i64>,
        session: Option<&str>,
    ) {
        let mut state = self.state();
        state.generation += 1;
        let generation = state.generation;
        let pool = state.pools.get_mut(pool).unwrap();
        pool.generation = generation;
        let m = pool.members.get_mut(member).unwrap();
        if let Some(ratio) = ratio {
            m.ratio = ratio;
        }
        if let Some(session) = session {
            m.session = session.into();
        }
        m.generation = generation;
    }

    /// The text of `list ltm monitor http <name>`, or the error of a monitor
    /// that is not there.
    fn tmsh_monitor(&self, rest: &str) -> TmshReply {
        let full = rest.split_whitespace().next().unwrap_or_default();
        let state = self.state();
        match state.monitors.get(full) {
            Some(m) => {
                let mut text = format!("ltm monitor http {} {{\n", &full[1..]);
                let _ = writeln!(text, "    interval {}", m.interval);
                if let Some(password) = &m.password {
                    let shown = state.shown_password(password, m.generation);
                    let _ = writeln!(text, "    password {}", objects::quote(&shown));
                }
                text.push_str("}\n");
                TmshReply {
                    stdout: text,
                    stderr: String::new(),
                    exit: Some(0),
                }
            }
            None => TmshReply {
                stdout: String::new(),
                stderr: format!("01020036:3: The requested monitor ({full}) was not found."),
                exit: Some(1),
            },
        }
    }

    /// The tmsh text of one pool, as `list ltm pool` gives it.
    #[must_use]
    pub fn tmsh_pool(&self, pool: &str) -> Option<String> {
        let options = traffic::text(&self.state().pool_json(pool)?);
        let header = format!("ltm pool {pool} {{\n");
        // From the folder `/`, a member without a monitor has this name.
        let text = self.saved_pool(pool)?;
        let text = text.replace("monitor none\n", "monitor Common/none\n");
        let text = text.replacen(&header, &format!("{header}{options}"), 1);
        // After `cd /`, tmsh writes the name of the object relative to `/`.
        Some(text.replacen(
            &format!("ltm pool {pool}"),
            &format!("ltm pool {}", &pool[1..]),
            1,
        ))
    }

    /// The pool as a saved configuration file has it: full names, and the
    /// name of the service of a well-known port, as a device writes them.
    #[must_use]
    pub fn saved_pool(&self, pool: &str) -> Option<String> {
        let state = self.state();
        let p = state.pools.get(pool)?;
        let mut text = format!("ltm pool {pool} {{\n    members {{\n");
        for (name, m) in &p.members {
            let (target, port) = name.rsplit_once(':').unwrap_or((name, ""));
            let of_name = target.rsplit_once('/').map_or(target, |(_, n)| n);
            let address = m.other.get("address").and_then(Value::as_str);
            let address = address.unwrap_or(of_name);
            let _ = write!(
                text,
                "        {target}:{} {{\n            address {address}\n{}            ratio {}\n            session {}\n        }}\n",
                service(port),
                members::text(m),
                m.ratio,
                p.shown_session(m)
            );
        }
        text.push_str("    }\n}\n");
        Some(text)
    }
}

/// The name that a device writes for a well-known port.
fn service(port: &str) -> &str {
    match port {
        "80" => "http",
        "443" => "https",
        "8443" => "pcsync-https",
        other => other,
    }
}

fn reply(status: u16, body: &Value) -> HttpReply {
    HttpReply {
        status,
        headers: vec![],
        body: body.to_string().into_bytes(),
    }
}

fn error(status: u16, message: &str) -> HttpReply {
    reply(
        status,
        &json!({"code": status, "message": message, "errorStack": []}),
    )
}

fn path_name(segment: &str) -> String {
    segment.replace('~', "/")
}

/// The REST form of an LTM policy, with its rules.
fn ltm_policy_json(full_path: &str, generation: u64, rules: &Value) -> Value {
    let rest = full_path.trim_start_matches('/');
    let (partition, tail) = rest.split_once('/').unwrap_or(("Common", rest));
    let (sub_path, name) = tail
        .rsplit_once('/')
        .map_or((None, tail), |(s, n)| (Some(s), n));
    let mut policy = json!({
        "kind": "tm:ltm:policy:policystate",
        "name": name,
        "partition": partition,
        "fullPath": full_path,
        "generation": generation,
        "strategy": "/Common/first-match",
        "status": if sub_path.is_some() { "draft" } else { "published" },
        "requires": policy::requires(rules),
        "controls": policy::controls(rules),
        "rulesReference": rules.clone(),
    });
    if let Some(sub_path) = sub_path {
        policy["subPath"] = json!(sub_path);
    }
    policy
}

fn no_policy(name: &str) -> (u16, String) {
    (
        404,
        format!("01020036:3: The requested Policy ({name}) was not found."),
    )
}

/// The copy of a policy with the settings of the other one.
fn same_policy(policy: &Value, mut copy: Value) -> Value {
    for field in ["description", "strategy"] {
        if let Some(value) = policy.get(field) {
            copy[field] = value.clone();
        }
    }
    copy
}

/// The draft of an LTM policy: the same name in the folder `Drafts`.
/// True for a request that the apply cycles of the fixture answer.
fn cycle_route(method: &str, route: &str) -> bool {
    let task = ["bulk", "export-policy", "import-policy", "apply-policy"]
        .iter()
        .any(|t| route.starts_with(&format!("/mgmt/tm/asm/tasks/{t}")));
    let read = method == "GET"
        && [
            "/mgmt/tm/asm/policies",
            "/mgmt/tm/asm/server-technologies",
            "/mgmt/tm/asm/signature-sets",
            "/mgmt/tm/asm/signatures",
            "/mgmt/tm/asm/signature-systems",
            "/mgmt/tm/asm/attack-types",
            "/mgmt/tm/asm/file-content-detection-formats",
            "/mgmt/tm/asm/sub-violations/",
            "/mgmt/tm/asm/violations",
            "/mgmt/tm/apm/profile/access",
            "/mgmt/tm/apm/policy/",
        ]
        .iter()
        .any(|p| route.starts_with(p));
    let delete = method == "DELETE" && route.starts_with("/mgmt/tm/asm/policies/");
    task || read || delete
}

fn draft_of(full_path: &str) -> String {
    match full_path.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/Drafts/{name}"),
        None => full_path.to_owned(),
    }
}

impl State {
    /// A change of an LTM policy: create-draft, a change of an action of a
    /// draft, or the publish of a draft.
    fn apply_ltm_policy(
        &mut self,
        method: &str,
        path: &str,
        body: &Value,
        generation: u64,
    ) -> Result<Value, (u16, String)> {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        let missing = no_policy;
        if method == "POST" && route == "/mgmt/tm/ltm/policy" && body["command"] == "publish" {
            return self.publish_ltm(body, generation);
        }
        if method == "POST" && route == "/mgmt/tm/ltm/policy" {
            return self.new_ltm_draft(body, generation);
        }
        let rest = route.trim_start_matches("/mgmt/tm/ltm/policy/");
        let (object, tail) = rest.split_once('/').unwrap_or((rest, ""));
        let name = path_name(object);
        match (method, tail, query) {
            ("PATCH", "", "options=create-draft") => {
                let draft = draft_of(&name);
                if self.ltm_policies.contains_key(&draft) {
                    return Err((
                        409,
                        format!(
                            "01070734:3: Configuration error: Draft policy \"{draft}\" already exists."
                        ),
                    ));
                }
                let policy = self.ltm_policies.get(&name).ok_or_else(|| missing(&name))?;
                let copy = ltm_policy_json(&draft, generation, &policy["rulesReference"]);
                let copy = same_policy(policy, copy);
                if let Some(all) = &mut self.drafts_written {
                    all.insert(draft.clone(), true);
                }
                self.ltm_policies.insert(draft, copy);
            }
            ("DELETE", "", _) => {
                self.ltm_policies
                    .remove(&name)
                    .ok_or_else(|| missing(&name))?;
            }
            ("PATCH", "", _) => {
                let policy = self
                    .ltm_policies
                    .get_mut(&name)
                    .ok_or_else(|| missing(&name))?;
                for (field, value) in body.as_object().into_iter().flatten() {
                    policy[field] = value.clone();
                }
            }
            (_, tail, _) if tail.starts_with("rules") => {
                if !name.contains("/Drafts/") {
                    return Err((
                        400,
                        format!("01071712:3: Cannot modify the published policy {name}"),
                    ));
                }
                let policy = self
                    .ltm_policies
                    .get_mut(&name)
                    .ok_or_else(|| missing(&name))?;
                if let Some(new) = self
                    .drafts_written
                    .as_mut()
                    .and_then(|all| all.get_mut(&name))
                {
                    *new = true;
                }
                let words: Vec<String> = tail.split('/').map(path_name).collect();
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                policy::write(policy, method, &words, body)?;
            }
            _ => return Err((400, format!("unsupported {method} {path}"))),
        }
        self.generation = generation;
        Ok(json!({}))
    }

    /// The publish of a draft.
    fn publish_ltm(&mut self, body: &Value, generation: u64) -> Result<Value, (u16, String)> {
        let draft = body["name"].as_str().unwrap_or_default().to_owned();
        if self
            .drafts_written
            .as_ref()
            .is_some_and(|all| all.get(&draft) == Some(&true))
        {
            return Err((
                400,
                format!(
                    "01070712:3: Values ({draft}) specified for policy rule: foreign key index (policy_FK) do not point at an item that exists in the database."
                ),
            ));
        }
        let policy = self
            .ltm_policies
            .remove(&draft)
            .ok_or_else(|| no_policy(&draft))?;
        let published = draft.replacen("/Drafts/", "/", 1);
        let rules = policy["rulesReference"].clone();
        // As on the device, the virtual servers of the policy go with
        // the WAF policy that its actions now name.
        let names = |policy: Option<&Value>| -> Vec<String> {
            let rules = policy.map(|p| p["rulesReference"]["items"].clone());
            rules
                .as_ref()
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|r| r["actionsReference"]["items"].as_array().cloned())
                .flatten()
                .filter_map(|a| a["policy"].as_str().map(str::to_owned))
                .collect()
        };
        let before = names(self.ltm_policies.get(&published));
        for (old, new) in before.iter().zip(names(Some(&policy))) {
            self.waf.move_attachment(old, &new);
        }
        let published_policy =
            same_policy(&policy, ltm_policy_json(&published, generation, &rules));
        self.ltm_policies.insert(published, published_policy);
        self.generation = generation;
        Ok(json!({"command": "publish", "name": draft}))
    }

    fn new_ltm_draft(&mut self, body: &Value, generation: u64) -> Result<Value, (u16, String)> {
        let text = |field: &str| body[field].as_str().unwrap_or_default();
        if text("subPath") != "Drafts" {
            return Err((
                400,
                "01071712:3: A new policy must be in the folder Drafts".into(),
            ));
        }
        let draft = format!("/{}/Drafts/{}", text("partition"), text("name"));
        if self.ltm_policies.contains_key(&draft) {
            return Err((
                409,
                format!("01020066:3: The requested Policy ({draft}) already exists in partition."),
            ));
        }
        let mut made = ltm_policy_json(&draft, generation, &policy::rules(body));
        if let Some(strategy) = body["strategy"].as_str() {
            let folder = if strategy.starts_with('/') {
                ""
            } else {
                "/Common/"
            };
            made["strategy"] = json!(format!("{folder}{strategy}"));
        }
        if let Some(all) = &mut self.drafts_written
            && body["rules"]
                .as_array()
                .is_some_and(|rules| !rules.is_empty())
        {
            all.insert(draft.clone(), true);
        }
        self.ltm_policies.insert(draft, made);
        self.generation = generation;
        Ok(json!({}))
    }

    /// One tmsh line about an LTM policy, as the requests that REST has for it.
    fn ltm_policy_line(&mut self, words: &[&str], name: &str) -> Result<(), String> {
        let requests = policy::requests(words)
            .ok_or_else(|| format!("Syntax Error: the fixture does not model {words:?}"))?;
        let generation = self.generation + 1;
        for (method, tail, mut body) in requests {
            let path = if method == "POST" && tail.is_empty() {
                let mut parts = name.trim_start_matches('/').rsplitn(2, '/');
                let short = parts.next().unwrap_or_default();
                if body["command"].is_null()
                    && let Some((partition, folder)) =
                        parts.next().and_then(|rest| rest.split_once('/'))
                {
                    body["name"] = json!(short);
                    body["partition"] = json!(partition);
                    body["subPath"] = json!(folder);
                }
                "/mgmt/tm/ltm/policy".to_owned()
            } else {
                format!("/mgmt/tm/ltm/policy/{}{tail}", name.replace('/', "~"))
            };
            self.apply_ltm_policy(method, &path, &body, generation)
                .map_err(|(_, message)| message)?;
        }
        Ok(())
    }

    fn get_ltm_policy(&self, route: &str) -> HttpReply {
        if route == "/mgmt/tm/ltm/policy" {
            let items: Vec<Value> = self.ltm_policies.values().cloned().collect();
            return reply(
                200,
                &json!({"kind": "tm:ltm:policy:policycollectionstate", "items": items}),
            );
        }
        let name = path_name(route.trim_start_matches("/mgmt/tm/ltm/policy/"));
        self.ltm_policies.get(&name).map_or_else(
            || {
                error(
                    404,
                    &format!("01020036:3: The requested Policy ({name}) was not found."),
                )
            },
            |v| reply(200, v),
        )
    }

    /// The REST form of a pool.
    #[must_use]
    pub fn pool(&self, name: &str) -> Option<Value> {
        self.pool_json(name)
    }

    /// The REST form of a virtual server.
    #[must_use]
    pub fn virtual_server(&self, name: &str) -> Option<Value> {
        self.virtual_json(name)
    }

    fn pool_json(&self, name: &str) -> Option<Value> {
        let pool = self.pools.get(name)?;
        let items: Vec<Value> = pool
            .members
            .iter()
            .map(|(full, m)| {
                let (partition, short) = full.trim_start_matches('/').split_once('/').unwrap();
                let mut json = json!({"kind": "tm:ltm:pool:members:membersstate", "name": short, "partition": partition,
                       "fullPath": full, "generation": m.generation, "ratio": m.ratio, "session": pool.shown_session(m),
                       "address": short.rsplit_once(':').map(|(a, _)| a)});
                json.as_object_mut().unwrap().extend(m.other.clone());
                json
            })
            .collect();
        let (partition, short) = name.trim_start_matches('/').split_once('/').unwrap();
        let mut json = traffic::pool_defaults();
        let own = json!({"kind": "tm:ltm:pool:poolstate", "name": short, "partition": partition, "fullPath": name,
                    "generation": pool.generation, "loadBalancingMode": pool.mode,
                    "membersReference": {"isSubcollection": true, "items": items}});
        json.as_object_mut()?.extend(traffic::fields(own));
        json.as_object_mut()?.extend(pool.options.clone());
        if let Some(monitor) = &pool.monitor {
            json["monitor"] = json!(monitor);
        }
        Some(json)
    }

    fn monitor_json(&self, name: &str) -> Option<Value> {
        let monitor = self.monitors.get(name)?;
        let (partition, short) = name.trim_start_matches('/').split_once('/').unwrap();
        let mut json = json!({"kind": "tm:ltm:monitor:http:httpstate", "name": short,
            "partition": partition, "fullPath": name, "generation": monitor.generation,
            "interval": monitor.interval});
        if let Some(password) = &monitor.password {
            json["password"] = json!(self.shown_password(password, monitor.generation));
        }
        Some(json)
    }

    /// What a read shows for a password. It is not a real encryption: enough
    /// to show that the read never gives the clear text. The text is new at
    /// each write, as BIG-IP makes it, from the generation of the write.
    fn shown_password(&self, password: &str, generation: u64) -> String {
        match self.shown {
            Shown::Encrypted => format!("$M$fx${generation}"),
            Shown::Clear => password.to_owned(),
            Shown::Masked => "****".to_owned(),
        }
    }

    fn get_user(&self, route: &str) -> HttpReply {
        let name = route.trim_start_matches("/mgmt/tm/auth/user/");
        let Some((shell, roles)) = self.users.get(name) else {
            return error(404, &format!("The requested user ({name}) was not found."));
        };
        let access: Vec<Value> = roles
            .iter()
            .map(|(partition, role)| json!({"name": partition, "role": role}))
            .collect();
        reply(
            200,
            &json!({"kind": "tm:auth:user:userstate", "name": name,
                "partitionAccess": access, "shell": shell}),
        )
    }

    fn get_monitor(&self, route: &str) -> HttpReply {
        let name = path_name(route.trim_start_matches("/mgmt/tm/ltm/monitor/http/"));
        self.monitor_json(&name).map_or_else(
            || {
                error(
                    404,
                    &format!("01020036:3: The requested monitor ({name}) was not found."),
                )
            },
            |v| reply(200, &v),
        )
    }

    fn apply_monitor(
        &mut self,
        method: &str,
        route: &str,
        body: &Value,
        generation: u64,
    ) -> Result<Value, (u16, String)> {
        let mut name = path_name(route.trim_start_matches("/mgmt/tm/ltm/monitor/http/"));
        if method == "POST" {
            let text = |field: &str| body[field].as_str().unwrap_or_default();
            name = format!("/{}/{}", text("partition"), text("name"));
            if self.monitors.contains_key(&name) {
                let refusal = format!("01020066:3: The requested monitor ({name}) already exists.");
                return Err((409, refusal));
            }
            let monitor = Monitor {
                interval: 5,
                password: None,
                generation,
            };
            self.monitors.insert(name.clone(), monitor);
        } else if method == "DELETE" && self.monitors.remove(&name).is_some() {
            self.generation = generation;
            return Ok(json!({}));
        }
        let monitor = self.monitors.get_mut(&name).ok_or((
            404,
            format!("01020036:3: The requested monitor ({name}) was not found."),
        ))?;
        if !matches!(method, "PATCH" | "POST") {
            return Err((400, format!("unsupported {method} {route}")));
        }
        if let Some(interval) = body["interval"].as_i64() {
            monitor.interval = interval;
        }
        match &body["password"] {
            Value::String(text) if self.refuse_passwords => {
                return Err((400, format!("01070734:3: invalid password ({text})")));
            }
            Value::Null => {}
            Value::String(text) => monitor.password = Some(kept_password(text)),
            _ => return Err((400, "password must be text".into())),
        }
        monitor.generation = generation;
        self.generation = generation;
        Ok(json!({"generation": generation}))
    }

    /// `records add { NAME { data DATA } }` or `records delete { NAME }` as
    /// the options of a PATCH: a record that exists, or that does not, is
    /// refused.
    fn record_options(
        &mut self,
        full: &str,
        options: &str,
        generation: u64,
    ) -> Result<Value, (u16, String)> {
        let partition = full
            .trim_start_matches('/')
            .split('/')
            .next()
            .unwrap_or("Common");
        let (records, group_generation) = self.data_groups.get_mut(full).ok_or((
            404,
            format!("01020036:3: The requested value list ({full}) was not found."),
        ))?;
        let (verb, found) = tmsh_records(options);
        let verb: Vec<&str> = verb.iter().map(String::as_str).collect();
        match verb.as_slice() {
            ["records", "add"] if !found.is_empty() => {
                if let Some(name) = found.keys().find(|name| records.contains_key(*name)) {
                    return Err((
                        409,
                        format!(
                            "01020066:3: The requested class string item ({full} {name}) already exists in partition {partition}."
                        ),
                    ));
                }
                records.extend(found);
            }
            ["records", "delete"] if !found.is_empty() => {
                if let Some(name) = found.keys().find(|name| !records.contains_key(*name)) {
                    return Err((
                        404,
                        format!(
                            "01020036:3: The requested class string item ({full} {name}) was not found."
                        ),
                    ));
                }
                records.retain(|name, _| !found.contains_key(name));
            }
            _ => return Err((400, format!("unsupported options {options}"))),
        }
        *group_generation = generation;
        self.generation = generation;
        Ok(json!({"generation": generation}))
    }

    fn apply_data_group(
        &mut self,
        method: &str,
        route: &str,
        query: &str,
        body: &Value,
        generation: u64,
    ) -> Option<Result<Value, (u16, String)>> {
        if method == "POST" && route == "/mgmt/tm/ltm/data-group/internal" {
            let name = body["name"].as_str().unwrap_or_default();
            let partition = body["partition"].as_str().unwrap_or("Common");
            let full = format!("/{partition}/{name}");
            if self.data_groups.contains_key(&full) {
                return Some(Err((
                    409,
                    format!(
                        "01020066:3: The requested value list ({full}) already exists in partition {partition}."
                    ),
                )));
            }
            let records = body["records"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| {
                    (
                        r["name"].as_str().unwrap_or_default().to_owned(),
                        r["data"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect();
            self.data_groups.insert(full, (records, generation));
            self.generation = generation;
            return Some(Ok(json!({"fullPath": name, "generation": generation})));
        }
        if let Some(rest) = route.strip_prefix("/mgmt/tm/ltm/data-group/internal/") {
            let full = path_name(rest);
            if method == "PATCH"
                && let Some((_, options)) =
                    form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == "options")
            {
                return Some(self.record_options(&full, &options, generation));
            }
            // A PATCH with a body replaces the records, or changes only the
            // description, which the fixture does not keep.
            if method == "PATCH" {
                let Some((records, group_generation)) = self.data_groups.get_mut(&full) else {
                    return Some(Err((
                        404,
                        format!("01020036:3: The requested value list ({full}) was not found."),
                    )));
                };
                if let Some(new) = body["records"].as_array() {
                    *records = new
                        .iter()
                        .map(|r| {
                            (
                                r["name"].as_str().unwrap_or_default().to_owned(),
                                r["data"].as_str().unwrap_or_default().to_owned(),
                            )
                        })
                        .collect();
                }
                *group_generation = generation;
                self.generation = generation;
                return Some(Ok(json!({"fullPath": full, "generation": generation})));
            }
            if method == "DELETE" {
                return Some(
                    self.data_groups
                        .remove(&full)
                        .map(|_| {
                            self.generation = generation;
                            json!({})
                        })
                        .ok_or((
                            404,
                            format!("01020036:3: The requested value list ({full}) was not found."),
                        )),
                );
            }
        }
        None
    }

    /// Runs a WAF bulk task: every command or none.
    fn bulk(&mut self, body: &Value) -> HttpReply {
        self.next_task += 1;
        let id = format!("task{}", self.next_task);
        let saved = self.waf.clone();
        let mut errors = vec![];
        for command in body["commands"].as_array().into_iter().flatten() {
            let uri = command["uri"].as_str().unwrap_or_default();
            let method = command["method"].as_str().unwrap_or_default();
            if let Err(error) = self.waf.command(method, uri, &command["body"]) {
                errors.push(error);
                self.waf = saved;
                break;
            }
        }
        let status = if errors.is_empty() {
            "COMPLETED"
        } else {
            "FAILURE"
        };
        self.bulk_tasks.insert(
            id.clone(),
            json!({"id": id, "status": status, "commands": body["commands"], "errors": errors}),
        );
        reply(
            200,
            &json!({"id": id, "status": "NEW", "commands": body["commands"]}),
        )
    }

    /// A write to an access profile or a policy item.
    fn apply_access(
        &mut self,
        method: &str,
        route: &str,
        body: &Value,
        generation: u64,
    ) -> Option<Result<Value, (u16, String)>> {
        if method == "POST"
            && (route == "/mgmt/tm/apm/profile/access" || route.starts_with("/mgmt/tm/apm/policy/"))
        {
            let made = self.access_objects.create(route, body);
            return Some(made.map(|full| {
                // A new profile has never been applied.
                if route == "/mgmt/tm/apm/profile/access" {
                    self.access.insert(full, 0);
                }
                self.generation = generation;
                json!({"generation": generation})
            }));
        }
        if method == "DELETE" && route.starts_with("/mgmt/tm/apm/") {
            let full = path_name(route.rsplit('/').next().unwrap_or_default());
            // As on the device, a profile that a virtual server uses stays.
            if self.virtuals.values().flatten().any(|p| *p == full) {
                return Some(Err((
                    400,
                    format!("the access profile {full} is in use by a virtual server"),
                )));
            }
            let deleted = self.access_objects.delete(route);
            if deleted.is_ok() && route.starts_with("/mgmt/tm/apm/profile/access/") {
                self.access.remove(&full);
            }
            self.generation = generation;
            return Some(deleted.map(|()| json!({})));
        }
        if let Some(name) = route.strip_prefix("/mgmt/tm/apm/profile/access/") {
            let name = path_name(name);
            let Some(active) = self.access.get_mut(&name) else {
                return Some(Err((
                    404,
                    format!("01020036:3: The requested Access Profile ({name}) was not found."),
                )));
            };
            if body["generationAction"] == "increment" {
                *active += 1;
                self.applies += 1;
                self.access_objects.unapplied.remove(&name);
            }
            self.generation = generation;
            return Some(Ok(
                json!({"generation": generation, "tmGeneration": *active}),
            ));
        }
        if let Some(name) = route.strip_prefix("/mgmt/tm/apm/policy/policy-item/") {
            let name = path_name(name);
            let caption = body["caption"].as_str().unwrap_or_default();
            if method != "PATCH" || !self.access_objects.set_caption(&name, caption) {
                return Some(Err((
                    404,
                    format!("01020036:3: The requested policy item ({name}) was not found."),
                )));
            }
            self.generation = generation;
            return Some(Ok(json!({"generation": generation})));
        }
        None
    }

    /// A change of the profiles of a virtual server.
    fn apply_virtual(
        &mut self,
        method: &str,
        rest: &str,
        body: &Value,
        generation: u64,
    ) -> Result<Value, (u16, String)> {
        let (name, tail) = rest.split_once('/').unwrap_or((rest, ""));
        let name = path_name(name);
        if method == "POST" && name.is_empty() {
            return self.create_virtual(body, generation);
        }
        if method == "DELETE" && tail.is_empty() && self.virtuals.remove(&name).is_some() {
            self.listeners.remove(&name);
            self.virtual_fields.remove(&name);
            self.contexts.retain(|(owner, _), _| *owner != name);
            self.generation = generation;
            return Ok(json!({}));
        }
        let profiles = self.virtuals.get_mut(&name).ok_or_else(|| {
            (
                404,
                format!("01020036:3: The requested Virtual Server ({name}) was not found."),
            )
        })?;
        match (method, tail) {
            ("POST", "profiles") => {
                let profile = body["name"].as_str().unwrap_or_default().to_owned();
                if profiles.contains(&profile) {
                    return Err((409, format!("the profile {profile} is on {name} already")));
                }
                if let Some(context) = body["context"].as_str() {
                    let key = (name.clone(), profile.clone());
                    self.contexts.insert(key, context.into());
                }
                profiles.push(profile);
            }
            ("PATCH", t) if t.starts_with("profiles/") => {
                let profile = path_name(t.trim_start_matches("profiles/"));
                let context = body["context"]
                    .as_str()
                    .filter(|_| profiles.contains(&profile));
                let context = context.ok_or((404, format!("no profile {profile} on {name}")))?;
                if profile == "/Common/websocket" && context != "all" {
                    let text = "01070734:3: websocket requires both clientside and serverside";
                    return Err((400, text.into()));
                }
                self.contexts.insert((name, profile), context.into());
            }
            ("DELETE", t) if t.starts_with("profiles/") => {
                let profile = path_name(t.trim_start_matches("profiles/"));
                let before = profiles.len();
                profiles.retain(|p| *p != profile);
                if profiles.len() == before {
                    return Err((404, format!("the profile {profile} is not on {name}")));
                }
            }
            ("POST", "policies") => {
                let all = traffic::policies(self.virtual_fields.entry(name).or_default());
                let policy = body["name"].as_str().unwrap_or_default();
                traffic::attach(all, policy).map_err(|text| (409, text))?;
            }
            ("DELETE", t) if t.starts_with("policies/") => {
                let all = traffic::policies(self.virtual_fields.entry(name).or_default());
                let policy = path_name(t.trim_start_matches("policies/"));
                traffic::detach(all, &policy).map_err(|text| (404, text))?;
            }
            ("PATCH", "") => {
                if let Some(listener) = self.listeners.get_mut(&name) {
                    if let Some(text) = body["destination"].as_str() {
                        let text = text.rsplit('/').next().unwrap_or(text);
                        text.clone_into(&mut listener.destination);
                    }
                    if body["enabled"] == json!(true) || body["disabled"] == json!(true) {
                        listener.enabled = body["enabled"] == json!(true);
                    }
                }
                let fields = self.virtual_fields.entry(name).or_default();
                // The type changes only together with the pool that it had.
                let native = "sourceAddressTranslation";
                let new = &body[native];
                let had = fields
                    .get(native)
                    .is_some_and(|old| old["pool"].as_str().is_some_and(|pool| pool != "none"));
                if new.is_object() && new["type"] != "snat" && had && new["pool"].is_null() {
                    let text =
                        "01071753:3: The source address translation type cannot support pool";
                    return Err((400, text.into()));
                }
                traffic::keep(fields, body);
            }
            _ => return Err((400, format!("unsupported {method} on {name}/{tail}"))),
        }
        self.generation = generation;
        Ok(json!({"generation": generation}))
    }

    /// A new virtual server. The device adds a TCP profile to one for TCP that
    /// has none.
    fn create_virtual(&mut self, body: &Value, generation: u64) -> Result<Value, (u16, String)> {
        let text = |field: &str| body[field].as_str().unwrap_or_default();
        let name = format!("/{}/{}", text("partition"), text("name"));
        if self.virtuals.contains_key(&name) {
            return Err((409, format!("01020066:3: {name} already exists")));
        }
        if body["sourceAddressTranslation"].is_string() {
            return Err((400, "sourceAddressTranslation must be an object".into()));
        }
        let mut profiles = Vec::new();
        for item in body["profiles"].as_array().into_iter().flatten() {
            let profile = item.as_str().or(item["name"].as_str()).unwrap_or_default();
            if let Some(context) = item["context"].as_str() {
                let key = (name.clone(), profile.to_owned());
                self.contexts.insert(key, context.into());
            }
            profiles.push(profile.to_owned());
        }
        if text("ipProtocol") == "tcp" && !profiles.iter().any(|name| name.contains("tcp")) {
            profiles.push("/Common/tcp".into());
        }
        let mut fields = traffic::from_destination(body);
        traffic::keep(&mut fields, body);
        fields
            .entry("sourceAddressTranslation")
            .or_insert_with(|| json!({"type": "none"}));
        let attached = traffic::policies(&mut fields);
        for item in body["policies"].as_array().into_iter().flatten() {
            let policy = item.as_str().or(item["name"].as_str()).unwrap_or_default();
            traffic::attach(attached, policy).map_err(|text| (409, text))?;
        }
        let destination = text("destination").rsplit('/').next().unwrap_or_default();
        let listener = Listener {
            destination: destination.into(),
            enabled: body["disabled"] != json!(true),
            connections: vec![0],
        };
        self.virtuals.insert(name.clone(), profiles);
        self.listeners.insert(name.clone(), listener);
        self.virtual_fields.insert(name, fields);
        self.generation = generation;
        Ok(json!({"generation": generation}))
    }

    /// A read of virtual servers, one or all.
    fn get_virtual(&self, route: &str) -> HttpReply {
        if route == "/mgmt/tm/ltm/virtual" {
            let items: Vec<Value> = self
                .virtuals
                .keys()
                .filter_map(|name| self.virtual_json(name))
                .collect();
            return reply(
                200,
                &json!({"kind": "tm:ltm:virtual:virtualcollectionstate", "items": items}),
            );
        }
        if route == "/mgmt/tm/ltm/virtual/stats" {
            let entries: serde_json::Map<String, Value> = self
                .listeners
                .iter()
                .flat_map(|(name, listener)| {
                    let rows = listener.connections.iter().enumerate();
                    rows.map(move |(row, connections)| {
                        let entries = json!({
                            "tmName": {"description": name},
                            "clientside.curConns": {"value": connections},
                        });
                        let link = format!("{name}/{row}");
                        (link, json!({"nestedStats": {"entries": entries}}))
                    })
                })
                .collect();
            return reply(200, &json!({"entries": entries}));
        }
        let name = path_name(route.trim_start_matches("/mgmt/tm/ltm/virtual/"));
        self.virtual_json(&name).map_or_else(
            || {
                error(
                    404,
                    &format!("01020036:3: The requested Virtual Server ({name}) was not found."),
                )
            },
            |object| reply(200, &object),
        )
    }

    /// The REST form of a virtual server.
    fn virtual_json(&self, name: &str) -> Option<Value> {
        let profiles = self.virtuals.get(name)?;
        let (partition, short) = name
            .trim_start_matches('/')
            .split_once('/')
            .unwrap_or(("Common", name));
        let items: Vec<Value> = profiles
            .iter()
            .map(|p| {
                let (pp, pn) = p
                    .trim_start_matches('/')
                    .split_once('/')
                    .unwrap_or(("Common", p));
                json!({"kind": "tm:ltm:virtual:profiles:profilesstate", "name": pn, "partition": pp,
                       "fullPath": p,
                       "context": self.contexts.get(&(name.to_owned(), p.clone())).map_or("all", String::as_str)})
            })
            .collect();
        let listener = self.listeners.get(name);
        let destination = listener.map_or("10.0.0.1:80", |listener| &listener.destination);
        let mut object = traffic::virtual_defaults();
        object.as_object_mut()?.extend(traffic::fields(json!({
            "kind": "tm:ltm:virtual:virtualstate", "name": short, "partition": partition,
            "fullPath": name, "generation": self.generation,
            "destination": format!("/{partition}/{destination}"), "ipProtocol": "tcp",
            "profilesReference": {"link": "x", "isSubcollection": true, "items": items},
        })));
        if let Some(listener) = listener {
            let state = if listener.enabled {
                "enabled"
            } else {
                "disabled"
            };
            object[state] = json!(true);
        }
        for (field, value) in self.virtual_fields.get(name).into_iter().flatten() {
            object[field] = value.clone();
        }
        Some(object)
    }

    /// Applies one write. Returns an error text for a refusal.
    fn apply(&mut self, method: &str, path: &str, body: &Value) -> Result<Value, (u16, String)> {
        let generation = self.generation + 1;
        let route = path.split('?').next().unwrap_or(path);
        if let Some(answer) = self.apply_access(method, route, body, generation) {
            return answer;
        }
        if let Some(stored) = self.firewall.apply(method, route, body) {
            self.generation = generation;
            return stored
                .then(|| json!({}))
                .ok_or_else(|| (404, "01020036:3: The requested rule was not found.".into()));
        }
        if let Some(answer) = gtm::apply(&mut self.gtm, method, route, body, generation) {
            if answer.is_ok() {
                self.generation = generation;
            }
            return answer;
        }
        if route.starts_with("/mgmt/tm/ltm/data-group/internal")
            && let Some(answer) = self.apply_data_group(
                method,
                route,
                path.split_once('?').map_or("", |(_, q)| q),
                body,
                generation,
            )
        {
            return answer;
        }
        if route.starts_with("/mgmt/tm/ltm/monitor/http") {
            return self.apply_monitor(method, route, body, generation);
        }
        if let Some(rest) = route.strip_prefix("/mgmt/tm/ltm/virtual") {
            let rest = rest.trim_start_matches('/');
            return self.apply_virtual(method, rest, body, generation);
        }
        if route.starts_with("/mgmt/tm/ltm/policy") {
            return self.apply_ltm_policy(method, path, body, generation);
        }
        self.apply_pool(method, route, body, generation)
    }

    fn apply_pool(
        &mut self,
        method: &str,
        route: &str,
        body: &Value,
        generation: u64,
    ) -> Result<Value, (u16, String)> {
        if method == "POST" && route == "/mgmt/tm/ltm/pool" {
            let name = body["name"]
                .as_str()
                .ok_or((400, "a pool needs a name".into()))?;
            let name = if name.starts_with('/') {
                name.to_owned()
            } else {
                let partition = body["partition"].as_str().unwrap_or("Common");
                format!("/{partition}/{name}")
            };
            if self.pools.contains_key(&name) {
                return Err((409, "the pool exists".into()));
            }
            let mode = body["loadBalancingMode"].as_str().unwrap_or("round-robin");
            let mut pool = Pool {
                mode: mode.into(),
                generation,
                monitor: body["monitor"].as_str().map(str::to_owned),
                ..Pool::default()
            };
            traffic::keep(&mut pool.options, body);
            if body.get("members").is_some() {
                pool.replace_members(&name, body, generation)?;
            }
            self.pools.insert(name, pool);
            members::make(self, generation);
            self.generation = generation;
            return Ok(json!({"generation": generation}));
        }
        if let Some(rest) = route.strip_prefix("/mgmt/tm/ltm/pool/") {
            let (pool_name, member) = match rest.split_once("/members") {
                Some((pool, member)) => (
                    path_name(pool),
                    Some(path_name(member.trim_start_matches('/'))),
                ),
                None => (path_name(rest), None),
            };
            if method == "DELETE" && member.is_none() {
                if self.pools.remove(&pool_name).is_none() {
                    return Err((404, format!("the pool {pool_name} does not exist")));
                }
                self.generation = generation;
                return Ok(json!({"generation": generation}));
            }
            let pool = self.pools.get_mut(&pool_name).ok_or((
                404,
                format!("01020036:3: The requested pool ({pool_name}) was not found."),
            ))?;
            if let Some(refused) = members::refusal(pool, &pool_name, method, member.as_deref()) {
                return Err(refused);
            }
            let items = body["members"].as_array().into_iter().flatten();
            if items
                .chain([body])
                .any(|item| item["session"] == "monitor-enabled")
            {
                return Err((
                    400,
                    "invalid property value \"session\":\"monitor-enabled\"".into(),
                ));
            }
            match (method, member) {
                ("PATCH", Some(member)) if !member.is_empty() => {
                    let m = pool.members.get_mut(&member).ok_or((
                        404,
                        format!("01020036:3: The requested pool member ({member}) was not found."),
                    ))?;
                    if let Some(ratio) = body["ratio"].as_i64() {
                        m.ratio = ratio;
                    }
                    if let Some(session) = body["session"].as_str() {
                        m.session = session.into();
                    }
                    m.other.extend(other_properties(body));
                    m.generation = generation;
                }
                ("DELETE", Some(member)) if !member.is_empty() => pool.remove_member(&member)?,
                ("POST", Some(member)) if member.is_empty() => {
                    pool.add_member(&pool_name, body, generation)?;
                }
                ("PATCH", None) if body.get("members").is_none() => {
                    if let Some(mode) = body.get("loadBalancingMode") {
                        let mode = mode
                            .as_str()
                            .ok_or((400, "loadBalancingMode must be a string".to_owned()))?;
                        pool.mode = mode.into();
                    }
                    traffic::keep(&mut pool.options, body);
                }
                ("PATCH" | "PUT", None) => pool.replace_members(&pool_name, body, generation)?,
                _ => return Err((400, format!("unsupported {method} {route}"))),
            }
            pool.generation = generation;
            members::make(self, generation);
            self.generation = generation;
            return Ok(json!({"generation": generation}));
        }
        Err((400, format!("unsupported {method} {route}")))
    }

    /// A transaction, or the list of its commands.
    fn get_transaction(&self, r: &str) -> HttpReply {
        let r = r.trim_start_matches("/mgmt/tm/transaction/");
        let (id, commands_only) = match r.strip_suffix("/commands") {
            Some(id) => (id, true),
            None => (r, false),
        };
        let id: u64 = id.parse().unwrap_or_default();
        match self.transactions.get(&id) {
            Some((_, commands)) if commands_only => {
                let items = commands.iter().map(|(method, path, body)| {
                    json!({"method": method, "uri": format!("https://localhost{path}"),
                           "body": body})
                });
                reply(200, &json!({"items": items.collect::<Vec<_>>()}))
            }
            Some((state, commands)) => {
                let open = state == "STARTED" && !commands.is_empty();
                let state = if open { "UPDATING" } else { state };
                reply(200, &json!({"transId": id, "state": state}))
            }
            None => error(404, &format!("Transaction {id} not found")),
        }
    }

    /// Commits a transaction: every command or none.
    fn commit(&mut self, r: &str) -> HttpReply {
        let id: u64 = r
            .trim_start_matches("/mgmt/tm/transaction/")
            .parse()
            .unwrap_or_default();
        let Some((_, commands)) = self.transactions.get(&id).cloned() else {
            return error(404, &format!("Transaction {id} not found"));
        };
        let saved = (
            self.generation,
            self.pools.clone(),
            self.data_groups.clone(),
            self.monitors.clone(),
            self.access.clone(),
            self.applies,
            self.access_objects.clone(),
            self.virtuals.clone(),
            self.listeners.clone(),
            self.virtual_fields.clone(),
        );
        let ltm_policies = self.ltm_policies.clone();
        let gtm = self.gtm.clone();
        let contexts = self.contexts.clone();
        self.drafts_written = Some(BTreeMap::new());
        let refused = commands
            .iter()
            .find_map(|(method, path, body)| self.apply(method, path, body).err())
            .or_else(|| policy::settle_waf(self).err().map(|text| (400, text)))
            .or_else(|| traffic::pool_in_use(self, &saved.1).map(|text| (400, text)));
        self.drafts_written = None;
        if let Some((status, text)) = refused {
            (
                self.generation,
                self.pools,
                self.data_groups,
                self.monitors,
                self.access,
                self.applies,
                self.access_objects,
                self.virtuals,
                self.listeners,
                self.virtual_fields,
            ) = saved;
            self.ltm_policies = ltm_policies;
            self.gtm = gtm;
            self.contexts = contexts;
            self.transactions.get_mut(&id).unwrap().0 = "FAILED".into();
            return error(status, &format!("transaction failed:{text}"));
        }
        // One generation for every object of the commit.
        let generation = self.generation;
        for (_, path, _) in &commands {
            if let Some(rest) = path.strip_prefix("/mgmt/tm/ltm/pool/") {
                let name = path_name(rest.split("/members").next().unwrap());
                if let Some(pool) = self.pools.get_mut(&name) {
                    pool.generation = generation;
                }
            }
        }
        self.commits += 1;
        self.transactions.get_mut(&id).unwrap().0 = "COMPLETED".into();
        reply(200, &json!({"transId": id, "state": "COMPLETED"}))
    }

    /// The device groups, each with its `asm-sync`.
    fn device_groups(&self) -> Vec<(&'static str, &'static str)> {
        let pair = self.asm_sync.map(|sync| ("pair", sync));
        [("device_trust_group", "disabled")]
            .into_iter()
            .chain(pair)
            .collect()
    }

    /// Lists the internal data groups by name.
    fn list_data_groups(&self) -> HttpReply {
        let items: Vec<Value> = self
            .data_groups
            .keys()
            .map(|name| {
                let (partition, short) = name
                    .trim_start_matches('/')
                    .split_once('/')
                    .unwrap_or(("Common", name));
                json!({"name": short, "partition": partition, "fullPath": name})
            })
            .collect();
        reply(200, &json!({ "items": items }))
    }

    /// The type of an internal data group.
    fn data_group_type(&self, name: &str) -> &'static str {
        if self.address_groups.contains(name) {
            "ip"
        } else {
            "string"
        }
    }

    /// Reads one internal data group.
    fn get_data_group(&self, r: &str) -> HttpReply {
        let name = path_name(r.trim_start_matches("/mgmt/tm/ltm/data-group/internal/"));
        match self.data_groups.get(&name) {
            Some((records, generation)) => reply(
                200,
                &json!({"fullPath": name, "generation": generation, "type": self.data_group_type(&name),
                        "records": records.iter().map(|(k, v)| json!({"name": k, "data": v})).collect::<Vec<_>>()}),
            ),
            None => error(
                404,
                &format!("01020036:3: The requested value list ({name}) was not found."),
            ),
        }
    }

    /// The routes of the WAF bulk tasks and the reads of access profiles.
    fn handle_cycle(&mut self, request: &HttpRequest, route: &str, body: &Value) -> HttpReply {
        match (request.method.as_str(), route) {
            ("POST", "/mgmt/tm/asm/tasks/bulk") => self.bulk(body),
            ("POST", "/mgmt/tm/asm/tasks/export-policy") => match self.waf.export(body) {
                Ok(task) => reply(200, &task),
                Err(message) => error(400, &message),
            },
            // Each task ends in its reply, so none is listed as running.
            ("GET", "/mgmt/tm/asm/tasks/import-policy") => reply(200, &json!({"items": []})),
            ("POST", "/mgmt/tm/asm/tasks/apply-policy") => {
                match self
                    .waf
                    .command("POST", "/mgmt/tm/asm/tasks/apply-policy", body)
                {
                    Ok(()) => reply(200, &json!({"id": "apply", "status": "COMPLETED"})),
                    Err(message) => error(400, &message),
                }
            }
            ("POST", "/mgmt/tm/asm/tasks/import-policy") => match self.waf.import(body) {
                Ok(task) => reply(200, &task),
                Err(message) => error(400, &message),
            },
            ("GET", "/mgmt/tm/asm/tasks/bulk") => reply(
                200,
                &json!({"items": self.bulk_tasks.values().cloned().collect::<Vec<_>>()}),
            ),
            ("GET" | "DELETE", r) if r.starts_with("/mgmt/tm/asm/tasks/bulk/") => {
                let id = r.trim_start_matches("/mgmt/tm/asm/tasks/bulk/");
                let task = if request.method == "DELETE" {
                    self.bulk_tasks.remove(id)
                } else {
                    self.bulk_tasks.get(id).cloned()
                };
                task.map_or_else(
                    || {
                        error(
                            404,
                            "Could not get the Bulk Task, No matching record was found.",
                        )
                    },
                    |task| reply(200, &task),
                )
            }
            ("DELETE", r) if r.starts_with("/mgmt/tm/asm/policies/") => {
                let id = r.trim_start_matches("/mgmt/tm/asm/policies/");
                match self.waf.by_id.get(id) {
                    // The device refuses to delete a policy that a virtual
                    // server uses.
                    Some(policy) if policy.attached() => error(
                        400,
                        "the policy is assigned to a virtual server, and cannot be deleted",
                    ),
                    Some(_) => {
                        self.waf.by_id.remove(id);
                        reply(200, &json!({}))
                    }
                    None => error(404, &format!("no policy {id}")),
                }
            }
            ("GET", r) if r.starts_with("/mgmt/tm/asm/") => {
                let query = request.path.split_once('?').map_or("", |(_, q)| q);
                match self.waf.get(r, query) {
                    Some(Ok(value)) => reply(200, &value),
                    Some(Err((status, message))) => error(status, &message),
                    None => error(400, &format!("unsupported GET {r}")),
                }
            }
            ("GET", r) if r.starts_with("/mgmt/tm/apm/policy/") => self.access_object(r),
            ("GET", "/mgmt/tm/apm/profile/access") => {
                let items: Vec<Value> = self
                    .access
                    .keys()
                    .filter_map(|name| self.profile_json(name))
                    .collect();
                reply(
                    200,
                    &json!({"kind": "tm:apm:profile:access:accesscollectionstate", "items": items}),
                )
            }
            ("GET", r)
                if r.starts_with("/mgmt/tm/apm/profile/access/") && r.ends_with("/stats") =>
            {
                let name = path_name(
                    r.trim_start_matches("/mgmt/tm/apm/profile/access/")
                        .trim_end_matches("/stats"),
                );
                reply(200, &self.access_objects.stats_json(&name))
            }
            ("GET", r) if r.starts_with("/mgmt/tm/apm/profile/access/") => {
                let name = path_name(r.trim_start_matches("/mgmt/tm/apm/profile/access/"));
                self.profile_json(&name).map_or_else(
                    || {
                        error(
                            404,
                            &format!(
                                "01020036:3: The requested Access Profile ({name}) was not found."
                            ),
                        )
                    },
                    |profile| reply(200, &profile),
                )
            }
            _ => error(400, &format!("unsupported {} {route}", request.method)),
        }
    }

    /// The REST form of an access profile.
    fn profile_json(&self, name: &str) -> Option<Value> {
        let active = self.access.get(name)?;
        let rest = name.trim_start_matches('/');
        let (partition, short) = rest.split_once('/').unwrap_or(("Common", rest));
        Some(json!({
            "kind": "tm:apm:profile:access:accessstate",
            "name": short, "partition": partition, "fullPath": name,
            "tmGeneration": active, "generation": self.generation,
            "accessPolicy": self.access_objects.profiles.get(name),
            "accessPolicyReference": self.access_objects.profiles.get(name)
                .map(|p| access::link("apm/policy/access-policy", p)),
            "generalUiGroup": format!("{name}_general_ui"),
            "generalUiGroupReference": access::link("apm/policy/customization-group", &format!("{name}_general_ui")),
        }))
    }

    /// A read of access policies or policy items, one or all.
    fn access_object(&self, route: &str) -> HttpReply {
        let objects = &self.access_objects;
        let generation = self.generation;
        let (kind, rest) = match route.strip_prefix("/mgmt/tm/apm/policy/") {
            Some(rest) => rest.split_once('/').unwrap_or((rest, "")),
            None => ("", ""),
        };
        let (names, one): (Vec<String>, AccessJson) = match kind {
            "access-policy" => (
                objects.policies.keys().cloned().collect(),
                access::Objects::policy_json,
            ),
            "policy-item" => (
                objects.items.keys().cloned().collect(),
                access::Objects::item_json,
            ),
            "customization-group" => (
                objects
                    .profiles
                    .keys()
                    .map(|p| format!("{p}_general_ui"))
                    .collect(),
                access::Objects::customization_json,
            ),
            _ => return error(400, &format!("unsupported GET {route}")),
        };
        if rest.is_empty() {
            let items: Vec<Value> = names
                .iter()
                .filter_map(|name| one(objects, name, generation))
                .collect();
            let state = format!("tm:apm:policy:{kind}:{kind}collectionstate");
            return reply(200, &json!({"kind": state, "items": items}));
        }
        let name = path_name(rest);
        one(objects, &name, generation).map_or_else(
            || {
                error(
                    404,
                    &format!("01020036:3: The requested {kind} ({name}) was not found."),
                )
            },
            |object| reply(200, &object),
        )
    }

    #[expect(clippy::too_many_lines, reason = "one arm for each request")]
    fn handle(&mut self, request: &HttpRequest) -> HttpReply {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let route = request
            .path
            .split('?')
            .next()
            .unwrap_or(&request.path)
            .to_owned();
        if let Some(id) = request.header_value("X-F5-REST-Coordination-Id") {
            let id: u64 = id.parse().unwrap_or_default();
            let Some((state, commands)) = self.transactions.get_mut(&id) else {
                return error(404, &format!("Transaction {id} not found"));
            };
            if state != "STARTED" {
                return error(400, "transaction is not open");
            }
            commands.push((request.method.clone(), request.path.clone(), body.clone()));
            let order = commands.len();
            return reply(
                200,
                &json!({"transId": id, "evaluationOrder": order, "commandId": order}),
            );
        }
        match (request.method.as_str(), route.as_str()) {
            ("GET", r) if self.replies.contains_key(r) => reply(200, &self.replies[r]),
            ("GET", r) if r.starts_with("/mgmt/tm/ltm/snatpool/") => no_snat_pool(r),
            ("GET", r) if r.starts_with("/mgmt/tm/auth/user/") => self.get_user(r),
            ("GET", "/mgmt/tm/cm/device-group") => {
                let groups = self.device_groups().into_iter();
                let items: Vec<_> = groups
                    .map(|(name, sync)| json!({"fullPath": format!("/Common/{name}"), "asmSync": sync}))
                    .collect();
                reply(200, &json!({ "items": items }))
            }
            ("GET", r) if r.split('?').next() == Some("/mgmt/tm/cm/device") => local_device(),
            ("GET", "/mgmt/tm/sys/version") => reply(
                200,
                &json!({"entries": {"https://localhost/mgmt/tm/sys/version/0": {"nestedStats": {"entries": {
                "Build": {"description": "0.0.3"}, "Product": {"description": "BIG-IP"}, "Version": {"description": "21.1.0.4"}}}}}}),
            ),
            ("POST", "/mgmt/tm/transaction") => {
                self.next_transaction += 1;
                let id = self.next_transaction;
                self.transactions.insert(id, ("STARTED".into(), vec![]));
                reply(
                    200,
                    &json!({"transId": id, "state": "STARTED", "timeoutSeconds": 120}),
                )
            }
            ("GET", r) if r.starts_with("/mgmt/tm/transaction/") => self.get_transaction(r),
            ("DELETE", r) if r.starts_with("/mgmt/tm/transaction/") => {
                let id: u64 = r
                    .trim_start_matches("/mgmt/tm/transaction/")
                    .parse()
                    .unwrap_or_default();
                self.transactions.remove(&id);
                reply(200, &json!({}))
            }
            ("PATCH", r) if r.starts_with("/mgmt/tm/transaction/") => self.commit(r),
            ("GET", "/mgmt/tm/ltm/pool") => {
                let items: Vec<_> = self
                    .pools
                    .keys()
                    .filter_map(|name| self.pool_json(name))
                    .collect();
                reply(200, &json!({ "items": items }))
            }
            ("GET", r) if r.starts_with("/mgmt/tm/ltm/pool/") => {
                let name = path_name(r.trim_start_matches("/mgmt/tm/ltm/pool/"));
                self.pool_json(&name).map_or_else(
                    || {
                        error(
                            404,
                            &format!("01020036:3: The requested pool ({name}) was not found."),
                        )
                    },
                    |v| reply(200, &v),
                )
            }
            ("GET", r) if gtm::route(r).is_some() => match gtm::get(&self.gtm, r) {
                Some(Ok(mut value)) => {
                    if request.path.ends_with("?options=non-default-properties") {
                        plain::leave_followed(&self.own, &mut value);
                    }
                    reply(200, &value)
                }
                Some(Err((status, text))) => error(status, &text),
                None => error(404, "not found"),
            },
            ("GET", r) if r.starts_with("/mgmt/tm/ltm/monitor/http/") => self.get_monitor(r),
            ("GET", r) if r.starts_with("/mgmt/tm/ltm/policy") => self.get_ltm_policy(r),
            (method, r) if cycle_route(method, r) => self.handle_cycle(request, r, &body),
            ("GET", "/mgmt/tm/ltm/data-group/internal") => self.list_data_groups(),
            ("GET", r) if r.starts_with("/mgmt/tm/ltm/virtual") => self.get_virtual(r),
            ("GET", r) if r.starts_with("/mgmt/tm/ltm/data-group/internal/") => {
                self.get_data_group(r)
            }
            (method, _) => {
                let path = request.path.clone();
                match self.apply(method, &path, &body) {
                    Ok(value) => {
                        self.commits += 1;
                        reply(200, &value)
                    }
                    Err((status, text)) => error(status, &text),
                }
            }
        }
    }
}

impl State {
    /// The hidden partition that a path or a command names, if any.
    fn hidden_object(&self, text: &str) -> Option<String> {
        let words = text.split(|c: char| !(c.is_ascii_alphanumeric() || "/_-.".contains(c)));
        let names = |partition: &String| {
            let name = format!("/{partition}");
            words
                .clone()
                .any(|word| word.ends_with(&name) || word.contains(&format!("{name}/")))
                .then_some(name)
        };
        self.hidden.iter().find_map(names)
    }

    /// The reply for an object in a hidden partition, for the firewall or for
    /// a folder.
    fn first_reply(&mut self, request: &HttpRequest) -> Option<HttpReply> {
        // A list of WAF policies leaves out the ones that the account does not see.
        let (route, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        if route == waf::POLICIES
            && let Some(path) = waf::filter_path(query)
            && self.hidden_object(&path).is_some()
        {
            return Some(reply(200, &json!({"items": []})));
        }
        if let Some(name) = self.hidden_object(&request.path.replace('~', "/")) {
            let text = format!("01020036:3: The requested object ({name}) was not found.");
            return Some(error(404, &text));
        }
        if let Some(answer) = self.firewall.rest(&request.method, &request.path) {
            return Some(match answer {
                Ok(body) => reply(200, &body),
                Err(text) if text.starts_with("01020036") => error(404, &text),
                Err(text) => error(400, &text),
            });
        }
        let folder = request.path.strip_prefix("/mgmt/tm/sys/folder/")?;
        let name = path_name(folder.split('?').next()?);
        let body = json!({"kind": "tm:sys:folder:folderstate", "fullPath": name});
        (request.method == "GET").then(|| reply(200, &body))
    }
}

/// The folder that AS3 makes. A device of these tests has no AS3. The log does
/// not have the read, so a count shows only the requests of a change.
const AS3_FOLDER: &str = "/Common/appsvcs";

/// The answer about [`AS3_FOLDER`], for a test with an exchange of its own.
#[must_use]
pub fn without_as3(request: &HttpRequest) -> Option<HttpReply> {
    let route = request.path.split('?').next();
    (request.method == "GET" && route == Some("/mgmt/tm/sys/folder/~Common~appsvcs"))
        .then(|| error(404, &no_folder()))
}

/// The start of the name of a fence of [`AS3_FOLDER`]. A read over tmsh also
/// lists the fences of its object.
const AS3_FOLDER_FENCE: &str = "bigip_fence_8de970035866_";

/// As [`without_as3`], for a command of tmsh.
#[must_use]
pub fn without_as3_tmsh(command: &str) -> Option<TmshReply> {
    if command.contains(AS3_FOLDER_FENCE) {
        return Some(shown(String::new()));
    }
    command
        .contains(&format!("list sys folder {AS3_FOLDER} "))
        .then(|| tmsh_listing(Err(no_folder())))
}

fn no_folder() -> String {
    format!("01020036:3: The requested folder ({AS3_FOLDER}) was not found.")
}

impl HttpExchange for Device {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        call.check()?;
        if let Some(reply) = without_as3(request) {
            return Ok(reply);
        }
        let mut state = self.state();
        state
            .log
            .push((request.method.clone(), request.path.clone()));
        let fault = state.faults.iter().position(|f| {
            let publish = || {
                let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
                f.path == "publish" && body["command"] == "publish"
            };
            f.method == request.method && (request.path.contains(&f.path) || publish())
        });
        let point = fault.map(|index| state.faults.remove(index).point);
        match point {
            Some(Point::BeforeSend) => return Err(not_sent("connection refused")),
            Some(Point::AfterSend) => {
                return Err(lost_reply("the connection closed after the request"));
            }
            Some(Point::Reply(status, "")) => {
                return Ok(HttpReply {
                    status,
                    headers: vec![],
                    body: vec![],
                });
            }
            Some(Point::Reply(status, message)) => return Ok(error(status, message)),
            _ => {}
        }
        let reply = match state.first_reply(request) {
            Some(reply) => reply,
            None => state.handle(request),
        };
        drop(state);
        match point {
            Some(Point::AfterApply) => Err(lost_reply("the connection closed before the reply")),
            Some(Point::ReplyAfterApply(status, message)) => Ok(error(status, message)),
            Some(Point::Delay(delay)) => {
                if call.sleep(delay).is_err() || call.check().is_err() {
                    return Err(Problem::new(
                        bigip_call::Class::Unavailable,
                        "bigip.transport.no-reply",
                        "no reply came before the deadline",
                    )
                    .delivered(bigip_call::Delivery::MaybeDelivered));
                }
                Ok(reply)
            }
            _ => Ok(reply),
        }
    }

    fn protects_secrets(&self) -> bool {
        self.state().verified
    }
}

/// The text between the outer braces of a tmsh value, such as `{ data x }`.
fn inner(value: &str) -> &str {
    let value = value.trim();
    let value = value.strip_prefix('{').unwrap_or(value);
    value.strip_suffix('}').unwrap_or(value)
}

/// The words before the first brace of tmsh text such as
/// `records add { NAME { data DATA } … }`, and the records in the braces:
/// the name and the data of each. A record without data has empty data.
fn tmsh_records(text: &str) -> (Vec<String>, BTreeMap<String, String>) {
    let Some(stanza) = tmsh::stanzas(text).0.into_iter().next() else {
        return (tmsh::words(text), BTreeMap::new());
    };
    let words = tmsh::words(&stanza.header);
    let records = tmsh::settings(&stanza.body)
        .into_iter()
        .map(|record| {
            let data = tmsh::settings(inner(&record.value))
                .into_iter()
                .find(|setting| setting.key == "data")
                .map_or_else(String::new, |setting| {
                    tmsh::unquote(&setting.value).to_owned()
                });
            (tmsh::unquote(&record.key).to_owned(), data)
        })
        .collect();
    (words, records)
}

/// One data group line of a `cli transaction`, or the native error.
fn tmsh_group_line(
    state: &mut State,
    folder: &str,
    line: &str,
    verb: &str,
    name: &str,
    rest: &[&str],
) -> Result<(), String> {
    let full = if name.starts_with('/') {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    };
    let partition = full
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or("Common")
        .to_owned();
    state.generation += 1;
    let generation = state.generation;
    let exists = state.data_groups.contains_key(&full);
    let unknown = || format!("Syntax Error: the fixture does not model {verb} of {full}");
    match (verb, rest) {
        ("create", _) if exists => Err(format!(
            "01020066:3: The requested value list ({full}) already exists in partition {partition}."
        )),
        ("create", _) => {
            // The settings of a new object can be in a block of their own.
            let flat = line.split_once(" { type ").and_then(|(head, rest)| {
                let rest = rest.trim_end().strip_suffix('}')?;
                Some(format!("{head} type {rest}"))
            });
            let (_, records) = tmsh_records(flat.as_deref().unwrap_or(line));
            state.data_groups.insert(full, (records, generation));
            Ok(())
        }
        (_, _) if !exists => Err(format!(
            "01020036:3: The requested value list ({full}) was not found."
        )),
        ("delete", []) => {
            state.data_groups.remove(&full);
            Ok(())
        }
        ("modify", ["records", "delete", "{", names @ .., "}"]) => {
            let group = state.data_groups.get_mut(&full).ok_or_else(unknown)?;
            for name in names {
                if group.0.remove(*name).is_none() {
                    return Err(format!(
                        "01020036:3: The requested class string item ({full} {name}) was not found."
                    ));
                }
            }
            group.1 = generation;
            Ok(())
        }
        (
            "modify",
            [
                "records",
                verb @ ("replace-all-with" | "add" | "modify"),
                "{",
                ..,
            ],
        ) => {
            let (_, records) = tmsh_records(line);
            let group = state.data_groups.get_mut(&full).ok_or_else(unknown)?;
            if *verb == "add" {
                if let Some(name) = records.keys().find(|n| group.0.contains_key(*n)) {
                    return Err(format!(
                        "01020066:3: The requested class string item ({full} {name}) already exists in partition {partition}."
                    ));
                }
                group.0.extend(records);
            } else if *verb == "modify" {
                if let Some(name) = records.keys().find(|n| !group.0.contains_key(*n)) {
                    return Err(format!(
                        "01020036:3: The requested class string item ({full} {name}) was not found."
                    ));
                }
                group.0.extend(records);
            } else {
                group.0 = records;
            }
            group.1 = generation;
            Ok(())
        }
        ("modify", ["description", _]) => {
            if let Some(group) = state.data_groups.get_mut(&full) {
                group.1 = generation;
            }
            Ok(())
        }
        _ => Err(unknown()),
    }
}

/// The password that the monitored service gets: BIG-IP 21.1.0.4 puts a
/// backslash before each double quote and backslash, for a write through REST
/// and through tmsh.
fn kept_password(sent: &str) -> String {
    sent.replace('\\', "\\\\").replace('"', "\\\"")
}

/// One `create`, `modify` or `delete ltm monitor http <name>` line of a `cli
/// transaction`. A refusal repeats the value, as a worst case.
fn tmsh_monitor_line(state: &mut State, line: &str, verb: &str, name: &str) -> Result<(), String> {
    match verb {
        "create" if state.monitors.contains_key(name) => {
            return Err(format!(
                "01020066:3: The requested monitor ({name}) already exists."
            ));
        }
        "create" => {
            let monitor = Monitor {
                interval: 5,
                password: None,
                generation: 0,
            };
            state.monitors.insert(name.to_owned(), monitor);
        }
        "delete" if state.monitors.remove(name).is_some() => return Ok(()),
        _ => {}
    }
    let settings = tmsh::stanzas(line)
        .0
        .first()
        .map_or_else(Vec::new, |stanza| tmsh::settings(&stanza.body));
    state.generation += 1;
    let generation = state.generation;
    let refuse = state.refuse_passwords;
    let monitor = state
        .monitors
        .get_mut(name)
        .ok_or_else(|| format!("01020036:3: The requested monitor ({name}) was not found."))?;
    for setting in settings {
        let value = tmsh::unquote(&setting.value)
            .replace("\\\"", "\"")
            .replace("\\\\", "\\");
        match setting.key.as_str() {
            "interval" => {
                monitor.interval = value.parse().map_err(|_| format!("bad interval {value}"))?;
            }
            "password" if refuse => {
                return Err(format!("01070734:3: invalid password ({value})"));
            }
            "password" => monitor.password = Some(kept_password(&value)),
            other => return Err(format!("Syntax Error: \"{other}\" unexpected argument")),
        }
    }
    monitor.generation = generation;
    Ok(())
}

fn tmsh_plain_line(state: &mut State, line: &str, words: &[&str]) -> Result<(), String> {
    state.generation += 1;
    let generation = state.generation;
    gtm::tmsh::line(&mut state.gtm, generation, words)
        .or_else(|| plain::line(&mut state.gtm, generation, words))
        .unwrap_or_else(|| Err(format!("Syntax Error: the fixture does not model {line}")))
}

/// The reply to a `list`, with the text of the objects or of the refusal.
fn tmsh_listing(listed: Result<String, String>) -> TmshReply {
    let exit = Some(i32::from(listed.is_err()));
    let (stdout, stderr) = listed.map_or_else(
        |refusal| (String::new(), refusal),
        |text| (text, String::new()),
    );
    TmshReply {
        stdout,
        stderr,
        exit,
    }
}

/// A reply of tmsh without an error.
fn shown(stdout: String) -> TmshReply {
    TmshReply {
        stdout,
        stderr: String::new(),
        exit: Some(0),
    }
}

/// The answer to a command that does not need the state of the device.
fn fixed_answer(state: &State, command: &str) -> Option<String> {
    if command.contains("list /cm device-group") {
        let groups = state.device_groups().into_iter();
        let shown = groups.map(|(name, sync)| {
            format!("cm device-group Common/{name} {{\n    asm-sync {sync}\n    devices none\n}}\n")
        });
        return Some(shown.collect());
    }
    if let Some((_, name)) = command.split_once("list sys folder /") {
        let name = name.split(' ').next().unwrap_or_default();
        return Some(format!(
            "sys folder {name} {{\n    traffic-group none\n}}\n"
        ));
    }
    if command == LIST_DEVICES {
        return Some(list_devices(BASE_MAC));
    }
    if command == "show sys version" {
        return Some("Sys::Version\nMain Package\n  Product     BIG-IP\n  Version     21.1.0.4\n  Build       0.0.3\n".into());
    }
    None
}

/// Writes the answer of a line, and gives the error that shows at the `submit`.
fn answer(stdout: &mut String, result: Result<(), String>, added: bool) -> Option<String> {
    match result {
        Err(message) if message.starts_with("Syntax Error") => {
            let _ = writeln!(stdout, "{message}");
            None
        }
        result => {
            if added {
                stdout.push_str("Command added to the current transaction\n");
            }
            result.err()
        }
    }
}

impl Device {
    /// Runs the lines of a `cli transaction` that the fixture models. As on
    /// the device, a line with a syntax error is not in the transaction, and
    /// `submit` commits the others. An error of the configuration shows at the
    /// `submit` and changes nothing. Without a `submit`, nothing changes.
    fn tmsh_transaction(&self, input: &str) -> TmshReply {
        let mut state = self.state();
        let saved = (
            state.data_groups.clone(),
            state.pools.clone(),
            state.monitors.clone(),
            state.firewall.clone(),
            state.gtm.clone(),
            state.generation,
            state.virtuals.clone(),
            state.listeners.clone(),
            state.virtual_fields.clone(),
        );
        state.drafts_written = Some(BTreeMap::new());
        let ltm_policies = state.ltm_policies.clone();
        let mut folder = "/Common".to_owned();
        let mut inside = false;
        let mut submitted = false;
        let mut failure = None;
        let mut stdout = String::new();
        for line in input.lines() {
            let words = tmsh::words(line);
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let result = match words.as_slice() {
                words if inside && traffic::read_only(words).is_some() => Err(format!(
                    "Syntax Error: \"{}\" is a read-only property",
                    traffic::read_only(words).unwrap_or_default()
                )),
                ["cd", path] => {
                    (*path).clone_into(&mut folder);
                    Ok(())
                }
                ["create", "cli", "transaction"] => {
                    inside = true;
                    Ok(())
                }
                ["submit", "cli", "transaction"] => {
                    submitted = true;
                    break;
                }
                [verb, "ltm", "data-group", "internal", name, rest @ ..] if inside => {
                    tmsh_group_line(&mut state, &folder, line, verb, name, rest)
                }
                [verb, "ltm", "pool" | "virtual", name, ..]
                    if inside && traffic::whole(line, verb) =>
                {
                    traffic::line(&mut state, line, verb, words[2], name)
                }
                [_, "ltm", "policy", name, ..] if inside => state.ltm_policy_line(&words, name),
                ["modify", "ltm", "virtual", name, "policies", rest @ ..] if inside => {
                    traffic::policy_line(&mut state, name, rest)
                }
                ["modify", "ltm", "virtual", name, "profiles", rest @ ..] if inside => {
                    traffic::profile_line(&mut state, name, rest)
                }
                ["modify", "ltm", "pool", name, "members", rest @ ..] if inside => {
                    members::line(&mut state, &folder, name, rest)
                }
                [
                    verb @ ("create" | "modify" | "delete"),
                    "ltm",
                    "monitor",
                    "http",
                    name,
                    ..,
                ] if inside => tmsh_monitor_line(&mut state, line, verb, name),
                ["modify", "security", "firewall", "policy", name, rest @ ..] if inside => state
                    .firewall
                    .line(line, name, rest)
                    .then_some(())
                    .ok_or_else(|| format!("01020036:3: The requested rule was not found: {line}")),
                [] => Ok(()),
                words if inside => tmsh_plain_line(&mut state, line, words),
                _ => Ok(()),
            };
            let added = inside && !line.is_empty() && !line.starts_with("create cli");
            failure = failure.or(answer(&mut stdout, result, added));
        }
        state.drafts_written = None;
        failure = failure.or_else(|| policy::settle_waf(&mut state).err());
        failure = failure.or_else(|| traffic::pool_in_use(&state, &saved.1));
        if submitted && failure.is_none() {
            state.commits += 1;
        } else {
            (
                state.data_groups,
                state.pools,
                state.monitors,
                state.firewall,
                state.gtm,
                state.generation,
                state.virtuals,
                state.listeners,
                state.virtual_fields,
            ) = saved;
            state.ltm_policies = ltm_policies;
        }
        if let Some(message) = failure.filter(|_| submitted) {
            let _ = writeln!(stdout, "transaction failed: {message}");
        }
        shown(stdout)
    }
}

impl TmshCarrier for Device {
    /// A fault of tmsh has the method `TMSH` and a part of the command or of
    /// the input.
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        call.check()?;
        if let Some(reply) = request.command.as_deref().and_then(without_as3_tmsh) {
            return Ok(reply);
        }
        let text = request.command.as_ref().or(request.input.as_ref());
        let point = {
            let mut state = self.state();
            let line = text.cloned().unwrap_or_default();
            state.log.push(("TMSH".into(), line));
            let fault = state.faults.iter().position(|f| {
                f.method == "TMSH" && text.is_some_and(|text| text.contains(&f.path))
            });
            fault.map(|index| state.faults.remove(index).point)
        };
        match point {
            Some(Point::BeforeSend) => Err(not_sent("connection refused")),
            Some(Point::AfterSend) => Err(lost_reply("the connection closed after the request")),
            Some(Point::Reply(_, message)) => Ok(TmshReply {
                stdout: String::new(),
                stderr: message.to_owned(),
                exit: Some(1),
            }),
            Some(Point::AfterApply) => {
                self.answer_tmsh(request);
                Err(lost_reply("the connection closed before the reply"))
            }
            Some(Point::ReplyAfterApply(status, message)) => {
                self.answer_tmsh(request);
                let native = bigip_call::Native {
                    status: Some(status),
                    text: Some(message.to_owned()),
                    ..bigip_call::Native::default()
                };
                Err(Problem::new(
                    bigip_call::Class::Unavailable,
                    &format!("bigip.rest.{status}"),
                    format!("the device replied {status}"),
                )
                .delivered(bigip_call::Delivery::Answered)
                .native(native))
            }
            Some(Point::Delay(delay)) => {
                let reply = self.answer_tmsh(request);
                call.sleep(delay)
                    .and_then(|()| call.check())
                    .map_err(|problem| problem.delivered(bigip_call::Delivery::MaybeDelivered))?;
                Ok(reply)
            }
            None => Ok(self.answer_tmsh(request)),
        }
    }

    fn protects_input(&self) -> bool {
        self.state().verified
    }
}

impl Device {
    /// A merge of one iRule or one tmsh script, which is its own load.
    fn tmsh_merge(&self, text: &str) -> TmshReply {
        let mut state = self.state();
        state.generation += 1;
        let generation = state.generation;
        let merged = plain::merge(&mut state.gtm, generation, text);
        state.commits += u32::from(merged.is_some());
        let refusal = "Syntax Error: the fixture merges only an iRule or a tmsh script";
        TmshReply {
            stdout: String::new(),
            stderr: merged.map_or(refusal, |()| "").into(),
            exit: Some(0),
        }
    }

    fn answer_tmsh(&self, request: &TmshRequest) -> TmshReply {
        let mut reply = self.answer_command(request);
        let command = request.command.as_deref().unwrap_or_default();
        if command.contains("list ") {
            reply.stdout = traffic::with_partition(&reply.stdout);
        }
        reply
    }

    /// One change of a data group outside a transaction.
    fn tmsh_group_change(&self, command: &str, words: &[String]) -> Option<TmshReply> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let [
            verb @ ("delete" | "modify"),
            "ltm",
            "data-group",
            "internal",
            name,
            rest @ ..,
        ] = words.as_slice()
        else {
            return None;
        };
        let done = tmsh_group_line(&mut self.state(), "/Common", command, verb, name, rest);
        Some(TmshReply {
            stdout: String::new(),
            exit: Some(i32::from(done.is_err())),
            stderr: done.err().unwrap_or_default(),
        })
    }

    /// The LTM policy with this full name, or each one.
    fn tmsh_ltm_policies(&self, name: &str) -> TmshReply {
        let state = self.state();
        let found = state.ltm_policies.iter();
        let found = found.filter(|(one, _)| *one == name || !name.starts_with('/'));
        shown(
            found
                .map(|(one, found)| policy::listing(one, found))
                .collect(),
        )
    }

    fn answer_command(&self, request: &TmshRequest) -> TmshReply {
        if let Some(input) = request
            .input
            .as_deref()
            .filter(|input| input.contains("create cli transaction"))
        {
            return self.tmsh_transaction(input);
        }
        if let Some((_, text)) = request
            .input
            .as_deref()
            .and_then(|input| input.split_once("load sys config merge from-terminal\n"))
        {
            return self.tmsh_merge(text);
        }
        let command = request.command.clone().unwrap_or_default();
        if let Some(name) = self.state().hidden_object(&command) {
            return TmshReply {
                stdout: String::new(),
                stderr: format!("01020036:3: The requested object ({name}) was not found."),
                exit: Some(1),
            };
        }
        if let Some(reply) = self.state().firewall.tmsh(&command) {
            return reply;
        }
        if let Some(text) = fixed_answer(&self.state(), &command) {
            return shown(text);
        }
        if let Some(name) = command.strip_prefix("delete ltm policy ") {
            let deleted = self
                .state()
                .ltm_policy_line(&["delete", "ltm", "policy", name], name);
            return shown(deleted.err().unwrap_or_default());
        }
        if let Some((_, rest)) = command.split_once("list ltm policy ") {
            return self.tmsh_ltm_policies(rest.split(' ').next().unwrap_or_default());
        }
        if let Some(rest) = command.strip_prefix("cd / ; list asm policy ") {
            return self.state().waf.tmsh_policy(rest);
        }
        if let ["modify", "ltm", "monitor", "http", name, option] =
            command.split(' ').collect::<Vec<_>>().as_slice()
        {
            return self.tmsh_option(name, option);
        }
        if let Some(stderr) = plain::without_value(&command) {
            return TmshReply {
                stdout: String::new(),
                stderr,
                exit: Some(1),
            };
        }
        let words = tmsh::words(&command);
        if let Some(reply) = self.tmsh_group_change(&command, &words) {
            return reply;
        }
        let name = words
            .iter()
            .skip_while(|w| *w != "pool")
            .nth(1)
            .cloned()
            .unwrap_or_default();
        if let Some(pattern) = words
            .windows(5)
            .find(|w| w[..4] == ["list", "ltm", "data-group", "internal"])
            .map(|w| w[4].as_str())
        {
            return self.tmsh_data_groups(pattern);
        }
        if let Some(rest) = command.split("list ltm monitor http ").nth(1) {
            return self.tmsh_monitor(rest);
        }
        if let Some(listed) = gtm::tmsh::list(&self.state().gtm, &command) {
            return tmsh_listing(listed);
        }
        if let Some(listed) = plain::list(&self.state(), &command) {
            return tmsh_listing(listed);
        }
        if let Some((_, rest)) = command.split_once("list ltm virtual ") {
            return self.tmsh_virtual(rest.split(' ').next().unwrap_or_default());
        }
        if command.contains("list ltm pool") {
            return tmsh_listing(
                self.tmsh_pool(&name).ok_or_else(|| {
                    format!("01020036:3: The requested pool ({name}) was not found.")
                }),
            );
        }
        TmshReply {
            stdout: String::new(),
            stderr: "Syntax Error: unexpected argument".into(),
            exit: Some(1),
        }
    }

    /// The list of the data groups with a name.
    fn tmsh_data_groups(&self, pattern: &str) -> TmshReply {
        // A name with `*` at its end lists each data group that starts so.
        let prefix = pattern.trim_end_matches('*');
        let names: Vec<String> = self
            .state()
            .data_groups
            .keys()
            .filter(|name| {
                if pattern.ends_with('*') {
                    name.starts_with(prefix)
                } else {
                    name.as_str() == pattern
                }
            })
            .cloned()
            .collect();
        if names.is_empty() {
            TmshReply {
                stdout: String::new(),
                stderr: format!("01020036:3: The requested value list ({pattern}) was not found."),
                exit: Some(1),
            }
        } else {
            TmshReply {
                stdout: names.iter().fold(String::new(), |mut out, n| {
                    let _ = writeln!(
                        out,
                        "ltm data-group internal {} {{\n    records {{",
                        n.trim_start_matches('/')
                    );
                    for (record, data) in &self.state().data_groups[n].0 {
                        let _ = writeln!(
                            out,
                            "        {} {{\n            data {}\n        }}",
                            objects::quote(record),
                            objects::quote(data)
                        );
                    }
                    let kind = self.state().data_group_type(n);
                    let _ = writeln!(out, "    }}\n    type {kind}\n}}");
                    out
                }),
                stderr: String::new(),
                exit: Some(0),
            }
        }
    }

    /// The answer to an option of a monitor without its value.
    fn tmsh_option(&self, name: &str, option: &str) -> TmshReply {
        let mut state = self.state();
        let bare = state.bare_password;
        let stderr = match (state.monitors.get_mut(name), option, bare) {
            (None, ..) => format!("01020036:3: The requested monitor ({name}) was not found."),
            (Some(_), "password", Bare::Missing) => {
                format!("Syntax Error: \"{option}\" missing value")
            }
            (Some(monitor), "password", Bare::Clears) => {
                monitor.password = None;
                return TmshReply {
                    exit: Some(0),
                    ..TmshReply::default()
                };
            }
            _ => format!("Syntax Error: \"{option}\" unexpected argument"),
        };
        TmshReply {
            stdout: String::new(),
            stderr,
            exit: Some(1),
        }
    }
}
