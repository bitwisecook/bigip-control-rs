// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Each option of an SSL profile, a node, an iRule, a cipher rule, a
//! cipher group and a tmsh script, through REST and through tmsh: a create, a
//! second preview that has nothing to do, a change, and an exact revert.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::appliance::preview;
use bigip_adaptor::codec::{rest::RestCodec, tmsh::TmshCodec};
use bigip_adaptor::port::{ChangeSet, Outcome, Receipt, Recorder, Step, Transactions, Unit};
use bigip_adaptor::preview::Preview;
use bigip_adaptor::{Bound, CODE, Read, load, schema};
use bigip_call::{
    Call, Problem,
    secret::{SecretLookup, SecretToken, is_secret_field},
};
use bigip_object::{
    Field, FieldState, Form, Kind, ObjectRef, Observation, Presence, Provenance, Value,
};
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
        // The next create of the same object has the same fence. The tmsh of the
        // fixture has no command that removes one.
        if codec.name == "rest" {
            codec.writes.release(&Call::new(), unit).unwrap();
        }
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
        "ltm/node" => vec![("fqdn", "host.example.test".into())],
        "ltm/cipher/rule" => vec![("cipher", "ECDHE".into())],
        "ltm/rule" => vec![(CODE, RULE.into())],
        "cli/script" => vec![(CODE, PROC.into())],
        _ => vec![],
    }
}

/// Two values that differ and that the field takes.
fn values(field: &Field) -> [Value; 2] {
    match (&field.form, &field.keywords[..]) {
        (Form::List(_), _) => [field.form.read("a b"), Value::List(vec!["c".into()])],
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
        // An edit can give the words of a list as one text.
        let list = |items: &Vec<Value>| {
            let words: Vec<_> = items.iter().map(ToString::to_string).collect();
            Value::from(&*words.join(" "))
        };
        let as_text = match first {
            Value::List(items) => vec![(name.into(), list(items))],
            _ => vec![],
        };
        for (name, value) in fields.clone().into_iter().chain(as_text) {
            let (name, value) = (&name, &value);
            let (units, blockers) = plan(codec, set(name, value));
            assert_eq!(blockers, [], "{what}: second preview of {name}");
            assert_eq!(units.len(), 0, "{what}: second preview of {name}");
        }

        let before = stored(&device, &key);
        let (units, blockers) = plan(codec, set(name, second));
        // A merge has no fence, so the preview refuses it as the commit does.
        if codec.name == "tmsh" && name == CODE {
            assert_eq!(codes(&blockers), ["bigip.content.unfenced-merge"]);
            device.state().gtm.get_mut(kind).unwrap().clear();
            continue;
        }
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

        send(codec, &inverse(codec, &units, &key), "revert");
        assert_eq!(before, stored(&device, &key), "{what}: revert");
        device.state().gtm.get_mut(kind).unwrap().clear();
    }
}

#[test]
fn each_option_is_made_changed_and_given_back() {
    // The fields of these kinds that earlier tests cover, or that hold names. An
    // object of an application service takes no change, and the device checks a
    // checksum or a signature against the code, which the fixture does not.
    let other = [
        "address",
        "allow",
        "app-service",
        "cert",
        "chain",
        "cipher",
        "defaults-from",
        "exclude",
        "key",
        "monitor",
        "options",
        "require",
        "script-checksum",
        "script-signature",
    ];
    for kind in [
        "ltm/profile/client-ssl",
        "ltm/profile/server-ssl",
        "ltm/node",
        "ltm/rule",
        "ltm/cipher/rule",
        "ltm/cipher/group",
        "cli/script",
    ] {
        let known = schema().get(&Kind::new(kind)).unwrap();
        let fields = known
            .fields
            .iter()
            .filter(|f| !f.device && !f.fixed && !f.unproven_write && f.form.block().is_none());
        for field in fields.filter(|f| !other.contains(&&*f.name) && !is_secret_field(&f.name)) {
            round(kind, &field.name, &values(field));
        }
    }
}

/// `sys ntp` has no name, so no name goes into its command or its path.
#[test]
fn a_setting_without_a_name_is_written_without_one() {
    let device = Device::with_pool("/P/checkout", &[]);
    let provenance = Provenance {
        source: "rest".into(),
        revision: None,
        complete: true,
    };
    // A load gives the key an empty name, and the object of a view has none.
    let loaded = ObjectRef::new("sys/ntp", "");
    let mut nameless = loaded.clone();
    nameless.name = None;
    let mut seen = Observation::present("east", loaded.clone(), provenance);
    let zone = FieldState::explicit(Value::from("UTC"));
    seen.fields.insert("timezone".into(), zone);
    let baselines = BTreeMap::from([(loaded.clone(), seen)]);
    for codec in &codecs(&device) {
        for key in [&loaded, &nameless] {
            let edit = Edit::Set {
                key: key.clone(),
                path: FieldPath::new(["timezone"]),
                value: "Europe/London".into(),
            };
            let preview = preview(&baselines, &[edit], Some(&*codec.writes));
            assert_eq!(preview.blockers, []);
            let units = preview.units_for_execution();
            let steps = format!("{:?}", units[0].steps);
            let expected = match codec.name {
                "rest" => "/mgmt/tm/sys/ntp\"",
                _ => "modify sys ntp { timezone Europe/London }",
            };
            assert!(steps.contains(expected), "{steps}");
        }
    }
}

#[test]
fn no_monitor_on_a_node_is_set_and_given_back() {
    let (default, none): (Value, Value) = ("default".into(), "none".into());
    round("ltm/node", "monitor", &[default.clone(), none.clone()]);
    round("ltm/node", "monitor", &[none, default]);
}

