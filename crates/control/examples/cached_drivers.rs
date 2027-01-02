// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shows the pools of a device from a cache, and then from the device.
//!
//! The program connects to a device over HTTPS and SSH. It only reads, and it
//! changes nothing. Set `BIGIP_HOST`, `BIGIP_USERNAME` and `BIGIP_PASSWORD`
//! first.
//!
//! ```text
//! cargo run --features model-ltm,ssh --example cached_drivers -- known_hosts
//! ```

use std::{env, error::Error, time::Duration};

use bigip_control::{
    Call, Read,
    blocking::{Adaptor, CacheOptions, Driver, Providers},
    driver::{rest::RestDriver, tmsh::TmshDriver},
    model::{self, ltm},
    transport::Connection,
};

#[path = "support/https.rs"]
mod https;

fn main() -> Result<(), Box<dyn Error>> {
    let known_hosts = env::args()
        .nth(1)
        .ok_or("usage: cached_drivers KNOWN_HOSTS")?;

    // Make one driver for each connection. This step does not connect to the device.
    let rest = Driver::from(RestDriver::new(https::connection()?));
    let (host, account) = (env::var("BIGIP_HOST")?, env::var("BIGIP_USERNAME")?);
    let ssh = Connection::ssh(&host, &account, known_hosts)?;
    let tmsh = Driver::from(TmshDriver::new(ssh));

    // Put the two drivers in a list. A read uses iControl REST first.
    // The tmsh driver gives what iControl REST does not have.
    let both = Driver::list([rest, tmsh]);

    // Put a cache in front of the list. It keeps each answer for a maximum of five minutes.
    // The result is a driver, so you can also put it in another list.
    let driver = both.cached(CacheOptions::new(Duration::from_mins(5)));

    // Open the device. The adaptor does not know that the driver has a cache.
    let providers = Providers::in_memory().credentials(https::password());
    let device = Adaptor::open([("site", driver)], providers)?.device("site")?;
    let call = Call::new();

    // Load the pools two times. The first load reads from the device.
    // The second load uses the cache and sends no request.
    device.load(&call, Read::kind(ltm::Pool::KIND))?;
    let view = device.load(&call, Read::kind(ltm::Pool::KIND))?;

    // Show each pool. The types and the links are the same as without a cache.
    for (name, pool) in model::all::<ltm::Pool>(&view)? {
        println!("{name}: {} members", pool.members()?.len());
    }

    // Show the age of the data. The view keeps the time at which the device answered.
    if let Some(time) = view.read_at() {
        println!("the data is {} seconds old", time.elapsed()?.as_secs());
    }

    // Load the pools from the device again. Use this step when the age of the data is important.
    // The cache keeps the new answer. A write always reads from the device, so it does not need this step.
    let fresh = device.load_fresh(&call, Read::kind(ltm::Pool::KIND))?;
    println!(
        "the device has {} pools now",
        model::all::<ltm::Pool>(&fresh)?.len()
    );

    // Show what the cache holds, and how many answers it gave.
    for cache in device.caches()? {
        println!("{} answers kept, {} given", cache.entries, cache.hits);
    }
    Ok(())
}
