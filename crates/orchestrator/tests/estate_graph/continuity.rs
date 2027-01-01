// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A host-only continuity harness using one conditional ledger across drivers.

use std::sync::{Arc, Barrier, Mutex};

use super::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Decision {
    Reserved,
    Stale,
    Hold,
}

#[derive(Clone, Debug)]
struct Charge {
    service: &'static str,
    paths: BTreeSet<&'static str>,
    start_by: u64,
    possible_effect: bool,
}

#[derive(Clone, Debug)]
struct Service {
    version: u64,
    verified: BTreeSet<&'static str>,
    floor: usize,
}

#[derive(Clone, Debug, Default)]
struct Ledger {
    services: BTreeMap<&'static str, Service>,
    pending: BTreeMap<&'static str, Charge>,
}

impl Ledger {
    fn reserve(&mut self, version: u64, id: &'static str, charge: Charge) -> Decision {
        let service = &self.services[charge.service];
        if version != service.version || self.pending.contains_key(id) {
            return Decision::Stale;
        }
        let loss: BTreeSet<_> = self
            .pending
            .values()
            .filter(|item| item.service == charge.service)
            .flat_map(|item| item.paths.iter())
            .chain(&charge.paths)
            .copied()
            .collect();
        if service.verified.difference(&loss).count() < service.floor {
            return Decision::Hold;
        }
        self.services.get_mut(charge.service).unwrap().version += 1;
        self.pending.insert(id, charge);
        Decision::Reserved
    }

    fn reclaim(&mut self, id: &str, now: u64, no_possible_send: bool) -> bool {
        let charge = &self.pending[id];
        if charge.possible_effect || !no_possible_send || charge.start_by > now {
            return false;
        }
        self.services.get_mut(charge.service).unwrap().version += 1;
        self.pending.remove(id);
        true
    }

    fn settle_loss(&mut self, id: &str, proved: &BTreeSet<&str>) -> bool {
        let charge = &self.pending[id];
        if !charge.paths.iter().all(|path| proved.contains(path)) {
            return false;
        }
        let service = self.services.get_mut(charge.service).unwrap();
        service.verified.retain(|path| !charge.paths.contains(path));
        service.version += 1;
        self.pending.remove(id);
        true
    }
}

fn disruption(service: &'static str, path: &'static str) -> Charge {
    Charge {
        service,
        paths: [path].into(),
        start_by: 10,
        possible_effect: false,
    }
}

#[test]
fn different_native_footprints_race_on_the_same_host_capacity_key() {
    let ledger = Arc::new(Mutex::new(Ledger {
        services: BTreeMap::from([
            (
                "east",
                Service {
                    version: 40,
                    verified: ["A", "B", "C"].into(),
                    floor: 2,
                },
            ),
            (
                "west",
                Service {
                    version: 19,
                    verified: ["D", "E"].into(),
                    floor: 1,
                },
            ),
        ]),
        ..Ledger::default()
    }));
    let contenders = [
        ("maintenance", "A"),
        ("membership", "B"),
        ("certificate", "C"),
    ];
    // All three distinct physical effects can qualify in isolation.
    for (id, path) in contenders {
        assert_eq!(
            ledger
                .lock()
                .unwrap()
                .clone()
                .reserve(40, id, disruption("east", path)),
            Decision::Reserved
        );
    }
    let start = Barrier::new(3);
    let results = std::thread::scope(|scope| {
        let children = contenders.map(|(id, path)| {
            let ledger = Arc::clone(&ledger);
            let start = &start;
            scope.spawn(move || {
                start.wait();
                (
                    id,
                    path,
                    ledger
                        .lock()
                        .unwrap()
                        .reserve(40, id, disruption("east", path)),
                )
            })
        });
        children.map(|child| child.join().unwrap())
    });
    let mut ledger = ledger.lock().unwrap();
    let &(winner, impaired, _) = results
        .iter()
        .find(|(_, _, decision)| *decision == Decision::Reserved)
        .unwrap();
    assert_eq!(
        results
            .iter()
            .filter(|(_, _, decision)| *decision == Decision::Reserved)
            .count(),
        1
    );
    ledger.pending.get_mut(winner).unwrap().possible_effect = true;
    assert!(!ledger.reclaim(winner, 100, true));
    for (id, path, decision) in results {
        if id == winner {
            continue;
        }
        assert_eq!(decision, Decision::Stale);
        assert_eq!(
            ledger.reserve(41, id, disruption("east", path)),
            Decision::Hold
        );
    }
    assert_eq!(
        ledger.reserve(19, "west-drain", disruption("west", "D")),
        Decision::Reserved
    );
    assert!(!ledger.settle_loss(winner, &BTreeSet::new()));
    assert!(ledger.settle_loss(winner, &[impaired].into()));
    let east = &ledger.services["east"];
    assert_eq!(east.verified.len(), 2);
    assert_eq!(east.version, 42);
}

/// Submitted solver witnesses are checked against edge capacities and the
/// available routes. Credits are charged once for each physical resource.
#[derive(Clone, Debug)]
struct Path {
    edges: BTreeSet<&'static str>,
    source: &'static str,
    served: bool,
}