#[test]
fn a_cipher_group_is_made_changed_and_given_back_with_its_rules() {
    let key = ObjectRef::new("ltm/cipher/group", "/P/group");
    let rules = |names: &[&str]| Value::List(names.iter().map(|n| Value::from(*n)).collect());
    let device = Device::with_pool("/P/checkout", &[]);
    for codec in &codecs(&device) {
        let what = codec.name;
        let fields = [
            ("allow", rules(&["/P/one", "/P/two"])),
            ("exclude", rules(&["/P/three"])),
        ];
        let (units, blockers) = plan(codec, add(&key, &fields));
        assert_eq!(blockers, [], "{what}");
        send(codec, &units, "create");
        let rules_of = || {
            let group = stored(&device, &key);
            [group["allow"].clone(), group["exclude"].clone()]
        };
        let made = rules_of();
        for edit in [
            set_in(&key, "allow", &rules(&["/P/three"])),
            Edit::Delete { key: key.clone() },
        ] {
            let (units, blockers) = plan(codec, edit);
            assert_eq!(blockers, [], "{what}");
            assert!(!units.is_empty(), "{what}");
            send(codec, &units, "change");
            send(codec, &inverse(codec, &units, &key), "revert");
            assert_eq!(rules_of(), made, "{what}");
        }
        let groups = &mut device.state().gtm;
        groups.get_mut("ltm/cipher/group").unwrap().clear();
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

#[test]
fn a_server_ssl_profile_warns_when_the_name_is_not_checked() {
    let key = ObjectRef::new("ltm/profile/server-ssl", "/P/tls");
    let untrusted = "untrusted-cert-response-control";
    let device = Device::with_pool("/P/checkout", &[]);
    for codec in &codecs(&device) {
        let warnings = |edits: &[Edit]| {
            let preview = plan_all(codec, &key, edits);
            assert_eq!(preview.blockers, [], "{}", codec.name);
            preview
                .warnings
                .iter()
                .map(|one| one.code.clone())
                .collect::<Vec<_>>()
        };
        let weak = ["bigip.preview.unchecked-name"];
        let required = [("peer-cert-mode", "require".into())];
        let both = [
            ("peer-cert-mode", "require".into()),
            (untrusted, "ignore".into()),
        ];
        let unused = [
            ("peer-cert-mode", "ignore".into()),
            (untrusted, "ignore".into()),
        ];
        assert_eq!(warnings(&[add(&key, &required)]), [""; 0]);
        assert_eq!(warnings(&[add(&key, &unused)]), [""; 0]);
        assert_eq!(warnings(&[add(&key, &both)]), weak);

        let (units, _) = plan(codec, add(&key, &required));
        send(codec, &units, "create");
        let ignore = set_in(&key, untrusted, &"ignore".into());
        assert_eq!(warnings(std::slice::from_ref(&ignore)), weak);
        let off = set_in(&key, "peer-cert-mode", &"ignore".into());
        assert_eq!(warnings(&[ignore.clone(), off]), [""; 0]);
        let (units, _) = plan(codec, ignore);
        send(codec, &units, "ignore");
        let name = set_in(&key, "authenticate-name", &"web.example".into());
        assert_eq!(warnings(&[name]), weak);
        assert_eq!(
            warnings(&[set_in(&key, "description", &"one".into())]),
            [""; 0]
        );
        device.state().gtm.clear();
    }
}

/// The create has code of more than one line, so it is a merge. The other writes
/// are commands in a transaction.
#[test]
fn each_write_of_a_script_over_tmsh_has_a_record_for_its_route() {
    let key = ObjectRef::new("cli/script", "/P/drain");
    let device = Device::with_pool("/P/checkout", &[]);
    let [_, tmsh] = &codecs(&device);
    let records = bigip_adaptor::appliance::capabilities();
    for (edit, operation, route) in [
        (
            add(&key, &[(CODE, PROC.into())]),
            "create",
            "route:tmsh-merge:1",
        ),
        (
            set_in(&key, "description", &"one".into()),
            "set-field",
            "route:tmsh-transaction:1",
        ),
        (
            Edit::Delete { key: key.clone() },
            "delete",
            "route:tmsh-transaction:1",
        ),
    ] {
        let (units, blockers) = plan(tmsh, edit);
        assert_eq!(blockers, [], "{operation}");
        let needs: Vec<_> = units.iter().flat_map(|unit| &unit.needs).collect();
        let [need] = needs[..] else {
            panic!("{operation}: {needs:?}");
        };
        assert_eq!((&*need.operation, &*need.route), (operation, route));
        assert!(
            records.iter().any(|record| record.kind == need.kind
                && record.operation == need.operation
                && record.route == need.route),
            "{need:?}"
        );
        send(tmsh, &units, operation);
    }
}

fn add(key: &ObjectRef, fields: &[(&str, Value)]) -> Edit {
    let fields = fields.iter().map(|(n, v)| ((*n).into(), v.clone()));
    Edit::Add {
        key: key.clone(),
        fields: fields.collect(),
    }
}

/// The catalogue does not describe `signature-algorithms`, and not the list
/// `cert-extension-includes`.
#[test]
fn a_deleted_object_comes_back_with_an_option_that_the_catalogue_lacks() {
    let extensions = json!(["basic-constraints", "subject-alternative-name"]);
    for (kind, fields) in [
        (
            "ltm/cipher/rule",
            json!({"cipher": "ECDHE", "signatureAlgorithms": "DEFAULT"}),
        ),
        (
            "ltm/profile/client-ssl",
            json!({"certExtensionIncludes": extensions}),
        ),
    ] {
        let key = ObjectRef::new(kind, "/P/own");
        let device = Device::with_pool("/P/checkout", &[]);
        let made = gtm::object(kind, "/P/own", 100, &fields);
        let objects = [("/P/own".to_owned(), made)].into();
        device.state().gtm.insert(key.kind.path(), objects);
        for codec in &codecs(&device) {
            let what = format!("{kind} over {}", codec.name);
            let gone = plan_all(codec, &key, &[Edit::Delete { key: key.clone() }]);
            assert_eq!(gone.blockers, [], "{what}");
            assert_eq!(gone.irreversible, [], "{what}");
            let units = gone.units_for_execution();
            send(codec, units, "delete");
            let [Operation { change, .. }] = &units[0].inverse()[..] else {
                panic!("{units:?}")
            };
            let Change::Create(back) = change.clone() else {
                panic!("{change:?}")
            };
            let restore = Edit::Restore {
                key: key.clone(),
                fields: back,
            };
            let (units, blockers) = plan(codec, restore);
            assert_eq!(blockers, [], "{what}");
            send(codec, &units, "revert");
            for (field, value) in fields.as_object().unwrap() {
                assert_eq!(stored(&device, &key)[field], *value, "{what}");
            }
        }
    }
}

#[test]
fn a_node_with_a_domain_name_is_made_with_its_options_and_given_back() {
    let key = ObjectRef::new("ltm/node", "/P/web");
    let device = Device::with_pool("/P/checkout", &[]);
    for codec in &codecs(&device) {
        let fields = [
            ("fqdn", "web.example.test".into()),
            ("fqdn-address-family", "all".into()),
            ("fqdn-autopopulate", "enabled".into()),
            ("fqdn-down-interval", Value::Integer(10)),
            ("fqdn-interval", "60".into()),
        ];
        let (units, blockers) = plan(codec, add(&key, &fields));
        assert_eq!(blockers, [], "{}", codec.name);
        send(codec, &units, "create");
        let made = stored(&device, &key);
        let fqdn = json!({"tmName": "web.example.test", "addressFamily": "all",
            "autopopulate": "enabled", "downInterval": 10, "interval": "60"});
        assert_eq!(made["fqdn"], fqdn, "{}", codec.name);

        let ensure = Edit::Ensure {
            key: key.clone(),
            fields: fields.map(|(n, v)| (n.into(), v)).into(),
        };
        let (units, blockers) = plan(codec, ensure);
        assert_eq!((units.len(), blockers), (0, vec![]), "{}", codec.name);

        // The name stays for the life of the node.
        let rename = Edit::Set {
            key: key.clone(),
            path: FieldPath::new(["fqdn"]),
            value: "other.example.test".into(),
        };
        let (_, blockers) = plan(codec, rename);
        assert_eq!(blockers.len(), 1, "{}", codec.name);
        assert!(blockers[0].message.contains("only at creation"));

        // A delete gives the node back with its name and its options.
        let (units, blockers) = plan(codec, Edit::Delete { key: key.clone() });
        assert_eq!(blockers, [], "{}", codec.name);
        send(codec, &units, "delete");
        send(codec, &inverse(codec, &units, &key), "revert");
        assert_eq!(stored(&device, &key), made, "{}", codec.name);
        device.state().gtm.get_mut("ltm/node").unwrap().clear();
    }
}

#[test]
fn a_node_that_big_ip_made_from_a_domain_name_stays_with_the_device() {
    let key = ObjectRef::new("ltm/node", "/P/_auto_192.0.2.7");
    let device = Device::with_pool("/P/checkout", &[]);
    let fields = json!({"address": "192.0.2.7", "ephemeral": "true", "ratio": 1,
        "fqdn": {"tmName": "web.example.test", "addressFamily": "ipv4",
            "autopopulate": "disabled", "downInterval": 5, "interval": "3600"}});
    let made = gtm::object("ltm/node", "/P/_auto_192.0.2.7", 100, &fields);
    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert("/P/_auto_192.0.2.7".to_owned(), made);
    device.state().gtm.insert("ltm/node".into(), nodes);
    for codec in &codecs(&device) {
        let address: BTreeMap<Box<str>, Value> = [("address".into(), "192.0.2.7".into())].into();
        for edit in [
            Edit::Ensure {
                key: key.clone(),
                fields: address,
            },
            Edit::Delete { key: key.clone() },
            Edit::Set {
                key: key.clone(),
                path: FieldPath::new(["ratio"]),
                value: Value::Integer(3),
            },
        ] {
            let (_, blockers) = plan(codec, edit);
            let codes: Vec<_> = blockers.iter().map(|b| &*b.code).collect();
            assert_eq!(
                codes,
                ["bigip.ownership.other"],
                "{} {blockers:#?}",
                codec.name
            );
        }
        let (_, blockers) = plan(codec, Edit::RequirePresent { key: key.clone() });
        assert_eq!(blockers, [], "{}", codec.name);
    }
}

const DOMAIN: &str = "web.example.test";

fn pool_member(name: &str) -> ObjectRef {
    ObjectRef::new("ltm/pool", "/P/web").part("ltm/pool/members", name)
}

/// A device whose DNS knows two addresses for the name.
fn with_dns() -> Device {
    let device = Device::with_pool("/P/web", &[("/P/192.0.2.9:80", 1)]);
    let addresses = ["192.0.2.77", "192.0.2.78"].map(str::to_owned);
    device.state().dns.insert(DOMAIN.into(), addresses.into());
    device
}

/// The members with their ratios and what the device shows of the name.
fn shown(device: &Device) -> BTreeMap<String, (i64, Json)> {
    let state = device.state();
    let Some(pool) = state.pools.get("/P/web") else {
        return BTreeMap::new();
    };
    let of = |name: &String, member: &bigip_transport_fixture::Member| {
        (name.clone(), (member.ratio, json!(member.other)))
    };
    pool.members.iter().map(|(n, m)| of(n, m)).collect()
}

#[test]
fn a_member_with_a_domain_name_is_made_changed_and_given_back() {
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    let member = pool_member("/P/web.example.test:80");
    let fields = [
        ("fqdn", DOMAIN.into()),
        ("fqdn-autopopulate", "enabled".into()),
    ];
    for at in 0..2 {
        let device = with_dns();
        let codec = &codecs(&device)[at];
        let what = codec.name;
        let commit = |edits: &[Edit], attempt: &str| {
            let made = plan_all(codec, &pool, edits);
            assert_eq!(made.blockers, [], "{what} {attempt}");
            assert_eq!(made.irreversible, [], "{what} {attempt}");
            let units = made.units_for_execution().to_vec();
            assert!(!units.is_empty(), "{what} {attempt}");
            send(codec, &units, attempt);
            units
        };
        let empty = shown(&device);
        let created = commit(&[add(&member, &fields)], "create");
        let before = shown(&device);
        let names: Vec<_> = before.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "/Common/_auto_192.0.2.77:80",
                "/Common/_auto_192.0.2.78:80",
                "/P/192.0.2.9:80",
                "/P/web.example.test:80"
            ],
            "{what}"
        );
        let ensure = Edit::Ensure {
            key: member.clone(),
            fields: fields.clone().map(|(n, v)| (n.into(), v)).into(),
        };
        let again = plan_all(codec, &pool, &[ensure]);
        assert_eq!((again.units.len(), again.blockers), (0, vec![]), "{what}");

        // The members that the device made take the ratio.
        let changed = commit(&[set_in(&member, "ratio", &Value::Integer(4))], "ratio");
        assert_eq!(shown(&device)["/Common/_auto_192.0.2.78:80"].0, 4, "{what}");
        send(codec, &inverse(codec, &changed, &pool), "ratio-back");
        assert_eq!(shown(&device), before, "{what}");

        for (field, value) in [("fqdn", "other.test"), ("fqdn-autopopulate", "disabled")] {
            let fixed = plan_all(codec, &pool, &[set_in(&member, field, &value.into())]);
            assert_eq!(codes(&fixed.blockers), ["bigip.units.field"], "{what}");
        }

        let edits = [Edit::Delete {
            key: member.clone(),
        }];
        let deleted = commit(&edits, "delete");
        assert_eq!(shown(&device), empty, "{what}");
        send(codec, &inverse(codec, &deleted, &pool), "delete-back");
        assert_eq!(shown(&device), before, "{what}");
        send(codec, &inverse(codec, &created, &pool), "create-back");
        assert_eq!(shown(&device), empty, "{what}");
    }
}

