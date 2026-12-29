// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmsh commands that add, change and remove the entries of an object.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::appliance::preview;
use bigip_adaptor::codec::archive::ArchiveCodec;
use bigip_adaptor::codec::tmsh::{read_text, units};
use bigip_adaptor::port::{ChangeSet, Step, overtaken};
use bigip_adaptor::{Read, ReadPlan, assemble};
use bigip_call::{Call, Problem};
use bigip_object::{Kind, ObjectRef, Observation, Value};
use bigip_planner::{Change, Desired, Edit, FieldPath, plan, plan_with, root};
use bigip_transport_file::Bytes;

const DEVICE: &str = "\
gtm wideip a /P/www.example.net {
    pools {
        /P/one {
            order 0
        }
        /P/two {
            order 1
        }
    }
}
gtm pool a /P/answers {
    members {
        /P/edge:/P/a {
            disabled
            member-order 0
        }
        /P/edge:/P/b {
            member-order 1
        }
    }
}
gtm server /P/edge {
    devices {
        edge-1 {
            addresses {
                192.0.2.101 { }
                192.0.2.102 { }
            }
        }
        edge-2 {
            addresses {
                192.0.2.103 {
                    translation 198.51.100.3
                }
            }
        }
    }
    virtual-servers {
        /P/a {
            destination 192.0.2.1:80
        }
    }
}
ltm data-group internal /P/hosts {
    records {
        \"a key\" {
            data \"two words\"
        }
        b.example.net {
            data v1
        }
        c.example.net { }
    }
    type string
}
ltm pool /P/web {
    members {
        /P/web1:80 {
            address 192.0.2.1
            ratio 3
        }
    }
}
";

fn owner(kind: &str, name: &str) -> ObjectRef {
    ObjectRef::new(kind, name)
}

fn add(key: ObjectRef, fields: &[(&str, Value)]) -> Edit {
    let fields = fields.iter().map(|(n, v)| ((*n).into(), v.clone()));
    Edit::Add {
        key,
        fields: fields.collect(),
    }
}

fn baselines(edits: &[Edit]) -> BTreeMap<ObjectRef, Observation> {
    baselines_of(DEVICE, edits)
}

fn baselines_of(text: &str, edits: &[Edit]) -> BTreeMap<ObjectRef, Observation> {
    let names: Vec<_> = edits.iter().map(|e| root(e.key()).clone()).collect();
    let read = ReadPlan {
        names: names.clone(),
        ..ReadPlan::default()
    };
    names
        .into_iter()
        .map(|key| {
            let batch = read_text(text, "/", &read, "tmsh");
            let view = assemble("east", batch, &Read::key(key.clone())).unwrap();
            let seen = view.observation(&key).unwrap().clone();
            (key, seen)
        })
        .collect()
}

