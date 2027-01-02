// SPDX-License-Identifier: MIT

//! Creates an HTTPS virtual server, changes it and removes it. The program uses a simulated
//! device, so it needs no address and no password. It changes only the objects that it creates.

use bigip_control::{
    Call, Error, ObjectRef, Read, Value,
    blocking::{Adaptor, Device, Providers},
    driver::rest::RestDriver,
    model::{self, ltm},
    transport::Connection,
};
use bigip_transport_fixture::Device as FixtureDevice;

const POOL: &str = "/Common/shop";
const SERVER: &str = "/Common/192.0.2.21:8080";
const TLS: &str = "/Common/shop-tls";
const LISTENER: &str = "/Common/shop-https";

fn pool() -> ObjectRef {
    ObjectRef::new(ltm::Pool::KIND, POOL)
}

fn tls() -> ObjectRef {
    ObjectRef::new(ltm::ProfileClientSsl::KIND, TLS)
}

fn listener() -> ObjectRef {
    ObjectRef::new(ltm::Virtual::KIND, LISTENER)
}

fn fields<const N: usize>(fields: [(&str, Value); N]) -> [(String, Value); N] {
    fields.map(|(name, value)| (name.into(), value))
}

fn create(device: &Device, call: &Call) -> Result<(), Error> {
    // Put all the objects in one transaction. The device creates all of them, or none.
    let mut tx = device.transaction(Some("shop-create"));

    // The pool sends the traffic to one web server.
    let mode = fields([("load-balancing-mode", "round-robin".into())]);
    tx.add(&pool(), mode);
    let member = fields([("address", "192.0.2.21".into()), ("ratio", 1.into())]);
    tx.add(&pool().part("ltm/pool/members", SERVER), member);

    // The client SSL profile has the site name that a browser asks for.
    // It uses the certificate and key of its parent profile, which each device has.
    let site = fields([("server-name", "shop.example.test".into())]);
    tx.add(&tls(), site);

    // The virtual server receives the HTTPS traffic and sends it to the pool.
    let address = fields([
        ("destination", "/Common/192.0.2.10:443".into()),
        ("ip-protocol", "tcp".into()),
        ("default-pool", POOL.into()),
    ]);
    tx.add(&listener(), address);
    // The profile is for the connections from the clients.
    let context = fields([("context", "clientside".into())]);
    tx.add(&listener().part("ltm/virtual/profiles", TLS), context);

    // Read the device, then make sure that nothing blocks the change. The preview writes nothing.
    tx.load(call)?;
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    // Write the change.
    assert!(tx.commit(call)?.is_committed());
    Ok(())
}

fn show(device: &Device, call: &Call) -> Result<(), Error> {
    // Read the virtual server again, and follow its link to the pool.
    let view = device.load(call, Read::from(&[listener()]).follow("default-pool"))?;
    let servers = model::all::<ltm::Virtual>(&view)?;
    let server = &servers[LISTENER];
    let pool = server
        .default_pool()?
        .expect("the virtual server has a pool");
    // Read the client SSL profile.
    let view = device.load(call, &[tls()])?;
    let profiles = model::all::<ltm::ProfileClientSsl>(&view)?;
    let name = profiles[TLS].server_name()?.unwrap_or_default();
    // Each line has the address, the site name, and the web server with its ratio.
    let destination = server
        .destination()?
        .expect("the virtual server has an address");
    for (member, part) in &pool.members()? {
        let ratio = part.ratio()?.unwrap_or_default();
        println!("{destination} {name} -> {member} ratio {ratio}");
    }
    Ok(())
}

fn change(device: &Device, call: &Call) -> Result<(), Error> {
    // Change the site name of the profile and the ratio of the member, in one transaction.
    let mut tx = device.transaction(Some("shop-change"));
    tx.set(&tls(), &["server-name"], "store.example.test".into());
    tx.edit(&pool(), |edit| {
        edit.member(SERVER).set_ratio(3);
    });
    assert!(tx.commit(call)?.is_committed());
    Ok(())
}

fn remove(device: &Device, call: &Call) -> Result<(), Error> {
    // Delete the virtual server first, because it uses the profile and the pool.
    let mut tx = device.transaction(Some("shop-remove"));
    tx.delete(&listener());
    tx.delete(&tls());
    tx.delete(&pool());
    assert!(tx.commit(call)?.is_committed());
    Ok(())
}

fn main() -> Result<(), Error> {
    // The simulated device has one pool, which belongs to another application.
    let simulator = FixtureDevice::with_pool("/Common/other", &[("/Common/web9:80", 1)]);
    let driver = RestDriver::new(Connection::fixture(simulator));
    let adaptor = Adaptor::open([("edge", driver)], Providers::in_memory())?;
    let device = adaptor.device("edge")?;
    let call = Call::new();
    create(&device, &call)?;
    show(&device, &call)?;
    change(&device, &call)?;
    show(&device, &call)?;
    remove(&device, &call)?;
    // Read the names again. Only the pool of the other application stays.
    let mut left = device.names(&call, ltm::Virtual::KIND)?;
    left.extend(device.names(&call, ltm::Pool::KIND)?);
    let left: Vec<_> = left.iter().filter_map(|key| key.name.as_deref()).collect();
    println!("After the removal: {}", left.join(" "));
    Ok(())
}
