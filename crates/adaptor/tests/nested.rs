// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Each nested block of the catalogue gives the same typed fields over REST,
//! over tmsh and in an archive.

use std::fmt::Write as _;
use std::sync::Arc;

use bigip_adaptor::{
    Bound, Read, ReadPlan, View, assemble, codec::archive::ArchiveCodec, codec::rest::native,
    codec::tmsh::read_text, load, schema,
};
use bigip_call::Call;
use bigip_object::{Field, Form, Kind, KindSchema, ObjectRef, Observation, Value as FieldValue};
use bigip_transport_file::Bytes;
use serde_json::{Map, Value, json};

/// The name of an object that a link of these kinds leads to. An object that is in
/// no partition has a bare name.
fn target(kinds: &[Kind], name: &str) -> String {
    let bare = [
        "asm/server-technologies",
        "auth/partition",
        "auth/user",
        "net/interface",
        "net/trunk",
    ];
    if !kinds.is_empty() && kinds.iter().all(|kind| bare.contains(&&*kind.path())) {
        name.to_owned()
    } else {
        format!("/Common/{name}")
    }
}

/// One value of a field as text and as JSON.
fn value(field: &Field) -> Option<(String, Value)> {
    let word = |text: &str| Some((text.to_owned(), json!(text)));
    match &field.form {
        Form::Text => match field.keywords.first() {
            Some(first) => word(first),
            None => word("some-word"),
        },
        Form::Integer => Some(("7".into(), json!(7))),
        Form::Time => word("2026-12-24T21:42:12Z"),
        Form::Address => word("192.0.2.1"),
        Form::Network => word("192.0.2.0/24"),
        Form::Target => word("*:80"),
        Form::Endpoint(_) => word("192.0.2.1:80"),
        Form::Monitors(_) => word("/Common/one"),
        Form::Link(kinds) => word(&target(kinds, "one")),
        Form::Links(kinds) => {
            let [one, two] = ["one", "two"].map(|name| target(kinds, name));
            Some((format!("{{ {one} {two} }}"), json!([one, two])))
        }
        Form::List(_) => Some(("{ 1 2 }".into(), json!(["1", "2"]))),
        Form::Block(kind) => {
            let (text, value) = body(schema().get(kind)?, None);
            Some((format!("{{\n{text}}}"), value))
        }
        Form::Blocks(kind) => {
            let known = schema().get(kind)?;
            let mut text = String::new();
            let mut all = vec![];
            for at in 0..2 {
                let key = known.key.as_deref().and_then(|key| known.get(key));
                let name = match key.map(|key| &key.form) {
                    None => at.to_string(),
                    Some(Form::Link(kinds)) => target(kinds, &format!("key{at}")),
                    Some(Form::Integer) => (at + 10).to_string(),
                    Some(_) => format!("key{at}"),
                };
                let (inner, mut value) = body(known, known.key.as_deref());
                if key.is_some() {
                    value["name"] = json!(name);
                }
                writeln!(text, "{name} {{\n{inner}}}").unwrap();
                all.push(value);
            }
            Some((format!("{{\n{text}}}"), json!(all)))
        }
        _ => None,
    }
}

fn body(known: &KindSchema, key: Option<&str>) -> (String, Value) {
    let mut text = String::new();
    let mut all = Map::new();
    for field in &known.fields {
        if Some(&*field.name) == key || field.not_in_text {
            continue;
        }
        if field.form == Form::Flag {
            writeln!(text, "{}", field.tmsh).unwrap();
            all.insert(field.rest.to_string(), json!(true));
        } else if let Some((shown, value)) = value(field) {
            writeln!(text, "{} {shown}", field.tmsh).unwrap();
            all.insert(field.rest.to_string(), value);
        }
    }
    (text, Value::Object(all))
}

fn flat(object: &Observation, path: &str, found: &mut Vec<String>) {
    for (field, blocks) in &object.blocks {
        for (at, block) in blocks.iter().enumerate() {
            let name = block.key.name.as_deref().unwrap_or_default();
            let path = format!("{path}{field}[{at} {name}].");
            let known = schema().get(&block.key.kind).unwrap();
            for (name, state) in &block.fields {
                let is_block = known
                    .get(name)
                    .is_none_or(|f| matches!(f.form, Form::Block(_) | Form::Blocks(_)));
                if !is_block {
                    found.push(format!("{path}{name}={state:?}"));
                }
            }
            flat(block, &path, found);
        }
    }
}

