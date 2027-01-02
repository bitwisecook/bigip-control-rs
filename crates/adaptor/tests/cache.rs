// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Caches in front of, behind and beside the drivers of one device.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use bigip_adaptor::appliance::Writes;
use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::ordered::{self, Ordered};
use bigip_adaptor::port::{ChangeSet, Guarantee, Outcome, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::{
    Appliance, Batch, Bound, CacheOptions, Cached, Changes, DeviceIdentity, Joined, Native, Reach,
    Read, ReadPlan, Source, View,
};
use bigip_call::clock::Instant;
use bigip_call::clock::Moment;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::{Input, Kind, ObjectRef};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::json;

const POOL: &str = "ltm/pool";

/// A device with pools, which counts the reads.
struct Device {
    name: &'static str,
    pools: Mutex<BTreeMap<String, String>>,
    reads: Mutex<Vec<String>>,
    /// Called during each read, after the answer is made.
    during: Mutex<Option<Box<dyn FnMut() + Send>>>,
    outcome: Mutex<Option<Outcome>>,
    /// Fields that this driver does not give.
    missing: Vec<&'static str>,
}

struct Nothing;

impl Recorder for Nothing {
    fn receipt(&self, _: &str, _: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

impl Device {
    fn new(name: &'static str, pools: usize) -> Arc<Self> {
        Self::without(name, pools, vec![])
    }

    fn without(name: &'static str, pools: usize, missing: Vec<&'static str>) -> Arc<Self> {
        let pools = (0..pools).map(|n| (format!("/P/p{n:02}"), "first".into()));
        Arc::new(Self {
            name,
            pools: Mutex::new(pools.collect()),
            reads: Mutex::default(),
            during: Mutex::default(),
            outcome: Mutex::default(),
            missing,
        })
    }

    fn set(&self, pool: &str, description: &str) {
        let mut pools = self.pools.lock().unwrap();
        pools.insert(pool.into(), description.into());
    }

    /// The reads since the last call.
    fn reads(&self) -> Vec<String> {
        std::mem::take(&mut *self.reads.lock().unwrap())
    }

    fn asked(&self, what: impl Into<String>) {
        self.reads.lock().unwrap().push(what.into());
        if let Some(during) = &mut *self.during.lock().unwrap() {
            during();
        }
    }
}

impl Source for Device {
    fn identity(&self, _: &Call) -> Result<DeviceIdentity, Problem> {
        self.asked("identity");
        Ok(DeviceIdentity {
            version: "21.1.0.4".into(),
            build: "0.0.3".into(),
        })
    }

    fn settled(&self) -> bool {
        true
    }

    fn names(&self, _: &Call, kind: &Kind) -> Result<Option<Vec<ObjectRef>>, Problem> {
        let pools = self.pools.lock().unwrap().clone();
        self.asked("names");
        let names = pools.keys().map(|name| ObjectRef::new(kind.clone(), name));
        Ok(Some(names.collect()))
    }

    fn read(&self, _: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let pools = self.pools.lock().unwrap().clone();
        self.asked(if plan.kinds.is_empty() {
            format!("{} by name", plan.names.len())
        } else {
            "all".into()
        });
        let monitor = |kind: &Kind| kind.as_str().starts_with("ltm monitor");
        if plan.kinds.iter().any(monitor) {
            return Err(Problem::new(Class::Denied, "test.denied", "no right to it")
                .delivered(Delivery::Answered));
        }
        let wanted: BTreeSet<_> = plan.names.iter().filter_map(|k| k.name.clone()).collect();
        let native = |(name, description): (&String, &String)| {
            let mut input = Input::new(POOL, name);
            let mut give = |field: &str, value: &str| {
                if self.missing.contains(&field) {
                    input.not_given.insert(field.into());
                } else {
                    input.words.insert(field.into(), value.into());
                }
            };
            give("description", description);
            give("load-balancing-mode", "round-robin");
            Native {
                input,
                revision: None,
            }
        };
        let given = |name: &str| !plan.kinds.is_empty() || wanted.contains(name);
        let inputs = pools.iter().filter(|(name, _)| given(name)).map(native);
        let absent = plan.names.iter().filter(|key| {
            let name = key.name.as_deref().unwrap_or_default();
            !pools.contains_key(name)
        });
        Ok(Batch {
            inputs: inputs.collect(),
            absent: absent.cloned().collect(),
            epochs: BTreeMap::new(),
            source: self.name.into(),
            complete: true,
            supplied: true,
            reach: Reach::Kinds,
            activations: BTreeMap::new(),
            joined: Joined::default(),
        })
    }
}

impl Transactions for Device {
    fn units(&self, _: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        Ok(vec![])
    }

    fn submit(&self, _: &Call, _: &Unit, _: &str, _: &str, _: &dyn Recorder) -> Outcome {
        self.set("/P/p00", "written");
        self.outcome.lock().unwrap().clone().unwrap()
    }

    fn resolve(&self, _: &Call, _: &Unit, _: &str, _: &str, _: Option<&Receipt>) -> Outcome {
        self.outcome.lock().unwrap().clone().unwrap()
    }

    fn revoke(&self, _: &Call, _: &Unit, _: Option<&Receipt>) -> Result<(), Problem> {
        Ok(())
    }

    fn release(&self, _: &Call, _: &Unit) -> Result<(), Problem> {
        Ok(())
    }
}

/// A clock that only the test moves, in seconds.
#[derive(Clone)]
struct Clock(Instant, Arc<AtomicU64>, Arc<AtomicU64>);

impl Clock {
    fn new() -> Self {
        Self(
            Instant::now(),
            Arc::default(),
            Arc::new(AtomicU64::new(1000)),
        )
    }

    fn pass(&self, seconds: u64) {
        self.1.fetch_add(seconds, Ordering::SeqCst);
        self.2.fetch_add(seconds, Ordering::SeqCst);
    }

    fn options(&self, seconds: u64) -> CacheOptions {
        let clock = self.clone();
        CacheOptions::new(Duration::from_secs(seconds)).clock(move || Moment {
            steady: clock.0 + Duration::from_secs(clock.1.load(Ordering::SeqCst)),
            wall: Duration::from_secs(clock.2.load(Ordering::SeqCst)),
        })
    }
}

fn minutes(count: u64) -> CacheOptions {
    CacheOptions::new(Duration::from_secs(count * 60))
}

/// A call that takes any answer that the caches permit.
fn kept() -> Call {
    Call::new().accept_kept(Duration::MAX)
}

fn pool(name: &str) -> ObjectRef {
    ObjectRef::new(POOL, name)
}

fn load(call: &Call, source: &Arc<dyn Source>, read: &Read) -> View {
    let bound = Bound::Codec(Arc::clone(source));
    let view = match call.accepts_kept() {
        Some(age) => bigip_adaptor::load_kept(call, "east-a", &bound, read, age),
        None => bigip_adaptor::load(call, "east-a", &bound, read),
    };
    view.unwrap()
}

fn description(view: &View, name: &str) -> String {
    let pool = view.observation(&pool(name)).unwrap();
    format!("{:?}", pool.field("description").value().unwrap())
}

fn cached(source: Arc<dyn Source>, options: CacheOptions, changes: &Changes) -> Arc<dyn Source> {
    Arc::new(Cached::new(source, options, changes))
}

fn list<const N: usize>(drivers: [(&str, Arc<dyn Source>, &Arc<Device>); N]) -> Arc<dyn Source> {
    let drivers = drivers.map(|(name, source, device)| ordered::Driver {
        name: name.into(),
        source,
        transactions: Arc::clone(device) as Arc<dyn Transactions>,
    });
    Arc::new(Ordered::new(drivers.into()).unwrap())
}

fn unit() -> Unit {
    Unit {
        key: pool("/P/p00"),
        route: "route:test:1".into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: None,
        baseline_digest: String::new(),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![],
        footprint: vec![],
        expect: vec![],
        needs: vec![],
        operations: vec![],
    }
}

fn unavailable() -> Problem {
    let mut problem = Problem::new(Class::Unavailable, "test.lost", "no reply");
    problem.delivery = Delivery::MaybeDelivered;
    problem
}

#[test]
fn only_a_call_that_accepts_kept_answers_gets_them() {
    let device = Device::new("rest", 3);
    let source = cached(device.clone(), minutes(5), &Changes::default());
    let all = Read::kind(POOL);
    let first = load(&kept(), &source, &all);
    let after = Some(bigip_call::clock::wall_time());
    device.set("/P/p00", "second");
    assert_eq!(device.reads(), ["all"]);
    let again = load(&kept(), &source, &all);
    assert_eq!(description(&again, "/P/p00"), description(&first, "/P/p00"));
    assert!(
        again.read_at() < after,
        "the time of the read, not of the load"
    );
    // One object and the names come from the list. Only a read by name proves
    // that an object is not there.
    let keys = Read::keys([pool("/P/p01"), pool("/P/none")]);
    load(&kept(), &source, &keys);
    assert_eq!(device.reads(), ["1 by name"]);
    let some = load(&kept(), &source, &keys);
    assert!(some.get(&pool("/P/p01")).is_some());
    assert!(some.get(&pool("/P/none")).is_none() && some.observation(&pool("/P/none")).is_some());
    let names = source.names(&kept(), &Kind::new(POOL)).unwrap().unwrap();
    assert_eq!(names.len(), 3);
    assert_eq!(device.reads(), [""; 0]);

    let fresh = load(&Call::new(), &source, &all);
    assert!(description(&fresh, "/P/p00").contains("second"));
    assert!(fresh.read_at() > first.read_at());
    assert_eq!(device.reads(), ["all"]);
    let old = load(&kept(), &source, &all);
    assert!(description(&old, "/P/p00").contains("first"));

    // With an age of zero the device answers, and the cache keeps that.
    let now = Call::new().accept_kept(Duration::ZERO);
    load(&now, &source, &all);
    assert_eq!(device.reads(), ["all"]);
    let new = load(&kept(), &source, &all);
    assert!(description(&new, "/P/p00").contains("second"));
    assert_eq!(device.reads(), [""; 0]);
}

#[test]
fn two_caches_never_add_their_ages() {
    let (device, clock, changes) = (Device::new("rest", 1), Clock::new(), Changes::default());
    let behind = cached(device.clone(), clock.options(60), &changes);
    let front = cached(behind.clone(), clock.options(60), &changes);
    let all = Read::kind(POOL);
    load(&kept(), &behind, &all);
    clock.pass(50);
    let view = load(&kept(), &front, &all);
    let read_at = view.read_at().unwrap();
    assert_eq!(
        read_at.duration_since(std::time::UNIX_EPOCH).unwrap(),
        Duration::from_secs(1000)
    );
    assert_eq!(device.reads(), ["all"]);
    clock.pass(9);
    load(&kept(), &front, &all);
    assert_eq!(device.reads(), [""; 0]);
    clock.pass(1);
    load(&kept(), &front, &all);
    assert_eq!(device.reads(), ["all"]);

    // The caller can want a newer answer than the caches permit.
    clock.pass(20);
    let recent = Call::new().accept_kept(Duration::from_secs(10));
    load(&recent, &front, &all);
    assert_eq!(device.reads(), ["all"]);
    // The host slept, or somebody set its clock back.
    clock.2.fetch_add(60, Ordering::SeqCst);
    load(&kept(), &front, &all);
    assert_eq!(device.reads(), ["all"]);
    clock.2.fetch_sub(500, Ordering::SeqCst);
    load(&kept(), &front, &all);
    assert_eq!(device.reads(), ["all"]);
}

#[test]
fn each_order_of_caches_and_lists_gives_the_view_of_the_list() {
    let changes = Changes::default();
    let drivers = || {
        (
            Device::without("rest", 3, vec!["load-balancing-mode"]),
            Device::new("tmsh", 3),
        )
    };
    let cache = |source| cached(source, minutes(5), &changes);
    let plain =
        |a: &Arc<Device>, b: &Arc<Device>| list([("rest", a.clone(), a), ("tmsh", b.clone(), b)]);
    let (a, b) = drivers();
    let want = load(&Call::new(), &plain(&a, &b), &Read::kind(POOL));
    let mode = want.observation(&pool("/P/p01")).unwrap();
    assert_eq!(&*mode.source_of("load-balancing-mode").source, "tmsh");

    let trees = [
        ("in front", {
            let (a, b) = drivers();
            (cache(plain(&a, &b)), a, b)
        }),
        ("behind each", {
            let (a, b) = drivers();
            let members = [
                ("rest", cache(a.clone()), &a),
                ("tmsh", cache(b.clone()), &b),
            ];
            (list(members), a, b)
        }),
        ("in front and behind", {
            let (a, b) = drivers();
            let members = [
                ("rest", cache(a.clone()), &a),
                ("tmsh", cache(b.clone()), &b),
            ];
            (cache(cache(list(members))), a, b)
        }),
        ("a list in a list", {
            let (a, b) = drivers();
            let inner = cache(plain(&a, &b));
            (cache(list([("both", inner, &a)])), a, b)
        }),
    ];
    for (name, (source, a, b)) in trees {
        for read in [Read::kind(POOL), Read::key(pool("/P/p01"))] {
            for round in 0..2 {
                let view = load(&kept(), &source, &read);
                for (key, got) in view.observations() {
                    assert_eq!(got, want.observation(key).unwrap(), "{name} {round}");
                }
                assert!(view.observation(&pool("/P/p01")).is_some(), "{name}");
                let asked = [a.reads(), b.reads()].concat().len();
                assert!(round == 0 || asked == 0, "{name}: {asked}");
            }
        }
    }
}

#[test]
fn a_write_through_one_driver_empties_every_cache_of_the_device() {
    let changes = Changes::default();
    let (rest, tmsh) = (Device::new("rest", 2), Device::new("tmsh", 2));
    let behind = cached(rest.clone(), minutes(5), &changes);
    let beside = cached(tmsh.clone(), minutes(5), &changes);
    let both = list([
        ("rest", behind.clone(), &rest),
        ("tmsh", beside.clone(), &tmsh),
    ]);
    let front = cached(both, minutes(5), &changes);
    let peer = cached(rest.clone(), minutes(5), &changes.peer());
    let writes = changes.watch(Writes {
        transactions: rest.clone(),
        source: rest.clone(),
    });
    let (call, all) = (Call::new(), Read::kind(POOL));
    let fill = || {
        for source in [&front, &behind, &beside, &peer] {
            load(&kept(), source, &all);
        }
        [rest.reads().len(), tmsh.reads().len()]
    };
    let submit = |attempt: &str| {
        writes
            .transactions
            .submit(&call, &unit(), "run", attempt, &Nothing)
    };
    assert_eq!(fill(), [2, 1]);
    assert_eq!(fill(), [0, 0]);

    let refused = Outcome::Refused {
        step: None,
        problem: unavailable(),
    };
    *rest.outcome.lock().unwrap() = Some(refused.clone());
    submit("one");
    assert_eq!(fill(), [2, 1], "also after a refusal");
    assert_eq!(fill(), [0, 0]);

    // In doubt: the change can still come, so nothing is kept.
    *rest.outcome.lock().unwrap() = Some(Outcome::InDoubt {
        receipt: None,
        next_check: bigip_call::clock::wall_time(),
        cause: unavailable(),
    });
    submit("two");
    assert_eq!(fill(), [3, 1], "the peer keeps its answer");
    assert_eq!(fill(), [2, 1]);
    assert_eq!(changes.running(), 1);
    writes
        .transactions
        .resolve(&call, &unit(), "run", "two", None);
    assert_eq!(fill(), [3, 1], "still in doubt");
    *rest.outcome.lock().unwrap() = Some(refused);
    writes
        .transactions
        .resolve(&call, &unit(), "run", "two", None);
    assert_eq!(fill(), [2, 1]);
    assert_eq!(fill(), [0, 0]);

    // A write of another path, such as a file or a ConfigSync push.
    changes.begin("push");
    assert_eq!(fill(), [3, 1]);
    assert_eq!(fill(), [2, 1]);
    changes.end("push");
    assert_eq!(fill(), [2, 1]);
    assert_eq!(fill(), [0, 0]);
}

#[test]
fn an_answer_that_a_write_overtook_is_not_kept() {
    let (device, changes) = (Device::new("rest", 1), Changes::default());
    let source = cached(device.clone(), minutes(5), &changes);
    let write = changes.clone();
    *device.during.lock().unwrap() = Some(Box::new(move || {
        write.begin("w");
        write.end("w");
    }));
    for read in [Read::kind(POOL), Read::key(pool("/P/p00"))] {
        load(&kept(), &source, &read);
        load(&kept(), &source, &read);
        assert_eq!(device.reads().len(), 2);
    }
    source.names(&kept(), &Kind::new(POOL)).unwrap();
    source.names(&kept(), &Kind::new(POOL)).unwrap();
    assert_eq!(device.reads().len(), 2);
}

#[test]
fn a_kind_that_the_device_refuses_is_not_kept_as_empty() {
    let device = Device::new("rest", 2);
    let source = cached(device.clone(), minutes(5), &Changes::default());
    let mut read = Read::kind(POOL).partial();
    read.follow = vec!["monitor".into()];
    let first = load(&kept(), &source, &read);
    assert!(!first.refused().is_empty());
    device.reads();
    let again = load(&kept(), &source, &read);
    assert_eq!(again.refused(), first.refused());
    assert_eq!(again.observations().len(), 2);
    // The refused kind two times, first with the others and then alone. The
    // pools come from the cache.
    assert_eq!(device.reads(), ["all", "0 by name", "all"]);
}

#[test]
fn many_threads_make_one_read() {
    let device = Device::new("rest", 5);
    *device.during.lock().unwrap() = Some(Box::new(|| {
        bigip_call::clock::sleep(Duration::from_millis(50)).unwrap();
    }));
    let source = cached(device.clone(), minutes(5), &Changes::default());
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                load(&kept(), &source, &Read::kind(POOL));
            });
        }
    });
    assert_eq!(device.reads(), ["all"]);
}

