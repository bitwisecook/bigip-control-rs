// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, de::Error as _};
use thiserror::Error;

pub(super) const CASES: &str =
    include_str!("../../../../docs/design/estate-stdlib/implementation/cases.json");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Vectors {
    schema: String,
    synthetic: bool,
    shapes: Vec<Shape>,
    pub(super) pair: Vec<Pair>,
    joins: Vec<Join>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Shape {
    assignment: String,
    workload: String,
    estate: String,
    edge: u16,
    t2: u16,
    private: u16,
    vips: u16,
    views: u16,
    public_sites: Vec<SiteName>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "lowercase")]
enum SiteName {
    East,
    West,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pair {
    pub(super) id: String,
    base: Base,
    inject: Fault,
    pub(super) attempts: Vec<Action>,
    pub(super) result: Outcome,
    #[serde(deserialize_with = "Option::deserialize")]
    pub(super) stop: Option<Stop>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Base {
    Empty,
    Installed,
    Current,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
enum Fault {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "http.refused")]
    HttpRefused,
    #[serde(rename = "waf.refused")]
    WafRefused,
    #[serde(rename = "waf.accepted")]
    WafAccepted,
    #[serde(rename = "waf.reply_lost")]
    WafReplyLost,
    #[serde(rename = "waf.reply_lost_reopen_applied")]
    WafReplyLostReopenApplied,
    #[serde(rename = "waf.peer_unreadable")]
    WafPeerUnreadable,
    #[serde(rename = "waf.peer_wrong_mode")]
    WafPeerWrongMode,
    #[serde(rename = "waf.owner_missing")]
    WafOwnerMissing,
    #[serde(rename = "waf.preinstalled")]
    WafPreinstalled,
    #[serde(rename = "waf.external")]
    WafExternal,
    #[serde(rename = "waf.approval_missing")]
    WafApprovalMissing,
    #[serde(rename = "shop.refused")]
    ShopRefused,
    #[serde(rename = "shop.peer_unreadable")]
    ShopPeerUnreadable,
    #[serde(rename = "dns.refused")]
    DnsRefused,
    #[serde(rename = "dns.reply_lost")]
    DnsReplyLost,
    #[serde(rename = "dns.reply_lost_reopen_applied")]
    DnsReplyLostReopenApplied,
    #[serde(rename = "waf.double_success")]
    WafDoubleSuccess,
    #[serde(rename = "waf.conflicting_receipts")]
    WafConflictingReceipts,
    #[serde(rename = "waf.publication_unknown")]
    WafPublicationUnknown,
    #[serde(rename = "waf.foreign")]
    WafForeign,
    #[serde(rename = "waf.eager")]
    WafEager,
    #[serde(rename = "shop.changed_generation")]
    ShopChangedGeneration,
    #[serde(rename = "job.lost_proof")]
    JobLostProof,
    #[serde(rename = "job.new_head")]
    JobNewHead,
    #[serde(rename = "waf.recheck_before_shop")]
    WafRecheckBeforeShop,
    #[serde(rename = "waf.incomplete_coverage")]
    WafIncompleteCoverage,
    #[serde(rename = "job.preview")]
    JobPreview,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub(super) enum Outcome {
    Succeeded,
    Failed,
    Waiting,
    NeedsDependency,
    NeedsApproval,
    Blocked,
    Superseded,
    NeedsInputs,
    Preview,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Stop {
    Http,
    Waf,
    Shop,
    Dns,
    Job,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Join {
    id: String,
    group: Group,
    t2: Bits<4>,
    sockets: Bits<2>,
    t1: Bits<2>,
    host_tests: Bits<2>,
    offer: Vec<SiteKey>,
    host_dispatchable: Vec<SiteKey>,
    dns: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Group {
    Common,
    Split,
    Missing,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
enum SiteKey {
    E,
    W,
}

#[derive(Debug)]
struct Bits<const N: usize>([bool; N]);

impl<'de, const N: usize> Deserialize<'de> for Bits<N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let input = String::deserialize(deserializer)?;
        if input.len() != N || !input.bytes().all(|bit| matches!(bit, b'0' | b'1')) {
            return Err(D::Error::custom(format_args!("expected {N} binary digits")));
        }
        let mut bits = [false; N];
        for (out, bit) in bits.iter_mut().zip(input.bytes()) {
            *out = bit == b'1';
        }
        Ok(Self(bits))
    }
}

#[derive(Debug, Error)]
pub(super) enum InvalidVectors {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("unsupported fixture schema or missing synthetic declaration")]
    Header,
    #[error("duplicate fixture identifier {0}")]
    Duplicate(String),
    #[error("invalid shape in {0}")]
    Shape(String),
    #[error("invalid pair trace in {0}")]
    Trace(String),
    #[error("invalid join in {0}")]
    Join(String),
}

impl Vectors {
    pub(super) fn load(input: &str) -> Result<Self, InvalidVectors> {
        let vectors: Self = serde_json::from_str(input)?;
        if vectors.schema != "estate-design-vectors/1" || !vectors.synthetic {
            return Err(InvalidVectors::Header);
        }
        let mut ids = BTreeSet::new();
        for id in vectors
            .shapes
            .iter()
            .map(|case| &case.assignment)
            .chain(vectors.pair.iter().map(|case| &case.id))
            .chain(vectors.joins.iter().map(|case| &case.id))
        {
            if !ids.insert(id) {
                return Err(InvalidVectors::Duplicate(id.clone()));
            }
        }
        for shape in &vectors.shapes {
            shape.validate()?;
        }
        for case in &vectors.pair {
            case.validate()?;
        }
        for join in &vectors.joins {
            join.validate()?;
        }
        Ok(vectors)
    }

    pub(super) fn counts(&self) -> (usize, usize, usize) {
        (self.shapes.len(), self.pair.len(), self.joins.len())
    }
}

impl Shape {
    fn validate(&self) -> Result<(), InvalidVectors> {
        let pinned = |key: &str| {
            key.split_once('@')
                .is_some_and(|(id, revision)| !id.is_empty() && !revision.is_empty())
        };
        let destinations = u32::from(self.edge) + u32::from(self.t2) + u32::from(self.private);
        if ![&self.assignment, &self.workload, &self.estate]
            .into_iter()
            .all(|pin| pinned(pin))
            || self.public_sites.is_empty()
            || !self.public_sites.is_sorted_by(|left, right| left < right)
            || usize::from(self.edge) < self.public_sites.len()
            || self.vips == 0
            || u32::from(self.vips) > destinations
            || self.views == 0
        {
            return Err(InvalidVectors::Shape(self.assignment.clone()));
        }
        Ok(())
    }
}

impl Pair {
    fn validate(&self) -> Result<(), InvalidVectors> {
        use Action::{Dns, Http, Shop, Waf};

        let changed = match self.base {
            Base::Empty => &[Http, Waf, Shop, Dns][..],
            Base::Installed => &[Shop, Dns][..],
            Base::Current => &[][..],
        };
        let completed = matches!(self.result, Outcome::Succeeded | Outcome::Preview);
        let past_stop = self.stop.is_some_and(|stop| {
            let action = match stop {
                Stop::Http => Http,
                Stop::Waf => Waf,
                Stop::Shop => Shop,
                Stop::Dns => Dns,
                Stop::Job => return false,
            };
            self.attempts.last().is_some_and(|last| *last > action)
        });
        if !case_id(&self.id, 'P')
            || !changed.starts_with(&self.attempts)
            || completed != self.stop.is_none()
            || past_stop
            || (self.result == Outcome::Succeeded && self.attempts != changed)
            || ((self.result == Outcome::Preview) != (self.inject == Fault::JobPreview))
            || (self.result == Outcome::Preview && !self.attempts.is_empty())
        {
            return Err(InvalidVectors::Trace(self.id.clone()));
        }
        Ok(())
    }
}

impl Join {
    fn validate(&self) -> Result<(), InvalidVectors> {
        let ordered = |sites: &[SiteKey]| sites.is_sorted_by(|left, right| left < right);
        let contradictory_offer = self.offer.iter().any(|site| {
            let index = usize::from(*site == SiteKey::W);
            self.t1.0[index] || !self.sockets.0[index] || !self.t2.0.iter().any(|bit| *bit)
        });
        if !case_id(&self.id, 'G')
            || !ordered(&self.offer)
            || !ordered(&self.host_dispatchable)
            || contradictory_offer
            || self.host_dispatchable.iter().any(|site| {
                !self.offer.contains(site) || !self.host_tests.0[usize::from(*site == SiteKey::W)]
            })
            || (self.group == Group::Missing && (!self.offer.is_empty() || self.dns))
            || (self.dns && self.t1.0 != [true, true])
        {
            return Err(InvalidVectors::Join(self.id.clone()));
        }
        Ok(())
    }
}

fn case_id(id: &str, prefix: char) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|digits| digits.len() == 2 && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub(super) enum Action {
    Http,
    Waf,
    Shop,
    Dns,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Call {
    Submit(Action),
    NativeWrite { unit: Action, object: &'static str },
    Allocate { slot: &'static str },
    PeerRead { member: &'static str },
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct TraceMismatch {
    pub(super) index: usize,
    pub(super) expected: Option<Call>,
    pub(super) actual: Option<Call>,
}

#[derive(Default)]
pub(super) struct Recorder(Vec<Call>);

impl Recorder {
    pub(super) fn record(&mut self, call: Call) {
        self.0.push(call);
    }

    pub(super) fn count(&self, mut predicate: impl FnMut(Call) -> bool) -> usize {
        self.0.iter().filter(|&&call| predicate(call)).count()
    }

    pub(super) fn verify(&self, expected: &[Call]) -> Result<(), TraceMismatch> {
        for index in 0..self.0.len().max(expected.len()) {
            let actual = self.0.get(index).copied();
            let expected = expected.get(index).copied();
            if actual != expected {
                return Err(TraceMismatch {
                    index,
                    expected,
                    actual,
                });
            }
        }
        Ok(())
    }
}