fn commands(edits: &[Edit]) -> Vec<String> {
    let baselines = baselines(edits);
    let plan = plan(&baselines, edits);
    assert_eq!(plan.blockers, []);
    let change = ChangeSet {
        baselines: baselines.into_values().collect(),
        operations: plan.operations,
    };
    let units = units(&change).unwrap();
    let steps = units.into_iter().flat_map(|unit| unit.steps);
    steps
        .map(|step| match step {
            Step::Tmsh { command } => command,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn entries_of_a_pool_are_removed_and_then_added() {
    let member = |name: &str| owner("ltm/pool", "/P/web").part("ltm/pool/members", name);
    let edits = [
        add(member("/P/web2:80"), &[("ratio", 2.into())]),
        Edit::Delete {
            key: member("/P/web1:80"),
        },
    ];
    assert_eq!(
        commands(&edits),
        [
            "modify ltm pool /P/web members delete { /P/web1:80 }",
            "modify ltm pool /P/web members add { /P/web2:80 { ratio 2 } }",
        ]
    );
}

/// A create of a program with an option that the catalogue lacks, or that has no
/// proven write, is refused. The revert of a removal gives such an option back.
#[test]
fn a_removed_entry_comes_back_with_the_options_that_a_program_cannot_set() {
    let planned = |text: &str, edit: Edit| {
        let edits = [edit];
        let seen = baselines_of(text, &edits);
        let plan = plan_with(&seen, &edits, Some(bigip_adaptor::schema()));
        (seen, plan)
    };
    for (kind, header, parts, name, option, code) in [
        (
            "ltm/pool",
            "ltm pool",
            "members",
            "/P/b:80",
            "delay-timeout 5",
            "bigip.preview.unproven-write",
        ),
        (
            "ltm/pool",
            "ltm pool",
            "members",
            "/P/b:80",
            "other-option 5",
            "bigip.preview.incomplete-baseline",
        ),
        (
            "gtm/pool/a",
            "gtm pool a",
            "members",
            "/P/e:/P/b",
            "depends-on none",
            "bigip.preview.incomplete-baseline",
        ),
        (
            "ltm/virtual",
            "ltm virtual",
            "profiles",
            "/P/tls",
            "other-option none",
            "bigip.preview.incomplete-baseline",
        ),
    ] {
        let text = |entry: &str| format!("{header} /P/one {{\n    {parts} {{\n{entry}    }}\n}}\n");
        let full = text(&format!(
            "        {name} {{\n            {option}\n        }}\n"
        ));
        let key = owner(kind, "/P/one").part(&*format!("{kind}/{parts}"), name);
        let (_, removed) = planned(&full, Edit::Delete { key: key.clone() });
        assert_eq!((removed.blockers, removed.irreversible), (vec![], vec![]));
        let Change::Create(fields) = removed.operations[0].inverse.clone() else {
            panic!("the inverse of a removal is a create")
        };

        let restore = Edit::Restore {
            key: key.clone(),
            fields: fields.clone(),
        };
        let (seen, back) = planned(&text(""), restore);
        assert_eq!(back.blockers, [], "{kind}");
        let units = units(&ChangeSet {
            baselines: seen.into_values().collect(),
            operations: back.operations,
        });
        let steps = &units.unwrap()[0].steps;
        assert!(format!("{steps:?}").contains(option), "{steps:?}");

        let (_, refused) = planned(&text(""), Edit::Add { key, fields });
        let codes: Vec<_> = refused.blockers.iter().map(|b| &*b.code).collect();
        assert_eq!(codes, [code], "{kind}");
    }
}

#[test]
fn a_new_pool_has_its_entries_in_its_create() {
    let pool = owner("ltm/pool", "/P/new");
    let edits = [
        add(pool.clone(), &[("description", "ours".into())]),
        add(pool.part("ltm/pool/members", "/P/web1:80"), &[]),
    ];
    assert_eq!(
        commands(&edits),
        ["create ltm pool /P/new { description ours members add { /P/web1:80 { } } }"]
    );
}

#[test]
fn dns_entries_take_the_word_of_their_collection_and_the_last_place() {
    let server = owner("gtm/server", "/P/edge");
    let pool = owner("gtm/pool/a", "/P/answers");
    let name = owner("gtm/wideip/a", "/P/www.example.net");
    let edits = [
        add(
            server.part("gtm/server/virtual-servers", "/P/c"),
            &[("destination", "192.0.2.3:80".into())],
        ),
        add(
            pool.part("gtm/pool/a/members", "/P/edge:/P/c"),
            &[("enabled", false.into())],
        ),
        add(name.part("gtm/wideip/a/pools", "/P/three"), &[]),
    ];
    assert_eq!(
        commands(&edits),
        [
            "modify gtm server /P/edge virtual-servers add { /P/c { destination 192.0.2.3:80 } }",
            "modify gtm pool a /P/answers members add { /P/edge:/P/c { disabled member-order 2 } }",
            "modify gtm wideip a /P/www.example.net pools add { /P/three { order 2 } }",
        ]
    );
}

#[test]
fn the_devices_of_a_dns_server_have_their_addresses() {
    const KIND: &str = "gtm/server/devices";
    let server = owner("gtm/server", "/P/edge");
    let edits = [
        add(
            server.clone().part(KIND, "edge-3"),
            &[("addresses", "192.0.2.105 2001:db8::5".into())],
        ),
        Edit::Set {
            key: server.clone().part(KIND, "edge-1"),
            path: FieldPath::new(["addresses"]),
            value: "192.0.2.104".into(),
        },
    ];
    let seen = baselines(&edits);
    let device = |name: &str| {
        let key = server.clone().part(KIND, name);
        let part = seen[&server].parts.values().find(|part| part.key == key);
        part.unwrap().fields["addresses"].clone()
    };
    assert_eq!(
        device("edge-1").value(),
        Some(&"192.0.2.101 192.0.2.102".into())
    );
    assert_eq!(device("edge-2").value(), None, "it has a translation");
    assert_eq!(
        commands(&edits),
        [
            "modify gtm server /P/edge devices modify { edge-1 { addresses replace-all-with { 192.0.2.104 { } } } }",
            "modify gtm server /P/edge devices add { edge-3 { addresses add { 192.0.2.105 { } 2001:db8::5 { } } } }",
        ]
    );

    let new = owner("gtm/server", "/Common/new");
    let edits = [
        add(new.clone(), &[]),
        add(
            new.clone().part(KIND, "edge-1"),
            &[("addresses", "192.0.2.1".into())],
        ),
    ];
    assert_eq!(
        commands(&edits),
        [
            "create gtm server /Common/new { devices add { edge-1 { addresses add { 192.0.2.1 { } } } } }"
        ]
    );
}

/// From the folder `/`, tmsh writes `Common/none` for a member without a monitor.
#[test]
fn a_dns_member_without_a_monitor_has_none() {
    let pool = owner("gtm/pool/a", "/P/new");
    let edits = [add(pool.clone(), &[])];
    for (word, monitor) in [
        ("Common/none", "none"),
        ("none", "none"),
        ("default", "default"),
        ("Common/tcp", "/Common/tcp"),
    ] {
        let text = format!(
            "gtm pool a P/new {{\n    members {{\n        P/edge:P/a {{\n            monitor {word}\n        }}\n    }}\n}}\n"
        );
        let seen = &baselines_of(&text, &edits)[&pool];
        let part = seen.parts.values().next().unwrap();
        assert_eq!(
            part.field("monitor").value(),
            Some(&monitor.into()),
            "{word}"
        );
    }
}

/// BIG-IP keeps `default` for `none` in a pool of addresses. A pool of another
/// type has no monitor, and REST drops one without a message.
#[test]
fn a_dns_pool_takes_no_monitor_that_the_device_does_not_keep() {
    for (pool, value, code) in [
        ("a", "none", Some("bigip.preview.path")),
        ("aaaa", "none", Some("bigip.preview.path")),
        ("aaaa", "default", None),
        ("aaaa", "/Common/tcp", None),
        ("cname", "none", Some("bigip.preview.incomplete-baseline")),
        ("mx", "none", Some("bigip.preview.incomplete-baseline")),
        ("naptr", "none", Some("bigip.preview.incomplete-baseline")),
        ("srv", "none", Some("bigip.preview.incomplete-baseline")),
    ] {
        let key = |name| owner(&format!("gtm/pool/{pool}"), name);
        let text = format!("gtm pool {pool} P/old {{\n    ttl 30\n}}\n");
        let set = Edit::Set {
            key: key("/P/old"),
            path: FieldPath::new(["monitor"]),
            value: value.into(),
        };
        for edit in [set, add(key("/P/new"), &[("monitor", value.into())])] {
            let edits = [edit];
            let seen = baselines_of(&text, &edits);
            let blockers = plan_with(&seen, &edits, Some(bigip_adaptor::schema())).blockers;
            let found: Vec<_> = blockers.iter().map(|b| &*b.code).collect();
            assert_eq!(found, Vec::from_iter(code), "{pool} {value}: {blockers:?}");
        }
    }
}

/// tmsh refuses a monitor of the other members, and REST drops it without a
/// message.
#[test]
fn only_a_dns_member_with_an_address_has_a_monitor() {
    for (pool, has) in [
        ("a", true),
        ("aaaa", true),
        ("cname", false),
        ("mx", false),
        ("naptr", false),
        ("srv", false),
    ] {
        let kind = Kind::new(&format!("gtm/pool/{pool}/members"));
        let known = bigip_adaptor::schema().get(&kind).unwrap();
        assert_eq!(known.get("monitor").is_some(), has, "{pool}");
        assert!(known.get("ratio").is_some(), "{pool}");
    }
}

#[test]
fn a_flag_with_two_keywords_is_read_from_each() {
    let pool = owner("gtm/pool/a", "/P/answers");
    let edits = [add(pool.clone().part("gtm/pool/a/members", "x"), &[])];
    let seen = &baselines(&edits)[&pool];
    let enabled = |name: &str| {
        let kind = Kind::new("gtm/pool/a/members");
        let mut parts = seen.parts.values();
        let part = parts.find(|p| p.key.kind == kind && p.key.name.as_deref() == Some(name));
        part.unwrap().field("enabled").value().cloned()
    };
    assert_eq!(enabled("/P/edge:/P/a"), Some(Value::Flag(false)));
    assert_ne!(enabled("/P/edge:/P/b"), Some(Value::Flag(false)));
}

#[test]
fn the_records_of_a_data_group_are_entries() {
    let hosts = owner("ltm/data-group/internal", "/P/hosts");
    let record = |name: &str| hosts.clone().part("ltm/data-group/internal/records", name);
    let edits = [
        add(record("d.example.net"), &[("data", "v 2".into())]),
        Edit::Converge {
            key: record("b.example.net"),
            desired: [("data".into(), Desired::Value("v2".into()))].into(),
            managed: ["data".into()].into(),
        },
        Edit::Delete {
            key: record("a key"),
        },
    ];
    let seen = &baselines(&edits)[&hosts];
    let data: Vec<_> = seen
        .parts
        .values()
        .map(|part| {
            (
                part.key.name.as_deref().unwrap(),
                part.field("data").value().cloned(),
            )
        })
        .collect();
    assert_eq!(
        data,
        [
            ("a key", Some("two words".into())),
            ("b.example.net", Some("v1".into())),
            ("c.example.net", Some("".into())),
        ]
    );
    assert_eq!(
        commands(&edits),
        [
            "modify ltm data-group internal /P/hosts records delete { \"a key\" }",
            "modify ltm data-group internal /P/hosts records modify { b.example.net { data v2 } }",
            "modify ltm data-group internal /P/hosts records add { d.example.net { data \"v 2\" } }",
        ]
    );
}

/// Over REST, BIG-IP 21.1.0.4 removes a quotation mark from the data of a record
/// if there is no backslash before it. It takes the name of a record as it is.
/// A REST change sends the whole list.
#[test]
fn a_quotation_mark_in_a_record_stays_on_each_carrier() {
    let device = "ltm data-group internal /P/d {\n    records {\n        \"\\\"one\\\" a\" {\n            data \"a \\\"b\\\" c\"\n        }\n    }\n    type string\n}\n";
    let group = owner("ltm/data-group/internal", "/P/d");
    let record = |name: &str| group.clone().part("ltm/data-group/internal/records", name);
    let change = |name: &str| {
        let edits = [add(record(name), &[("data", "say \"hi\" \\d".into())])];
        let baselines = baselines_of(device, &edits);
        let plan = plan(&baselines, &edits);
        assert_eq!(plan.blockers, []);
        ChangeSet {
            baselines: baselines.into_values().collect(),
            operations: plan.operations,
        }
    };
    let added = change("the \"two\"");
    let part = added.baselines[0].parts.values().next().unwrap();
    assert_eq!(part.field("data").value(), Some(&"a \"b\" c".into()));

    let rest = bigip_adaptor::codec::rest::units(&added).unwrap();
    let [Step::Rest { body, .. }] = rest[0].steps.as_slice() else {
        panic!("{:?}", rest[0].steps)
    };
    let written = serde_json::json!([
        {"name": "\"one\" a", "data": "a \\\"b\\\" c"},
        {"name": "the \"two\"", "data": "say \\\"hi\\\" \\d"},
    ]);
    assert_eq!(body["records"], written);
    let tmsh = units(&added).unwrap();
    let Step::Tmsh { command } = &tmsh[0].steps[0] else {
        panic!("{:?}", tmsh[0].steps)
    };
    assert!(
        command.ends_with("add { \"the \\\"two\\\"\" { data \"say \\\"hi\\\" \\d\" } }"),
        "{command}"
    );
}

/// tmsh in the folder `/` writes a name without the first slash, and a port as
/// the name of its service (LAB-81).
#[test]
fn a_dns_server_that_tmsh_lists_is_what_was_written() {
    const LISTED: &str = "\
gtm server Common/new {
    app-service none
    datacenter Common/dc
    description none
    devices {
        edge-1 {
            addresses {
                192.0.2.1 {
                    translation none
                }
            }
            app-service none
            description none
        }
    }
    monitor Common/bigip and Common/tcp
    partition Common
    product generic-host
    virtual-servers {
        web {
            app-service none
            destination 192.0.2.3:http
            enabled
            translation-address none
            translation-port 0
        }
    }
}
gtm wideip a P/www.example.net {
    last-resort-pool a P/last
    partition P
}
";
    let server = owner("gtm/server", "/Common/new");
    let name = owner("gtm/wideip/a", "/P/www.example.net");
    let written = |key: &ObjectRef, fields: &[(&str, Value)]| Edit::Converge {
        key: key.clone(),
        managed: fields.iter().map(|(name, _)| (*name).into()).collect(),
        desired: fields
            .iter()
            .map(|(name, value)| ((*name).into(), Desired::Value(value.clone())))
            .collect(),
    };
    let edits = [
        written(
            &server,
            &[
                ("datacenter", "/Common/dc".into()),
                ("monitor", "/Common/bigip and /Common/tcp".into()),
            ],
        ),
        written(
            &server.clone().part("gtm/server/devices", "edge-1"),
            &[("addresses", "192.0.2.1".into())],
        ),
        written(
            &server.clone().part("gtm/server/virtual-servers", "web"),
            &[("destination", "192.0.2.3:80".into())],
        ),
        written(&name, &[("last-resort-pool", "a /P/last".into())]),
    ];
    let seen = baselines_of(LISTED, &edits);
    let again = plan(&seen, &edits);
    assert_eq!((again.blockers, again.operations), (vec![], vec![]));

    // A wide IP without that pool lists an empty text, which no create takes.
    let without = LISTED.replace("last-resort-pool a P/last", "last-resort-pool \"\"");
    let delete = [Edit::Delete { key: name.clone() }];
    let plan_of = |text: &str| plan(&baselines_of(text, &delete), &delete);
    for (text, pool) in [(LISTED, Some(Value::from("a /P/last"))), (&without, None)] {
        let gone = plan_of(text);
        assert_eq!((gone.blockers, gone.irreversible), (vec![], vec![]));
        let Change::Create(back) = &gone.operations[0].inverse else {
            panic!("{:?}", gone.operations)
        };
        assert_eq!(back.get("last-resort-pool"), pool.as_ref());
    }

    // The inverse of the creates, the last one first.
    let undo: Vec<_> = edits
        .iter()
        .rev()
        .map(|edit| Edit::Delete {
            key: edit.key().clone(),
        })
        .collect();
    let gone = plan(&seen, &undo);
    assert_eq!((gone.blockers, gone.irreversible), (vec![], vec![]));
}

/// A monitor can finish between the load and the commit (LAB-86).
#[test]
fn a_monitor_that_finishes_leaves_the_units_of_a_pool_as_they_are() {
    let edits = [Edit::Delete {
        key: owner("ltm/pool", "/P/web").part("ltm/pool/members", "/P/web1:80"),
    }];
    let units = |state: &str| {
        let text = format!(
            "ltm pool P/web {{\n    members {{\n        P/web1:http {{\n            address 192.0.2.1\n            session monitor-enabled\n            state {state}\n        }}\n        P/web2:http {{\n            address 192.0.2.2\n            state {state}\n        }}\n    }}\n    monitor Common/http\n}}\n"
        );
        let baselines = baselines_of(&text, &edits);
        let plan = plan(&baselines, &edits);
        assert_eq!((plan.blockers, plan.irreversible), (vec![], vec![]));
        units(&ChangeSet {
            baselines: baselines.into_values().collect(),
            operations: plan.operations,
        })
        .unwrap()
    };
    assert_eq!(units("checking"), units("up"));
    assert_eq!(units("up"), units("down"));
    assert_ne!(units("up"), units("user-down"));
}

#[test]
fn a_member_with_a_monitor_is_enabled_with_the_word_for_a_write() {
    const LISTED: &str = "\
ltm pool P/web {
    members {
        P/web1:http {
            address 192.0.2.1
            session user-disabled
        }
        P/web2:http {
            address 192.0.2.2
            session monitor-enabled
        }
    }
}
";
    let pool = owner("ltm/pool", "/P/web");
    let enable = |member: &str, value: &str| Edit::Set {
        key: pool.clone().part("ltm/pool/members", member),
        path: FieldPath::new(["session"]),
        value: value.into(),
    };
    // The second value is what an inverse has.
    for value in ["user-enabled", "monitor-enabled"] {
        let edits = [enable("/P/web1:80", value), enable("/P/web2:80", value)];
        let baselines = baselines_of(LISTED, &edits);
        let plan = plan(&baselines, &edits);
        assert_eq!(plan.blockers, []);
        let units = units(&ChangeSet {
            baselines: baselines.into_values().collect(),
            operations: plan.operations,
        });
        let Step::Tmsh { command } = &units.unwrap()[0].steps[0] else {
            panic!("a command")
        };
        assert_eq!(
            command,
            "modify ltm pool /P/web members modify { /P/web1:80 { session user-enabled } }"
        );
    }
}

/// As tmsh in the folder `/` lists a virtual server.
const LISTENER: &str = "\
ltm virtual P/shop {
    destination P/192.0.2.10:https
    ip-protocol tcp
    profiles {
        Common/http { }
        P/tls {
            context clientside
        }
    }
    source-address-translation {
        pool P/addresses
        type snat
    }
}
";

