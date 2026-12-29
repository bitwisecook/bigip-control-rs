// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The traffic commit point of an estate (layers.md "The traffic commit
//! point"). The estate definition gives each serving path: a wide IP of
//! type A on a DNS device, with two pools, one for each cohort. Exactly one
//! pool is enabled, and its cohort gets the traffic. Each device changes
//! only the other cohort, which gets no traffic. After every device
//! switched, one native transaction on the DNS device enables the idle pool
//! and disables the live one: that switch moves the traffic, and a revert is
//! the same switch the other way.

use bigip_call::{Call, Class, Error, Problem};
use bigip_object::{ObjectRef, Value};

use super::{Adaptor, EstateTransaction, Preview, Transaction};

/// One cohort of a serving path: a pool of type A on the DNS device, and
/// the virtual servers of its listeners, each with the authority of its
/// device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cohort {
    /// The full path of the pool of type A.
    pub pool: String,
    /// Each listener: the authority of the device and the full path of the
    /// virtual server.
    pub listeners: Vec<(String, String)>,
}

/// A path of the estate definition that DNS selects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServingPath {
    /// The name of the path.
    pub name: String,
    /// The authority of the device that answers for the wide IP.
    pub dns: String,
    /// The full path of the wide IP of type A.
    pub wide_ip: String,
    /// The two cohorts.
    pub cohorts: [Cohort; 2],
}

/// Which cohort of a serving path gets the traffic now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrafficPlan {
    /// The name of the path.
    pub path: String,
    /// The authority of the DNS device.
    pub dns: String,
    /// The cohort that gets the traffic.
    pub live: Cohort,
    /// The cohort that gets no traffic: the devices change this one.
    pub idle: Cohort,
}

/// The guarantee of an estate transaction, as its preview shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EstateGuarantee {
    /// One switch on a DNS device moves the traffic of each path, after
    /// every device switched: atomic for traffic, one outcome for all
    /// devices.
    AtomicForTraffic {
        /// The serving paths.
        paths: Vec<String>,
    },
    /// Traffic can see both versions while participants switch or a
    /// device group converges.
    MixedVersions {
        /// The order of the switches.
        order: Vec<String>,
    },
}

impl EstateGuarantee {
    /// The wire spelling.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AtomicForTraffic { .. } => "atomic-for-traffic",
            Self::MixedVersions { .. } => "mixed-versions",
        }
    }
}

fn pool(name: &str) -> ObjectRef {
    ObjectRef::new("gtm/pool/a", name)
}

fn invalid(code: &str, message: String) -> Error {
    Problem::new(Class::Invalid, code, message).into()
}

/// Reads which cohort of a path gets the traffic.
fn plan(adaptor: &Adaptor, path: &ServingPath, call: &Call) -> Result<TrafficPlan, Error> {
    let device = adaptor.device(&path.dns)?;
    let wide_ip = ObjectRef::new("gtm/wideip/a", &path.wide_ip);
    let pools = [pool(&path.cohorts[0].pool), pool(&path.cohorts[1].pool)];
    let mut keys = vec![wide_ip.clone()];
    keys.extend(pools.iter().cloned());
    let view = device.load_live(call, &keys)?;
    if view
        .observation(&wide_ip)
        .is_none_or(|o| o.presence != bigip_object::Presence::Present)
    {
        return Err(invalid(
            "bigip.estate.wide-ip",
            format!("{} has no wide IP {}", path.dns, path.wide_ip),
        ));
    }
    let mut enabled = Vec::new();
    for (index, key) in pools.iter().enumerate() {
        let observation = view
            .observation(key)
            .filter(|o| o.presence == bigip_object::Presence::Present)
            .ok_or_else(|| {
                invalid(
                    "bigip.estate.cohorts",
                    format!("{} has no pool {}", path.dns, path.cohorts[index].pool),
                )
            })?;
        if observation.field("enabled").value() == Some(&Value::Flag(true)) {
            enabled.push(index);
        }
    }
    let [live] = enabled.as_slice() else {
        return Err(invalid(
            "bigip.estate.cohorts",
            format!(
                "{} of {} has {} enabled pools; a serving path needs exactly one, the cohort that gets the traffic",
                path.wide_ip,
                path.dns,
                enabled.len()
            ),
        ));
    };
    Ok(TrafficPlan {
        path: path.name.clone(),
        dns: path.dns.clone(),
        live: path.cohorts[*live].clone(),
        idle: path.cohorts[1 - live].clone(),
    })
}

