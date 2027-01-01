// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_orchestrator::estate::recovery::{
    Action, Blocker, Confirmed, Decision, Drain, Effect, Proof, decide,
};

use super::{BTreeMap, BTreeSet, FixturePack, Graph, Time, digest, fixture, placement};

struct Rehearsal {
    graph: Graph,
    effects: BTreeMap<String, Effect>,
    proofs: BTreeMap<String, Proof>,
}

impl Rehearsal {
    fn new() -> Self {
        let graph =
            Graph::compile(&fixture(), &placement("public", "web"), Some(&FixturePack)).unwrap();
        let mut effects = BTreeMap::new();
        let mut proofs = BTreeMap::new();
        for (index, key) in graph.order().iter().enumerate() {
            if key == "waf" {
                effects.insert(key.clone(), Effect::Unchanged);
                continue;
            }
            let after = digest(key);
            let prior_dependencies = BTreeSet::from([digest("old-cert"), digest("old-address")]);
            effects.insert(
                key.clone(),
                Effect::Confirmed(Confirmed {
                    after,
                    before: Some(digest(&format!("old-{index}"))),
                    prior_dependencies: prior_dependencies.clone(),
                    retained_rights: [digest("reserved-current")].into(),
                    cache_seconds: 10,
                    needs_drain: key == "ingress",
                }),
            );
            proofs.insert(
                key.clone(),
                Proof {
                    after,
                    valid_until: Time(100),
                    authorised: true,
                    exact_ownership: true,
                    reverse_consumers_complete: true,
                    external_consumers: 0,
                    prior_usable: prior_dependencies,
                    draining: None,
                },
            );
        }
        Self {
            graph,
            effects,
            proofs,
        }
    }

    fn next(&self, now: u64) -> Decision {
        decide(
            &self.graph,
            digest("original-publish-failure"),
            &self.effects,
            &self.proofs,
            &[digest("previous-address-reservation")].into(),
            Time(now),
        )
        .unwrap()
    }
}

#[test]
fn recovery_retains_previous_bindings_until_dns_and_cached_connections_settle() {
    let mut trace = Rehearsal::new();
    let original = trace.next(20);
    assert!(matches!(original.action, Action::Inverse { unit, .. } if unit == "dns"));
    assert!(
        original
            .retained_rights
            .contains(&digest("previous-address-reservation"))
    );
    trace.effects.insert(
        "dns".into(),
        Effect::InverseOutstanding {
            attempt: digest("original-inverse-dns"),
        },
    );
    let lost = trace.next(21);
    assert_eq!(
        lost.action,
        Action::Inspect {
            unit: "dns".into(),
            attempt: digest("original-inverse-dns")
        }
    );
    assert_eq!(lost.original_failure, original.original_failure);
    trace.effects.insert(
        "dns".into(),
        Effect::Inverted {
            proof: digest("dns-restored"),
            at: Time(22),
        },
    );
    assert_eq!(
        trace.next(28).action,
        Action::WaitDrain {
            unit: "ingress".into(),
            until: Time(32)
        }
    );
    assert!(
        matches!(trace.next(32).action, Action::EstablishDrain { unit, .. } if unit == "ingress")
    );
    trace.proofs.get_mut("ingress").unwrap().draining = Some(Drain {
        withdrawal: digest("old-vip-drain"),
        withdrawn_at: Time(32),
        last_seen: Time(42),
        valid_until: Time(60),
        next_observation: Time(46),
        new_connections_blocked: true,
        remaining: 1,
    });
    assert_eq!(
        trace.next(42).action,
        Action::WaitDrain {
            unit: "ingress".into(),
            until: Time(46)
        }
    );
    let drain = trace
        .proofs
        .get_mut("ingress")
        .unwrap()
        .draining
        .as_mut()
        .unwrap();
    drain.remaining = 0;
    drain.last_seen = Time(46);
    assert!(matches!(trace.next(46).action, Action::Inverse { unit, .. } if unit == "ingress"));
    trace.effects.insert(
        "ingress".into(),
        Effect::Inverted {
            proof: digest("ingress-restored"),
            at: Time(46),
        },
    );
    assert!(matches!(trace.next(47).action, Action::Inverse { unit, .. } if unit == "web"));
}

#[test]
fn revoked_rollback_material_or_failed_dns_recovery_protects_the_reverse_set() {
    let mut trace = Rehearsal::new();
    let initial = trace.next(12);
    trace
        .proofs
        .get_mut("dns")
        .unwrap()
        .prior_usable
        .remove(&digest("old-cert"));
    let revoked = trace.next(12);
    assert_eq!(
        revoked.action,
        Action::Held {
            unit: "dns".into(),
            reason: Blocker::PriorBinding
        }
    );
    assert_eq!(revoked.protected_objects, initial.protected_objects);
    trace.effects.insert(
        "dns".into(),
        Effect::InverseFailed {
            proof: digest("authoritative-writer-denied"),
        },
    );
    let failed = trace.next(12);
    assert_eq!(
        failed.action,
        Action::Held {
            unit: "dns".into(),
            reason: Blocker::InverseFailed
        }
    );
    assert_eq!(failed.protected_objects, initial.protected_objects);
    assert_eq!(failed.retained_rights, initial.retained_rights);
}