fn on_a_profile(name: &str) -> ObjectRef {
    owner("ltm/virtual", "/P/shop").part("ltm/virtual/profiles", name)
}

#[test]
fn the_profiles_and_the_translation_of_a_virtual_server_go_in_its_create() {
    let listener = owner("ltm/virtual", "/P/new");
    let tls = listener.clone().part("ltm/virtual/profiles", "/P/tls");
    let create = |fields: &[(&str, Value)]| {
        let destination = ("destination", "192.0.2.10:443".into());
        let fields: Vec<_> = [destination]
            .into_iter()
            .chain(fields.iter().cloned())
            .collect();
        add(listener.clone(), &fields)
    };
    assert_eq!(
        commands(&[
            create(&[("snat", "automap".into())]),
            add(tls, &[("context", "clientside".into())]),
        ]),
        ["create ltm virtual /P/new { destination 192.0.2.10:443 \
          source-address-translation { type automap } \
          profiles add { /P/tls { context clientside } } }"]
    );
    let names = Value::List(vec!["/Common/http".into(), "/P/tls".into()]);
    assert_eq!(
        commands(&[create(&[("profiles", names)])]),
        ["create ltm virtual /P/new { destination 192.0.2.10:443 \
          profiles add { /Common/http /P/tls } }"]
    );
}