impl EstateTransaction {
    /// Reads, for each serving path of the estate, which cohort gets the
    /// traffic. The edits of each device go to the idle cohort.
    ///
    /// # Errors
    /// `invalid` for a path whose wide IP or pools are missing, or that has
    /// not exactly one enabled pool; the problem of a read.
    pub fn cohorts(&self, call: &Call) -> Result<Vec<TrafficPlan>, Error> {
        self.estate
            .paths
            .iter()
            .map(|path| plan(&self.estate.adaptor, path, call))
            .collect()
    }

    /// Drafts the traffic switches that run after the device participants.
    pub(super) fn plan_traffic(
        &self,
        call: &Call,
        previews: &[(String, Preview)],
    ) -> Result<Vec<(String, Transaction)>, Error> {
        let plans = self.cohorts(call)?;
        check_idle(&plans, previews, &self.sync_groups)?;
        plans
            .into_iter()
            .map(|plan| {
                let tx = switch(
                    &self.estate.adaptor,
                    &self.release,
                    &self.stage.name,
                    &plan,
                    call,
                )?;
                Ok((plan.path, tx))
            })
            .collect()
    }

    /// The guarantee of the transaction: atomic for traffic when the
    /// estate has a serving path, else mixed versions in the order of the
    /// stage. No I/O.
    #[must_use]
    pub fn guarantee(&self) -> EstateGuarantee {
        if self.estate.paths.is_empty() || !self.sync_groups.is_empty() {
            let order = self
                .stage
                .devices
                .iter()
                .map(|authority| {
                    self.sync_groups.get(authority).map_or_else(
                        || authority.clone(),
                        |group| format!("sync:{authority}:{}", group.before.group),
                    )
                })
                .chain(
                    self.estate
                        .paths
                        .iter()
                        .map(|path| format!("traffic:{}", path.name)),
                )
                .collect();
            EstateGuarantee::MixedVersions { order }
        } else {
            EstateGuarantee::AtomicForTraffic {
                paths: self.estate.paths.iter().map(|p| p.name.clone()).collect(),
            }
        }
    }
}

/// Refuses a change of a virtual server that a live cohort uses: it would
/// reach traffic before the commit point.
fn check_idle(
    plans: &[TrafficPlan],
    previews: &[(String, Preview)],
    groups: &std::collections::BTreeMap<String, bigip_execution::estate::SyncParticipant>,
) -> Result<(), Error> {
    let mut live = Vec::new();
    for (authority, preview) in previews {
        for difference in &preview.differences {
            let key = &difference.key;
            let name = key.name.as_deref().unwrap_or_default();
            for plan in plans {
                if key.kind.path() == "ltm/virtual"
                    && plan.live.listeners.iter().any(|(a, v)| {
                        v == name
                            && (a == authority
                                || groups
                                    .get(authority)
                                    .is_some_and(|group| group.before.peers.contains_key(a)))
                    })
                {
                    live.push(format!("{name} on {authority} ({})", plan.path));
                }
            }
        }
    }
    live.sort();
    live.dedup();
    if live.is_empty() {
        Ok(())
    } else {
        Err(invalid(
            "bigip.estate.live-path",
            format!(
                "the change reaches traffic before the commit point: {} serves now; change the idle cohort",
                live.join(", ")
            ),
        ))
    }
}

/// The traffic switch of a path: enable the idle pool and disable the live
/// one, in one transaction on the DNS device.
fn switch(
    adaptor: &Adaptor,
    release: &str,
    stage: &str,
    plan: &TrafficPlan,
    call: &Call,
) -> Result<Transaction, Error> {
    let device = adaptor.device(&plan.dns)?;
    let mut tx = device.transaction(Some(&format!("{release}/{stage}/traffic/{}", plan.path)));
    tx.set(&pool(&plan.idle.pool), &["enabled"], Value::Flag(true));
    tx.set(&pool(&plan.live.pool), &["enabled"], Value::Flag(false));
    tx.load(call)?;
    let preview = tx.preview();
    if let Some(blocker) = preview.blockers.first() {
        return Err(blocker.clone().into());
    }
    Ok(tx)
}