fn feasible(
    paths: &BTreeMap<&str, Path>,
    capacity: &BTreeMap<&str, u64>,
    allocations: &BTreeMap<&str, u64>,
    demand: u64,
) -> bool {
    let mut used = BTreeMap::new();
    let mut total = 0u64;
    for (name, charge) in allocations {
        let Some(path) = paths.get(name).filter(|path| path.served) else {
            return false;
        };
        let Some(updated) = total.checked_add(*charge) else {
            return false;
        };
        total = updated;
        for edge in &path.edges {
            let consumed: &mut u64 = used.entry(*edge).or_default();
            let Some(sum) = consumed.checked_add(*charge) else {
                return false;
            };
            if capacity.get(edge).is_none_or(|limit| sum > *limit) {
                return false;
            }
            *consumed = sum;
        }
    }
    total == demand
}

#[test]
fn losing_the_preferred_t3_charges_the_shared_fallback_during_drain() {
    // Old flows on the losing pair have incomplete outcomes. They remain
    // charged, while new connections can use the already verified fallback.
    let mut paths = BTreeMap::from([
        (
            "web-old",
            Path {
                edges: ["amber", "origins"].into(),
                source: "amber-snat",
                served: true,
            },
        ),
        (
            "web-new",
            Path {
                edges: ["blue", "origins"].into(),
                source: "blue-snat",
                served: true,
            },
        ),
        (
            "private",
            Path {
                edges: ["blue", "origins"].into(),
                source: "blue-snat",
                served: true,
            },
        ),
    ]);
    let capacity = BTreeMap::from([("amber", 2000), ("blue", 2000), ("origins", 2600)]);
    assert!(feasible(
        &paths,
        &capacity,
        &[("web-old", 600), ("web-new", 1000), ("private", 600)].into(),
        2200
    ));
    paths.get_mut("web-old").unwrap().served = false;
    assert!(!feasible(
        &paths,
        &capacity,
        &[("web-old", 600), ("web-new", 1000), ("private", 600)].into(),
        2200
    ));
    assert_eq!(paths["web-new"].source, "blue-snat");
    assert!(feasible(
        &paths,
        &capacity,
        &[("web-new", 1000), ("private", 600)].into(),
        1600
    ));
    assert!(!feasible(
        &paths,
        &capacity,
        &[("web-new", 1500), ("private", 600)].into(),
        2100
    ));
}

#[derive(Clone)]
struct TrafficGroup {
    owner: &'static str,
    epoch: u64,
    load: u64,
    converged: bool,
}

fn evacuated(
    member: &str,
    known: &BTreeMap<&str, TrafficGroup>,
    observed: &BTreeMap<&str, TrafficGroup>,
    recipients: &BTreeMap<&str, u64>,
    complete: bool,
    fenced: bool,
    connections: u64,
) -> bool {
    if !complete || !fenced || connections != 0 || known.keys().ne(observed.keys()) {
        return false;
    }
    let mut charge = BTreeMap::<_, u64>::new();
    for (key, old) in known {
        let now = &observed[key];
        if !now.converged
            || now.owner == member
            || (old.owner == member && now.epoch <= old.epoch)
            || old.load != now.load
        {
            return false;
        }
        let used = charge.entry(now.owner).or_default();
        let Some(sum) = used.checked_add(now.load) else {
            return false;
        };
        if recipients.get(now.owner).is_none_or(|limit| sum > *limit) {
            return false;
        }
        *used = sum;
    }
    true
}

#[test]
fn active_active_evacuation_requires_all_groups_and_current_recipient_evidence() {
    let group = |owner, epoch, load| TrafficGroup {
        owner,
        epoch,
        load,
        converged: true,
    };
    let baseline = BTreeMap::from([
        ("public", group("a", 7, 80)),
        ("unrelated-private", group("a", 8, 70)),
        ("another", group("b", 9, 60)),
    ]);
    let mut moved = BTreeMap::from([
        ("public", group("b", 8, 80)),
        ("unrelated-private", group("c", 9, 70)),
        ("another", group("b", 9, 60)),
    ]);
    let cap = BTreeMap::from([("b", 150), ("c", 80)]);
    assert!(evacuated("a", &baseline, &moved, &cap, true, true, 0));
    assert!(!evacuated("a", &baseline, &moved, &cap, false, true, 0));
    assert!(!evacuated("a", &baseline, &moved, &cap, true, false, 0));
    assert!(!evacuated("a", &baseline, &moved, &cap, true, true, 1));
    moved.insert("unrelated-private", group("b", 9, 70));
    assert!(!evacuated("a", &baseline, &moved, &cap, true, true, 0));
    moved.insert("unrelated-private", group("a", 10, 70));
    assert!(!evacuated("a", &baseline, &moved, &cap, true, true, 0));
    moved.remove("unrelated-private");
    assert!(!evacuated("a", &baseline, &moved, &cap, true, true, 0));
}