#[test]
fn the_profiles_and_the_translation_of_a_virtual_server_change_on_their_own() {
    let listener = owner("ltm/virtual", "/P/shop");
    let set = |key: &ObjectRef, field: &str, value: Value| Edit::Set {
        key: key.clone(),
        path: FieldPath::new([field]),
        value,
    };
    let same = [set(&listener, "snat", "/P/addresses".into())];
    let seen = baselines_of(LISTENER, &same);
    let parts = &seen[&listener].parts;
    let names: Vec<_> = parts
        .values()
        .map(|part| part.key.name.as_deref())
        .collect();
    assert_eq!(names, [Some("/Common/http"), Some("/P/tls")]);
    assert_eq!(plan(&seen, &same).operations, []);

    for word in ["automap", "none"] {
        let change = plan(&seen, &[set(&listener, "snat", word.into())]);
        let change = ChangeSet {
            baselines: seen.values().cloned().collect(),
            operations: change.operations,
        };
        let command = format!(
            "modify ltm virtual /P/shop {{ source-address-translation {{ type {word} pool none }} }}"
        );
        assert_eq!(units(&change).unwrap()[0].steps, [Step::Tmsh { command }]);
    }

    let edits = [
        set(&listener, "snat", "/P/others".into()),
        Edit::Delete {
            key: on_a_profile("/Common/http"),
        },
        add(on_a_profile("/P/http"), &[]),
    ];
    let change = plan(&seen, &edits);
    assert_eq!((change.blockers, change.irreversible), (vec![], vec![]));
    let change = ChangeSet {
        baselines: seen.into_values().collect(),
        operations: change.operations,
    };
    let steps: Vec<_> = units(&change).unwrap().remove(0).steps;
    let step = |text: &str| Step::Tmsh {
        command: format!("modify ltm virtual /P/shop {text}"),
    };
    assert_eq!(
        steps,
        [
            step("{ source-address-translation { type snat pool /P/others } }"),
            step("profiles delete { /Common/http }"),
            step("profiles add { /P/http { } }"),
        ]
    );
}

