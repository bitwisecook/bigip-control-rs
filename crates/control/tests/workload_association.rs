// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    thread,
    time::Duration,
};

use bigip_control::application::association::{
    Association, AsyncResolver, Coverage, Index, Lookup, Match, Observation, ObserveFuture,
    Resolver, WorkloadId,
};
use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Adaptor, Call, Error, Estate, ObjectId, Problem, Value};
use bigip_transport_fixture::Device;

const POOL: &str = "/Common/payments_api";

fn workload(provider: &str, name: &str) -> WorkloadId {
    WorkloadId::new(provider, name)
}

fn observation(source: &str, revision: &str, associations: Vec<Association>) -> Observation {
    Observation {
        source: source.into(),
        revision: Some(revision.into()),
        coverage: Coverage::Complete,
        associations,
    }
}

fn matched(workload: WorkloadId, object: ObjectId) -> Association {
    Association {
        workload,
        object,
        interpretation: Match::Matched,
    }
}

fn driver(fixture: &Device) -> Driver {
    RestDriver::new(Connection::fixture(fixture.clone())).into()
}

fn registry_observation(east: &ObjectId, west: &ObjectId) -> Observation {
    // An external registry supplies candidates and definite associations at its own revision.
    serde_json::from_value(serde_json::json!({
        "source": "external-registry",
        "revision": "rv-19",
        "coverage": {"state": "partial", "reason": "one namespace is unavailable"},
        "associations": [
            {
                "workload": {"provider": "registry", "name": "payments"},
                "object": east,
                "interpretation": {"state": "ambiguous", "reason": "two registry records disagree"}
            },
            {
                "workload": {"provider": "registry", "name": "payments"},
                "object": west,
                "interpretation": {"state": "matched"}
            }
        ]
    }))
    .unwrap()
}

#[test]
fn naming_description_and_registry_resolve_both_directions_without_claims() -> Result<(), Error> {
    let lab = Device::with_pool(POOL, &[]);
    lab.state()
        .pools
        .get_mut(POOL)
        .unwrap()
        .options
        .insert("description".into(), serde_json::json!("workload:billing"));
    let adaptor = blocking::Adaptor::open(
        [("east", driver(&lab)), ("west", driver(&lab))],
        Providers::in_memory(),
    )?;
    let estate = blocking::Estate::new(adaptor.clone(), vec![]);
    let call = Call::new();
    let east = ObjectId::new("east", "ltm/pool", POOL);
    let west = ObjectId::new("west", "ltm/pool", POOL);

    // Our local naming policy reads the prefix of this canonical pool name.
    let prefix = east
        .name()
        .rsplit('/')
        .next()
        .unwrap()
        .split('_')
        .next()
        .unwrap();
    let payment = workload("names", prefix);
    let naming = observation(
        "naming-policy",
        "rules-v1",
        vec![matched(payment.clone(), east.clone())],
    );

    // A separate provider reads the schema's actual description field.
    let device = adaptor.device("east")?;
    let view = device.load(&call, vec![east.object.clone()])?;
    let actual = view.observation(&east.object).unwrap();
    let Some(Value::Text(text)) = actual
        .fields
        .get("description")
        .and_then(|field| field.value())
    else {
        panic!("fixture pool did not return its description");
    };
    let billing = workload("descriptions", text.strip_prefix("workload:").unwrap());
    let by_description = observation(
        "device-description",
        &actual.provenance.revision.unwrap().to_string(),
        vec![matched(billing.clone(), east.clone())],
    );

    let registry = registry_observation(&east, &west);
    let index = Index::new(&call, vec![naming, by_description, registry])?;

    let reverse = estate.workload_associations(&call, Lookup::Object(east.clone()), &index)?;
    let results: Vec<_> = reverse.associations().collect();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].0.source, "naming-policy");
    assert_eq!(results[0].1.workload, payment);
    assert_eq!(results[1].1.workload, billing);
    assert_eq!(results[1].1.interpretation, Match::Matched);
    assert_eq!(results[2].0.revision.as_deref(), Some("rv-19"));
    assert!(matches!(
        results[2].1.interpretation,
        Match::Ambiguous { .. }
    ));

    for association in results.iter().map(|(_, entry)| *entry) {
        let forward = estate.workload_associations(
            &call,
            Lookup::Workload(association.workload.clone()),
            &index,
        )?;
        assert!(
            forward
                .associations()
                .any(|(_, entry)| entry == association)
        );
        if association.workload.provider == "registry" {
            assert!(
                forward
                    .associations()
                    .any(|(_, entry)| entry.object == west)
            );
        } else {
            assert_eq!(forward.associations().count(), 1);
        }
    }

    let missing = estate.workload_associations(
        &call,
        Lookup::Workload(workload("registry", "unknown")),
        &index,
    )?;
    assert_eq!(missing.associations().count(), 0);
    assert_eq!(missing.observations().len(), 3);
    assert!(matches!(
        missing.observations()[0].coverage,
        Coverage::Complete
    ));
    assert!(matches!(
        missing.observations()[2].coverage,
        Coverage::Partial { .. }
    ));

    assert_eq!(device.claims(&[east.object])?, vec![None]);
    assert!(lab.state().log.iter().all(|(method, _)| method == "GET"));
    Ok(())
}

