// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The traffic commit point of an estate: each device changes the idle
//! cohort, and one switch on the DNS device moves the traffic last.

use bigip_control::blocking::{
    self, Cohort, Estate, EstateGuarantee, EstateState, Phase, Providers, ServingPath, Stage,
};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Value, pool};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WIDE_IP: &str = "/P/shop.example";
const BLUE: &str = "/P/shop_blue";
const GREEN: &str = "/P/shop_green";

/// Two devices, each with a blue and a green virtual server, and a DNS
/// device whose wide IP sends traffic to blue. With `dns_on_a`, the first
/// device is also the DNS device.
fn estate(dns_on_a: bool) -> Result<(Estate, [Device; 3]), Error> {
    let devices = [
        Device::with_pool(POOL, &[(WEB1, 2)]),
        Device::with_pool(POOL, &[(WEB1, 2)]),
        Device::default(),
    ];
    for device in &devices[..2] {
        device.add_virtual("/P/vs_blue", &["/Common/http"]);
        device.add_virtual("/P/vs_green", &["/Common/http"]);
    }
    let dns = if dns_on_a { &devices[0] } else { &devices[2] };
    dns.add_wide_ip(WIDE_IP, &[(BLUE, true), (GREEN, false)]);
    let adaptor = blocking::Adaptor::open(
        [
            (
                "east-a",
                RestDriver::new(Connection::exchange(devices[0].clone())),
            ),
            (
                "east-b",
                RestDriver::new(Connection::exchange(devices[1].clone())),
            ),
            (
                "dns",
                RestDriver::new(Connection::exchange(devices[2].clone())),
            ),
        ],
        Providers::in_memory(),
    )?;
    let cohort = |pool: &str, virtual_server: &str| Cohort {
        pool: pool.into(),
        listeners: vec![
            ("east-a".into(), virtual_server.into()),
            ("east-b".into(), virtual_server.into()),
        ],
    };
    let path = ServingPath {
        name: "shop".into(),
        dns: if dns_on_a { "east-a" } else { "dns" }.into(),
        wide_ip: WIDE_IP.into(),
        cohorts: [cohort(BLUE, "/P/vs_blue"), cohort(GREEN, "/P/vs_green")],
    };
    Ok((Estate::new(adaptor, vec![]).serving(vec![path]), devices))
}

fn both() -> Stage {
    Stage {
        name: "all".into(),
        devices: vec!["east-a".into(), "east-b".into()],
    }
}

/// The lock and token data groups on a device.
fn locks(device: &Device) -> usize {
    device
        .state()
        .data_groups
        .keys()
        .filter(|name| name.contains("bigip_lock_") || name.contains("bigip_held_"))
        .count()
}

fn ratio(device: &Device) -> i64 {
    device.ratio(POOL, WEB1).unwrap_or_default()
}

fn set_ratio(tx: &mut blocking::EstateTransaction, value: i64) -> Result<(), Error> {
    tx.edit_each(|_, t| {
        t.edit(&pool(POOL), |p| {
            p.member(WEB1).set_ratio(value);
        });
    })
}

#[test]
fn the_switch_of_the_wide_ip_moves_the_traffic_after_every_device() -> Result<(), Error> {
    for dns_on_a in [false, true] {
        let (estate, [a, b, dns]) = estate(dns_on_a)?;
        let dns = if dns_on_a { a.clone() } else { dns };
        let call = Call::new();
        let mut tx = estate.transaction(&format!("release-{dns_on_a}"), &both());
        assert_eq!(
            tx.guarantee(),
            EstateGuarantee::AtomicForTraffic {
                paths: vec!["shop".into()]
            }
        );
        let plans = tx.cohorts(&call)?;
        assert_eq!(
            (plans[0].live.pool.as_str(), plans[0].idle.pool.as_str()),
            (BLUE, GREEN)
        );
        set_ratio(&mut tx, 6)?;
        let prepared = tx.prepare(&call)?;
        let status = prepared.status();
        assert_eq!(
            status
                .participants
                .iter()
                .map(|p| p.0.as_str())
                .collect::<Vec<_>>(),
            ["east-a", "east-b", "traffic:shop"]
        );
        // Before the decision, traffic is on blue and nothing changed.
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
        let id = prepared.id().to_owned();
        let outcomes = prepared.commit(&call)?;
        assert_eq!(
            outcomes.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(),
            ["east-a", "east-b", "traffic:shop"]
        );
        assert_eq!((ratio(&a), ratio(&b)), (6, 6));
        assert!(!dns.gtm_pool_enabled(BLUE) && dns.gtm_pool_enabled(GREEN));
        let status = estate.status(&id)?;
        assert_eq!(status.state, EstateState::Committed);
        assert!(status.participants.iter().all(|p| p.1 == Phase::Switched));
        // The revert of the traffic switch moves the traffic back.
        assert!(outcomes[2].1.revert(&call)?.is_committed());
        assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
    }
    Ok(())
}

