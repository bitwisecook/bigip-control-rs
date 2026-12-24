// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A write on a device with a cache. The program gives each step a call that
//! accepts old answers, and each step still asks the device.

use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::Transactions;
use bigip_adaptor::{Appliance, Bound, CacheOptions, Cached, Changes, Source, Writes};
use bigip_call::Call;
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::{Device, Point};

const POOL: &str = "/Payments/checkout";
const WEB1: &str = "/Payments/web1:8443";

fn ratio(value: i64) -> Edit {
    Edit::Set {
        key: pool(POOL),
        path: FieldPath::new(["members", WEB1, "ratio"]),
        value: Value::Integer(value),
    }
}

type Tree = (Appliance, Cached, Changes);

/// An appliance whose writes also read through the cache.
fn appliance<C: Source + Transactions + 'static>(codec: C) -> Tree {
    let (codec, changes) = (Arc::new(codec), Changes::default());
    let options = CacheOptions::new(Duration::from_secs(3600));
    let cache = Cached::new(codec.clone(), options, &changes);
    let writes = changes.watch(Writes {
        transactions: codec,
        source: Arc::new(cache.clone()),
    });
    let reads = Bound::Codec(Arc::new(cache.clone()));
    let appliance = Appliance::new("east-a", reads, Some(writes));
    (appliance, cache, changes)
}

fn without_cache<C: Source + Transactions + 'static>(codec: C) -> Appliance {
    let codec = Arc::new(codec);
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    Appliance::new("east-a", Bound::Codec(codec), Some(writes))
}

fn commit_and_recover(
    tree: &Tree,
    plain: &Appliance,
    device: &Device,
    (method, commit): (&str, &str),
) {
    let (appliance, cache, changes) = tree;
    let old = Call::new().accept_kept(Duration::MAX);
    let keys: [ObjectRef; 1] = [pool(POOL)];
    let warm = || {
        let load = || appliance.load_kept(&Call::new(), &keys, Duration::MAX);
        load().unwrap();
        let hits = cache.status().hits;
        load().unwrap();
        assert!(cache.status().hits > hits, "the cache is in use");
        cache.status()
    };
    let store = MemoryStore::default();
    let executor = Executor::new(&store, appliance);

    let before = warm();
    let view = appliance.load(&old, &keys).unwrap();
    let preview = appliance.preview(&view, &[ratio(5)]);
    let preview = appliance.qualify(&old, &preview, &[ratio(5)]).unwrap();
    let run = executor.admit("req-one", &preview, &[ratio(5)]).unwrap();
    let state = executor.drive(&old, &run).unwrap().state;
    assert_eq!(state, RunState::Committed);
    let after = cache.status();
    assert_eq!((after.hits, after.misses), (before.hits, before.misses));
    assert_eq!((after.entries, after.writes), (0, 0));

    // The next commit is lost. Until the recovery settles it, the caches of the
    // device keep nothing.
    let before = warm();
    let view = appliance.load(&old, &keys).unwrap();
    let preview = appliance.preview(&view, &[ratio(7)]);
    device.fault_at(method, commit, Point::AfterSend);
    let run = executor.admit("req-two", &preview, &[ratio(7)]).unwrap();
    let state = executor.drive(&old, &run).unwrap().state;
    assert_eq!(state, RunState::InDoubt);
    assert_eq!(changes.running(), 1);
    let recovered = executor.recover(&old, Duration::ZERO).unwrap()[0].state;
    let again = Executor::new(&store, plain).recover(&Call::new(), Duration::ZERO);
    let same = again.unwrap().first().map_or(recovered, |run| run.state);
    assert_eq!(recovered, same, "a device without a cache gives the same");
    let after = cache.status();
    assert_eq!((after.hits, after.misses), (before.hits, before.misses));
    let in_doubt = usize::from(recovered == RunState::InDoubt);
    assert_eq!((after.entries, after.writes), (0, in_doubt));
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
}

#[test]
fn a_write_over_rest_never_uses_the_cache() {
    let device = Device::with_pool(POOL, &[(WEB1, 2)]);
    let tree = appliance(RestCodec::new(device.clone()));
    let plain = without_cache(RestCodec::new(device.clone()));
    commit_and_recover(&tree, &plain, &device, ("PATCH", "/mgmt/tm/transaction"));
}

#[test]
fn a_write_over_tmsh_never_uses_the_cache() {
    let device = Device::with_pool(POOL, &[(WEB1, 2)]);
    let tree = appliance(TmshCodec::new(device.clone()));
    let plain = without_cache(TmshCodec::new(device.clone()));
    commit_and_recover(&tree, &plain, &device, ("TMSH", "submit cli transaction"));
}