#[derive(Clone)]
struct Replies {
    count: Arc<AtomicUsize>,
    observations: Vec<Observation>,
}

impl Resolver for Replies {
    fn observe(&self, _: &Call, _: &Lookup) -> Result<Vec<Observation>, Problem> {
        self.count.fetch_add(1, Ordering::SeqCst);
        Ok(self.observations.clone())
    }
}

#[test]
fn mismatched_evidence_and_foreign_authorities_are_refused() -> Result<(), Error> {
    let lab = Device::with_pool(POOL, &[]);
    let adaptor = blocking::Adaptor::open([("east", driver(&lab))], Providers::in_memory())?;
    let estate = blocking::Estate::new(adaptor, vec![]);
    let call = Call::new();
    let payment = workload("catalogue", "payments");
    let other = workload("other-catalogue", "payments");
    let east = ObjectId::new("east", "ltm/pool", POOL);
    let west = ObjectId::new("west", "ltm/pool", POOL);
    let counter = Arc::new(AtomicUsize::new(0));
    let observed = observation("registry", "rev-2", vec![matched(other, east)]);
    let resolver = Replies {
        count: Arc::clone(&counter),
        observations: vec![observed],
    };
    assert!(matches!(
        estate.workload_associations(&call, Lookup::Object(west.clone()), &resolver),
        Err(Error::NotFound(_))
    ));
    assert_eq!(counter.load(Ordering::SeqCst), 0);
    assert!(matches!(
        estate.workload_associations(&call, Lookup::Workload(payment.clone()), &resolver),
        Err(Error::Invalid(_))
    ));
    assert_eq!(counter.load(Ordering::SeqCst), 1);

    let foreign = observation("registry", "rev-2", vec![matched(payment.clone(), west)]);
    let resolver = Replies {
        observations: vec![foreign],
        ..resolver
    };
    assert!(matches!(
        estate.workload_associations(&call, Lookup::Workload(payment.clone()), &resolver),
        Err(Error::NotFound(_))
    ));
    assert_eq!(lab.state().log, Vec::<(String, String)>::new());
    Ok(())
}

struct Thread(thread::Thread);

impl Wake for Thread {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Thread(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        thread::park();
    }
}

struct BlockingProvider {
    caller: thread::ThreadId,
}

impl Resolver for BlockingProvider {
    fn observe(&self, call: &Call, _: &Lookup) -> Result<Vec<Observation>, Problem> {
        assert_ne!(thread::current().id(), self.caller);
        assert!(call.remaining().is_some());
        Ok(vec![observation("blocking", "v1", vec![])])
    }
}

struct Panics;

impl Resolver for Panics {
    fn observe(&self, _: &Call, _: &Lookup) -> Result<Vec<Observation>, Problem> {
        panic!("resolver panic");
    }
}

struct AsyncProvider {
    caller: thread::ThreadId,
    calls: AtomicUsize,
    cancel: bool,
}

impl AsyncResolver for AsyncProvider {
    fn observe<'a>(&'a self, call: &'a Call, _: &'a Lookup) -> ObserveFuture<'a> {
        Box::pin(async move {
            assert_eq!(thread::current().id(), self.caller);
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.cancel {
                call.cancel();
            }
            Ok(vec![observation("async", "v1", vec![])])
        })
    }
}

#[test]
fn async_estate_separates_blocking_providers_and_refuses_a_late_answer() -> Result<(), Error> {
    let lab = Device::with_pool(POOL, &[]);
    let adaptor = block_on(Adaptor::open(
        vec![("east".into(), driver(&lab))],
        Providers::in_memory(),
    ))?;
    let estate = Estate::new(adaptor.clone(), vec![]);
    let caller = thread::current().id();
    let lookup = Lookup::Object(ObjectId::new("east", "ltm/pool", POOL));
    let call = Call::within(Duration::from_secs(5));
    let blocking = block_on(estate.workload_associations(
        &call,
        lookup.clone(),
        Arc::new(BlockingProvider { caller }),
    ))?;
    assert_eq!(blocking.observations()[0].source, "blocking");
    let panic = catch_unwind(AssertUnwindSafe(|| {
        block_on(estate.workload_associations(&call, lookup.clone(), Arc::new(Panics)))
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"resolver panic"));

    let provider = AsyncProvider {
        caller,
        calls: AtomicUsize::new(0),
        cancel: false,
    };
    let native = block_on(estate.workload_associations_async(&call, lookup.clone(), &provider))?;
    assert_eq!(native.observations()[0].source, "async");
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);

    let cancelled = Call::new();
    cancelled.cancel();
    assert!(matches!(
        block_on(estate.workload_associations_async(&cancelled, lookup.clone(), &provider)),
        Err(Error::Cancelled(_))
    ));
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);

    let still_pending = Call::new();
    let provider = AsyncProvider {
        cancel: true,
        ..provider
    };
    let err = block_on(estate.workload_associations_async(&still_pending, lookup, &provider))
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled(_)));
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
    assert_eq!(lab.state().log, Vec::<(String, String)>::new());
    block_on(adaptor.close());
    Ok(())
}
