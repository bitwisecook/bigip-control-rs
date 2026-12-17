// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;

use bigip_estate::{
    Answer, AuthorityKind, Call, Carries, Configures, Demand, Device, DnsZone, Error, Estate,
    Functions, Group, Item, Limit, Link, Listener, Nat, Part, Placement, Role, Space, SyncMode,
    Unit,
};

use crate::support::{ROLES, at, global, message, office, pair};

const SHARED: &str = "198.51.100.10";

fn shop() -> Demand {
    Demand::new("shop", ROLES)
        .addresses([at(SHARED)])
        .hosts(["shop.example"])
}

fn names(placement: &Placement, role: &str) -> Vec<String> {
    placement
        .units(role)
        .iter()
        .map(|unit| unit.name.clone())
        .collect()
}

/// Devices with one label, and a role for all of them.
fn farm(labels: &[(&str, &str)], role: Role) -> Estate {
    let mut estate = Estate::new("farm");
    for (device, value) in labels {
        let device = Device::new(*device)
            .labels([("rack", *value)])
            .capacity([("tps", 100_u64)]);
        estate.add(device);
    }
    estate.add(role);
    estate
}

#[test]
fn each_tier_gets_its_units_from_the_tier_before() {
    let snapshot = global().snapshot([]).unwrap();
    let shop = snapshot.place(&shop()).unwrap();
    assert_eq!(shop.units("edge").len(), 2);
    for edge in shop.units("edge") {
        assert_eq!(edge.addresses, [at::<std::net::IpAddr>(SHARED)]);
        assert_eq!(edge.advertises, edge.addresses);
        assert_eq!(edge.reaches["app"].len(), 3, "{edge:?}");
        let site = &edge.labels["site"];
        assert!(
            edge.reaches["app"]
                .iter()
                .all(|name| name.starts_with(site))
        );
    }
    for app in shop.units("app") {
        // The edge does not change the destination address.
        assert_eq!(app.addresses, [at::<std::net::IpAddr>(SHARED)]);
        assert_eq!(app.hosts, ["shop.example"]);
        assert_eq!(app.reaches["egress"], [app.labels["egress"].clone()]);
    }
    let sources: BTreeSet<_> = shop
        .units("egress")
        .iter()
        .flat_map(|unit| &unit.sources)
        .map(ToString::to_string)
        .collect();
    assert_eq!(sources.len(), shop.units("egress").len());
    assert_eq!(shop.units("nothing"), []);

    // The egress pairs are static, so no plan writes to them.
    assert_eq!(shop.authorities.len(), 1 + 2 + 6);
    assert_eq!(shop.authorities["gtm"].kind, AuthorityKind::Dns);
    assert_eq!(shop.authorities["gtm"].writer, "gtm-a");
    let waves: Vec<_> = shop.waves.iter().map(Vec::len).collect();
    assert_eq!(waves, [6, 2, 1]);
    assert_eq!(shop.waves[2], ["gtm"]);
}

#[test]
fn all_applications_on_one_address_use_the_same_edge() {
    let snapshot = global().snapshot([]).unwrap();
    let shop = snapshot.place(&shop()).unwrap();
    let blog = snapshot
        .place(
            &Demand::new("blog", ROLES)
                .addresses([at(SHARED)])
                .hosts(["blog.example"]),
        )
        .unwrap();
    assert_eq!(names(&shop, "edge"), names(&blog, "edge"));
    assert_ne!(names(&shop, "app"), names(&blog, "app"));
}

#[test]
fn an_address_stays_on_the_device_that_has_it() {
    let mut estate = global();
    let first = estate.snapshot([]).unwrap().place(&shop()).unwrap();
    let chosen = &first.units("edge")[0].name;
    let held = ["fra-edge-1", "fra-edge-2"]
        .into_iter()
        .find(|name| name != chosen)
        .unwrap();
    estate.add(
        Listener::new(format!("{held}-b"), "/Common/old")
            .address(at::<bigip_estate::Endpoint>("198.51.100.10:80")),
    );
    let second = estate.snapshot([]).unwrap().place(&shop()).unwrap();
    assert_eq!(second.units("edge")[0].name, held);

    // An IPAM can be wrong, and then the device is correct.
    let mut items = std::mem::take(&mut estate.items);
    for item in &mut items {
        if let Item::Role(role) = item
            && role.name == "edge"
        {
            **role = role.clone().choose(Call::to(|part: Part| {
                (part.part.as_deref() == Some("fra")).then(|| vec!["fra-edge-9".to_owned()])
            }));
        }
    }
    estate.items = items;
    let third = estate.snapshot([]).unwrap().place(&shop()).unwrap();
    assert_eq!(names(&second, "edge"), names(&third, "edge"));
    let [correction] = third.corrections.as_slice() else {
        panic!("{third:?}")
    };
    assert_eq!(
        (correction.returned.as_str(), correction.correct.as_str()),
        ("fra-edge-9", held)
    );

    let moved = shop().avoid([held]);
    let reason = message(estate.snapshot([]).unwrap().place(&moved));
    assert!(
        reason.contains(&format!("{held}: the planner excludes it")),
        "{reason}"
    );
    assert!(reason.contains("none is possible"), "{reason}");
}