/// An old configuration names the SNAT pool without the block.
#[test]
fn a_snat_pool_reads_the_same_from_its_old_name() {
    let old = LISTENER.split("    source-address").next().unwrap();
    let old = format!("{old}    snatpool P/addresses\n}}\n");
    for text in [LISTENER, &old] {
        for field in ["snat", "snatpool"] {
            let same = [set("ltm/virtual", "/P/shop", field, "/P/addresses".into())];
            assert_eq!(plan(&baselines_of(text, &same), &same).operations, []);
        }
    }
}

/// tmsh refuses these lists without a verb.
#[test]
fn the_vlans_of_a_virtual_server_and_the_members_of_a_snat_pool_have_a_verb() {
    let names = |all: &[&str]| Value::List(all.iter().map(|name| (*name).into()).collect());
    let create = [
        add(
            owner("ltm/virtual", "/P/new"),
            &[("rules", names(&["/P/r"])), ("vlans", names(&["/P/a"]))],
        ),
        add(
            owner("ltm/snatpool", "/P/pool"),
            &[("members", names(&["/P/192.0.2.1"]))],
        ),
    ];
    assert_eq!(
        commands(&create),
        [
            "create ltm virtual /P/new { rules { /P/r } vlans add { /P/a } }",
            "create ltm snatpool /P/pool { members add { /P/192.0.2.1 } }",
        ]
    );
    let change = [Edit::Set {
        key: owner("ltm/virtual", "/P/shop"),
        path: FieldPath::new(["vlans"]),
        value: names(&["/P/a", "/P/b"]),
    }];
    let seen = baselines_of(LISTENER, &change);
    let change = ChangeSet {
        operations: plan(&seen, &change).operations,
        baselines: seen.into_values().collect(),
    };
    let command = "modify ltm virtual /P/shop { vlans replace-all-with { /P/a /P/b } }".into();
    assert_eq!(units(&change).unwrap()[0].steps, [Step::Tmsh { command }]);
}

fn names(all: &[&str]) -> Value {
    Value::List(all.iter().map(|name| (*name).into()).collect())
}

fn set(kind: &str, name: &str, field: &str, value: Value) -> Edit {
    Edit::Set {
        key: owner(kind, name),
        path: FieldPath::new([field]),
        value,
    }
}

const SNAT_POOL: &str = "\
ltm snatpool /P/pool {
    members {
        /P/192.0.2.1
        /P/2001:db8::1
    }
}
";

#[test]
fn a_bare_address_of_a_snat_pool_is_in_the_partition_of_the_pool() {
    let members = |all: &[&str]| [set("ltm/snatpool", "/P/pool", "members", names(all))];
    let preview = |edits: &[Edit]| preview(&baselines_of(SNAT_POOL, edits), edits, None);

    // The device sorts the addresses, and writes IPv6 in the short form.
    let same = preview(&members(&["2001:DB8:0::1", "192.0.2.1"]));
    assert_eq!((same.units.len(), same.blockers), (0, vec![]));

    let changed = preview(&members(&["192.0.2.9"]));
    assert_eq!(changed.blockers, []);
    assert!(changed.units[0].native.contains("/P/192.0.2.9"));

    let new = [add(
        owner("ltm/snatpool", "/P/new"),
        &[("members", names(&["192.0.2.9"]))],
    )];
    assert!(preview(&new).units[0].native.contains("/P/192.0.2.9"));

    // No source shows the folder of an address of a pool in a folder.
    let nested = [add(
        owner("ltm/snatpool", "/P/app/new"),
        &[("members", names(&["192.0.2.9"]))],
    )];
    assert_eq!(&*preview(&nested).blockers[0].code, "bigip.units.name");
}

