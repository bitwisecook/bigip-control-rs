// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The typed readers of samples: iRule timing, and the connections of
//! virtual servers and pool members.

use std::time::SystemTime;

use bigip_object::{ObjectRef, Value};

use super::{Epoch, Sample, SourceId, StatId};

/// The timing of one event and priority of an iRule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventTiming {
    /// The event, such as `HTTP_REQUEST`.
    pub event: Box<str>,
    /// The priority.
    pub priority: Option<u64>,
    /// The executions.
    pub executions: Option<u64>,
    /// The executions that failed.
    pub failures: Option<u64>,
    /// The executions that stopped early.
    pub aborts: Option<u64>,
    /// The fewest cycles of one execution.
    pub min_cycles: Option<u64>,
    /// The mean cycles of one execution.
    pub avg_cycles: Option<u64>,
    /// The most cycles of one execution.
    pub max_cycles: Option<u64>,
}

/// The timing of one iRule, from its samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleTiming {
    /// The authority of the rule.
    pub authority: Box<str>,
    /// The rule.
    pub rule: ObjectRef,
    /// The time that the device gave.
    pub time: SystemTime,
    /// The epoch of the counters.
    pub epoch: Epoch,
    /// The source.
    pub source: SourceId,
    /// One row for each event and priority, in that order.
    pub events: Vec<EventTiming>,
}

const RULE: &str = "ltm/rule";

impl RuleTiming {
    /// Reads the timing of a rule from samples. The samples of the rule must
    /// come from one read: one time, one epoch and one source.
    ///
    /// Returns `None` when no sample is of the rule, when the samples of the
    /// rule come from more than one read, or when two rows have the same
    /// event and priority.
    #[must_use]
    pub fn read(samples: &[Sample], rule: &ObjectRef) -> Option<Self> {
        let own: Vec<&Sample> = samples.iter().filter(|s| s.object == *rule).collect();
        let first = own.first()?;
        let time = first.time?;
        let epoch = first.epoch.as_ref()?;
        let one_read = own.iter().all(|s| {
            s.authority == first.authority
                && s.time == first.time
                && s.epoch == first.epoch
                && s.source == first.source
        });
        if !one_read {
            return None;
        }
        let number = |sample: &Sample, name: &str| sample.number(&StatId::new(RULE, name));
        let mut events: Vec<EventTiming> = own
            .iter()
            .map(|sample| {
                let event = match sample.values.get(&StatId::new(RULE, "event-type")) {
                    Some(Value::Text(event)) => event.clone(),
                    _ => "".into(),
                };
                let priority = match sample.values.get(&StatId::new(RULE, "priority")) {
                    Some(Value::Text(text)) => text.parse().ok(),
                    Some(Value::Integer(n)) => u64::try_from(*n).ok(),
                    _ => None,
                };
                EventTiming {
                    event,
                    priority,
                    executions: number(sample, "total-executions"),
                    failures: number(sample, "failures"),
                    aborts: number(sample, "aborts"),
                    min_cycles: number(sample, "min-cycles"),
                    avg_cycles: number(sample, "avg-cycles"),
                    max_cycles: number(sample, "max-cycles"),
                }
            })
            .collect();
        events.sort_by(|a, b| (&a.event, a.priority).cmp(&(&b.event, b.priority)));
        if events.iter().any(|e| e.event.is_empty())
            || events
                .windows(2)
                .any(|w| (&w[0].event, w[0].priority) == (&w[1].event, w[1].priority))
        {
            return None;
        }
        Some(Self {
            authority: first.authority.clone(),
            rule: rule.clone(),
            time,
            epoch: epoch.clone(),
            source: first.source.clone(),
            events,
        })
    }

    /// The executions of each event and priority since an earlier timing of
    /// the same rule. A row whose counter went down is left out. Nothing
    /// comes from another epoch.
    #[must_use]
    pub fn executions_since(&self, before: &Self) -> Vec<(Box<str>, Option<u64>, u64)> {
        if self.authority != before.authority
            || self.rule != before.rule
            || self.epoch != before.epoch
        {
            return vec![];
        }
        self.events
            .iter()
            .filter_map(|now| {
                let old = before
                    .events
                    .iter()
                    .find(|old| (&old.event, old.priority) == (&now.event, now.priority))?;
                let delta = now.executions?.checked_sub(old.executions?)?;
                Some((now.event.clone(), now.priority, delta))
            })
            .collect()
    }
}

/// The traffic of one side of an object.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Leg {
    /// The connections now.
    pub current: Option<u64>,
    /// The most connections at one time.
    pub maximum: Option<u64>,
    /// The connections since a reset.
    pub total: Option<u64>,
    /// The bytes in.
    pub bytes_in: Option<u64>,
    /// The bytes out.
    pub bytes_out: Option<u64>,
    /// The packets in.
    pub packets_in: Option<u64>,
    /// The packets out.
    pub packets_out: Option<u64>,
}

/// The connections of a virtual server or a pool member, from one sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connections {
    /// The authority of the object.
    pub authority: Box<str>,
    /// The object.
    pub object: ObjectRef,
    /// The time the device reported, when available.
    pub time: Option<SystemTime>,
    /// The counter epoch, when established by the source.
    pub epoch: Option<Epoch>,
    /// The source.
    pub source: SourceId,
    /// The side of the clients, where the kind has one.
    pub clientside: Option<Leg>,
    /// The side of the servers.
    pub serverside: Option<Leg>,
}

impl Connections {
    /// Reads the connections of each sample that has them.
    #[must_use]
    pub fn read(samples: &[Sample]) -> Vec<Self> {
        samples
            .iter()
            .filter_map(|sample| {
                let clientside = leg(sample, "clientside");
                let serverside = leg(sample, "serverside");
                (clientside.is_some() || serverside.is_some()).then(|| Self {
                    authority: sample.authority.clone(),
                    object: sample.object.clone(),
                    time: sample.time,
                    epoch: sample.epoch.clone(),
                    source: sample.source.clone(),
                    clientside,
                    serverside,
                })
            })
            .collect()
    }
}

fn leg(sample: &Sample, side: &str) -> Option<Leg> {
    // The statistics name the kind of the catalogue, such as
    // `ltm/pool/members`; the reference of a part names only its own part.
    let first = sample.values.keys().next()?;
    let kind = first.as_str().split_once('#')?.0;
    let number = |name: &str| sample.number(&StatId::new(kind, &format!("{side}.{name}")));
    let leg = Leg {
        current: number("cur-conns"),
        maximum: number("max-conns"),
        total: number("tot-conns"),
        bytes_in: number("bytes-in"),
        bytes_out: number("bytes-out"),
        packets_in: number("pkts-in"),
        packets_out: number("pkts-out"),
    };
    (leg != Leg::default()).then_some(leg)
}
