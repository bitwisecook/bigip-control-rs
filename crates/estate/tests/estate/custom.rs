// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A kind of the user: a range of addresses for virtual servers.

use bigip_estate::{
    Call, Custom, Demand, Device, Error, Estate, Functions, Labels, Part, Role, Unit,
};

use crate::support::message;

const VIP_POOL: &str = "acme/vip-pool";

fn functions() -> Functions {
    Functions::new()
        .with("ipam", |_: &[String], pool: serde_json::Value| {
            let purpose = if pool["name"] == "web" {
                "public"
            } else {
                "lab"
            };
            Labels::from([("purpose".to_owned(), purpose.to_owned())])
        })
        // The placement rule: a unit without the range is not possible.
        .with("has-range", |purpose: &[String], part: Part| {
            let has = |unit: &Unit| {
                let mut pools = unit.customs.iter().filter(|custom| custom.kind == VIP_POOL);
                pools.any(|pool| pool.label("purpose") == Some(&*purpose[0]))
            };
            let names = part.units.into_iter().filter(has).map(|unit| unit.name);
            names.collect::<Vec<_>>()
        })
}

const TEXT: &str = "\
estate edge
device edge-1 -labels {tier edge}
device edge-2 -labels {tier edge}
role edge -labels {tier edge} -choose {has-range public}
custom acme/vip-pool lab -version 1 -labels-from ipam -on edge-1
custom acme/vip-pool web -version 1 -labels-from ipam -on edge-2
";

#[test]
fn a_kind_of_the_user_stays_in_a_snapshot_without_its_code() {
    let estate = Estate::from_text(TEXT, &functions()).unwrap();
    assert_eq!(estate.to_text().unwrap(), TEXT);
    let snapshot = estate.snapshot([]).unwrap();
    let demand = Demand::new("shop", ["edge"]);
    let placement = snapshot.place(&demand).unwrap();
    assert_eq!(placement.units("edge")[0].name, "edge-2");

    // Another program has the definition and the answers only.
    let saved = serde_json::to_string(&(&estate, snapshot.answers())).unwrap();
    let (read, answers): (Estate, Vec<_>) = serde_json::from_str(&saved).unwrap();
    let again = read.snapshot(answers).unwrap();
    assert_eq!(again.place(&demand).unwrap(), placement);
    let pools: Vec<_> = again.customs(VIP_POOL).collect();
    assert_eq!(pools.len(), 2);
    assert_eq!(pools, snapshot.customs(VIP_POOL).collect::<Vec<_>>());
    assert_eq!(again.customs("other/vip-pool").count(), 0);

    // An application that needs a new answer reports the function.
    let new = again.place(&Demand::new("office", ["edge"])).unwrap_err();
    assert!(matches!(new, Error::Asks(_)), "{new}");
}

#[test]
fn a_kind_of_the_user_needs_a_namespace_and_an_identity() {
    let mut estate = Estate::new("edge");
    estate
        .add(Device::new("edge-1"))
        .add(Role::new("edge").choose(Call::named("has-range")))
        .add(Custom::new("vip-pool", "web"))
        .add(Custom::new(VIP_POOL, "web").on(["edge-3"]))
        .add(Custom::new(VIP_POOL, "web"));
    let message = message(estate.snapshot([]));
    for fault in [
        "a kind has the form <namespace>/<kind> (custom vip-pool web",
        "no device, group or role has the name edge-3",
        "acme/vip-pool web is there twice",
    ] {
        assert!(message.contains(fault), "{message}");
    }
}
