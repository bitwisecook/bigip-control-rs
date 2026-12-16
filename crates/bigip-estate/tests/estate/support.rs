// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{fmt::Debug, str::FromStr};

use bigip_estate::{
    Advertise, Carries, Configures, Device, DnsZone, Error, Estate, Group, Link, LinkBy,
    Management, Nat, Network, Role, RoleBy, Route, Site, Snat, SyncMode,
};

pub const SITES: [&str; 2] = ["fra", "iad"];
pub const ROLES: [&str; 4] = ["dns", "edge", "app", "egress"];

/// Reads an address, a prefix or an endpoint.
pub fn at<T: FromStr<Err: Debug>>(text: &str) -> T {
    text.parse().unwrap()
}

pub fn message<T: Debug>(result: Result<T, Error>) -> String {
    result.unwrap_err().to_string()
}

pub fn pair(estate: &mut Estate, name: &str, device: impl Fn(Device) -> Device) -> Group {
    let members = ["a", "b"].map(|member| format!("{name}-{member}"));
    for member in &members {
        estate.add(device(Device::new(member.as_str())));
    }
    Group::new(name).members(members).sync(SyncMode::Automatic)
}

/// One pair behind the firewall of the administrator, and a DNS pair.
pub fn office() -> Estate {
    let mut estate = Estate::new("office");
    let lb = pair(&mut estate, "lb", |device| device.space("corp"));
    let dns = pair(&mut estate, "gtm", |device| device.space("corp")).configures(Configures::Gtm);
    estate
        .add(lb)
        .add(dns)
        .add(Device::new("fw").kind("firewall"))
        .add(Link::new("gtm", "lb").carries(Carries::Dns))
        .add(
            Nat::new("public")
                .at("fw")
                .outside(at::<ipnet::IpNet>("203.0.113.0/28"))
                .inside(at::<ipnet::IpNet>("10.0.0.0/28"))
                .outside_space("internet")
                .inside_space("corp"),
        )
        .add(DnsZone::new("example.com").by("gtm").space("internet"))
        .add(DnsZone::new("corp.example").by("gtm").space("corp"));
    estate
}

/// Two sites. Each has three edge pairs with anycast addresses, 12 application
/// devices in two groups, and an egress pair for each group.
pub fn global() -> Estate {
    let mut estate = Estate::new("global");
    let gtm = pair(&mut estate, "gtm", |device| device).configures(Configures::Gtm);
    estate.add(gtm);
    for site in SITES {
        estate.add(Site::new(site));
        for number in 1..=3 {
            let edge = pair(&mut estate, &format!("{site}-edge-{number}"), |device| {
                device
                    .site(site)
                    .space("internet")
                    .labels([("tier", "edge")])
            });
            estate.add(edge);
        }
        for number in 1..=12 {
            let egress = format!("{site}-egress-{}", number % 2 + 1);
            estate.add(
                Device::new(format!("{site}-app-{number}"))
                    .site(site)
                    .space("handoff")
                    .labels([("tier", "app"), ("egress", egress.as_str())]),
            );
        }
        for number in 1..=2 {
            let name = format!("{site}-egress-{number}");
            let egress = pair(&mut estate, &name, |device| {
                device
                    .site(site)
                    .space("inside")
                    .labels([("tier", "egress"), ("egress", name.as_str())])
            });
            let index = if site == "fra" { number } else { number + 2 };
            let outside: ipnet::IpNet = at(&format!("198.18.0.{}/28", index * 16));
            estate
                .add(egress.floating(at::<std::net::IpAddr>(&format!("10.64.0.{index}"))))
                .add(Snat::new(name.as_str()).at(name.as_str()).to([outside]));
        }
    }
    let role = |name: &'static str, tier| Role::new(name).labels([("tier", tier)]).per("site");
    estate
        .add(
            Role::new("dns")
                .devices(["gtm"])
                .configures(Configures::Gtm),
        )
        .add(role("edge", "edge").by(RoleBy::Address).count(1_u32))
        .add(role("app", "app").count(3_u32).folder("/Common"))
        .add(role("egress", "egress").management(Management::Static))
        .add(Link::new("dns", "edge").carries(Carries::Dns))
        .add(
            Link::new("edge", "app")
                .within("site")
                .by(LinkBy::Host)
                .into_space("handoff")
                .same_address(),
        )
        .add(
            Link::new("app", "egress")
                .within("egress")
                .into_space("inside"),
        )
        .add(
            Route::new(at::<ipnet::IpNet>("0.0.0.0/0"))
                .space("handoff")
                .via(["egress"])
                .into_space("internet"),
        )
        .add(
            Network::new(at::<ipnet::IpNet>("0.0.0.0/0"))
                .name("internet")
                .space("internet"),
        );
    // Each site has its own anycast address, and the two sites share another.
    for (prefix, sites) in [
        ("198.51.100.0/24", &SITES[..]),
        ("203.0.113.0/25", &SITES[..1]),
        ("203.0.113.128/25", &SITES[1..]),
    ] {
        for site in sites {
            estate.add(
                Route::new(at::<ipnet::IpNet>(prefix))
                    .space("internet")
                    .via(["edge"])
                    .within([("site", *site)])
                    .source("bgp")
                    .advertise(Advertise::Address),
            );
        }
    }
    estate
}
