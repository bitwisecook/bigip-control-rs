// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One application on two sites, and a backend that fails on request. The tests
//! of the journal package also use this file.

use std::collections::{BTreeMap, BTreeSet};

use bigip_model::{
    lifecycle::{Change, CheckedChange, Kind, ObjectId, Observation, WriteResult},
    secret::SecretToken,
};
use bigip_orchestrator::estate::{
    Authority, AuthorityKind, Backend, BackendError, Manifest, Object, PlanStep, ServingPath,
};
use serde_json::json;

pub fn object(authority: &str, kind: Kind, name: &str, requires: &[ObjectId]) -> Object {
    Object {
        id: ObjectId {
            authority: authority.into(),
            partition: "Common".into(),
            kind,
            name: name.into(),
        },
        desired: json!({"value": name}),
        requires: requires.iter().cloned().collect(),
        borrowed: false,
    }
}

pub fn manifest() -> Manifest {
    let authorities = [
        ("east", AuthorityKind::Ltm),
        ("west", AuthorityKind::Ltm),
        ("dns", AuthorityKind::Dns),
    ]
    .into_iter()
    .map(|(name, kind)| {
        let writer = format!("{name}-writer");
        (
            name.into(),
            Authority {
                kind,
                members: BTreeSet::from([writer.clone()]),
                writer,
            },
        )
    })
    .collect();
    let mut objects = Vec::new();
    let mut sites = Vec::new();
    for name in ["west", "east"] {
        let pool = object(name, Kind::Pool, &format!("/Common/{name}-pool"), &[]);
        let listener = object(
            name,
            Kind::Virtual,
            &format!("/Common/{name}-listener"),
            std::slice::from_ref(&pool.id),
        );
        let member = object(
            "dns",
            Kind::DnsServerVirtual,
            &format!("/Common/{name}-member"),
            std::slice::from_ref(&listener.id),
        );
        sites.push(ServingPath {
            name: name.into(),
            listener: listener.id.clone(),
            dns_member: member.id.clone(),
        });
        objects.extend([member, listener, pool]);
    }
    let pool = object(
        "dns",
        Kind::DnsPool,
        "/Common/checkout-pool",
        &sites
            .iter()
            .map(|site| site.dns_member.clone())
            .collect::<Vec<_>>(),
    );
    let mut wide = object(
        "dns",
        Kind::WideIp,
        "/Common/checkout.example.net",
        std::slice::from_ref(&pool.id),
    );
    wide.desired = json!({"record_type":"A"});
    let publication = wide.id.clone();
    objects.extend([wide, pool]);
    Manifest {
        application: "checkout".into(),
        revision: "r1".into(),
        authorities,
        sites,
        publication,
        objects,
    }
}

pub fn absent(revision: impl Into<String>) -> Observation {
    Observation::VersionedAbsent {
        revision: revision.into(),
    }
}

#[derive(Default)]
pub struct Fixture {
    pub values: BTreeMap<ObjectId, Observation>,
    pub writes: Vec<(ObjectId, bool)>,
    pub fail: Option<ObjectId>,
    pub denied: Option<ObjectId>,
    pub fail_after_apply: bool,
    pub unavailable: Option<ObjectId>,
    pub fail_drain: bool,
    pub fail_at_barrier: Option<ObjectId>,
    pub verified: BTreeSet<ObjectId>,
    pub committed_fences: BTreeSet<String>,
    /// The map from names to secrets that the user maintains in this agent.
    pub secrets: BTreeSet<SecretToken>,
}

impl Backend for Fixture {
    fn observe(&mut self, _: &Authority, object: &ObjectId) -> Result<Observation, BackendError> {
        if self.unavailable.as_ref() == Some(object) {
            return Err("writer disconnected".into());
        }
        Ok(self
            .values
            .get(object)
            .cloned()
            .unwrap_or_else(|| absent("0")))
    }

    fn qualify(&mut self, _: &Authority, change: CheckedChange<'_>) -> Result<(), BackendError> {
        if self.denied.as_ref() == Some(change.object) {
            return Err("principal cannot perform the forward operation or its inverse".into());
        }
        Ok(())
    }

    fn check_secret(
        &mut self,
        _: &Authority,
        change: CheckedChange<'_>,
        field: &str,
        token: &SecretToken,
    ) -> Result<(), BackendError> {
        assert_eq!((change.owner, field), ("checkout", "/password"));
        if self.secrets.contains(token) {
            Ok(())
        } else {
            Err(format!("the agent has no secret for {token}").into())
        }
    }

    fn write(&mut self, authority: &Authority, change: CheckedChange<'_>) -> WriteResult {
        let fence = change.cooperative_fence().unwrap();
        if self.committed_fences.contains(fence.name()) {
            return WriteResult::Refused("duplicate fence".into());
        }
        assert_eq!(
            &self.observe(authority, change.object).unwrap(),
            change.expected
        );
        let mut result = WriteResult::Applied;
        let next = match change.change {
            Change::Ensure(value) => {
                self.writes.push((change.object.clone(), false));
                if self.fail.as_ref() == Some(change.object) {
                    if !self.fail_after_apply {
                        return WriteResult::Refused("write refused".into());
                    }
                    self.unavailable = Some(change.object.clone());
                    result = WriteResult::Uncertain("response lost".into());
                }
                Observation::Present {
                    revision: self.writes.len().to_string(),
                    owner: Some(change.owner.into()),
                    value: value.clone(),
                    restorable: true,
                }
            }
            Change::Restore(before) => {
                self.writes.push((change.object.clone(), true));
                match before {
                    Observation::Present {
                        owner,
                        value,
                        restorable,
                        ..
                    } => Observation::Present {
                        revision: self.writes.len().to_string(),
                        owner: owner.clone(),
                        value: value.clone(),
                        restorable: *restorable,
                    },
                    _ => absent(self.writes.len().to_string()),
                }
            }
            Change::Delete => {
                self.writes.push((change.object.clone(), true));
                absent(self.writes.len().to_string())
            }
        };
        self.committed_fences.insert(fence.name().into());
        self.values.insert(change.object.clone(), next);
        result
    }

    fn verify(&mut self, _: &Authority, step: &PlanStep) -> Result<(), BackendError> {
        let first = self.verified.insert(step.object.id.clone());
        if !first && self.fail_at_barrier.as_ref() == Some(&step.object.id) {
            Err("site lost health before publication".into())
        } else {
            Ok(())
        }
    }

    fn verify_restored(
        &mut self,
        _: &Authority,
        _: &PlanStep,
        _: &Observation,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    fn drained(&mut self, _: &Authority, _: &PlanStep) -> Result<(), BackendError> {
        if self.fail_drain {
            Err("old answers are still cached".into())
        } else {
            Ok(())
        }
    }
}
