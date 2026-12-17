// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_estate::{
    Action, Call, Change, Demand, Device, Endpoint, Error, Estate, Folder, Listener, Management,
    Network, Placement, Role, RoleBy, Rule, Snapshot, Space, SyncMode, Violation,
};

use crate::support::{ROLES, at, global, office, pair};

/// One pair with a folder and a space for each customer.
fn provider() -> Estate {
    let mut estate = Estate::new("provider");
    let shared = pair(&mut estate, "shared", |device| device.space("management"));
    estate
        .add(Space::new("management"))
        .add(shared.sync(SyncMode::Manual));
    for (number, name) in (1_u32..).zip(["acme", "globex"]) {
        estate
            .add(Space::new(name).route_domain(number))
            .add(
                Network::new(at::<ipnet::IpNet>("10.0.0.0/8"))
                    .space(name)
                    .name(format!("{name}-servers")),
            )
            .add(
                Role::new(name)
                    .devices(["shared"])
                    .folder(format!("/{name}"))
                    .space(name),
            );
    }
    estate
}

fn place(snapshot: &Snapshot, role: &str) -> Placement {
    snapshot.place(&Demand::new("portal", [role])).unwrap()
}

fn violations(result: Result<(), Error>) -> Vec<Violation> {
    match result {
        Ok(()) => Vec::new(),
        Err(Error::Rules(violations)) => violations,
        Err(error) => panic!("{error}"),
    }
}

fn messages(result: Result<(), Error>) -> Vec<String> {
    violations(result)
        .into_iter()
        .map(|violation| violation.message)
        .collect()
}

#[test]
fn a_customer_changes_only_its_own_folder() {
    let snapshot = provider().snapshot([]).unwrap();
    let portal = place(&snapshot, "acme");
    assert_eq!(portal.units("acme")[0].route_domain, Some(1));
    let check = |change| snapshot.check(&portal, &[change]);

    let pool = Change::new(Action::Create, "shared", "ltm pool", "/acme/portal")
        .uses(["/Common/http", "/acme/monitor"])
        .members([at("10.2.0.9:8443"), at("10.2.0.10%1:8443")]);
    check(pool.clone()).unwrap();
    // The default route domain of the partition is not 0.
    assert_eq!(
        messages(check(pool.clone().members([at("10.2.0.9%0:8443")]))),
        ["/acme/portal has the member 10.2.0.9%0:8443, which is in management and not in acme"]
    );

    let found = violations(check(Change {
        path: "/Common/http-xff".to_owned(),
        ..pool.clone()
    }));
    assert_eq!(
        found,
        [Violation {
            rule: "acme".to_owned(),
            message: "/Common/http-xff is not in /acme, so portal cannot create it".to_owned(),
            application: Some("portal".to_owned()),
            unit: Some("shared".to_owned()),
            object: Some("/Common/http-xff".to_owned()),
        }]
    );
    assert_eq!(
        messages(check(pool.clone().uses(["/globex/tls", "/acmeco/tls"]))),
        [
            "/acme/portal uses /globex/tls, and only /acme and /Common are possible",
            "/acme/portal uses /acmeco/tls, and only /acme and /Common are possible",
        ]
    );
    assert_eq!(
        messages(check(
            pool.clone()
                .members([at("10.2.0.9%2:8443"), at("10.2.0.9%7:8443")])
        )),
        [
            "/acme/portal has the member 10.2.0.9%2:8443, which is in globex and not in acme",
            "/acme/portal has the member 10.2.0.9%7:8443, which is in no space and not in acme",
        ]
    );
    assert_eq!(
        messages(check(Change {
            unit: "other".to_owned(),
            ..pool
        })),
        ["other is not in the placement of portal"]
    );
}

#[test]
fn an_address_has_one_unit_in_each_part() {
    let snapshot = global().snapshot([]).unwrap();
    let shop = Demand::new("shop", ROLES).addresses([at("198.51.100.10")]);
    let shop = snapshot.place(&shop).unwrap();
    let holder = &shop.units("edge")[0].name;
    let names = ["fra-edge-1", "fra-edge-2"];
    let other = names.into_iter().find(|name| name != holder).unwrap();
    let change = |unit: &str| {
        Change::new(Action::Create, unit, "ltm virtual", "/Common/shop")
            .address(at("198.51.100.10:443"))
    };
    snapshot
        .check(&shop, &[change(holder), change(&format!("{holder}-a"))])
        .unwrap();
    let [found] = &violations(snapshot.check(&shop, &[change(other)]))[..] else {
        panic!("one fault")
    };
    assert_eq!(found.rule, "edge");
    let expected = format!("198.51.100.10 is on {holder} in fra, so {other} cannot have it");
    assert_eq!(found.message, expected);

    let egress = &shop.units("egress")[0].name;
    let snat = Change::new(
        Action::Modify,
        egress.as_str(),
        "ltm snatpool",
        "/Common/out",
    );
    let expected = format!("a plan does not change {egress}, because the role egress is static");
    assert_eq!(messages(snapshot.check(&shop, &[snat])), [expected]);
}