#[test]
fn a_refusal_after_the_decision_leaves_the_traffic_on_the_live_cohort() -> Result<(), Error> {
    let (estate, [a, b, dns]) = estate(false)?;
    let call = Call::new();
    let mut tx = estate.transaction("release-refused", &both());
    set_ratio(&mut tx, 7)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    for _ in 0..8 {
        b.fault("PATCH", "/mgmt/tm/transaction/", false);
    }
    let error = prepared.commit(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.estate.partial");
    b.clear_faults();
    // The policy revert switched a back; the traffic never moved.
    assert_eq!((ratio(&a), ratio(&b)), (2, 2));
    assert!(dns.gtm_pool_enabled(BLUE) && !dns.gtm_pool_enabled(GREEN));
    let status = estate.status(&id)?;
    assert_eq!(status.state, EstateState::Partial);
    assert_eq!(
        status.participants,
        [
            ("east-a".into(), Phase::Reverted),
            ("east-b".into(), Phase::Refused),
            ("traffic:shop".into(), Phase::Aborted)
        ]
    );
    assert_eq!(locks(&dns), 0, "the traffic switch gave up its locks");
    Ok(())
}

#[test]
fn a_change_of_the_live_cohort_is_refused_before_any_lock() -> Result<(), Error> {
    let (estate, [a, b, dns]) = estate(false)?;
    let call = Call::new();
    let mut tx = estate.transaction("release-live", &both());
    tx.edit_each(|_, t| {
        t.set(
            &ObjectRef::new("ltm/virtual", "/P/vs_blue"),
            &["description"],
            Value::Text("new".into()),
        );
    })?;
    let error = tx.prepare(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.estate.live-path");
    assert!(error.problem().message.contains("/P/vs_blue on east-a"));
    assert_eq!((locks(&a), locks(&b), locks(&dns)), (0, 0, 0));
    Ok(())
}

#[test]
fn a_path_with_two_enabled_pools_has_no_commit_point() -> Result<(), Error> {
    let (estate, [_, _, dns]) = estate(false)?;
    dns.add_wide_ip("/P/other.example", &[(GREEN, true)]);
    // The second wide IP adds nothing; green is enabled now by hand.
    let adaptor = estate.adaptor().clone();
    let mut fix = adaptor.device("dns")?.transaction(Some("enable-green"));
    fix.set(
        &ObjectRef::new("gtm/pool/a", GREEN),
        &["enabled"],
        Value::Flag(true),
    );
    let call = Call::new();
    assert!(fix.commit(&call)?.is_committed());
    let mut tx = estate.transaction("release-two", &both());
    set_ratio(&mut tx, 3)?;
    let error = tx.prepare(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.estate.cohorts");
    Ok(())
}

#[test]
fn a_traffic_switch_in_doubt_is_completed_by_recovery() -> Result<(), Error> {
    let (estate, [a, b, dns]) = estate(false)?;
    let call = Call::new();
    let mut tx = estate.transaction("release-doubt", &both());
    set_ratio(&mut tx, 8)?;
    let prepared = tx.prepare(&call)?;
    let id = prepared.id().to_owned();
    // The reply of the traffic switch is lost after the device ran it.
    dns.fault("PATCH", "/mgmt/tm/transaction/", true);
    assert!(matches!(prepared.commit(&call), Err(Error::InDoubt(_))));
    let status = estate.status(&id)?;
    assert_eq!(
        status.participants[2],
        ("traffic:shop".into(), Phase::InDoubt)
    );
    let recovered = estate.recover(&call)?;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].state, EstateState::Committed);
    assert_eq!((ratio(&a), ratio(&b)), (8, 8));
    assert!(!dns.gtm_pool_enabled(BLUE) && dns.gtm_pool_enabled(GREEN));
    Ok(())
}

#[test]
fn an_estate_without_a_serving_path_shows_the_mixed_interval() {
    let adaptor = blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(Device::default())),
        )],
        Providers::in_memory(),
    )
    .unwrap();
    let tx = Estate::new(adaptor, vec![]).transaction("r", &both());
    assert_eq!(
        tx.guarantee(),
        EstateGuarantee::MixedVersions {
            order: vec!["east-a".into(), "east-b".into()]
        }
    );
    assert_eq!(tx.guarantee().as_str(), "mixed-versions");
}
