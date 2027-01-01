// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The facts that a loaded view gives from each source: an SCF, a UCS, a
//! `QKView` and REST.

use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::driver::rest::RestDriver;
use bigip_control::model::{self, cli, gtm, ltm};
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, FieldState, ObjectRef, Origin, Value, View};
use bigip_transport_fixture::{Device, gtm::KINDS, gtm::object};
use serde_json::{Value as Json, json};

const RULE: &str = "when HTTP_REQUEST {\n    pool /P/checkout\n}";
const DNS_RULE: &str = "when DNS_REQUEST {\n    host 192.0.2.1\n}";
const SCRIPT: &str = "proc script::run {} {\n    puts done\n}";

const DNS_OBJECTS: &str = "\
gtm pool a /P/answers {
    members {
        /Common/edge:/P/blue {
            member-order 0
        }
        /Common/edge:/P/green {
            member-order 1
        }
    }
}
gtm wideip a /P/www.example.net {
    pools {
        /P/answers {
            order 0
            ratio 3
        }
        /P/spare {
            order 1
            ratio 1
        }
    }
}
gtm server /Common/edge {
    virtual-servers {
        /P/blue {
            destination 192.0.2.1:443
        }
        /P/green {
            destination 192.0.2.2:443
        }
    }
}
";

fn device(driver: impl Into<Driver>) -> blocking::Device {
    blocking::Adaptor::open([("edge", driver.into())], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

fn tar_gzip(path: &str, text: &str) -> Vec<u8> {
    use flate2::{Compression, write::GzEncoder};
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o600);
    header.set_size(text.len() as u64);
    header.set_cksum();
    tar.append_data(&mut header, path, text.as_bytes()).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

fn archive(format: Format, text: &str, keys: &[ObjectRef]) -> View {
    let bytes = match format {
        Format::Scf => text.as_bytes().to_vec(),
        _ => tar_gzip("config/bigip.conf", text),
    };
    let driver = ArchiveDriver::new(Connection::bytes("archive", bytes));
    device(Driver::archive(&driver, Some(format), None))
        .load(&Call::new(), keys)
        .unwrap()
}

/// The same objects from each archive format.
fn archives(text: &str, keys: &[ObjectRef]) -> Vec<(Format, View)> {
    [Format::Scf, Format::Ucs, Format::Qkview]
        .map(|format| (format, archive(format, text, keys)))
        .into()
}

fn rest(objects: &[(&str, &str, Json)]) -> (Device, blocking::Device) {
    let fixture = Device::with_pool("/P/checkout", &[]);
    for (kind, name, fields) in objects {
        let reply = object(kind, name, 100, fields);
        let mut state = fixture.state();
        if KINDS.contains(kind) {
            let objects = state.gtm.entry((*kind).into()).or_default();
            objects.insert((*name).into(), reply);
        } else {
            let path = format!("/mgmt/tm/{kind}/{}", name.replace('/', "~"));
            state.replies.insert(path, reply);
        }
    }
    let driver = RestDriver::new(Connection::exchange(fixture.clone()));
    (fixture, device(driver))
}

#[test]
fn the_typed_source_of_a_rule_is_the_source_that_each_driver_gives() -> Result<(), Error> {
    let rule = ObjectRef::new("ltm/rule", "/P/web");
    let dns_rule = ObjectRef::new("gtm/rule", "/P/dns");
    let script = ObjectRef::new("cli/script", "/P/drain");
    let text = format!(
        "ltm rule /P/web {{\n{RULE}\n}}\ngtm rule /P/dns {{\n{DNS_RULE}\n}}\ncli script /P/drain {{\n{SCRIPT}\n}}\n"
    );
    for (format, view) in archives(&text, &[rule.clone(), dns_rule.clone(), script.clone()]) {
        let web: ltm::Rule = model::get(&view, &rule)?;
        assert_eq!(web.definition()?.as_deref(), Some(RULE), "{format:?}");
        let dns: gtm::Rule = model::get(&view, &dns_rule)?;
        assert_eq!(dns.definition()?.as_deref(), Some(DNS_RULE), "{format:?}");
        let drain: cli::Script = model::get(&view, &script)?;
        assert_eq!(drain.definition()?.as_deref(), Some(SCRIPT), "{format:?}");
    }
    let (_, device) = rest(&[
        ("ltm/rule", "/P/web", json!({"apiAnonymous": RULE})),
        ("gtm/rule", "/P/dns", json!({"apiAnonymous": DNS_RULE})),
    ]);
    let view = device.load(&Call::new(), &[rule.clone(), dns_rule.clone()])?;
    let web: ltm::Rule = model::get(&view, &rule)?;
    assert_eq!(web.definition()?.as_deref(), Some(RULE));
    let dns: gtm::Rule = model::get(&view, &dns_rule)?;
    assert_eq!(dns.definition()?.as_deref(), Some(DNS_RULE));
    Ok(())
}

#[test]
fn a_typed_edit_of_a_rule_changes_its_source() -> Result<(), Error> {
    let rule = ObjectRef::new("ltm/rule", "/P/web");
    let (fixture, device) = rest(&[("ltm/rule", "/P/web", json!({"apiAnonymous": RULE}))]);
    let changed = RULE.replace("checkout", "spare");
    let mut tx = device.transaction(None);
    ltm::RuleEdit::new(&mut tx, &rule)?.set_definition(changed.as_str());
    tx.load(&Call::new())?;
    tx.commit(&Call::new())?;
    assert_eq!(
        fixture.state().gtm["ltm/rule"]["/P/web"]["apiAnonymous"],
        changed
    );
    Ok(())
}

#[test]
fn a_rule_that_differs_only_at_its_ends_is_not_written_again() -> Result<(), Error> {
    let rule = ObjectRef::new("ltm/rule", "/P/web");
    let (fixture, device) = rest(&[("ltm/rule", "/P/web", json!({"apiAnonymous": RULE}))]);
    let mut tx = device.transaction(None);
    ltm::RuleEdit::new(&mut tx, &rule)?.set_definition(format!("\n\n  {RULE} \n\n"));
    tx.load(&Call::new())?;
    assert_eq!(tx.preview().units.len(), 0);

    let sent = format!("\n{}\n", RULE.replace("    pool", "  pool"));
    let mut tx = device.transaction(None);
    ltm::RuleEdit::new(&mut tx, &rule)?.set_definition(sent.as_str());
    tx.load(&Call::new())?;
    assert_eq!(tx.preview().units.len(), 1);
    tx.commit(&Call::new())?;
    assert_eq!(
        fixture.state().gtm["ltm/rule"]["/P/web"]["apiAnonymous"],
        sent
    );
    Ok(())
}

/// The entries of an object: the kind, the name and the values that the source
/// states.
fn entries(view: &View, key: &ObjectRef) -> Vec<(String, String, String)> {
    view.observation(key)
        .unwrap()
        .parts
        .values()
        .map(|part| {
            let known: Vec<_> = part
                .fields
                .iter()
                .filter_map(|(name, state)| match state {
                    FieldState::Known {
                        value,
                        origin: Origin::Explicit,
                    } => Some(format!("{name}={value}")),
                    _ => None,
                })
                .collect();
            assert_eq!(part.key.parent.as_deref(), Some(key));
            (
                part.key.kind.path(),
                part.key.name.as_deref().unwrap_or_default().to_owned(),
                known.join(" "),
            )
        })
        .collect()
}

#[test]
fn each_driver_gives_the_entries_of_dns_objects_as_typed_parts() {
    let pool = ObjectRef::new("gtm/pool/a", "/P/answers");
    let wide_ip = ObjectRef::new("gtm/wideip/a", "/P/www.example.net");
    let server = ObjectRef::new("gtm/server", "/Common/edge");
    let keys = [pool.clone(), wide_ip.clone(), server.clone()];
    let part = |kind: &str, name: &str, known: &str| (kind.into(), name.into(), known.into());
    let check = |view: &View, source: &str| {
        assert_eq!(
            entries(view, &pool),
            [
                part(
                    "gtm/pool/a/members",
                    "/Common/edge:/P/blue",
                    "member-order=0"
                ),
                part(
                    "gtm/pool/a/members",
                    "/Common/edge:/P/green",
                    "member-order=1"
                ),
            ],
            "{source}"
        );
        assert_eq!(
            entries(view, &wide_ip),
            [
                part("gtm/wideip/a/pools", "/P/answers", "order=0 ratio=3"),
                part("gtm/wideip/a/pools", "/P/spare", "order=1 ratio=1"),
            ],
            "{source}"
        );
        assert_eq!(
            entries(view, &server),
            [
                part(
                    "gtm/server/virtual-servers",
                    "/P/blue",
                    "destination=192.0.2.1:443"
                ),
                part(
                    "gtm/server/virtual-servers",
                    "/P/green",
                    "destination=192.0.2.2:443"
                ),
            ],
            "{source}"
        );
    };
    for (format, view) in archives(DNS_OBJECTS, &keys) {
        check(&view, &format!("{format:?}"));
    }
    let (_, device) = rest(&[
        (
            "gtm/pool/a",
            "/P/answers",
            json!({"membersReference": {"isSubcollection": true, "items": [
                {"name": "blue", "partition": "Common", "subPath": "edge:/P",
                 "fullPath": "/Common/edge:/P/blue", "memberOrder": 0},
                {"name": "green", "partition": "Common", "subPath": "edge:/P",
                 "fullPath": "/Common/edge:/P/green", "memberOrder": 1}
            ]}}),
        ),
        (
            "gtm/wideip/a",
            "/P/www.example.net",
            json!({"pools": [
                {"name": "answers", "partition": "P", "order": 0, "ratio": 3},
                {"name": "spare", "partition": "P", "order": 1, "ratio": 1}
            ]}),
        ),
        (
            "gtm/server",
            "/Common/edge",
            json!({"virtualServersReference": {"items": [
                {"name": "/P/blue", "fullPath": "/P/blue", "destination": "192.0.2.1:443"},
                {"name": "/P/green", "fullPath": "/P/green", "destination": "192.0.2.2:443"}
            ]}}),
        ),
    ]);
    check(&device.load(&Call::new(), &keys).unwrap(), "REST");
}

#[test]
fn dns_entries_that_an_archive_does_not_state_once_are_not_parts() {
    let pool = ObjectRef::new("gtm/pool/a", "/P/answers");
    for members in [
        "members none",
        "members { }",
        "members { /Common/edge:/P/blue { } }\n    members { /Common/edge:/P/green { } }",
    ] {
        let text = format!("gtm pool a /P/answers {{\n    {members}\n}}\n");
        for (format, view) in archives(&text, std::slice::from_ref(&pool)) {
            assert_eq!(entries(&view, &pool), [], "{format:?} {members}");
        }
    }
}

/// The objects of a partition whose references have no folder. An interface is
/// in no partition, so `1.1` is its full name.
const SHORT_NAMES: &str = "\
ltm pool /P/checkout {
    members {
        /P/web1:443 {
            address 192.0.2.1
            monitor tcp
        }
    }
    monitor min 1 of { http tcp }
}
ltm virtual /P/web {
    destination /P/192.0.2.10:443
    pool checkout
    rules {
        unqualified
        /Common/redirect
    }
}
gtm wideip a /P/www.example.net {
    pools {
        answers {
            order 0
        }
    }
}
net trunk uplink {
    interfaces {
        1.1
        1/1.2
    }
}
net interface 1.1 { }
";

fn short_name_keys() -> [ObjectRef; 3] {
    [
        ObjectRef::new("ltm/pool", "/P/checkout"),
        ObjectRef::new("ltm/virtual", "/P/web"),
        ObjectRef::new("gtm/wideip/a", "/P/www.example.net"),
    ]
}

#[test]
fn an_archive_completes_a_short_name_in_the_folder_that_it_states() -> Result<(), Error> {
    let [pool, server, wide_ip] = short_name_keys();
    let trunk = ObjectRef::new("net/trunk", "uplink");
    let interface = ObjectRef::new("net/interface", "1.1");
    let keys = [
        pool.clone(),
        server.clone(),
        wide_ip.clone(),
        trunk.clone(),
        interface.clone(),
    ];
    let views = archives(SHORT_NAMES, &keys);
    for format in [Format::Ucs, Format::Qkview] {
        let bytes = tar_gzip("config/partitions/P/bigip.conf", SHORT_NAMES);
        let driver = ArchiveDriver::new(Connection::bytes("archive", bytes));
        let device = device(Driver::archive(&driver, Some(format), None));
        let view = device.load(&Call::new(), &[server.clone(), trunk.clone()])?;
        assert!(view.observation(&trunk).is_some());
        let web: ltm::Virtual = model::get(&view, &server)?;
        assert_eq!(web.default_pool_name()?.as_deref(), Some("/P/checkout"));
        assert_eq!(
            web.rules()?.names().collect::<Vec<_>>(),
            ["/P/unqualified".into(), "/Common/redirect".into()]
        );
    }
    for (format, view) in &views {
        let checkout: ltm::Pool = model::get(view, &pool)?;
        assert_eq!(
            checkout.monitor()?.map(|rule| rule.to_string()).as_deref(),
            Some("min 1 of { /Common/http /Common/tcp }"),
            "{format:?}"
        );
        let member: ltm::PoolMember = checkout.members()?["/P/web1:443"];
        assert_eq!(
            member.monitor()?.map(|rule| rule.to_string()).as_deref(),
            Some("/Common/tcp")
        );
        let web: ltm::Virtual = model::get(view, &server)?;
        assert_eq!(
            web.default_pool_name()?.as_deref(),
            Some("/Common/checkout")
        );
        assert_eq!(
            web.rules()?.names().collect::<Vec<_>>(),
            ["/Common/unqualified".into(), "/Common/redirect".into()]
        );
        assert_eq!(entries(view, &wide_ip)[0].1, "/Common/answers");
        assert_eq!(
            view.observation(&trunk).unwrap().field("interfaces"),
            FieldState::explicit(Value::List(vec!["1.1".into(), "1/1.2".into()])),
            "{format:?}"
        );
        let user = view.get(&interface).unwrap().used_by().next();
        assert_eq!(user.unwrap().object.name(), trunk.name.as_deref());
    }
    Ok(())
}

#[test]
fn a_short_name_from_rest_is_not_readable_and_keeps_its_text() -> Result<(), Error> {
    let [pool, server, wide_ip] = short_name_keys();
    let trunk = ObjectRef::new("net/trunk", "uplink");
    let interface = ObjectRef::new("net/interface", "1.1");
    let (_, device) = rest(&[
        (
            "ltm/virtual",
            "/P/web",
            json!({"pool": "checkout", "rules": ["unqualified", "/Common/redirect"]}),
        ),
        (
            "ltm/virtual",
            "/P/full",
            json!({"pool": "/P/checkout", "rules": [{"name": "web", "partition": "P"}]}),
        ),
        (
            "gtm/wideip/a",
            "/P/www.example.net",
            json!({"pools": [{"name": "answers", "order": 0}]}),
        ),
        (
            "net/trunk",
            "uplink",
            json!({"interfaces": ["1.1", "1/1.2"]}),
        ),
        ("net/interface", "1.1", json!({})),
        (
            "ltm/node",
            "/P/web1",
            json!({"address": "192.0.2.1", "monitor": "min 1 of { http /Common/tcp }"}),
        ),
    ]);
    let full = ObjectRef::new("ltm/virtual", "/P/full");
    let node = ObjectRef::new("ltm/node", "/P/web1");
    let keys = [
        pool,
        server.clone(),
        full.clone(),
        wide_ip.clone(),
        trunk.clone(),
        interface.clone(),
        node.clone(),
    ];
    let view = device.load(&Call::new(), &keys)?;
    let web: ltm::Virtual = model::get(&view, &server)?;
    let web1: ltm::Node = model::get(&view, &node)?;
    for code in [
        web.default_pool().unwrap_err(),
        web.rules().unwrap_err(),
        web1.monitor().unwrap_err(),
    ]
    .map(|error| error.problem().code.clone())
    {
        assert_eq!(code, "bigip.view.not-loaded");
    }
    for (key, field, text) in [
        (&server, "default-pool", "checkout"),
        (&server, "rules", "unqualified\n/Common/redirect"),
        (&node, "monitor", "min 1 of { http /Common/tcp }"),
    ] {
        assert_eq!(
            view.observation(key).unwrap().field(field),
            FieldState::Opaque(text.into())
        );
    }
    // The device states the partition of these names.
    let web: ltm::Virtual = model::get(&view, &full)?;
    assert_eq!(web.default_pool_name()?.as_deref(), Some("/P/checkout"));
    assert_eq!(web.rules()?.names().collect::<Vec<_>>(), ["/P/web".into()]);
    assert_eq!(entries(&view, &wide_ip), []);
    assert_eq!(
        view.observation(&trunk).unwrap().field("interfaces"),
        FieldState::explicit(Value::List(vec!["1.1".into(), "1/1.2".into()]))
    );
    let user = view.get(&interface).unwrap().used_by().next();
    assert_eq!(user.unwrap().object.name(), Some("uplink"));
    Ok(())
}

#[test]
fn a_field_that_a_qkview_leaves_out_is_unread_and_not_unset() -> Result<(), Error> {
    let pool = ObjectRef::new("ltm/pool", "/P/checkout");
    let server = ObjectRef::new("ltm/virtual", "/P/web");
    let text = "\
ltm pool /P/checkout {
    members {
        /P/web1:443 {
            address 192.0.2.1
        }
    }
}
ltm virtual /P/web {
    destination /P/192.0.2.10:443
}
";
    let keys = [pool.clone(), server.clone()];
    let unread = |result: Result<_, Error>| -> bool {
        result.is_err_and(|error| error.problem().code == "bigip.view.not-provided")
    };
    let views = archives(text, &keys);
    for (format, view) in &views {
        let missing = *format == Format::Qkview;
        let checkout: ltm::Pool = model::get(view, &pool)?;
        let member: ltm::PoolMember = checkout.members()?["/P/web1:443"];
        let web: ltm::Virtual = model::get(view, &server)?;
        for result in [
            checkout.description(),
            member.description(),
            web.description(),
            web.default_pool_name(),
        ] {
            if missing {
                assert!(unread(result), "{format:?}");
            } else {
                assert_eq!(result?, None, "{format:?}");
            }
        }
        for (key, field) in [(&pool, "members"), (&server, "rules")] {
            let state = view.observation(key).unwrap().field(field);
            let given = field == "members";
            assert_eq!(state.is_read(), given || !missing, "{format:?} {field}");
        }
        // The text states these, the name gives the node, and the pack gives
        // the default.
        assert_eq!(member.node_name()?.as_deref(), Some("/P/web1"));
        assert_eq!(
            checkout
                .load_balancing_mode()?
                .as_ref()
                .map(ltm::PoolLoadBalancingMode::as_str),
            Some("round-robin")
        );
    }
    let (_, device) = rest(&[]);
    let view = device.load(&Call::new(), std::slice::from_ref(&pool))?;
    let checkout: ltm::Pool = model::get(&view, &pool)?;
    assert_eq!(checkout.description()?, None);
    Ok(())
}