#[test]
fn a_pool_goes_and_comes_back_with_the_members_that_the_device_made() {
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    let member = pool_member("/P/web.example.test:80");
    for at in 0..2 {
        let device = with_dns();
        let codec = &codecs(&device)[at];
        let what = codec.name;
        device.state().pools.clear();
        let edits = [add(&pool, &[]), add(&member, &[("fqdn", DOMAIN.into())])];
        let made = plan_all(codec, &pool, &edits);
        assert_eq!(made.blockers, [], "{what}");
        send(codec, made.units_for_execution(), "create");
        let before = shown(&device);
        assert_eq!(before.len(), 2, "one address without autopopulate, {what}");

        // A program can name each member that it read, or only its own.
        let seen = read(codec, &pool);
        let parts = seen[&pool].parts.values();
        let all: Vec<_> = parts.map(|part| part.key.clone()).collect();
        assert_eq!(all.len(), 2, "{what}");
        for keys in [all, vec![member.clone()]] {
            let keys = keys.into_iter().chain([pool.clone()]);
            let edits: Vec<_> = keys.map(|key| Edit::Delete { key }).collect();
            let gone = plan_all(codec, &pool, &edits);
            assert_eq!(
                (gone.blockers.len(), gone.irreversible.len()),
                (0, 0),
                "{what}"
            );
            let units = gone.units_for_execution();
            send(codec, units, "delete");
            assert!(device.state().pools.is_empty(), "{what}");
            send(codec, &inverse(codec, units, &pool), "revert");
            assert_eq!(shown(&device), before, "{what}");
        }
    }
}