#[test]
fn a_thread_that_waits_obeys_its_deadline() {
    let device = Device::new("rest", 1);
    let (entered, enter) = std::sync::mpsc::channel();
    let (leave, left) = std::sync::mpsc::channel::<()>();
    *device.during.lock().unwrap() = Some(Box::new(move || {
        entered.send(()).unwrap();
        left.recv().unwrap();
    }));
    let source = cached(device.clone(), minutes(5), &Changes::default());
    std::thread::scope(|scope| {
        scope.spawn(|| load(&kept(), &source, &Read::kind(POOL)));
        enter.recv().unwrap();
        let short = Call::within(Duration::from_millis(30));
        let bound = Bound::Codec(source.clone());
        let late =
            bigip_adaptor::load_kept(&short, "east-a", &bound, &Read::kind(POOL), Duration::MAX);
        leave.send(()).unwrap();
        assert_eq!(late.unwrap_err().class, Class::Deadline);
    });
    assert_eq!(device.reads(), ["all"]);
}

#[test]
fn many_missing_objects_become_one_read_of_the_kind() {
    let device = Device::new("rest", 40);
    let source = cached(device.clone(), minutes(5), &Changes::default());
    source.names(&kept(), &Kind::new(POOL)).unwrap();
    let keys =
        |from: usize, to: usize| Read::keys((from..to).map(|n| pool(&format!("/P/p{n:02}"))));
    load(&kept(), &source, &keys(0, 3));
    load(&kept(), &source, &keys(0, 5));
    assert_eq!(device.reads(), ["names", "3 by name", "2 by name"]);
    let view = load(&kept(), &source, &keys(0, 20));
    assert_eq!(view.observations().len(), 20);
    assert_eq!(device.reads(), ["all"]);
}

