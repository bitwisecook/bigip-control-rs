// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Each option of a client SSL profile, a node, an iRule, a cipher rule, a
//! cipher group and a tmsh script, through REST and through tmsh: a create, a
//! second preview that has nothing to do, a change, and an exact revert.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::appliance::preview;
use bigip_adaptor::codec::{rest::RestCodec, tmsh::TmshCodec};
use bigip_adaptor::port::{ChangeSet, Outcome, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::{Bound, CODE, Read, load, schema};
use bigip_call::{Call, Problem};
use bigip_object::{Field, Form, Kind, ObjectRef, Observation, Value};
use bigip_planner::{Change, Edit, FieldPath, Operation};
use bigip_transport_fixture::{Device, Point, gtm};
use serde_json::{Value as Json, json};

const PROC: &str = "proc script::run {} {\n    puts one\n}";
const RULE: &str = "when CLIENT_ACCEPTED {\n    set a 1\n}";

struct NoRecord;

impl Recorder for NoRecord {
    fn receipt(&self, _: &str, _: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

/// One driver of the fixture device: its reads and its writes.
struct Codec {
    name: &'static str,
    source: Bound,
    writes: Arc<dyn Transactions>,
}

fn codecs(device: &Device) -> [Codec; 2] {
    let rest = Arc::new(RestCodec::new(device.clone()));
    let tmsh = Arc::new(TmshCodec::new(device.clone()));
    [
        Codec {
            name: "rest",
            source: Bound::Codec(rest.clone()),
            writes: rest,
        },
        Codec {
            name: "tmsh",
            source: Bound::Codec(tmsh.clone()),
            writes: tmsh,
        },
    ]
}

fn read(codec: &Codec, key: &ObjectRef) -> BTreeMap<ObjectRef, Observation> {
    let read = Read::key(key.clone());
    let view = load(&Call::new(), "east", &codec.source, &read).unwrap();
    [(key.clone(), view.observation(key).unwrap().clone())].into()
}

fn plan(codec: &Codec, edit: Edit) -> (Vec<Unit>, Vec<Problem>) {
    let baselines = read(codec, edit.key());
    let preview = preview(&baselines, &[edit], Some(&*codec.writes));
    (preview.units_for_execution().to_vec(), preview.blockers)
}

fn send(codec: &Codec, units: &[Unit], attempt: &str) {
    for unit in units {
        let outcome = codec
            .writes
            .submit(&Call::new(), unit, "run", attempt, &NoRecord);
        assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:#?}");
    }
}

/// The object as the device keeps it, without its generation.
fn stored(device: &Device, key: &ObjectRef) -> Json {
    let state = device.state();
    let mut object = state.gtm[&key.kind.path()][key.name.as_deref().unwrap()].clone();
    object.as_object_mut().unwrap().remove("generation");
    if let Some(code) = object.get("apiAnonymous").and_then(Json::as_str) {
        object["apiAnonymous"] = json!(code.trim());
    }
    object
}

fn required(kind: &str) -> Vec<(&'static str, Value)> {
    match kind {
        "ltm/node" => vec![("address", "192.0.2.77".into())],
        "ltm/cipher/rule" => vec![("cipher", "ECDHE".into())],
        "ltm/rule" => vec![(CODE, RULE.into())],
        "cli/script" => vec![(CODE, PROC.into())],
        _ => vec![],
    }
}

/// Two values that differ and that the field takes.
fn values(field: &Field) -> [Value; 2] {
    match (&field.form, &field.keywords[..]) {
        (Form::Integer, _) => [Value::Integer(7), Value::Integer(9)],
        (_, [one, other, ..]) => [Value::from(&**one), Value::from(&**other)],
        (Form::Link(_), [word]) => ["/Common/a".into(), Value::from(&**word)],
        (Form::Link(_), _) => ["/Common/a".into(), "/Common/b".into()],
        (_, [word]) => ["10".into(), Value::from(&**word)],
        _ if &*field.name == "session" => ["user-disabled".into(), "user-enabled".into()],
        _ => ["10".into(), "20".into()],
    }
}

fn round(kind: &str, name: &str, [first, second]: &[Value; 2]) {
    let key = ObjectRef::new(kind, "/P/new");
    let device = Device::with_pool("/P/checkout", &[]);
    for codec in &codecs(&device) {
        let what = format!("{} {kind} {name}", codec.name);
        let mut fields: BTreeMap<Box<str>, Value> = BTreeMap::new();
        fields.extend(required(kind).into_iter().map(|(n, v)| (n.into(), v)));
        fields.insert(name.into(), first.clone());
        let add = Edit::Add {
            key: key.clone(),
            fields: fields.clone(),
        };
        let (units, blockers) = plan(codec, add);
        assert_eq!(blockers, [], "{what}");
        send(codec, &units, "create");

        let set = |name: &str, value: &Value| Edit::Set {
            key: key.clone(),
            path: FieldPath::new([name]),
            value: value.clone(),
        };
        for (name, value) in &fields {
            let (units, blockers) = plan(codec, set(name, value));
            assert_eq!(blockers, [], "{what}: second preview of {name}");
            assert_eq!(units.len(), 0, "{what}: second preview of {name}");
        }

        let before = stored(&device, &key);
        let (units, blockers) = plan(codec, set(name, second));
        assert_eq!(blockers, [], "{what}: change");
        send(codec, &units, "change");
        let after = stored(&device, &key);
        assert_ne!(before, after, "{what}: change");
        if name != CODE {
            assert_eq!(
                before.get("apiAnonymous"),
                after.get("apiAnonymous"),
                "{what}"
            );
        }

        let back = ChangeSet {
            operations: units
                .into_iter()
                .flat_map(|unit| unit.operations)
                .map(|op| Operation {
                    change: op.inverse,
                    inverse: op.change,
                    ..op
                })
                .collect(),
            baselines: read(codec, &key).into_values().collect(),
        };
        send(codec, &codec.writes.units(&back).unwrap(), "revert");
        assert_eq!(before, stored(&device, &key), "{what}: revert");
        device.state().gtm.get_mut(kind).unwrap().clear();
    }
}

#[test]
fn each_option_is_made_changed_and_given_back() {
    // The fields of these kinds that earlier tests cover, or that hold names.
    let other = [
        "address",
        "allow",
        "cert",
        "chain",
        "cipher",
        "defaults-from",
        "exclude",
        "key",
        "monitor",
        "options",
        "require",
    ];
    for kind in [
        "ltm/profile/client-ssl",
        "ltm/node",
        "ltm/rule",
        "ltm/cipher/rule",
        "ltm/cipher/group",
        "cli/script",
    ] {
        let known = schema().get(&Kind::new(kind)).unwrap();
        let fields = known.fields.iter().filter(|f| !f.device && !f.fixed);
        for field in fields.filter(|field| !other.contains(&&*field.name)) {
            round(kind, &field.name, &values(field));
        }
    }
}

#[test]
fn the_code_of_a_rule_and_of_a_script_is_changed_and_given_back() {
    round(
        "ltm/rule",
        CODE,
        &[RULE.into(), RULE.replace('1', "2").as_str().into()],
    );
    round(
        "cli/script",
        CODE,
        &[PROC.into(), PROC.replace("one", "two").as_str().into()],
    );
}

/// A script with a description, as REST and tmsh both read it.
fn script(device: &Device, more: &Json) -> ObjectRef {
    let mut fields = json!({"apiAnonymous": format!("{PROC}\n"), "description": "kept",
        "ignoreVerification": "false", "totalSigningStatus": "not-all-signed",
        "verificationStatus": "none"});
    let fields_map = fields.as_object_mut().unwrap();
    fields_map.extend(more.as_object().unwrap().clone());
    let made = gtm::object("cli/script", "/P/drain", 100, &fields);
    let mut state = device.state();
    let scripts = state.gtm.entry("cli/script".into()).or_default();
    scripts.insert("/P/drain".into(), made);
    ObjectRef::new("cli/script", "/P/drain")
}

#[test]
fn a_change_of_a_script_keeps_its_other_options() {
    let device = Device::with_pool("/P/checkout", &[]);
    let key = script(&device, &json!({}));
    for codec in &codecs(&device) {
        let driver = codec.name;
        let seen = read(codec, &key).remove(&key).unwrap();
        let text = |field: &str| seen.field(field).value().map(ToString::to_string);
        let code = stored(&device, &key)["apiAnonymous"].clone();
        assert_eq!(text(CODE).unwrap().trim(), code, "{driver}");
        assert_eq!(text("description").as_deref(), Some("kept"), "{driver}");
        let edit = Edit::Set {
            key: key.clone(),
            path: FieldPath::new([CODE]),
            value: PROC.replace("one", driver).as_str().into(),
        };
        let (units, _) = plan(codec, edit);
        send(codec, &units, driver);
        let now = stored(&device, &key);
        assert_eq!(now["description"], "kept", "{driver}");
        assert_eq!(now["apiAnonymous"], PROC.replace("one", driver), "{driver}");
    }
}

#[test]
fn a_change_of_a_script_is_refused_when_a_create_cannot_give_all_back() {
    let device = Device::with_pool("/P/checkout", &[]);
    let [codec, _] = codecs(&device);
    for lost in [
        "scriptSignature",
        "scriptChecksum",
        "signingKey",
        "anotherOption",
    ] {
        let key = script(&device, &json!({lost: "value"}));
        let before = stored(&device, &key);
        let edit = Edit::Set {
            key: key.clone(),
            path: FieldPath::new(["description"]),
            value: "other".into(),
        };
        let (units, blockers) = plan(&codec, edit);
        assert_eq!(units.len(), 0, "{lost}");
        assert!(
            blockers.iter().any(|b| b.message.contains(lost)),
            "{blockers:?}"
        );
        assert_eq!(before, stored(&device, &key));
    }
}

#[test]
fn a_script_that_the_device_does_not_delete_stays_as_it_was() {
    // The lab did not yet show the real text of such a refusal.
    const IN_USE: &str = "01070265:3: The script (/P/drain) cannot be deleted because it is in use";
    let device = Device::with_pool("/P/checkout", &[]);
    let key = script(&device, &json!({}));
    let before = stored(&device, &key);
    let [codec, _] = codecs(&device);
    let edit = Edit::Set {
        key: key.clone(),
        path: FieldPath::new(["description"]),
        value: "other".into(),
    };
    let (units, _) = plan(&codec, edit);
    let commit = "/mgmt/tm/transaction/";
    device.fault_at("PATCH", commit, Point::Reply(400, IN_USE));
    let outcome = codec
        .writes
        .submit(&Call::new(), &units[0], "run", "attempt", &NoRecord);
    let Outcome::Refused { problem, .. } = outcome else {
        panic!("{outcome:#?}");
    };
    assert_eq!(problem.native.text.as_deref(), Some(IN_USE), "{problem:#?}");
    assert_eq!(before, stored(&device, &key));
}

#[test]
fn a_deleted_node_comes_back_without_the_state_that_the_device_sets() {
    let device = Device::with_pool("/P/checkout", &[]);
    let [rest, _] = codecs(&device);
    let key = ObjectRef::new("ltm/node", "/P/new");
    let fields = || required("ltm/node").into_iter().map(|(n, v)| (n.into(), v));
    let add = Edit::Add {
        key: key.clone(),
        fields: fields().collect(),
    };
    send(&rest, &plan(&rest, add).0, "create");
    let irreversible = || {
        let edits = [Edit::Delete { key: key.clone() }];
        let found = preview(&read(&rest, &key), &edits, Some(&*rest.writes));
        let units = found.units_for_execution().to_vec();
        (units, found.irreversible)
    };
    let (units, one_way) = irreversible();
    assert_eq!(one_way, []);
    let Change::Create(back) = &units[0].operations[0].inverse else {
        panic!("{units:#?}");
    };
    assert!(!back.contains_key("state"), "{back:?}");

    let mut state = device.state();
    let nodes = state.gtm.get_mut("ltm/node").unwrap();
    nodes.get_mut("/P/new").unwrap()["state"] = json!("user-down");
    drop(state);
    let (_, one_way) = irreversible();
    assert!(one_way[0].message.contains("user-down"), "{one_way:?}");
}