#[test]
fn a_reference_without_its_folder_is_refused() {
    let refused = [
        set("ltm/virtual", "/P/shop", "vlans", names(&["external"])),
        set("ltm/virtual", "/P/shop", "rules", names(&["/P/r", "r"])),
        set("ltm/virtual", "/P/shop", "default-pool", "web".into()),
        set("ltm/pool", "/P/web", "monitor", "http".into()),
        add(on_a_profile("http"), &[]),
        add(
            owner("ltm/profile/http", "/P/h"),
            &[("defaults-from", "http".into())],
        ),
    ];
    for edit in refused {
        let text = format!("{DEVICE}{LISTENER}");
        let edits = [edit];
        let seen = baselines_of(&text, &edits);
        let blockers = preview(&seen, &edits, None).blockers;
        let codes: Vec<_> = blockers.iter().map(|b| &*b.code).collect();
        assert_eq!(codes, ["bigip.units.name"], "{edits:?}: {blockers:?}");
        assert!(blockers[0].message.contains("such as /Common/"));
    }
}

#[test]
fn a_list_of_vlans_without_its_flag_gives_a_warning() {
    const ENABLED: &str = "\
ltm virtual /P/shop {
    destination /P/192.0.2.10:443
    vlans {
        /P/a
        /P/b
    }
    vlans-enabled
}
";
    let warnings = |text: &str, edits: &[Edit]| {
        let preview = preview(&baselines_of(text, edits), edits, None);
        assert_eq!(preview.blockers, []);
        preview.warnings.len()
    };
    let list = |all: &[&str]| set("ltm/virtual", "/P/shop", "vlans", names(all));
    let flag = |on| set("ltm/virtual", "/P/shop", "vlans-enabled", Value::Flag(on));
    assert_eq!(warnings(LISTENER, &[list(&["/P/a"])]), 1);
    assert_eq!(warnings(LISTENER, &[list(&["/P/a"]), flag(true)]), 0);
    assert_eq!(warnings(ENABLED, &[list(&["/P/a"])]), 0);
    assert_eq!(warnings(ENABLED, &[list(&["/P/a"]), flag(false)]), 1);
    // An empty list with the flag on: the virtual server listens nowhere.
    assert_eq!(warnings(ENABLED, &[list(&[])]), 1);
    assert_eq!(warnings(ENABLED, &[list(&[]), flag(false)]), 0);
    // Only the flag changes.
    assert_eq!(warnings(LISTENER, &[flag(true)]), 1);
    assert_eq!(warnings(ENABLED, &[flag(false)]), 1);
    // The order of the names has no meaning.
    assert_eq!(warnings(ENABLED, &[list(&["/P/b", "/P/a"])]), 0);
    let same = [list(&["/P/b", "/P/a"])];
    assert_eq!(plan(&baselines_of(ENABLED, &same), &same).operations, []);
    let new = |fields: &[(&str, Value)]| [add(owner("ltm/virtual", "/P/new"), fields)];
    let vlans = ("vlans", names(&["/P/a"]));
    assert_eq!(warnings("", &new(std::slice::from_ref(&vlans))), 1);
    let both = new(&[vlans, ("vlans-enabled", Value::Flag(true))]);
    assert_eq!(warnings("", &both), 0);
    let only = new(&[("vlans-enabled", Value::Flag(true))]);
    assert_eq!(warnings("", &only), 1);
}

#[test]
fn a_flag_with_two_keywords_is_one_word_in_tmsh() {
    let created = [add(
        owner("ltm/virtual", "/P/new"),
        &[
            ("vlans", names(&["/P/a"])),
            ("vlans-enabled", Value::Flag(true)),
        ],
    )];
    assert_eq!(
        commands(&created),
        ["create ltm virtual /P/new { vlans add { /P/a } vlans-enabled }"]
    );
    let command = |change: Edit| {
        let edits = [change];
        let seen = baselines_of(LISTENER, &edits);
        let change = ChangeSet {
            operations: plan(&seen, &edits).operations,
            baselines: seen.into_values().collect(),
        };
        match &units(&change).unwrap()[0].steps[..] {
            [Step::Tmsh { command }] => command.clone(),
            other => panic!("{other:?}"),
        }
    };
    let flag = |on| set("ltm/virtual", "/P/shop", "vlans-enabled", Value::Flag(on));
    assert_eq!(
        command(flag(true)),
        "modify ltm virtual /P/shop { vlans-enabled }"
    );
}

/// tmsh lists the parent of most profiles and monitors without `/Common`.
#[test]
fn the_parent_that_tmsh_lists_has_its_full_name() {
    let kinds = [
        "ltm/profile/http",
        "ltm/profile/tcp",
        "ltm/profile/client-ssl",
        "ltm/monitor/http",
        "ltm/monitor/tcp",
        "ltm/persistence/cookie",
    ];
    for kind in kinds {
        let key = owner(kind, "/P/own");
        let title = Kind::new(kind).as_str().to_owned();
        for (listed, full) in [
            ("base", "/Common/base"),
            ("Common/base", "/Common/base"),
            ("P/base", "/P/base"),
            ("/P/base", "/P/base"),
        ] {
            if kind.ends_with("-ssl") && listed == "base" {
                continue;
            }
            let text = format!("{title} P/own {{\n    defaults-from {listed}\n}}\n");
            let same = [set(kind, "/P/own", "defaults-from", full.into())];
            let seen = baselines_of(&text, &same);
            assert_eq!(
                seen[&key].field("defaults-from").value(),
                Some(&full.into()),
                "{kind} {listed}"
            );
            assert_eq!(plan(&seen, &same).operations, []);
        }
    }
}

#[test]
fn a_list_that_tmsh_shows_as_none_or_leaves_out_is_empty() {
    for stated in ["", "    vlans none\n    rules none\n"] {
        let text = format!("ltm virtual P/shop {{\n    destination P/192.0.2.1:80\n{stated}}}\n");
        for field in ["vlans", "rules"] {
            let clear = [set("ltm/virtual", "/P/shop", field, names(&[]))];
            let seen = baselines_of(&text, &clear);
            assert_eq!(plan(&seen, &clear).operations, [], "{field} {stated:?}");
            let new = [set("ltm/virtual", "/P/shop", field, names(&["/P/a"]))];
            assert_eq!(plan(&seen, &new).operations.len(), 1);
        }
    }
}