#[test]
fn the_memory_has_a_limit_and_clear_empties_one_cache() {
    let device = Device::new("rest", 30);
    let options = minutes(5).max_bytes(4000);
    let cache = Cached::new(device.clone(), options, &Changes::default());
    let source: Arc<dyn Source> = Arc::new(cache.clone());
    load(&kept(), &source, &Read::kind(POOL));
    assert_eq!(cache.status().entries, 0, "larger than the limit");
    for n in 0..10 {
        load(&kept(), &source, &Read::key(pool(&format!("/P/p{n:02}"))));
        assert!(cache.status().bytes <= 4000);
    }
    let held = cache.status().entries;
    assert!((1..10).contains(&held), "{held}");
    device.reads();
    load(&kept(), &source, &Read::key(pool("/P/p09")));
    assert_eq!(device.reads(), [""; 0], "the newest stays");
    cache.clear();
    assert_eq!(cache.status().entries, 0);
    assert_eq!(cache.status().bytes, 0);
}

#[test]
fn a_key_and_the_identity_are_never_kept() {
    let device = Device::new("rest", 1);
    let source = cached(device.clone(), minutes(5), &Changes::default());
    for _ in 0..2 {
        source.identity(&kept()).unwrap();
        let plan = ReadPlan {
            kinds: BTreeSet::from([Kind::new("sys/crypto/key")]),
            ..ReadPlan::default()
        };
        source.read(&kept(), &plan).unwrap();
        let last = ReadPlan {
            names: vec![pool("/P/p00")],
            last: true,
            ..ReadPlan::default()
        };
        source.read(&kept(), &last).unwrap();
    }
    assert_eq!(device.reads().len(), 6);
}