#[test]
fn a_drain_keeps_the_configuration_and_moves_the_clients() {
    let snapshot = global().snapshot([]).unwrap();
    let shop = shop().addresses([at(SHARED), at("203.0.113.10")]);
    let placed = snapshot.place(&shop.clone().drain(["fra"])).unwrap();
    let [fra, iad] = placed.units("edge") else {
        panic!("{placed:?}")
    };
    assert_eq!((fra.addresses.len(), fra.advertises.len()), (2, 0));
    assert_eq!(iad.advertises, [at::<std::net::IpAddr>(SHARED)]);

    let answers = &placed.units("dns")[0].answers;
    let enabled: Vec<_> = answers
        .iter()
        .map(|answer| (answer.address.to_string(), answer.enabled))
        .collect();
    assert_eq!(
        enabled,
        [
            (SHARED.to_owned(), true),
            ("203.0.113.10".to_owned(), false)
        ]
    );
    assert_eq!(answers[0].units, std::slice::from_ref(&iad.name));

    let all = snapshot.place(&shop.clone().drain(["fra", "iad"]));
    assert_eq!(
        message(all),
        "no unit can serve shop after the drain of fra, iad"
    );
    let member = snapshot.place(&shop.clone().drain(["fra-edge-1-a"]));
    assert_eq!(
        message(member),
        "fra-edge-1-a is a member of fra-edge-1, so drain the group"
    );
    let wrong = snapshot.place(&shop.drain(["lhr"]));
    assert_eq!(message(wrong), "no site, group or device has the name lhr");
}

#[test]
fn a_spread_uses_each_value_one_time() {
    let role = || Role::new("app").labels([("rack", "r1")]);
    assert_eq!(
        message(
            farm(&[("a", "r1")], role().count(2_u32))
                .snapshot([])
                .unwrap()
                .place(&Demand::new("shop", ["app"]))
        ),
        "shop must have 2 units with the role app, and only 1 is possible"
    );
    let racks = [("a", "r1"), ("b", "r1"), ("c", "r2"), ("d", "r2")];
    let estate = farm(&racks, Role::new("app").count(2_u32).spread("rack"));
    let placed = estate
        .snapshot([])
        .unwrap()
        .place(&Demand::new("shop", ["app"]))
        .unwrap();
    let used: BTreeSet<_> = placed
        .units("app")
        .iter()
        .map(|unit| &unit.labels["rack"])
        .collect();
    assert_eq!(used.len(), 2);

    // A unit that a limit refuses does not use its rack.
    let mut estate = farm(
        &racks,
        Role::new("app")
            .count(2_u32)
            .spread("rack")
            .prefer(Call::to(
                |unit: Unit| if unit.name == "a" { 1.0 } else { 0.0 },
            )),
    );
    estate.add(Limit::new("small").on(["a"]).amounts([("tps", 5_u64)]));
    let demand = Demand::new("shop", ["app"]).need("app", "tps", 10);
    let placed = estate.snapshot([]).unwrap().place(&demand).unwrap();
    assert!(names(&placed, "app").contains(&"b".to_owned()));
}