/// The revert of a commit compares the device with what the commit left.
#[test]
fn a_revert_knows_an_empty_list_and_a_short_parent() {
    let source = |text: &str| {
        let bytes = Bytes::new("bigip.conf", text.as_bytes().to_vec());
        ArchiveCodec::new(Arc::new(bytes))
    };
    let units = |text: &str, edit: Edit| {
        let edits = [edit];
        let seen = baselines_of(text, &edits);
        let operations = plan(&seen, &edits).operations;
        assert_eq!(operations.len(), 1);
        let baselines = seen.into_values().collect();
        units(&ChangeSet {
            baselines,
            operations,
        })
        .unwrap()
    };
    let changed = |text: &str, units: &[_]| {
        overtaken(&source(text), &Call::new(), units, &[], units)
            .unwrap()
            .len()
    };
    let server = |vlans: &str| {
        format!("ltm virtual /P/shop {{\n    destination /P/192.0.2.1:80\n{vlans}}}\n")
    };
    let list = |name: &str| format!("    vlans {{\n        /P/{name}\n    }}\n");
    let cleared = units(
        &server(&list("a")),
        set("ltm/virtual", "/P/shop", "vlans", names(&[])),
    );
    assert_eq!(changed(&server("    vlans none\n"), &cleared), 0);
    assert_eq!(changed(&server(""), &cleared), 0);
    assert_eq!(changed(&server(&list("b")), &cleared), 1);

    let made = add(
        owner("ltm/monitor/http", "/P/own"),
        &[("defaults-from", "/Common/http".into())],
    );
    let made = units("", made);
    let monitor =
        |parent: &str| format!("ltm monitor http /P/own {{\n    defaults-from {parent}\n}}\n");
    assert_eq!(changed(&monitor("http"), &made), 0);
    assert_eq!(changed(&monitor("/P/http"), &made), 1);
}

#[test]
fn a_create_refuses_each_field_that_a_later_plan_cannot_read() {
    let blocked = |kind: &str, fields: &[(&str, Value)]| -> Vec<(String, String)> {
        let edits = [add(owner(kind, "/P/new"), fields)];
        let plan = preview(&baselines_of("", &edits), &edits, None);
        let blockers = plan.blockers.into_iter();
        blockers.map(|b| (b.code, b.message)).collect()
    };
    let text = || Value::from("text");
    let found = blocked(
        "ltm/pool",
        &[
            ("description", text()),
            ("no-such-option", text()),
            ("other-option", text()),
        ],
    );
    let fields = ["no-such-option", "other-option"];
    assert_eq!(found.len(), fields.len(), "{found:?}");
    for ((code, message), field) in found.iter().zip(fields) {
        assert_eq!(code, "bigip.preview.incomplete-baseline");
        let reason = format!("the catalogue has no field {field} of ltm/pool");
        assert!(message.ends_with(&reason), "{message}");
    }

    let [(code, message)] = &blocked("ltm/pool", &[("loadBalancingMode", text())])[..] else {
        panic!("one blocker for the native name");
    };
    assert_eq!(code, "bigip.preview.path");
    assert!(message.ends_with(" load-balancing-mode"), "{message}");

    assert_eq!(blocked("ltm/rule", &[("code", text())]), []);
}

#[test]
fn a_preview_refuses_an_irule_with_other_text_than_ascii() {
    let edits = [add(
        owner("ltm/rule", "/P/new"),
        &[("code", "when HTTP_REQUEST {\n    # Grüße\n}".into())],
    )];
    let blockers = preview(&baselines_of("", &edits), &edits, None).blockers;
    assert_eq!(&*blockers[0].code, "bigip.content.ascii");
    assert!(blockers[0].message.starts_with("line 2 "));
}

#[test]
fn removed_dns_members_get_their_places_back_from_the_first_to_the_last() {
    // One change took `a` and `b` away and added `d`, and the device closed the gap.
    const POOL: &str = "\
gtm pool a /P/four {
    members {
        /P/edge:/P/c {
            member-order 0
        }
        /P/edge:/P/d {
            member-order 1
        }
    }
}
";
    let member = |name: &str| {
        owner("gtm/pool/a", "/P/four").part("gtm/pool/a/members", &format!("/P/edge:/P/{name}"))
    };
    let inverse = [
        add(member("b"), &[("member-order", 1.into())]),
        add(member("a"), &[("member-order", 0.into())]),
        Edit::Delete { key: member("d") },
    ];
    let seen = baselines_of(POOL, &inverse);
    let change = plan(&seen, &inverse);
    assert_eq!((change.blockers, change.irreversible), (vec![], vec![]));
    let change = ChangeSet {
        baselines: seen.into_values().collect(),
        operations: change.operations,
    };
    let step = |text: &str| Step::Tmsh {
        command: format!("modify gtm pool a /P/four members {text}"),
    };
    assert_eq!(
        units(&change).unwrap().remove(0).steps,
        [
            step("delete { /P/edge:/P/d }"),
            step("add { /P/edge:/P/a { member-order 0 } /P/edge:/P/b { member-order 1 } }"),
        ]
    );
}

