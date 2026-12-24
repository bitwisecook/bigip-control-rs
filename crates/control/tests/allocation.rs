// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An allocated address in an estate stage: it goes to a virtual server on two
//! peers, and it is released after a drain.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;

use bigip_control::allocation::{
    Binding, Family, Fault, FixtureAllocator, Object, Proposal, Query, Record, State,
};
use bigip_control::blocking::{Adaptor, Estate, EstateState, Providers, Stage};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Value};
use bigip_transport_fixture::Device;

const WEB: &str = "/P/web";
const OLD: &str = "198.51.100.1:443";

struct Lab {
    folder: PathBuf,
    devices: [Device; 2],
    ipam: Arc<FixtureAllocator>,
    estate: Estate,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn address(last: u8) -> IpAddr {
    IpAddr::from([192, 0, 2, last])
}

impl Lab {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "bigip-stage-allocation-{name}-{}",
            std::process::id()
        ));
        let devices = [Device::default(), Device::default()];
        for device in &devices {
            device.add_listener(WEB, OLD);
        }
        let ipam = Arc::new(FixtureAllocator::new("ipam", "1").pool(
            "internet",
            "edge",
            "public-web",
            [address(10), address(11)],
        ));
        let estate = Self::open(&folder, &devices, &ipam);
        Self {
            folder,
            devices,
            ipam,
            estate,
        }
    }

    /// The estate of a new process with the same journal.
    fn open(folder: &PathBuf, devices: &[Device; 2], ipam: &Arc<FixtureAllocator>) -> Estate {
        let driver = |device: &Device| RestDriver::new(Connection::exchange(device.clone()));
        let adaptor = Adaptor::open(
            [("east", driver(&devices[0])), ("west", driver(&devices[1]))],
            Providers::journal(folder).unwrap().allocator(ipam.clone()),
        )
        .unwrap();
        Estate::new(adaptor, vec![])
    }

    /// Reserves an address that the provider selects now.
    fn reserve(&self, request: &str) -> Record {
        let allocations = self.estate.adaptor().allocations("ipam").unwrap();
        let call = Call::new();
        let query = Query {
            scope: "internet".into(),
            purpose: "public-web".into(),
            family: Family::V4,
            labels: [].into(),
            limit: 5,
        };
        let found = allocations.candidates(&call, &query).unwrap();
        let proposal = Proposal {
            id: format!("{request}/public/v4"),
            scope: query.scope,
            pool: found.candidates[0].pool.clone(),
            purpose: query.purpose,
            family: Family::V4,
            address: None,
            units: 1,
            until: Some(bigip_control::clock::since_epoch().as_secs() + 600),
        };
        allocations
            .reserve(&call, request, &proposal, &found.revision)
            .unwrap()
    }

    fn destinations(&self) -> [String; 2] {
        self.devices
            .each_ref()
            .map(|device| device.state().listeners[WEB].destination.clone())
    }

    fn listeners(&self, enabled: bool, connections: &[u64]) {
        for device in &self.devices {
            let mut state = device.state();
            let listener = state.listeners.get_mut(WEB).unwrap();
            listener.enabled = enabled;
            listener.connections = connections.to_vec();
        }
    }
}

fn stage() -> Stage {
    Stage {
        name: "edge".into(),
        devices: vec!["east".into(), "west".into()],
    }
}

fn binding() -> Binding {
    let object = |authority: &str| Object {
        authority: authority.into(),
        kind: "ltm/virtual".into(),
        name: WEB.into(),
    };
    Binding {
        objects: [object("east"), object("west")].into(),
        keep_until: None,
    }
}

fn move_to(tx: &mut bigip_control::blocking::EstateTransaction, address: &str) {
    let endpoint = Value::Endpoint(format!("{address}:443").parse().unwrap());
    tx.edit_each(|_, tx| {
        tx.set(
            &ObjectRef::new("ltm/virtual", WEB),
            &["destination"],
            endpoint.clone(),
        );
    })
    .unwrap();
}

fn code(error: &Error) -> String {
    error.problem().code.clone()
}