#[test]
fn devices_share_the_capacity_of_a_limit() {
    let mut estate = Estate::new("tenants");
    for (name, used) in [("a", 30_u64), ("b", 40), ("c", 0)] {
        let chassis = if name == "c" { "two" } else { "one" };
        estate.add(
            Device::new(name)
                .labels([("chassis", chassis)])
                .capacity([("tps", 100_u64)])
                .used([("tps", used)]),
        );
    }
    estate.add(Role::new("app"));
    estate.add(
        Limit::new("hardware")
            .per("chassis")
            .amounts([("tps", 100_u64)]),
    );
    let place = |estate: &Estate, tps| {
        let demand = Demand::new("shop", ["app"]).need("app", "tps", tps);
        estate.snapshot([]).unwrap().place(&demand)
    };
    // The chassis has 30 left, so one of its two tenants gets the application.
    assert_eq!(names(&place(&estate, 20).unwrap(), "app").len(), 2);
    assert_eq!(names(&place(&estate, 40).unwrap(), "app"), ["c"]);

    estate.add(Limit::new("licence").amounts([("tps", 90_u64)]));
    let reason = message(place(&estate, 40));
    assert!(
        reason.contains("c: limit licence leaves 20 tps"),
        "{reason}"
    );
    assert!(
        reason.contains("limit hardware leaves 30 tps on chassis one"),
        "{reason}"
    );
}

#[test]
fn a_limit_divides_the_changes() {
    let mut estate = farm(
        &[("a", "r1"), ("b", "r1"), ("c", "r2"), ("d", "r3")],
        Role::new("app"),
    );
    estate.add(Limit::new("rack").per("rack").amounts([("changes", 1_u64)]));
    let waves = |estate: &Estate| {
        let placed = estate
            .snapshot([])
            .unwrap()
            .place(&Demand::new("shop", ["app"]))
            .unwrap();
        assert_eq!(
            placed.waves.iter().flatten().collect::<BTreeSet<_>>().len(),
            4
        );
        // a and b are in one rack.
        let has = |wave: &Vec<String>, name: &str| wave.iter().any(|unit| unit == name);
        assert!(
            !placed
                .waves
                .iter()
                .any(|wave| has(wave, "a") && has(wave, "b"))
        );
        placed.waves.iter().map(Vec::len).collect::<Vec<_>>()
    };
    assert_eq!(waves(&estate), [3, 1]);
    estate.add(Limit::new("total").amounts([("changes", 2_u64)]));
    assert!(waves(&estate).iter().all(|wave| *wave <= 2));
}

#[test]
fn the_units_of_the_last_plan_are_first_and_need_no_more_capacity() {
    let mut estate = farm(&[("a", "r1"), ("b", "r1")], Role::new("app").count(1_u32));
    estate.add(
        Device::new("full")
            .capacity([("tps", 100_u64)])
            .used([("tps", 95_u64)]),
    );
    let snapshot = estate.snapshot([]).unwrap();
    let demand = Demand::new("shop", ["app"]).need("app", "tps", 10);
    let kept = snapshot.place(&demand.clone().keep(["full"])).unwrap();
    assert_eq!(names(&kept, "app"), ["full"]);
    let moved = snapshot.place(&demand.avoid(["a"])).unwrap();
    assert_eq!(names(&moved, "app"), ["b"]);
}

