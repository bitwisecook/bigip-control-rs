// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::{
    Call, Demand, Device, DnsZone, Endpoint, Estate, Flow, Hop, Interface, Link, Listener, Lookup,
    Nat, Network, Over, Role, Route, Snapshot, Snat, Step,
};

use crate::support::{ROLES, at, global, message, office};

fn path(hops: &[Hop]) -> Vec<String> {
    let line = |hop: &Hop| {
        let source = hop.source.map_or_default(|source| format!("{source} > "));
        format!(
            "{} {source}{} {:?} {}",
            hop.space, hop.destination, hop.does, hop.item
        )
    };
    hops.iter().map(line).collect()
}

/// The global estate, and the listeners of one application.
fn live() -> Snapshot {
    let mut estate = global();
    let shop = Demand::new("shop", ROLES).addresses([at("198.51.100.10")]);
    let shop = estate.snapshot([]).unwrap().place(&shop).unwrap();
    let address: Endpoint = at("198.51.100.10:443");
    for edge in shop.units("edge") {
        estate.add(Listener::new(edge.devices[0].as_str(), "/Common/shop").address(address));
        for app in &edge.reaches["app"] {
            estate.add(
                Listener::new(app.as_str(), "/Common/shop")
                    .address(address)
                    .space("handoff")
                    .names(["shop.example"])
                    .targets([at::<Endpoint>("192.0.2.200:8443")]),
            );
        }
    }
    estate.snapshot([]).unwrap()
}

#[test]
fn traffic_goes_through_all_tiers() {
    let snapshot = live();
    let flow = Flow::new("internet", at::<Endpoint>("198.51.100.10:443"))
        .source(at("192.0.2.77"))
        .host("Shop.Example")
        .within("site", "fra");
    let hops = snapshot.trace(&flow).unwrap();
    let mut way = vec![
        hops.iter()
            .position(|hop| hop.does == Step::Reaches)
            .unwrap(),
    ];
    while let Some(before) = hops[way[0]].after {
        way.insert(0, before);
    }
    let way: Vec<_> = way.into_iter().map(|hop| hops[hop].clone()).collect();
    let steps: Vec<_> = way
        .iter()
        .map(|hop| (hop.space.as_str(), hop.does))
        .collect();
    assert_eq!(
        steps,
        [
            ("internet", Step::Listens),
            ("handoff", Step::Listens),
            ("handoff", Step::Routes),
            ("internet", Step::Reaches),
        ],
        "{:#?}",
        path(&hops)
    );
    // The application device sends to the address of the active egress device.
    assert!(way[2].item.starts_with("fra-egress-"), "{}", way[2].item);
    assert!(way[2].item.contains(" at 10.64.0."), "{}", way[2].item);
    let source = way[3].source.unwrap().to_string();
    assert!(source.starts_with("198.18.0."), "{source}");
    assert!(hops.iter().all(|hop| !hop.item.starts_with("iad")));

    let other = Flow {
        host: Some("blog.example".to_owned()),
        ..flow
    };
    let hops = snapshot.trace(&other).unwrap();
    let last = hops.last().unwrap();
    assert_eq!(last.does, Step::Stops);
    assert_eq!(
        last.item,
        "no application at 198.51.100.10:443 has the host blog.example"
    );
}

#[test]
fn an_address_that_nobody_advertises_stops_at_the_edge() {
    let hops = live()
        .trace(&Flow::new("internet", at::<Endpoint>("198.51.100.10:80")))
        .unwrap();
    assert_eq!(
        path(&hops),
        ["internet 198.51.100.10:80 Stops no edge here advertises 198.51.100.10"]
    );
}

#[test]
fn translations_change_both_addresses() {
    let mut estate = office();
    estate
        .add(
            Listener::new("lb-a", "/Common/shop")
                .address(at::<Endpoint>("10.0.0.10:443"))
                .targets([at::<Endpoint>("10.1.0.5:8443")]),
        )
        .add(
            Snat::new("out")
                .at("lb")
                .to([at::<ipnet::IpNet>("10.0.0.2/32")]),
        )
        .add(Network::new(at::<ipnet::IpNet>("10.0.0.0/8")).space("corp"))
        .add(
            Network::new(at::<ipnet::IpNet>("10.1.0.0/24"))
                .space("corp")
                .name("servers"),
        )
        .add(
            DnsZone::new("shop.example")
                .space("internet")
                .records(Call::to(|_: String| ["203.0.113.10"])),
        );
    let snapshot = estate.snapshot([]).unwrap();
    let flow = snapshot
        .flow_to("www.shop.example", 443)
        .unwrap()
        .source(at("192.0.2.77"));
    assert_eq!(
        path(&snapshot.trace(&flow).unwrap()),
        [
            "internet 192.0.2.77 > 203.0.113.10:443 Translates public",
            "corp 192.0.2.77 > 10.0.0.10:443 Listens lb-a /Common/shop",
            "corp 10.0.0.2 > 10.1.0.5:8443 Reaches servers",
        ]
    );
    let outside = snapshot
        .publish("corp", at::<Endpoint>("10.0.0.10:443"), "internet")
        .unwrap();
    assert_eq!(outside, [at::<Endpoint>("203.0.113.10:443")]);
    assert_eq!(
        message(snapshot.resolve("shop.test")),
        "no dns-zone has records for shop.test"
    );
}