#[test]
fn devices_that_have_an_address_two_times_stop_the_placement() {
    let mut estate = global();
    for (device, port) in [
        ("fra-edge-1-a", 443),
        ("fra-edge-3-b", 80),
        ("iad-edge-1-a", 443),
    ] {
        let address = Endpoint::new(at("198.51.100.10"), Some(port));
        estate.add(Listener::new(device, "/Common/shop").address(address));
    }
    let snapshot = estate.snapshot([]).unwrap();
    let place = |address| {
        snapshot
            .place(&Demand::new("shop", ["edge"]).addresses([at(address)]))
            .map(|_| ())
    };
    let message = "198.51.100.10 is on fra-edge-1 and on fra-edge-3 in fra, \
                   and the role edge permits one unit";
    assert_eq!(messages(place("198.51.100.10")), [message]);
    place("198.51.100.11").unwrap();
}

#[test]
fn a_folder_of_another_team_stays_as_it_is() {
    let mut estate = office();
    estate
        .add(Folder::new("/Common/waf").owner("security"))
        .add(Folder::new("/Common/waf/shop").management(Management::Delegated))
        .add(Folder::new("/Common/old").on(["gtm"]));
    let snapshot = estate.snapshot([]).unwrap();
    let shop = snapshot.place(&Demand::new("shop", ["lb"])).unwrap();
    let check = |path: &str| {
        let change = Change::new(Action::Modify, "lb", "asm policy", path);
        messages(snapshot.check(&shop, &[change]))
    };
    assert_eq!(
        check("/Common/waf/base"),
        ["/Common/waf/base is in /Common/waf, which security owns"]
    );
    for path in ["/Common/waf/shop/api", "/Common/waffle", "/Common/old/pool"] {
        assert!(check(path).is_empty(), "{path}");
    }
}

#[test]
fn a_rule_of_the_user_gets_the_facts_of_the_change() {
    let mut estate = provider();
    estate.add(
        Network::new(at::<ipnet::IpNet>("10.9.0.0/16"))
            .space("acme")
            .name("management"),
    );
    estate.add(Rule::new("servers").change(Call::to(|change: Change| {
        assert_eq!(change.application.as_deref(), Some("portal"));
        assert_eq!(
            (change.role.as_deref(), change.space.as_deref()),
            (Some("acme"), Some("acme"))
        );
        let members = change.members.into_iter();
        let wrong = members.filter(|member| member.network.as_deref() == Some("management"));
        wrong
            .map(|member| format!("{} is a management address", member.address))
            .collect::<Vec<_>>()
    })));
    let snapshot = estate.snapshot([]).unwrap();
    let portal = place(&snapshot, "acme");
    let change = Change::new(Action::Modify, "shared-a", "ltm pool", "/acme/portal")
        .members([at("10.2.0.9:8443"), at("10.9.0.9:8443")]);
    let found = violations(snapshot.check(&portal, &[change]));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rule, "servers");
    assert_eq!(found[0].message, "10.9.0.9 is a management address");
}

#[test]
fn rules_examine_devices_and_placements() {
    let version = |device: BTreeMap<String, serde_json::Value>| {
        (device["version"] != "21.0").then(|| format!("{} is old", device["name"]))
    };
    let mut estate = Estate::new("rules");
    estate
        .add(Device::new("a").version("21.0"))
        .add(Device::new("b").version("17.1"))
        .add(Rule::new("version").device(Call::to(version)));
    let Err(Error::Rules(found)) = estate.snapshot([]) else {
        panic!("a device is old")
    };
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].unit.as_deref(), found[0].message.as_str()),
        (Some("b"), "\"b\" is old")
    );

    let mut estate = office();
    estate.add(Rule::new("two").placement(Call::to(|placement: Placement| {
        (placement.roles.len() < 2).then_some("an application must have two roles")
    })));
    let snapshot = estate.snapshot([]).unwrap();
    snapshot.place(&Demand::new("shop", ["gtm", "lb"])).unwrap();
    let Err(Error::Rules(found)) = snapshot.place(&Demand::new("shop", ["lb"])) else {
        panic!("one role is not sufficient")
    };
    assert_eq!(found[0].application.as_deref(), Some("shop"));
}

#[test]
fn a_role_that_selects_by_address_has_one_unit() {
    let mut estate = office();
    estate.add(
        Role::new("edge")
            .devices(["lb"])
            .by(RoleBy::Address)
            .count(2_u32),
    );
    let snapshot = estate.snapshot([]).unwrap();
    let demand = Demand::new("shop", ["edge"]).addresses([at("10.0.0.5")]);
    assert_eq!(
        snapshot.place(&demand).unwrap_err().to_string(),
        "the role edge selects by address, so its count cannot be more than 1"
    );
}
