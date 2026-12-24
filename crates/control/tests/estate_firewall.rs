// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An edit of the source of a firewall rule from an estate stage.

use bigip_control::blocking::{Adaptor, Estate, PreparedEstate, Providers, ReleasePolicy};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Stage, Value, pool};
use bigip_transport_fixture::Device;

const POLICY: &str = "/P/edge";
const OLD: &str = "/P/partners";
const NEW: &str = "/P/dns-clients";
const POOL: &str = "/P/checkout";
const MEMBER: &str = "/P/web1:8443";
const NAMES: [&str; 2] = ["a", "b"];

/// Two devices: `a` compiles and deploys by itself, `b` waits for a run of each.
fn lab(tmsh: bool) -> ([Device; 2], Estate) {
    let devices = [false, true].map(|on_demand| {
        let device = Device::with_pool(POOL, &[(MEMBER, 2)]);
        device.add_firewall_policy(POLICY, &[("allow-dns", OLD), ("other", OLD)]);
        device.state().firewall.on_demand = [on_demand; 2];
        device
    });
    let pairs = NAMES.into_iter().zip(devices.clone());
    let adaptor = if tmsh {
        let drivers = pairs.map(|(name, one)| (name, TmshDriver::new(Connection::tmsh(one))));
        Adaptor::open(drivers, Providers::in_memory())
    } else {
        let drivers = pairs.map(|(name, one)| (name, RestDriver::new(Connection::exchange(one))));
        Adaptor::open(drivers, Providers::in_memory())
    };
    (devices, Estate::new(adaptor.unwrap(), vec![]))
}

fn prepare(estate: &Estate, with_pool: bool) -> Result<PreparedEstate, Error> {
    let stage = Stage {
        name: "all".into(),
        devices: NAMES.map(String::from).into(),
    };
    let mut tx = estate.transaction("release", &stage);
    tx.policy(ReleasePolicy::Revert);
    tx.edit_each(|_, tx| {
        tx.set(
            &ObjectRef::new("security/firewall/policy", POLICY),
            &["rules", "allow-dns", "source-address-lists"],
            Value::List(vec![NEW.into()]),
        );
        if with_pool {
            tx.edit(&pool(POOL), |pool| {
                pool.member(MEMBER).set_ratio(5);
            });
        }
    })?;
    tx.prepare(&Call::new())
}

/// The lists in effect for the changed rule and the other one, and the ratio.
fn seen(device: &Device) -> ([Vec<String>; 2], Option<i64>) {
    let lists = ["allow-dns", "other"].map(|rule| device.enforced_lists(POLICY, rule));
    (lists, device.ratio(POOL, MEMBER))
}

fn state(list: &str, ratio: i64) -> ([Vec<String>; 2], Option<i64>) {
    ([list, OLD].map(|one| vec![one.to_owned()]), Some(ratio))
}

#[test]
fn a_stage_puts_the_new_source_into_effect_before_its_switch() {
    for tmsh in [false, true] {
        let (devices, estate) = lab(tmsh);
        let prepared = prepare(&estate, true).unwrap();
        for (device, runs) in devices.iter().zip([0, 2]) {
            assert_eq!(seen(device), state(NEW, 2));
            assert_eq!(device.state().firewall.runs, runs);
        }
        let outcomes = prepared.commit(&Call::new()).unwrap();
        assert!(outcomes.iter().all(|(_, one)| one.is_committed()));
        assert!(devices.iter().all(|one| seen(one) == state(NEW, 5)));
        for (_, one) in outcomes {
            assert!(one.revert(&Call::new()).unwrap().is_committed());
        }
        assert!(devices.iter().all(|one| seen(one) == state(OLD, 2)));
    }
}

/// The device with the failed compile keeps the stored change, which is not in
/// effect, and the error names it.
#[test]
fn a_failed_compile_on_one_device_undoes_the_edit_on_the_other() {
    for tmsh in [false, true] {
        let (devices, estate) = lab(tmsh);
        devices[0].state().firewall.fails = true;
        let error = prepare(&estate, true).unwrap_err();
        let problem = error.problem();
        assert_eq!(problem.code, "bigip.commit.failed");
        let message = &problem.message;
        assert!(message.contains("failed-compilation"), "{message}");
        assert!(
            message.contains("a keeps the changes from before its switch: security firewall policy /P/edge rules allow-dns; a did not go back: bigip.cycle.pending"),
            "{message}"
        );
        assert!(!message.contains("b keeps"), "{message}");
        assert!(devices.iter().all(|one| seen(one) == state(OLD, 2)));
        let stored = devices[1].state().firewall.stored[POLICY]["allow-dns"].clone();
        assert_eq!(stored.lists, [OLD]);
    }
}

#[test]
fn a_stage_with_only_the_edit_is_refused_and_nothing_is_sent() {
    for tmsh in [false, true] {
        let (devices, estate) = lab(tmsh);
        let error = prepare(&estate, false).unwrap_err();
        assert_eq!(error.problem().code, "bigip.prepare.switch");
        assert!(devices.iter().all(|one| one.state().commits == 0));
        assert!(devices.iter().all(|one| seen(one) == state(OLD, 2)));
    }
}