/// Three pools over REST, with two on each page.
#[derive(Clone, Default)]
struct Names(Arc<Mutex<Vec<String>>>);

impl HttpExchange for Names {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.0.lock().unwrap().push(request.path.clone());
        let skip = request
            .path
            .rsplit_once("skip=")
            .unwrap()
            .1
            .parse()
            .unwrap();
        let items = ["/P/c", "/P/a", "/P/b"].map(|name| json!({"fullPath": name}));
        let page: Vec<_> = items.into_iter().skip(skip).take(2).collect();
        let body = json!({"kind": "tm:ltm:pool:poolcollectionstate",
            "totalItems": 3, "items": page});
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

#[test]
fn rest_reads_only_the_names_and_the_appliance_sorts_them() {
    let carrier = Names::default();
    let rest = Arc::new(RestCodec::new(carrier.clone()));
    let source = cached(rest, minutes(5), &Changes::default());
    let appliance = Appliance::new("east-a", Bound::Codec(source), None);
    for _ in 0..2 {
        let names = appliance
            .names_kept(&Call::new(), &Kind::new(POOL), Duration::MAX)
            .unwrap();
        assert_eq!(names, ["/P/a", "/P/b", "/P/c"].map(pool));
    }
    let paths = carrier.0.lock().unwrap();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(paths[0].starts_with("/mgmt/tm/ltm/pool?%24select=fullPath&"));
}