/// The entries of SNMP have a folder in a file and over REST, and none in the
/// list of tmsh. BIG-IP has no kind of its own for them, so tmsh changes them
/// through `sys snmp`, and a REST change goes to the address of the entry: a
/// PATCH of `sys/snmp` would replace the whole list.
#[test]
fn an_entry_of_snmp_is_changed_on_its_own() {
    let device = "sys snmp {\n    communities {\n        one {\n            access ro\n            community-name kept\n        }\n    }\n    traps {\n        out {\n            port 162\n        }\n    }\n    users {\n        reader {\n            access ro\n        }\n    }\n}\n";
    let snmp = ObjectRef {
        kind: Kind::new("sys/snmp"),
        name: None,
        parent: None,
    };
    let entry = |list: &str, name: &str| snmp.clone().part(&*format!("sys/snmp/{list}"), name);
    let set = |list: &str, name: &str, field: &str, value: Value| Edit::Set {
        key: entry(list, name),
        path: FieldPath::new([field]),
        value,
    };
    let edits = [
        add(
            entry("communities", "/Common/two"),
            &[("source", "192.0.2.92".into())],
        ),
        set("communities", "/Common/one", "access", "rw".into()),
        set("traps", "/Common/out", "port", Value::Integer(1162)),
        Edit::Delete {
            key: entry("users", "/Common/reader"),
        },
    ];
    let baselines = baselines_of(device, &edits);
    let plan = plan(&baselines, &edits);
    assert_eq!(plan.blockers, []);
    let change = ChangeSet {
        baselines: baselines.into_values().collect(),
        operations: plan.operations,
    };
    let units_of = |units: Vec<bigip_adaptor::port::Unit>| -> Vec<Step> {
        units.into_iter().flat_map(|unit| unit.steps).collect()
    };
    let command = |text: &str| Step::Tmsh {
        command: format!("modify sys snmp {text}"),
    };
    assert_eq!(
        units_of(units(&change).unwrap()),
        [
            command("users delete { /Common/reader }"),
            command("communities modify { /Common/one { access rw } }"),
            command("traps modify { /Common/out { port 1162 } }"),
            command("communities add { /Common/two { source 192.0.2.92 } }"),
        ]
    );
    let request = |method: &str, path: &str, body: serde_json::Value| Step::Rest {
        method: method.into(),
        path: format!("/mgmt/tm/sys/snmp/{path}"),
        body,
    };
    assert_eq!(
        units_of(bigip_adaptor::codec::rest::units(&change).unwrap()),
        [
            request("DELETE", "users/~Common~reader", serde_json::Value::Null),
            request(
                "PATCH",
                "communities/~Common~one",
                serde_json::json!({"access": "rw"})
            ),
            request(
                "PATCH",
                "traps/~Common~out",
                serde_json::json!({"port": 1162})
            ),
            request(
                "POST",
                "communities",
                serde_json::json!({"name": "two", "source": "192.0.2.92"}),
            ),
        ]
    );
}

/// A new community has its secret in the command that adds it, and an existing
/// user gets its two secrets in two commands.
#[test]
fn a_secret_of_an_snmp_entry_has_its_own_command() {
    let device =
        "sys snmp {\n    users {\n        reader {\n            access ro\n        }\n    }\n}\n";
    let entry = |list: &str, name: &str| {
        ObjectRef::new("sys/snmp", "").part(&*format!("sys/snmp/{list}"), name)
    };
    let secret = |key: ObjectRef, field: &str| Edit::Secret {
        key,
        path: FieldPath::new([field]),
        token: bigip_call::secret::SecretToken::new("t1").unwrap(),
        recorded: None,
    };
    let steps = |edits: &[Edit]| {
        let baselines = baselines_of(device, edits);
        let plan = plan(&baselines, edits);
        assert_eq!(plan.blockers, []);
        let change = ChangeSet {
            baselines: baselines.into_values().collect(),
            operations: plan.operations,
        };
        let units = units(&change)?;
        let steps = units.into_iter().flat_map(|unit| unit.steps);
        Ok::<_, bigip_call::Problem>(steps.map(|step| step.native()).collect::<Vec<_>>())
    };
    let new = entry("communities", "/Common/two");
    let reader = entry("users", "/Common/reader");
    let edits = [
        add(new.clone(), &[("source", "192.0.2.92".into())]),
        secret(new, "community-name"),
        secret(reader.clone(), "auth-password"),
        secret(reader, "privacy-password"),
    ];
    assert_eq!(
        steps(&edits).unwrap(),
        [
            "modify sys snmp users modify { /Common/reader { auth-password <secret t1> } }",
            "modify sys snmp users modify { /Common/reader { privacy-password <secret t1> } }",
            "modify sys snmp communities add { /Common/two { source 192.0.2.92 \
             community-name <secret t1> } }",
        ]
    );
    for name in ["two", "/two", "/P/two", "/Common/a/two"] {
        let new = add(entry("traps", name), &[("host", "192.0.2.9".into())]);
        let refused = steps(&[new]).unwrap_err();
        assert_eq!(refused.code, "bigip.units.field", "{name}: {refused:?}");
    }
}

/// REST takes a number for a new traffic group and gives it the next free one, and
/// it refuses a change of the number (lab, 21.1.0.4).
#[test]
fn a_unit_number_of_a_traffic_group_is_refused_before_a_request() {
    let text = "cm traffic-group /Common/web {\n    unit-id 3\n}\n";
    let group = |name: &str| ObjectRef::new("cm/traffic-group", name);
    let unit = |value: i64| [("unit-id".into(), Value::Integer(value))].into();
    let new = Edit::Add {
        key: group("/Common/new"),
        fields: unit(7),
    };
    let ensured = Edit::Ensure {
        key: group("/Common/new"),
        fields: unit(7),
    };
    let changed = Edit::Set {
        key: group("/Common/web"),
        path: FieldPath::new(["unit-id"]),
        value: Value::Integer(7),
    };
    let cleared = Edit::Clear {
        key: group("/Common/web"),
        path: FieldPath::new(["unit-id"]),
    };
    for edit in [new, ensured, changed, cleared] {
        let edits = [edit];
        let preview = preview(&baselines_of(text, &edits), &edits, None);
        let refused = |problem: &Problem| {
            problem.code == "bigip.units.field" && problem.message.contains("the device sets it")
        };
        assert!(
            preview.blockers.iter().any(refused),
            "{edits:?} {:?}",
            preview.blockers
        );
    }
    // The number that the device gave is no change.
    let same = [Edit::Ensure {
        key: group("/Common/web"),
        fields: unit(3),
    }];
    let preview = preview(&baselines_of(text, &same), &same, None);
    assert!(preview.blockers.is_empty(), "{:?}", preview.blockers);
}