#[test]
fn a_member_that_big_ip_made_from_a_domain_name_stays_with_the_device() {
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    let made = pool_member("/Common/_auto_192.0.2.77:80");
    for at in 0..2 {
        let device = with_dns();
        let codec = &codecs(&device)[at];
        let what = codec.name;
        let member = pool_member("/P/web.example.test:80");
        let added = plan_all(codec, &pool, &[add(&member, &[("fqdn", DOMAIN.into())])]);
        send(codec, added.units_for_execution(), "create");
        let ratio = |key: &ObjectRef, path: FieldPath| Edit::Set {
            key: key.clone(),
            path,
            value: Value::Integer(3),
        };
        let name = made.name.as_deref().unwrap();
        for edit in [
            Edit::Delete { key: made.clone() },
            ratio(&made, FieldPath::new(["ratio"])),
            ratio(&pool, FieldPath::new(["members", name, "ratio"])),
            Edit::Ensure {
                key: made.clone(),
                fields: BTreeMap::new(),
            },
        ] {
            let refused = plan_all(codec, &pool, &[edit]);
            let found = codes(&refused.blockers);
            assert_eq!(found, ["bigip.ownership.other"], "{what}");
        }

        // A list of the members that a host manages does not count it.
        let desired = [("ratio".into(), bigip_planner::Desired::Value(1.into()))];
        let list = [Edit::Converge {
            key: member.clone(),
            desired: desired.into(),
            managed: ["ratio".into()].into(),
        }];
        let kept = plan_all(codec, &pool, &list);
        assert_eq!(kept.preserved, [pool_member("/P/192.0.2.9:80")], "{what}");

        // A new answer of DNS does not make an approved change stale.
        let change = set_in(&member, "ratio", &Value::Integer(2));
        let approved = plan_all(codec, &pool, &[change]);
        let mut state = device.state();
        let members = &mut state.pools.get_mut("/P/web").unwrap().members;
        let one = members.remove(name).unwrap();
        members.insert("/Common/_auto_192.0.2.99:80".into(), one);
        drop(state);
        send(codec, approved.units_for_execution(), "change");
        assert_eq!(shown(&device)["/P/web.example.test:80"].0, 2, "{what}");
    }
}

/// The units that take the operations back.
fn inverse(codec: &Codec, units: &[Unit], key: &ObjectRef) -> Vec<Unit> {
    let back = ChangeSet {
        operations: units
            .iter()
            .flat_map(|unit| unit.operations.clone())
            .map(|op| Operation {
                change: op.inverse,
                inverse: op.change,
                ..op
            })
            .collect(),
        baselines: read(codec, key).into_values().collect(),
    };
    codec.writes.units(&back).unwrap()
}

fn plan_all(codec: &Codec, key: &ObjectRef, edits: &[Edit]) -> Preview {
    preview(&read(codec, key), edits, Some(&*codec.writes))
}

fn codes(problems: &[Problem]) -> Vec<&str> {
    problems.iter().map(|problem| &*problem.code).collect()
}