fn shown(view: &View, key: &ObjectRef) -> Vec<String> {
    let mut found = vec![];
    flat(view.observation(key).unwrap(), "", &mut found);
    found
}

/// The object over tmsh, in an archive and over REST.
fn views(kind: &Kind, name: &str, text: &str, reply: &Map<String, Value>) -> Option<[View; 3]> {
    let config = format!("{} {name} {{\n{text}}}\n", kind.as_str());
    let read = Read::kind(&kind.path());
    let plan = ReadPlan {
        kinds: [kind.clone()].into(),
        ..ReadPlan::default()
    };
    let tmsh = assemble("east", read_text(&config, "/", &plan, "tmsh"), &read).ok()?;

    let bytes = Arc::new(Bytes::new("site.scf", config.into_bytes()));
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    let archive = load(&Call::new(), "east", &codec, &read).ok()?;

    let mut reply = reply.clone();
    reply.insert("fullPath".into(), json!(name));
    let mut batch = read_text("", "/", &ReadPlan::default(), "rest");
    let mut one = native(kind, &Value::Object(reply)).ok()?;
    one.input.name = one.input.name.filter(|name| !name.is_empty());
    batch.inputs.push(one);
    let rest = assemble("east", batch, &read).ok()?;
    Some([tmsh, archive, rest])
}

#[test]
fn each_nested_block_is_the_same_from_each_source() {
    let (mut faults, mut skipped) = (vec![], vec![]);
    let (mut kinds, mut fields) = (0, 0);
    let catalogue = bigip_adaptor::catalogue();
    for entry in catalogue.kinds() {
        let kind = Kind::new(&entry.id);
        let Some(known) = schema().get(&kind) else {
            continue;
        };
        let has_block = |f: &Field| matches!(f.form, Form::Block(_) | Form::Blocks(_));
        // The text of a kind with code is the code.
        if known.code.is_some()
            || entry.part_of.is_some()
            || entry.id.ends_with('*')
            || !known.fields.iter().any(has_block)
        {
            continue;
        }
        let (mut text, mut reply) = (String::new(), Map::new());
        for field in known.fields.iter().filter(|f| has_block(f)) {
            if let Some((shown, value)) = value(field) {
                writeln!(text, "{} {shown}", field.tmsh).unwrap();
                reply.insert(field.rest.to_string(), value);
            }
        }
        // A kind has names in folders, bare names, or one object without a name.
        let views = ["/P/one", "one", ""].iter().find_map(|name| {
            let views = views(&kind, name, &text, &reply)?;
            let key = ObjectRef {
                name: (!name.is_empty()).then(|| (*name).into()),
                ..ObjectRef::new(kind.clone(), name)
            };
            let there = views.iter().all(|v| v.observation(&key).is_some());
            there.then_some((views, key))
        });
        let Some(([over_tmsh, archive, over_rest], key)) = views else {
            skipped.push(entry.id);
            continue;
        };
        let expected = shown(&over_tmsh, &key);
        kinds += 1;
        fields += expected.len();
        for (view, source) in [(&archive, "archive"), (&over_rest, "rest")] {
            let found = shown(view, &key);
            if let Some((one, two)) = expected.iter().zip(&found).find(|(a, b)| a != b) {
                faults.push(format!("{} {source}: {one} | {two}", entry.id));
            } else if expected.len() != found.len() {
                faults.push(format!(
                    "{} {source}: {} {}",
                    entry.id,
                    expected.len(),
                    found.len()
                ));
            }
        }
    }
    println!("{kinds} kinds, {fields} fields, skipped {skipped:?}");
    assert!(faults.is_empty(), "{} {}", faults.len(), faults.join("\n"));
}

/// Reads one object from each source and gives the entries of its blocks.
fn entries(kind: &str, name: &str, text: &str, reply: &Value) -> [Vec<String>; 3] {
    let kind = Kind::new(kind);
    let views = views(&kind, name, text, reply.as_object().unwrap()).unwrap();
    views.map(|view| shown(&view, &ObjectRef::new(kind.clone(), name)))
}