#[test]
fn a_pair_has_the_labels_and_the_capacity_of_both_members() {
    let mut estate = Estate::new("stretched");
    for (name, rack, used) in [("a", "r1", 10_u64), ("b", "r2", 60)] {
        estate.add(
            Device::new(name)
                .labels([("rack", rack), ("ring", "stable")])
                .capacity([("tps", 100_u64)])
                .used([("tps", used)]),
        );
    }
    estate.add(Group::new("lb").members(["a", "b"]));
    let placed = estate
        .snapshot([])
        .unwrap()
        .place(&Demand::new("shop", ["lb"]))
        .unwrap();
    let [unit] = placed.units("lb") else {
        panic!("{placed:?}")
    };
    assert_eq!(unit.labels.keys().collect::<Vec<_>>(), ["ring"]);
    assert_eq!(unit.free["tps"], 40);
    // The members do not synchronise, so each has its own writer.
    assert_eq!(placed.authorities.keys().collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn one_device_can_have_two_sorts_of_configuration() {
    let mut estate = Estate::new("small");
    estate
        .add(Device::new("one"))
        .add(Role::new("dns").configures(Configures::Gtm));
    let snapshot = estate.snapshot([]).unwrap();
    let placed = snapshot
        .place(&Demand::new("shop", ["dns", "one"]))
        .unwrap();
    let kinds: Vec<_> = placed
        .authorities
        .iter()
        .map(|(name, authority)| (name.as_str(), authority.kind))
        .collect();
    assert_eq!(
        kinds,
        [("one", AuthorityKind::Dns), ("one/ltm", AuthorityKind::Ltm)]
    );
    assert_eq!(placed.waves, [["one"]]);
}

#[test]
fn dns_gives_the_address_of_the_clients() {
    let snapshot = office().snapshot([]).unwrap();
    let shop = Demand::new("shop", ["gtm", "lb"]).addresses([at("10.0.0.10")]);
    let placed = snapshot.place(&shop).unwrap();
    let [answer] = placed.units("gtm")[0].answers.as_slice() else {
        panic!("{placed:?}")
    };
    assert_eq!(answer.address.to_string(), "203.0.113.10");
    assert_eq!(answer.translation, Some(at("10.0.0.10")));

    // Clients of an internal zone use the address on the device.
    let wiki = shop.clone().hosts(["wiki.CORP.example"]);
    let placed = snapshot.place(&wiki).unwrap();
    assert_eq!(placed.units("gtm")[0].answers[0].translation, None);

    let outside = shop.addresses([at("10.0.0.200")]);
    let reason = "no translation gives 10.0.0.200 an address in internet (lb)";
    assert_eq!(message(snapshot.place(&outside)), reason);
    // Without DNS, nobody must know the public address.
    let internal = Demand {
        roles: vec!["lb".to_owned()],
        ..outside
    };
    assert!(
        snapshot.place(&internal).unwrap().units("lb")[0]
            .published
            .is_empty()
    );
}

#[test]
fn a_translation_of_one_port_publishes_the_address() {
    let mut estate = Estate::new("shop");
    estate
        .add(Device::new("lb").space("corp"))
        .add(Device::new("gtm"))
        .add(
            Role::new("dns")
                .devices(["gtm"])
                .configures(Configures::Gtm),
        )
        .add(Link::new("dns", "lb").carries(Carries::Dns));
    for (name, port) in [("web", 443), ("mail", 25)] {
        estate.add(
            Nat::new(name)
                .outside(at::<std::net::IpAddr>("203.0.113.1"))
                .inside(at::<std::net::IpAddr>("10.0.0.5"))
                .outside_port(port)
                .inside_port(port + 8000)
                .outside_space("internet")
                .inside_space("corp"),
        );
    }
    let snapshot = estate.snapshot([]).unwrap();
    let demand = Demand::new("shop", ["dns", "lb"]).addresses([at("10.0.0.5")]);
    let placed = snapshot.place(&demand).unwrap();
    assert_eq!(placed.units("dns")[0].answers.len(), 1);
    let web = snapshot
        .publish(
            "corp",
            at::<bigip_estate::Endpoint>("10.0.0.5:8443"),
            "internet",
        )
        .unwrap();
    assert_eq!(web, [at::<bigip_estate::Endpoint>("203.0.113.1:443")]);
}

#[test]
fn a_host_name_gives_the_address_on_the_device() {
    let mut estate = office();
    estate.add(
        DnsZone::new("shop.example")
            .space("internet")
            .records(Call::to(|host: String| {
                (host == "www.shop.example").then_some("203.0.113.5")
            })),
    );
    let snapshot = estate.snapshot([]).unwrap();
    let place = |host: &str| snapshot.place(&Demand::new("shop", ["lb"]).hosts([host]));
    let placed = place("www.shop.example").unwrap();
    assert_eq!(
        placed.units("lb")[0].addresses,
        [at::<std::net::IpAddr>("10.0.0.5")]
    );
    assert!(message(place("api.shop.example")).contains("gives no address for api.shop.example"));
    let unknown = "shop gives no address, and no dns-zone has records for shop.test";
    assert_eq!(message(place("shop.test")), unknown);
}

#[test]
fn the_user_can_give_each_unit_its_own_address() {
    let mut estate = farm(
        &[("a", "r1"), ("b", "r2")],
        Role::new("pop").address(Call::to(|unit: Unit| {
            (unit.name == "a").then_some("192.0.2.7")
        })),
    );
    estate.add(Space::new("default"));
    let placed = estate
        .snapshot([])
        .unwrap()
        .place(&Demand::new("shop", ["pop"]))
        .unwrap();
    assert_eq!(placed.unaddressed, ["b"]);
    let units = placed.units("pop");
    assert_eq!(units[0].addresses, [at::<std::net::IpAddr>("192.0.2.7")]);
    assert_eq!(units[1].addresses.len(), 0);
}

#[test]
fn the_host_can_answer_all_questions() {
    let functions = Functions::new()
        .hosted("ring")
        .hosted("score")
        .hosted("pick");
    let mut estate = farm(
        &[("a", "r1"), ("b", "r1"), ("c", "r2")],
        Role::new("app")
            .count(1_u32)
            .matching(Call::named("ring").with(["stable"]))
            .prefer(Call::named("score"))
            .choose(Call::named("pick")),
    );
    estate.bind(&functions);
    let demand = Demand::new("shop", ["app"]);
    let mut answers: Vec<Answer> = Vec::new();
    let mut rounds = Vec::new();
    let placed = loop {
        let result = estate
            .snapshot(answers.clone())
            .and_then(|snapshot| Ok((snapshot.place(&demand)?, snapshot.answers())));
        let questions = match result {
            Ok((placed, all)) => {
                assert_eq!(all.len(), answers.len());
                break placed;
            }
            Err(Error::Asks(questions)) => questions,
            Err(error) => panic!("{error}"),
        };
        rounds.push(questions.len());
        answers.extend(questions.into_iter().map(|question| {
            let answer = match question.call.name() {
                "ring" => (question.input["name"] != "c").into(),
                "score" => u32::from(question.input["name"] == "b").into(),
                _ => vec![question.input["units"][0]["name"].clone()].into(),
            };
            Answer { question, answer }
        }));
    };
    assert_eq!(names(&placed, "app"), ["b"]);
    // Each round has all the questions of one step.
    assert_eq!(rounds, [3, 2, 1]);
    let saved = estate.snapshot(answers).unwrap();
    assert_eq!(saved.place(&demand).unwrap(), placed);
}

#[test]
fn an_error_of_a_function_arrives_with_its_source() {
    let role = Role::new("app").prefer(Call::try_to(|unit: Unit| {
        Err::<f64, _>(std::io::Error::other(format!("no data for {}", unit.name)))
    }));
    let error = farm(&[("a", "r1")], role)
        .snapshot([])
        .unwrap()
        .place(&Demand::new("shop", ["app"]))
        .unwrap_err();
    let Error::Function { point, source, .. } = error else {
        panic!("{error}")
    };
    assert_eq!(point, "role prefer");
    assert!(source.downcast_ref::<std::io::Error>().is_some());
}

#[test]
fn a_demand_with_a_fault_gives_the_reason() {
    let snapshot = global().snapshot([]).unwrap();
    let faults = [
        (
            Demand::new("shop", ["web"]),
            "no role, group or device has the name web",
        ),
        (
            Demand::new("shop", ["app", "app"]),
            "the role app is there twice",
        ),
        (
            Demand::new("shop", ["edge"]),
            "shop gives no address, and the role edge selects by address",
        ),
        (
            Demand::new("shop", ["edge"]).addresses([at("192.0.2.1")]),
            "no route sends 192.0.2.1 to the role edge",
        ),
        (
            Demand::new("shop", ["app"]).need("edge", "tps", 1),
            "shop gives its needs for edge, and does not use that role",
        ),
        (
            Demand::new("shop", ["app"]).label("site", "lhr"),
            "no unit has the role app with site lhr",
        ),
        (
            Demand::new("shop", ["app"])
                .label("site", "fra")
                .need("app", "tps", 1),
            "shop must have 3 units with the role app in fra, and none is possible: \
             fra-app-1: 0 tps of 1, fra-app-2: 0 tps of 1, fra-app-3: 0 tps of 1, and 9 more",
        ),
    ];
    for (demand, reason) in faults {
        assert_eq!(message(snapshot.place(&demand)), reason);
    }
}

#[test]
fn a_definition_with_faults_gives_all_of_them() {
    let mut estate = Estate::new("wrong");
    let lb = pair(&mut estate, "lb", |device| device.site("lhr").space("corp"));
    estate
        .add(Space::new("internet"))
        .add(lb.writer("lb-c"))
        .add(
            Group::new("other")
                .members(["lb-a", "lb-x"])
                .sync(SyncMode::Manual),
        )
        .add(Device::new("lb-b"))
        .add(Link::new("lb", "web").within("rack"))
        .add(
            Nat::new("half")
                .outside(at::<ipnet::IpNet>("203.0.113.0/24"))
                .inside(at::<ipnet::IpNet>("10.0.0.0/25")),
        );
    let found = message(estate.snapshot([]));
    for fault in [
        "no space has the name corp",
        "no site has the name lhr",
        "the writer lb-c is not a member",
        "no device has the name lb-x",
        "lb-a is in lb and in other",
        "lb-b is there twice",
        "no device, group or role has the name web",
        "no device has the label rack",
        "203.0.113.0/24 and 10.0.0.0/25 have different sizes",
    ] {
        assert!(found.contains(fault), "{fault} is not in:\n{found}");
    }
    assert!(found.contains("placement.rs:"), "{found}");
}
