// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The number of devices of a stage that work at the same time.

#![expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bigip_control::blocking::{Adaptor, Estate, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Problem, pool};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB: &str = "/P/web1:8443";
const DEVICES: usize = 6;

#[derive(Default)]
struct Load {
    now: AtomicUsize,
    most: AtomicUsize,
}

/// A slow device that counts the exchanges of all devices.
struct Counted(Device, Arc<Load>);

impl HttpExchange for Counted {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let now = self.1.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.1.most.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(5));
        let reply = self.0.exchange(call, request);
        self.1.now.fetch_sub(1, Ordering::SeqCst);
        reply
    }
}

/// Commits one stage, and returns the most exchanges at the same time.
fn commit(limit: Option<usize>) -> usize {
    let load = Arc::new(Load::default());
    let devices: Vec<_> = (0..DEVICES)
        .map(|_| Device::with_pool(POOL, &[(WEB, 1)]))
        .collect();
    let names: Vec<_> = (0..DEVICES).map(|index| format!("edge-{index}")).collect();
    let drivers = names.iter().zip(&devices).map(|(name, device)| {
        let exchange = Counted(device.clone(), Arc::clone(&load));
        (
            name.as_str(),
            RestDriver::new(Connection::exchange(exchange)),
        )
    });
    let adaptor = Adaptor::open(drivers, Providers::in_memory()).unwrap();
    let mut estate = Estate::new(adaptor, vec![]);
    if let Some(limit) = limit {
        estate = estate.parallel(limit);
    }
    let stage = Stage {
        name: "all".into(),
        devices: names.clone(),
    };
    let mut tx = estate.transaction("release-1", &stage);
    tx.edit_each(|_, tx| {
        tx.edit(&pool(POOL), |pool| {
            pool.member(WEB).set_ratio(5);
        });
    })
    .unwrap();
    tx.commit(&Call::new()).unwrap();
    for device in &devices {
        assert_eq!(device.ratio(POOL, WEB), Some(5));
    }
    load.most.load(Ordering::SeqCst)
}

#[test]
fn a_stage_works_on_no_more_devices_than_its_limit() {
    assert_eq!(commit(Some(1)), 1);
    assert_eq!(commit(Some(2)), 2);
    // All six are below the default limit.
    assert!(commit(None) > 2);
}