/// A lab read of an external monitor gave this REST form.
#[test]
fn a_variable_of_a_monitor_has_a_name_and_a_value() {
    for kind in [
        "gtm/monitor/external",
        "ltm/monitor/external",
        "ltm/monitor/snmp-dca",
        "ltm/monitor/snmp-dca-base",
    ] {
        let [tmsh, archive, rest] = entries(
            kind,
            "/P/one",
            "    timeout 16\n    user-defined HOST a.example\n    user-defined PATH \"/a b\"\n",
            &json!({"timeout": 16, "apiRawValues": {
                "userDefined HOST": "a.example", "userDefined PATH": "/a b"}}),
        );
        assert_eq!(tmsh.len(), 4, "{tmsh:?}");
        assert!(
            tmsh[0].starts_with("user-defined[0 HOST].name="),
            "{tmsh:?}"
        );
        assert!(tmsh[3].contains("Text(\"/a b\")"), "{tmsh:?}");
        assert_eq!(tmsh, archive);
        assert_eq!(tmsh, rest);
    }
}

#[test]
fn an_agent_of_an_access_policy_item_keeps_its_type() {
    let [tmsh, archive, rest] = entries(
        "apm/policy/policy-item",
        "/P/one",
        "    agents {\n        /P/deny {\n            type ending-deny\n        }\n    }\n",
        &json!({"agents": [{"name": "deny", "partition": "P", "type": "ending-deny"}]}),
    );
    assert_eq!(tmsh.len(), 2, "{tmsh:?}");
    assert!(tmsh[1].contains("ending-deny"), "{tmsh:?}");
    assert_eq!(tmsh, archive);
    assert_eq!(tmsh, rest);
}

#[test]
fn the_services_of_a_self_ip_are_a_list_from_each_source() {
    let kind = Kind::new("net/self");
    for (text, reply, expected) in [
        ("default", json!(["default"]), vec!["default"]),
        ("{ default }", json!(["default"]), vec!["default"]),
        (
            "{ tcp:22 tcp:443 }",
            json!(["tcp:22", "tcp:443"]),
            vec!["tcp:22", "tcp:443"],
        ),
        ("none", json!("none"), vec![]),
    ] {
        let mut fields = Map::new();
        fields.insert("allowService".into(), reply);
        let text = format!("    allow-service {text}\n");
        let expected = expected
            .into_iter()
            .map(|word| FieldValue::Text(word.into()));
        let expected = FieldValue::List(expected.collect());
        for view in views(&kind, "/P/one", &text, &fields).unwrap() {
            let object = view.observation(&ObjectRef::new(kind.clone(), "/P/one"));
            let state = object.unwrap().field("allow-service");
            assert_eq!(state.value(), Some(&expected), "{text}");
        }
    }
}

/// A saved configuration has no line for the bundle, and the device gives the
/// one of the partition of the profile.
#[test]
fn a_connectivity_profile_has_the_bundle_of_its_partition() {
    let kind = Kind::new("apm/profile/connectivity");
    for partition in ["Common", "P"] {
        let name = format!("/{partition}/one");
        let bundle = format!("/{partition}/default-citrix-client-bundle");
        let mut reply = Map::new();
        reply.insert("citrixClientBundle".into(), json!(bundle));
        for view in views(&kind, &name, "    location-specific true\n", &reply).unwrap() {
            let object = view.observation(&ObjectRef::new(kind.clone(), &name));
            let state = object.unwrap().field("citrix-client-bundle");
            let expected = FieldValue::Text(bundle.as_str().into());
            assert_eq!(state.value(), Some(&expected), "{name}");
        }
    }
}

/// REST gives a list of names with the links to the objects beside it, such as
/// `caDevices` and `caDevicesReference` of a trust domain.
#[test]
fn a_list_with_its_references_beside_it_is_not_lost() {
    let mut lost = vec![];
    for known in schema().kinds() {
        let kind = &known.kind;
        if kind.as_str().ends_with('*') || known.code.is_some() {
            continue;
        }
        for field in &known.fields {
            let reply = json!({
                "fullPath": "/P/one",
                &*field.rest: ["/Common/a", "/Common/b"],
                format!("{}Reference", field.rest): [
                    {"link": "https://localhost/mgmt/tm/x/~Common~a?ver=21.1.0"},
                    {"link": "https://localhost/mgmt/tm/x/~Common~b?ver=21.1.0"},
                ],
            });
            let Ok(one) = native(kind, &reply) else {
                continue;
            };
            let shown = format!("{:?}", one.input);
            if !shown.contains("Common/a") || !shown.contains("Common/b") {
                lost.push(format!("{kind} {} {:?}", field.name, field.form));
            }
        }
    }
    assert!(lost.is_empty(), "{} {}", lost.len(), lost.join("\n"));
}