#[test]
fn the_conditions_and_actions_of_a_policy_rule_have_types_and_links() -> Result<(), Error> {
    let policy = ObjectRef::new("ltm/policy", "/P/shop");
    let pool = ObjectRef::new("ltm/pool", "/P/checkout");
    let text = "\
ltm pool /P/checkout { }
ltm policy /P/shop {
    controls { forwarding }
    requires { http }
    rules {
        cart {
            actions {
                0 {
                    forward
                    select
                    pool /P/checkout
                }
            }
            conditions {
                0 {
                    http-uri
                    path
                    starts-with
                    values { /cart /checkout }
                }
            }
        }
    }
}
";
    let view = archive(Format::Scf, text, &[policy.clone(), pool.clone()]);
    let shop: ltm::Policy = model::get(&view, &policy)?;
    let rule = shop.rules()?["cart"];
    let action = rule.actions()?["0"];
    assert_eq!(action.forward()?, Some(true));
    assert_eq!(action.pool()?.unwrap().name(), Some("/P/checkout"));
    let condition = rule.conditions()?["0"];
    assert_eq!(condition.starts_with()?, Some(true));
    assert_eq!(condition.values()?.unwrap(), ["/cart", "/checkout"]);

    // The text of the rules names the pool too, and gives no second user.
    let checkout: ltm::Pool = model::get(&view, &pool)?;
    let users = checkout.used_by();
    let users: Vec<_> = users.iter().map(|u| (u.field, u.owner().name())).collect();
    assert_eq!(users, [("pool", Some("/P/shop"))]);
    Ok(())
}