#[test]
fn an_address_selected_at_execution_serves_and_is_released_after_a_drain() {
    let lab = Lab::new("serves");
    let call = Call::new();
    let record = lab.reserve("release-1");
    let (id, new) = (record.id.clone(), record.address().unwrap().to_string());
    let mut tx = lab.estate.transaction("release-1", &stage());
    move_to(&mut tx, &new);
    tx.use_allocation(&id, binding()).unwrap();
    let previews = tx.preview(&call).unwrap();
    assert!(previews.iter().all(|(_, preview)| preview.is_ready()));
    // The preview writes nothing, also not to the allocator.
    assert_eq!(lab.destinations(), [OLD, OLD]);
    assert_eq!(lab.ipam.requests().len(), 1);

    let prepared = tx.prepare(&call).unwrap();
    assert_eq!(lab.ipam.requests().len(), 1);
    prepared.commit(&call).unwrap();
    assert_eq!(
        lab.destinations(),
        [format!("{new}:443"), format!("{new}:443")]
    );
    assert_eq!(lab.ipam.requests()[1], format!("commit {id}"));

    // A new process releases the address when nothing can have it.
    let estate = Lab::open(&lab.folder, &lab.devices, &lab.ipam);
    let allocations = estate.adaptor().allocations("ipam").unwrap();
    assert!(allocations.check(&call, &id).unwrap().is_committed());
    for (enabled, connections, why) in [
        (true, vec![0], "new connections"),
        (false, vec![3], "3 connections"),
        (false, vec![0, 2], "2 connections"),
        (false, vec![], "no count"),
    ] {
        lab.listeners(enabled, &connections);
        let error = allocations.drain(&call, &id).unwrap_err();
        assert_eq!(code(&error), "bigip.allocation.in-use");
        assert!(error.problem().message.contains(why), "{error}");
    }
    lab.listeners(false, &[0, 0]);
    allocations.drain(&call, &id).unwrap();
    // The peers still have the address.
    let error = allocations.release(&call, &id).unwrap_err();
    assert_eq!(code(&error), "bigip.allocation.in-use");

    let mut retire = estate.transaction("retire-1", &stage());
    move_to(&mut retire, "198.51.100.1");
    retire.commit(&call).unwrap();
    assert_eq!(lab.ipam.requests().len(), 2);
    let released = allocations.release(&call, &id).unwrap();
    assert_eq!(released.state, State::Released);
    assert_eq!(lab.reserve("release-2").address(), Some(address(10)));
}

#[test]
fn a_lost_reservation_stops_the_stage_before_a_device_changes() {
    let lab = Lab::new("lost");
    let call = Call::new();
    let record = lab.reserve("release-1");
    let new = record.address().unwrap().to_string();

    // It is lost between the prepare and the decision.
    let mut tx = lab.estate.transaction("release-1", &stage());
    move_to(&mut tx, &new);
    tx.use_allocation(&record.id, binding()).unwrap();
    let prepared = tx.prepare(&call).unwrap();
    let id = prepared.id().to_owned();
    lab.ipam.advance(601);
    let error = prepared.commit(&call).unwrap_err();
    assert_eq!(code(&error), "bigip.allocation.lost");
    let status = lab.estate.status(&id).unwrap();
    assert_eq!(
        (status.state, status.decided),
        (EstateState::Aborted, false)
    );
    assert_eq!(status.first_failure.unwrap().0, "allocation");
    assert_eq!(lab.destinations(), [OLD, OLD]);

    // It is lost before the prepare.
    let mut tx = lab.estate.transaction("release-2", &stage());
    move_to(&mut tx, &new);
    tx.use_allocation(&record.id, binding()).unwrap();
    let error = tx.prepare(&call).unwrap_err();
    assert_eq!(code(&error), "bigip.allocation.lost");
    assert_eq!(lab.destinations(), [OLD, OLD]);
}

#[test]
fn a_commit_in_doubt_exposes_nothing_and_the_address_can_go_back() {
    let lab = Lab::new("doubt");
    let call = Call::new();
    let record = lab.reserve("release-1");
    let mut tx = lab.estate.transaction("release-1", &stage());
    move_to(&mut tx, &record.address().unwrap().to_string());
    tx.use_allocation(&record.id, binding()).unwrap();
    let prepared = tx.prepare(&call).unwrap();
    lab.ipam.fail(Fault::LostReply);
    lab.ipam.silent(true);
    let error = prepared.commit(&call).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));
    assert_eq!(lab.destinations(), [OLD, OLD]);
    lab.ipam.silent(false);

    // The stage has no decision, so the address never served.
    let allocations = lab.estate.adaptor().allocations("ipam").unwrap();
    assert!(allocations.recover(&call).unwrap()[0].is_committed());
    let released = allocations.release(&call, &record.id).unwrap();
    assert_eq!(released.state, State::Released);
}

#[test]
fn a_draft_with_a_different_address_is_refused() {
    let lab = Lab::new("draft");
    let call = Call::new();
    let record = lab.reserve("release-1");
    let mut tx = lab.estate.transaction("release-1", &stage());
    move_to(&mut tx, "192.0.2.11");
    tx.use_allocation(&record.id, binding()).unwrap();
    let error = tx.prepare(&call).unwrap_err();
    assert_eq!(code(&error), "bigip.estate.violations");
    let other = lab.estate.adaptor().allocations("spreadsheet").unwrap_err();
    assert_eq!(code(&other), "bigip.allocation.provider");
}