#[test]
fn a_fused_device_uses_its_second_virtual_server() {
    let mut estate = Estate::new("cloud");
    estate
        .add(Device::new("pop").space("vpc"))
        .add(Role::new("front").devices(["pop"]))
        .add(Role::new("back").devices(["pop"]))
        .add(Link::new("front", "back").over(Over::Virtual))
        .add(Interface::new("pop", "1.1").address(at::<ipnet::IpNet>("10.80.0.5/24")))
        .add(Listener::new("pop", "/Common/l4").address(at::<Endpoint>("10.80.0.9:443")))
        .add(
            Listener::new("pop", "/Common/shop")
                .names(["*.shop.example"])
                .targets([at::<Endpoint>("10.80.0.5:80")]),
        )
        .add(Listener::new("pop", "/Common/blog").names(["blog.example"]));
    let snapshot = estate.snapshot([]).unwrap();
    let flow = Flow::new("vpc", at::<Endpoint>("10.80.0.9:443")).host("www.shop.example");
    assert_eq!(
        path(&snapshot.trace(&flow).unwrap()),
        [
            "vpc 10.80.0.9:443 Listens pop /Common/l4",
            "vpc 10.80.0.9:443 Listens pop /Common/shop",
            "vpc 10.80.0.5:80 Reaches pop 1.1",
        ]
    );
}

#[test]
fn a_loop_of_routes_ends() {
    let mut estate = Estate::new("loop");
    estate.add(Device::new("a")).add(Device::new("b"));
    for (on, via) in [("a", "b"), ("b", "a")] {
        estate.add(
            Route::new(at::<ipnet::IpNet>("0.0.0.0/0"))
                .on([on])
                .via([via]),
        );
    }
    let snapshot = estate.snapshot([]).unwrap();
    let hops = snapshot
        .trace(&Flow::new("default", at::<Endpoint>("192.0.2.1")).at("a"))
        .unwrap();
    assert_eq!(hops.last().unwrap().item, "more than 16 hops");
}

#[test]
fn functions_can_do_the_translation() {
    let mut estate = Estate::new("functions");
    estate
        .add(Device::new("fw").kind("firewall"))
        .add(
            Nat::new("map")
                .at("fw")
                .outside_space("internet")
                .inside_space("corp")
                .translate(Call::to(|flow: Flow| {
                    (flow.destination.port == Some(443)).then(|| at::<Endpoint>("10.0.0.5:8443"))
                }))
                .publish(Call::to(|_: Endpoint| at::<Endpoint>("203.0.113.5:443"))),
        )
        .add(
            Network::new(at::<ipnet::IpNet>("10.0.0.0/24"))
                .space("corp")
                .name("servers"),
        )
        .add(Lookup::new("services").with(Call::to(|port: u16| (port == 443).then_some("https"))));
    let snapshot = estate.snapshot([]).unwrap();
    let trace = |to| {
        path(
            &snapshot
                .trace(&Flow::new("internet", at::<Endpoint>(to)))
                .unwrap(),
        )
    };
    assert_eq!(
        trace("203.0.113.5:443"),
        [
            "internet 203.0.113.5:443 Translates map",
            "corp 10.0.0.5:8443 Reaches servers",
        ]
    );
    assert_eq!(
        trace("203.0.113.5:80"),
        ["internet 203.0.113.5:80 Stops no route"]
    );
    let outside = snapshot
        .publish("corp", at::<Endpoint>("10.0.0.5:8443"), "internet")
        .unwrap();
    assert_eq!(outside, [at::<Endpoint>("203.0.113.5:443")]);
    assert_eq!(
        snapshot.lookup("services", &443).unwrap(),
        Some("https".to_owned())
    );
    assert_eq!(snapshot.lookup::<String>("services", &80).unwrap(), None);
    assert_eq!(snapshot.lookup::<String>("names", &80).unwrap(), None);
}

#[test]
fn the_links_give_the_tiers() {
    let architecture = global().snapshot([]).unwrap().architecture();
    let tiers: Vec<_> = architecture.tiers.iter().map(Vec::len).collect();
    assert_eq!(tiers, [2, 12, 24, 8]);
    assert_eq!(architecture.links.len(), 3);
}
