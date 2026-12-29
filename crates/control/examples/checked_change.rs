// SPDX-License-Identifier: MIT

//! Load, preview, commit and revert one pool-member change on an in-memory fixture.

use bigip_control::{
    Call,
    blocking::{Adaptor, Providers},
    driver::rest::RestDriver,
    pool,
    transport::Connection,
};
use bigip_transport_fixture::Device;

fn main() -> Result<(), bigip_control::Error> {
    const POOL: &str = "/P/checkout";
    const FIRST: &str = "/P/web1:8443";
    const SECOND: &str = "/P/web2:8443";
    let fixture = Device::with_pool(POOL, &[(FIRST, 2), (SECOND, 1)]);
    let driver = RestDriver::new(Connection::fixture(fixture.clone()));
    let adaptor = Adaptor::open([("east-a", driver)], Providers::in_memory())?;
    let device = adaptor.device("east-a")?;
    let call = Call::new();

    let mut tx = device.transaction(Some("checkout-member-ratio"));
    tx.edit(&pool(POOL), |edit| {
        edit.member(FIRST).set_ratio(5);
    });
    tx.load(&call)?;
    let preview = tx.preview();
    assert!(preview.is_ready());
    assert_eq!(preview.units.len(), 1);
    assert_eq!(preview.units[0].writes.len(), 1);
    assert_eq!(fixture.ratio(POOL, FIRST), Some(2));
    assert!(tx.run().is_none());
    println!("preview: ratio 2 -> 5");

    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed());
    assert_eq!(fixture.ratio(POOL, FIRST), Some(5));
    assert_eq!(fixture.ratio(POOL, SECOND), Some(1));
    let recorded = adaptor.run(outcome.run().id())?.status()?;
    assert_eq!(recorded.state, "committed");
    println!("commit: ratio 5, run committed");

    let inverse = outcome.revert(&call)?;
    assert!(inverse.is_committed());
    assert_eq!(fixture.ratio(POOL, FIRST), Some(2));
    assert_eq!(fixture.ratio(POOL, SECOND), Some(1));
    println!("revert: ratio 2, neighbour ratio 1");
    Ok(())
}