fn pair(name: &str) -> [(&'static str, Value); 2] {
    ["cert", "key"].map(|field| (field, format!("/P/{name}.{field}").as_str().into()))
}

fn set_in(key: &ObjectRef, field: &str, value: &Value) -> Edit {
    Edit::Set {
        key: key.clone(),
        path: FieldPath::new([field]),
        value: value.clone(),
    }
}

const ENTRY: &str = "ltm/profile/client-ssl/cert-key-chain";

#[test]
fn the_certificates_of_a_profile_are_made_changed_and_given_back() {
    let key = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    let entry = |name: &str| key.clone().part(Kind::new(ENTRY), name);
    let device = Device::with_pool("/P/checkout", &[]);
    for codec in &codecs(&device) {
        let what = codec.name;
        let mut ec = pair("e").to_vec();
        ec.push(("chain", "/P/ca.crt".into()));
        let both = [
            add(&key, &[]),
            add(&entry("rsa"), &pair("a")),
            add(&entry("ec"), &ec),
        ];
        let made = plan_all(codec, &key, &both);
        assert_eq!(made.blockers, [], "{what}");
        assert_eq!(made.irreversible, [], "{what}");
        send(codec, made.units_for_execution(), "create");
        let before = stored(&device, &key);
        assert_eq!(before["cert"], "/P/a.cert", "{what}");
        assert_eq!(before["certKeyChain"][0]["chain"], "/P/ca.crt", "{what}");

        let again: Vec<_> = [("rsa", pair("a").to_vec()), ("ec", ec)]
            .into_iter()
            .map(|(name, fields)| Edit::Ensure {
                key: entry(name),
                fields: fields.into_iter().map(|(n, v)| (n.into(), v)).collect(),
            })
            .collect();
        let again = plan_all(codec, &key, &again);
        assert_eq!(again.blockers, [], "{what}");
        assert_eq!(again.units_for_execution().len(), 0, "{what}");

        // A new certificate for one entry, and the other one goes.
        let mut edits: Vec<_> = pair("b").map(|(n, v)| set_in(&entry("rsa"), n, &v)).into();
        edits.push(Edit::Delete { key: entry("ec") });
        let changed = plan_all(codec, &key, &edits);
        assert_eq!(changed.blockers, [], "{what}");
        assert_eq!(changed.irreversible, [], "{what}");
        let units = changed.units_for_execution();
        send(codec, units, "change");
        let after = stored(&device, &key);
        assert_eq!(after["cert"], "/P/b.cert", "{what}");
        assert_eq!(after["certKeyChain"].as_array().unwrap().len(), 1, "{what}");
        send(codec, &inverse(codec, units, &key), "revert");
        assert_eq!(stored(&device, &key), before, "{what}");

        // One of them must stay.
        let none = ["rsa", "ec"].map(|name| Edit::Delete { key: entry(name) });
        let none = plan_all(codec, &key, &none);
        assert_eq!(codes(&none.blockers), ["bigip.preview.path"], "{what}");

        // The RSA entry has one name in a plan.
        let twice = [
            set_in(&key, "cert", &"/P/a.cert".into()),
            set_in(&entry("rsa"), "cert", &"/P/a.cert".into()),
        ];
        let twice = plan_all(codec, &key, &twice);
        assert_eq!(codes(&twice.blockers), ["bigip.preview.path"], "{what}");
        device
            .state()
            .gtm
            .get_mut(&key.kind.path())
            .unwrap()
            .clear();
    }
}

#[test]
fn the_first_own_certificate_takes_the_place_of_that_of_the_parent() {
    let key = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    let own = key.clone().part(Kind::new(ENTRY), "own");
    let device = Device::with_pool("/P/checkout", &[]);
    for codec in &codecs(&device) {
        let (units, _) = plan(codec, add(&key, &[]));
        send(codec, &units, "create");
        assert_eq!(read(codec, &key)[&key].parts.len(), 0, "{}", codec.name);

        // The profile alone can be deleted and given back with its parent's.
        let before = stored(&device, &key);
        let (units, blockers) = plan(codec, Edit::Delete { key: key.clone() });
        assert_eq!(blockers, [], "{}", codec.name);
        send(codec, &units, "delete");
        send(codec, &inverse(codec, &units, &key), "revert");
        assert_eq!(stored(&device, &key), before, "{}", codec.name);

        let first = plan_all(codec, &key, &[add(&own, &pair("a"))]);
        assert_eq!(first.blockers, [], "{}", codec.name);
        assert_eq!(codes(&first.irreversible), ["bigip.preview.irreversible"]);
        send(codec, first.units_for_execution(), "first");
        let after = stored(&device, &key);
        assert_eq!(after["certKeyChain"].as_array().unwrap().len(), 1);
        assert_eq!(after["certKeyChain"][0]["name"], "own", "{}", codec.name);
        device
            .state()
            .gtm
            .get_mut(&key.kind.path())
            .unwrap()
            .clear();
    }
}

#[test]
fn a_change_over_rest_never_erases_the_passphrase_of_an_entry() {
    let key = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    let entry = |name: &str| key.clone().part(Kind::new(ENTRY), name);
    let device = Device::with_pool("/P/checkout", &[]);
    let fields = json!({"inheritCertkeychain": "false", "certKeyChain": [
        {"name": "ec", "cert": "/P/e.cert", "key": "/P/e.key"},
        {"name": "rsa", "cert": "/P/a.cert", "key": "/P/a.key", "passphrase": "$M$fixture"},
    ]});
    let made = gtm::object("ltm/profile/client-ssl", "/P/tls", 100, &fields);
    let profiles = [("/P/tls".to_owned(), made)].into();
    device.state().gtm.insert(key.kind.path(), profiles);
    let [rest, tmsh] = codecs(&device);
    let chain = [set_in(&entry("ec"), "chain", &"/P/ca.crt".into())];

    let refused = plan_all(&rest, &key, &chain);
    assert_eq!(codes(&refused.blockers), ["bigip.units.field"]);
    assert!(refused.blockers[0].message.contains("rsa has a passphrase"));
    assert!(!format!("{refused:?}").contains("$M$"));

    let token = Edit::Secret {
        key: entry("rsa"),
        path: FieldPath::new(["passphrase"]),
        token: SecretToken::new("tls-key").unwrap(),
        recorded: None,
    };
    let given = plan_all(&rest, &key, &[chain[0].clone(), token]);
    assert_eq!(given.blockers, []);
    let [Step::Rest { body, .. }] = &given.units_for_execution()[0].steps[..] else {
        panic!("{given:?}");
    };
    assert_eq!(body["certKeyChain"][0]["chain"], "/P/ca.crt");
    assert_eq!(
        body["certKeyChain"][1]["passphrase"],
        json!({"secret": "tls-key"})
    );

    let changed = plan_all(&tmsh, &key, &chain);
    assert_eq!(changed.blockers, []);
    send(&tmsh, changed.units_for_execution(), "change");
    let entries = &stored(&device, &key)["certKeyChain"];
    assert_eq!(entries[0]["chain"], "/P/ca.crt");
    assert_eq!(entries[1]["passphrase"], "$M$fixture");
}

#[test]
fn an_own_certificate_in_the_fields_of_the_profile_has_no_way_back() {
    let key = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    let device = Device::with_pool("/P/checkout", &[]);
    for codec in &codecs(&device) {
        let what = codec.name;
        let (units, _) = plan(codec, add(&key, &[]));
        send(codec, &units, "create");
        let chain = [set_in(&key, "chain", &"/P/ca.crt".into())];
        let chain = plan_all(codec, &key, &chain).irreversible;
        assert!(
            chain
                .iter()
                .any(|one| one.message.contains("of its parent"))
        );

        let own = |pair_name| pair(pair_name).map(|(n, v)| set_in(&key, n, &v));
        let first = plan_all(codec, &key, &own("a"));
        assert_eq!(first.blockers, [], "{what}");
        assert_eq!(first.irreversible.len(), 2, "{what}");
        assert!(first.irreversible[0].message.contains("of its parent"));
        send(codec, first.units_for_execution(), "first");
        assert_eq!(stored(&device, &key)["inheritCertkeychain"], "false");

        // The next change starts from an own certificate.
        let next = plan_all(codec, &key, &own("b"));
        assert_eq!(next.blockers, [], "{what}");
        assert_eq!(next.irreversible, [], "{what}");
        // An option of another sort leaves the certificates alone.
        let other = [set_in(&key, "alert-timeout", &"20".into())];
        assert_eq!(plan_all(codec, &key, &other).irreversible, [], "{what}");
        let profiles = &mut device.state().gtm;
        profiles.get_mut(&key.kind.path()).unwrap().clear();
    }
}

#[test]
fn a_new_entry_next_to_one_with_a_recorded_passphrase_has_a_way_back() {
    let key = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    let entry = |name: &str| key.clone().part(Kind::new(ENTRY), name);
    let recorded = |edit: Edit| match edit {
        Edit::Secret {
            key, path, token, ..
        } => Edit::Secret {
            key,
            path,
            recorded: Some(token.clone()),
            token,
        },
        other => other,
    };
    let device = Device::with_pool("/P/checkout", &[]).verified();
    for codec in &with_value(&device) {
        let what = codec.name;
        let first = [
            add(&key, &[]),
            add(&entry("rsa"), &pair("a")),
            token(&entry("rsa"), "passphrase"),
        ];
        let first = plan_all(codec, &key, &first);
        send(codec, first.units_for_execution(), "create");
        let before = stored(&device, &key);

        let known = recorded(token(&entry("rsa"), "passphrase"));
        let alone = plan_all(codec, &key, std::slice::from_ref(&known));
        assert_eq!(alone.units_for_execution().len(), 0, "{what}");

        let edits = [
            add(&entry("ec"), &pair("e")),
            token(&entry("ec"), "passphrase"),
            known.clone(),
        ];
        let added = plan_all(codec, &key, &edits);
        assert_eq!(added.blockers, [], "{what}");
        assert_eq!(added.irreversible, [], "{what}");
        send(codec, added.units_for_execution(), "add");
        let after = stored(&device, &key);
        let entries = after["certKeyChain"].as_array().unwrap();
        assert_eq!(entries.len(), 2, "{what}");
        assert!(entries.iter().all(|e| e["passphrase"] == "$M$fixture"));

        let operations = added.units_for_execution()[0].inverse();
        assert!(
            operations
                .iter()
                .all(|op| op.change != Change::Irreversible)
        );
        let baselines = read(codec, &key).into_values().collect();
        let back = codec.writes.units(&ChangeSet {
            operations,
            baselines,
        });
        send(codec, &back.unwrap(), "revert");
        assert_eq!(stored(&device, &key), before, "{what}");
        let profiles = &mut device.state().gtm;
        profiles.get_mut(&key.kind.path()).unwrap().clear();
    }
}

const VALUE: &str = "dummy-one";

fn token(key: &ObjectRef, field: &str) -> Edit {
    Edit::Secret {
        key: key.clone(),
        path: FieldPath::new([field]),
        token: SecretToken::new("new-one").unwrap(),
        recorded: None,
    }
}

/// The drivers with a resolver that gives the value of each token.
fn with_value(device: &Device) -> [Codec; 2] {
    let source = Arc::new(|_: &SecretLookup| Ok(Some(VALUE.to_owned().into())));
    let rest = Arc::new(RestCodec::with_secrets(device.clone(), source.clone()));
    let tmsh = Arc::new(TmshCodec::new(device.clone()).with_secrets(source));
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

#[test]
fn a_new_object_gets_its_secret_in_the_same_write() {
    let server = ObjectRef::new("ltm/auth/radius-server", "/P/aaa");
    let profile = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    let entry = profile.clone().part(Kind::new(ENTRY), "rsa");
    let device = Device::with_pool("/P/checkout", &[]).verified();
    for codec in &with_value(&device) {
        // The token can come before the object that it is for.
        let of_server = [
            token(&server, "secret"),
            add(&server, &[("server", "192.0.2.9".into())]),
        ];
        let of_entry = [
            add(&profile, &[]),
            add(&entry, &pair("a")),
            token(&entry, "passphrase"),
        ];
        let own = [("cert", "/P/a.cert".into()), ("key", "/P/a.key".into())];
        let of_profile = [
            add(&profile, &own),
            token(&profile, "passphrase"),
            token(&profile, "proxy-ca-passphrase"),
        ];
        for (key, edits) in [
            (&server, &of_server[..]),
            (&profile, &of_entry),
            (&profile, &of_profile),
        ] {
            let what = format!("{} {key}", codec.name);
            let made = plan_all(codec, key, edits);
            assert_eq!(made.blockers, [], "{what}");
            assert_eq!(made.irreversible, [], "{what}");
            assert!(!format!("{made:?}").contains(VALUE), "{what}");
            let units = made.units_for_execution();
            assert!(!units[0].to_json().to_string().contains(VALUE), "{what}");
            send(codec, units, "create");
            let stored = stored(&device, key).to_string();
            assert!(stored.contains("$M$fixture"), "{what}: {stored}");

            // Its delete takes the secret away too.
            let back = units[0].inverse();
            assert!(
                back.iter().all(|op| op.change == Change::Delete),
                "{back:?}"
            );
            let baselines = read(codec, key).into_values().collect();
            let back = ChangeSet {
                operations: back,
                baselines,
            };
            send(codec, &codec.writes.units(&back).unwrap(), "revert");
            assert!(device.state().gtm[&key.kind.path()].is_empty(), "{what}");
        }
    }
    // Only a transaction carries the value.
    let log = device.state().log.clone();
    let sent = log
        .iter()
        .filter(|(how, text)| how == "TMSH" && text.contains(VALUE));
    assert!(sent.clone().count() > 0);
    assert!(
        sent.clone()
            .all(|(_, text)| text.contains("cli transaction"))
    );
}

#[test]
fn an_ssl_profile_takes_its_own_passphrase_when_it_is_new_and_later() {
    let device = Device::with_pool("/P/checkout", &[]).verified();
    let own = [("cert", "/P/a.cert".into()), ("key", "/P/a.key".into())];
    for codec in &with_value(&device) {
        let client = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
        // The fixture has no server SSL profile, so only the plan of one is made.
        let server = ObjectRef::new("ltm/profile/server-ssl", "/P/tls");
        let mut absent = read(codec, &client)[&client].clone();
        absent.key = server.clone();
        let edits = [add(&server, &own), token(&server, "passphrase")];
        let made = preview(
            &[(server.clone(), absent)].into(),
            &edits,
            Some(&*codec.writes),
        );
        assert_eq!(made.blockers, [], "{}", codec.name);

        let (units, _) = plan(codec, add(&client, &own));
        send(codec, &units, "create");
        assert!(stored(&device, &client).get("passphrase").is_none());
        let (units, blockers) = plan(codec, token(&client, "passphrase"));
        assert_eq!(blockers, [], "{}", codec.name);
        send(codec, &units, "change");
        assert_eq!(stored(&device, &client)["passphrase"], "$M$fixture");
        // No plan can give the passphrase back, and the preview says so.
        let gone = plan_all(
            codec,
            &client,
            &[Edit::Delete {
                key: client.clone(),
            }],
        );
        assert_eq!(
            codes(&gone.irreversible),
            ["bigip.preview.irreversible"],
            "{}",
            codec.name
        );
        device.state().gtm.clear();
    }
}

/// tmsh writes a line that it cannot read to its logs, with the secret in it.
#[test]
fn a_setting_that_tmsh_does_not_know_stops_before_the_secret() {
    let device = Device::with_pool("/P/checkout", &[]).verified();
    let [_, tmsh] = with_value(&device);
    let server = ObjectRef::new("ltm/auth/radius-server", "/P/aaa");
    let edits = [
        add(
            &server,
            &[("server", "192.0.2.9".into()), ("tm-partition", "P".into())],
        ),
        token(&server, "secret"),
    ];
    let made = plan_all(&tmsh, &server, &edits);
    let unit = &made.units_for_execution()[0];
    let outcome = tmsh
        .writes
        .submit(&Call::new(), unit, "run", "create", &NoRecord);
    assert!(
        matches!(outcome, Outcome::NotCommitted { .. }),
        "{outcome:?}"
    );
    let log = device.state().log.clone();
    assert!(log.iter().all(|(_, text)| !text.contains(VALUE)), "{log:?}");
}

#[test]
fn a_new_object_without_the_secret_that_it_needs_stops_in_the_preview() {
    let device = Device::with_pool("/P/checkout", &[]);
    let [rest, _] = codecs(&device);
    let server = ObjectRef::new("ltm/auth/radius-server", "/P/aaa");
    let new = add(&server, &[("server", "192.0.2.9".into())]);
    let (_, blockers) = plan(&rest, new);
    assert_eq!(codes(&blockers), ["bigip.preview.secret-field"]);
    assert!(blockers[0].message.contains("needs a token for secret"));

    // A profile and an entry need one only for a key that is encrypted.
    let profile = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    let file = ObjectRef::new("sys/file/ssl-key", "/P/a.key");
    let mut baselines = read(&rest, &profile);
    let of_entry = [
        add(&profile, &[]),
        add(&profile.clone().part(Kind::new(ENTRY), "rsa"), &pair("a")),
    ];
    let of_profile = [add(&profile, &[("key", "/P/a.key".into())])];
    for (kind, expected) in [("normal", 0), ("password", 1)] {
        let mut key = baselines[&profile].clone();
        key.key = file.clone();
        key.presence = Presence::Present;
        let state = FieldState::explicit(kind);
        key.fields = [("security-type".into(), state)].into();
        baselines.insert(file.clone(), key);
        for edits in [&of_entry[..], &of_profile] {
            let made = preview(&baselines, edits, Some(&*rest.writes));
            assert_eq!(made.blockers.len(), expected, "{kind}: {:?}", made.blockers);
        }
    }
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
    for (native, value, lost) in [
        ("appService", "/P/app.app/app", "application service"),
        ("scriptSignature", "value", "script-signature"),
        ("scriptChecksum", "value", "script-checksum"),
        ("signingKey", "/P/own.key", "signing-key"),
        ("anotherOption", "value", "anotherOption"),
    ] {
        let key = script(&device, &json!({native: value}));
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

fn fields(codec: &Codec, key: &ObjectRef) -> BTreeMap<Box<str>, FieldState> {
    read(codec, key).remove(key).unwrap().fields
}

/// Deletes an object and gives it back, over REST and over tmsh. tmsh lists the
/// partition of each object, and the times and the index of a virtual server. It
/// refuses each of them in a create (WB-085).
fn goes_and_comes_back(kind: &str, given: &[(&str, Value)]) {
    let key = ObjectRef::new(kind, "/P/own");
    let device = Device::with_pool("/P/checkout", &[]);
    let codecs = codecs(&device);
    for codec in &codecs {
        let (units, blockers) = plan(codec, add(&key, given));
        assert_eq!(blockers, [], "{}", codec.name);
        send(codec, &units, "create");
        let before = codecs.each_ref().map(|codec| fields(codec, &key));

        let baselines = read(codec, &key);
        let delete = [Edit::Delete { key: key.clone() }];
        let preview = preview(&baselines, &delete, Some(&*codec.writes));
        assert_eq!(preview.blockers, [], "{}", codec.name);
        assert_eq!(preview.irreversible, [], "{}", codec.name);
        let units = preview.units_for_execution();
        send(codec, units, "delete");
        let [Operation { change, .. }] = &units[0].inverse()[..] else {
            panic!("{units:?}")
        };
        let Change::Create(fields) = change.clone() else {
            panic!("{change:?}")
        };
        let restore = Edit::Restore {
            key: key.clone(),
            fields,
        };
        let (units, blockers) = plan(codec, restore);
        assert_eq!(blockers, [], "{}", codec.name);
        send(codec, &units, "revert");
        let after = codecs.each_ref().map(|codec| self::fields(codec, &key));
        for (after, before) in after.iter().zip(&before) {
            for (field, state) in before {
                assert_eq!(after.get(field), Some(state), "{field} over {}", codec.name);
            }
            assert_eq!(after.len(), before.len(), "{}", codec.name);
        }
        let (units, _) = plan(codec, Edit::Delete { key: key.clone() });
        send(codec, &units, "clean");
    }
}

#[test]
fn a_deleted_pool_comes_back() {
    goes_and_comes_back("ltm/pool", &[("description", "the shop".into())]);
}

#[test]
fn a_deleted_node_comes_back() {
    goes_and_comes_back("ltm/node", &[("address", "192.0.2.7".into())]);
}

#[test]
fn a_deleted_monitor_comes_back() {
    goes_and_comes_back("ltm/monitor/http", &[("interval", Value::Integer(7))]);
}

#[test]
fn a_deleted_virtual_server_comes_back() {
    let given = [
        ("destination", "/P/192.0.2.9:80".into()),
        ("description", "the shop".into()),
        ("ip-protocol", "udp".into()),
    ];
    goes_and_comes_back("ltm/virtual", &given);
}

/// A record without data has an empty text on both routes, and `none` is a word.
#[test]
fn the_data_of_a_record_is_cleared_and_given_back() {
    let device = Device::with_pool("/P/pool", &[("/P/a:80", 1)]);
    let records = [("one", "1"), ("two", "none"), ("three", "")];
    let records = records.map(|(name, data)| (name.to_owned(), data.to_owned()));
    device.state().data_groups = [("/P/hosts".to_owned(), (records.into(), 5))].into();
    let key = ObjectRef::new("ltm/data-group/internal", "/P/hosts");
    let stored = || device.state().data_groups["/P/hosts"].0.clone();
    let before = stored();
    for codec in codecs(&device) {
        let clear = |record: &str| {
            let edit = Edit::Clear {
                key: key.clone(),
                path: FieldPath::new(["records", record, "data"]),
            };
            let (units, blockers) = plan(&codec, edit);
            assert_eq!(codes(&blockers), <[&str; 0]>::default(), "{}", codec.name);
            units
        };
        assert_eq!(clear("three"), [], "{}", codec.name);
        for record in ["one", "two"] {
            let units = clear(record);
            send(&codec, &units, &format!("{}-{record}", codec.name));
            assert_eq!(stored()[record], "", "{}", codec.name);
            assert_eq!(clear(record), [], "{}", codec.name);
            let back = inverse(&codec, &units, &key);
            send(&codec, &back, &format!("{}-{record}-back", codec.name));
            assert_eq!(stored(), before, "{}", codec.name);
        }
    }
}

/// REST gives and takes the name of a record as it is, and tmsh needs a
/// backslash before each special character. The data has them in both.
#[test]
fn a_change_of_one_record_keeps_the_names_and_the_data_of_the_others() {
    const KIND: &str = "ltm/data-group/internal/records";
    let names = [r"a \ c", r"a \\ c", r#"a \"b\" \\ c"#, r#"a "b" c"#];
    let typed = [
        r"a \\ c",
        r"a \\\\ c",
        r#"a \\\"b\\\" \\\\ c"#,
        r#"a \"b\" c"#,
    ];
    let hosts = ObjectRef::new("ltm/data-group/internal", "/P/hosts");
    let device = Device::with_pool("/P/checkout", &[]);
    let records = names.map(|name| (name.to_owned(), r#"x \"y\""#.to_owned()));
    device.state().data_groups = [("/P/hosts".to_owned(), (records.into(), 5))].into();
    let [rest, tmsh] = &codecs(&device);
    let view = load(
        &Call::new(),
        "east",
        &rest.source,
        &Read::key(hosts.clone()),
    )
    .unwrap();
    let plan = |codec: &Codec, edit: Edit| {
        let mut preview = preview(view.observations(), &[edit], Some(&*codec.writes));
        match preview.blockers.pop() {
            Some(blocker) => Err(blocker),
            None => Ok(preview.units_for_execution()[0].steps[0].clone()),
        }
    };
    for (name, typed) in names.iter().zip(typed) {
        let edit = Edit::Set {
            key: hosts.clone(),
            path: FieldPath::new(["records", name, "data"]),
            value: r#"new "q""#.into(),
        };
        let Ok(Step::Rest { body, .. }) = plan(rest, edit.clone()) else {
            panic!("no step of REST for {name}");
        };
        let mut sent: Vec<_> = body["records"].as_array().unwrap().clone();
        sent.sort_by_key(|record| names.iter().position(|name| record["name"] == **name));
        let wanted = names.map(|other| {
            let data = if other == *name {
                r#"new \"q\""#
            } else {
                r#"x \"y\""#
            };
            json!({"name": other, "data": data})
        });
        assert_eq!(sent, wanted);
        let Ok(Step::Tmsh { command }) = plan(tmsh, edit) else {
            panic!("no step of tmsh for {name}");
        };
        let clause = format!(r#"records modify {{ "{typed}" {{ data "new \"q\"" }} }}"#);
        assert!(command.ends_with(&clause), "{command}");
    }
    let add = Edit::Add {
        key: hosts.clone().part(KIND, "a c?"),
        fields: [("data".into(), "d".into())].into(),
    };
    assert!(plan(rest, add.clone()).is_ok());
    let refused = plan(tmsh, add).unwrap_err();
    assert_eq!(&*refused.code, "bigip.units.field");
    assert!(refused.message.contains("use REST"), "{refused}");
}
