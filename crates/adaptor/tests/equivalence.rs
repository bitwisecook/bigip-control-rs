// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The equivalence cases for archives and REST: one configuration of the five
//! current kinds, as a saved configuration and as REST replies, gives one view.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::{
    Batch, Bound, Joined, Reach, Read, ReadPlan, View, codec::archive::ArchiveCodec,
    codec::rest::RestCodec, codec::rest::native, codec::tmsh::read_text, load, normalise,
};
use bigip_call::{Call, Class, Problem};
use bigip_object::{FieldState, Form, Input, ObjectRef, Observation, Presence, Value};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_file::Bytes;
use serde_json::{Value as Json, json};
use support::{MONITOR, SAVED, replies};

/// A device that answers GET from a table of replies.
struct Replies(BTreeMap<String, Json>);

impl HttpExchange for Replies {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let (status, body) = match self.0.get(path) {
            None if path == "/mgmt/tm/sys/folder/~P" => (200, json!({"fullPath": "/P"})),
            Some(reply) if request.method == "GET" => (200, reply.clone()),
            _ => (
                404,
                json!({"code": 404, "message": "The requested object was not found."}),
            ),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

fn keys() -> Vec<ObjectRef> {
    [
        ("ltm/virtual", "/P/vs"),
        ("ltm/pool", "/P/web"),
        ("ltm/node", "/P/web1"),
        ("ltm/node", "/P/web2"),
        ("ltm/rule", "/P/r"),
    ]
    .map(|(kind, name)| ObjectRef::new(kind, name))
    .into()
}

fn archive(text: &str) -> View {
    let bytes = Arc::new(Bytes::new("bigip.conf", text.as_bytes().to_vec()));
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    load(&Call::new(), "east-a", &codec, &Read::keys(keys())).unwrap()
}

fn rest(monitor: &str) -> View {
    let codec = Bound::Codec(Arc::new(RestCodec::new(Replies(replies(monitor)))));
    load(&Call::new(), "east-a", &codec, &Read::keys(keys())).unwrap()
}

fn field<'v>(view: &'v View, key: &ObjectRef, path: &[&str]) -> &'v FieldState {
    let mut observation = view.observation(key).unwrap();
    let (last, parts) = path.split_last().unwrap();
    for part in parts {
        observation = &observation.parts[*part];
    }
    &observation.fields[*last]
}

/// The object without the fields that only the device sets. A saved
/// configuration does not have them.
fn configured(object: &Observation) -> Observation {
    let mut object = object.clone();
    let known = bigip_adaptor::schema().get(&object.key.kind).unwrap();
    let is_set_by_device = |name: &str| known.get(name).is_some_and(|field| field.device);
    object.fields.retain(|name, _| !is_set_by_device(name));
    object
}

/// The stored forms are from 21.1.0.4.
#[test]
fn the_data_of_a_record_with_quotation_marks_is_the_same_from_each_source() {
    let key = ObjectRef::new("ltm/data-group/internal", "/P/d");
    let text = "ltm data-group internal /P/d {\n    records {\n        \"k \\\"1\\\"\" {\n            data \"a \\\"b\\\" c\"\n        }\n    }\n    type string\n}\n";
    let reply = json!({
        "fullPath": "/P/d",
        "type": "string",
        "records": [{"name": "k \"1\"", "data": "a \\\"b\\\" c"}],
    });
    let path = "/mgmt/tm/ltm/data-group/internal/~P~d".to_owned();
    let rest = RestCodec::new(Replies(BTreeMap::from([(path, reply)])));
    let saved = ArchiveCodec::new(Arc::new(Bytes::new("bigip.conf", text.as_bytes().to_vec())));
    for source in [Bound::Codec(Arc::new(rest)), Bound::Codec(Arc::new(saved))] {
        let view = load(&Call::new(), "east-a", &source, &Read::key(key.clone())).unwrap();
        let group = view.observation(&key).unwrap();
        let record = group.parts.values().next().unwrap();
        assert_eq!(record.key.name.as_deref(), Some("k \"1\""));
        assert_eq!(record.field("data").value(), Some(&"a \"b\" c".into()));
    }
}

/// `description "a "b" c"` can be more than one value, so the pool is unread.
/// The rest of the file is not.
#[test]
fn an_unclear_quotation_mark_leaves_only_its_object_unread_and_names_the_line() {
    let text = "ltm pool /P/web {\n    description \"a \"b\" c\"\n}\nltm node /P/web1 {\n    address 192.0.2.1\n}\n";
    let view = archive(text);
    let pool = view
        .observation(&ObjectRef::new("ltm/pool", "/P/web"))
        .unwrap();
    let Presence::Unknown(reason) = &pool.presence else {
        panic!("{:?}", pool.presence)
    };
    let reason = format!("{reason:?}");
    assert!(reason.contains("bigip.read.quotation-mark"), "{reason}");
    assert!(reason.contains("line 2"), "{reason}");
    assert!(!reason.contains("a \\\""), "{reason}");
    let node = view.observation(&ObjectRef::new("ltm/node", "/P/web1"));
    assert_eq!(node.unwrap().presence, Presence::Present);
    let absent = view.observation(&ObjectRef::new("ltm/node", "/P/web2"));
    assert!(absent.is_none_or(|node| node.presence != Presence::Absent));
}

#[test]
fn an_archive_and_rest_give_the_same_view_of_the_five_kinds() {
    let (archive, rest) = (archive(SAVED), rest(MONITOR));
    for key in keys() {
        let (a, r) = (
            archive.observation(&key).unwrap(),
            rest.observation(&key).unwrap(),
        );
        let same = configured(a).same_facts(&configured(r));
        assert!(same, "{key}\narchive {a:#?}\nrest {r:#?}");
    }
}

#[test]
fn a_ratio_as_text_or_an_integer_in_any_order_is_one_value() {
    let (archive, rest) = (archive(SAVED), rest(MONITOR));
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    for view in [&archive, &rest] {
        let ratio = field(view, &pool, &["/P/web2:8443", "ratio"]);
        assert_eq!(ratio.value(), Some(&Value::Integer(3)));
        let names: Vec<_> = view
            .observation(&pool)
            .unwrap()
            .parts
            .keys()
            .cloned()
            .collect();
        assert_eq!(names, ["/P/web1:443".into(), "/P/web2:8443".into()]);
    }
    // The provenance stays visible.
    assert_eq!(
        &*archive.observation(&pool).unwrap().provenance.source,
        "archive"
    );
    assert_eq!(&*rest.observation(&pool).unwrap().provenance.source, "rest");
    assert_eq!(
        rest.observation(&pool).unwrap().provenance.revision,
        Some(9)
    );
}

#[test]
fn a_default_that_the_text_leaves_out_is_a_default_and_rest_gives_it() {
    let (archive, rest) = (archive(SAVED), rest(MONITOR));
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    let path = ["/P/web2:8443", "session"];
    let (a, r) = (field(&archive, &pool, &path), field(&rest, &pool, &path));
    assert!(matches!(
        a,
        FieldState::Known {
            origin: bigip_object::Origin::Default { .. },
            ..
        }
    ));
    assert!(matches!(
        r,
        FieldState::Known {
            origin: bigip_object::Origin::Explicit,
            ..
        }
    ));
    assert!(a.same_value(r));
    let node = field(&rest, &pool, &["/P/web1:443", "node"]);
    assert_eq!(node.value(), Some(&Value::Text("/P/web1".into())));
}

#[test]
fn a_monitor_rule_with_another_count_is_a_difference() {
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    let (archive, rest) = (
        archive(SAVED),
        rest("min 2 of { /Common/http /Common/tcp }"),
    );
    assert!(
        !archive
            .observation(&pool)
            .unwrap()
            .same_facts(rest.observation(&pool).unwrap())
    );
}

#[test]
fn one_address_in_two_route_domains_is_two_members() {
    let text = SAVED.replace(
        "        /P/web1:https {",
        "        /P/10.0.0.5%1:80 {\n            address 10.0.0.5%1\n        }\n        /P/10.0.0.5%2:80 {\n            address 10.0.0.5%2\n        }\n        /P/web1:https {",
    );
    let view = archive(&text);
    let pool = view
        .observation(&ObjectRef::new("ltm/pool", "/P/web"))
        .unwrap();
    let one = &pool.parts["/P/10.0.0.5%1:80"];
    let two = &pool.parts["/P/10.0.0.5%2:80"];
    assert_ne!(one.key, two.key);
    assert_ne!(one.fields["address"].value(), two.fields["address"].value());
}

#[test]
fn an_object_that_is_not_there_is_absent_in_both() {
    let key = ObjectRef::new("ltm/pool", "/P/gone");
    let call = Call::new();
    for bound in [
        Bound::Codec(Arc::new(ArchiveCodec::new(Arc::new(Bytes::new(
            "bigip.conf",
            SAVED.as_bytes().to_vec(),
        ))))),
        Bound::Codec(Arc::new(RestCodec::new(Replies(replies(MONITOR))))),
    ] {
        let view = load(&call, "east-a", &bound, &Read::key(key.clone())).unwrap();
        assert_eq!(
            view.observation(&key).unwrap().presence,
            bigip_object::Presence::Absent
        );
    }
    let _ = Class::NotFound;
}

fn pools(saved: &str, replies: Vec<(&str, Json)>) -> (View, View) {
    let keys = ["/P/empty", "/P/omitted"].map(|name| ObjectRef::new("ltm/pool", name));
    let bytes = Arc::new(Bytes::new("bigip.conf", saved.as_bytes().to_vec()));
    let archive = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    let table = replies
        .into_iter()
        .map(|(path, reply)| (path.into(), reply));
    let rest = Bound::Codec(Arc::new(RestCodec::new(Replies(table.collect()))));
    let read = Read::keys(keys.to_vec());
    (
        load(&Call::new(), "east-a", &archive, &read).unwrap(),
        load(&Call::new(), "east-a", &rest, &read).unwrap(),
    )
}

fn pool_reply(name: &str, members: Option<Json>) -> Json {
    let mut reply = json!({
        "kind": "tm:ltm:pool:poolstate",
        "name": name,
        "partition": "P",
        "fullPath": format!("/P/{name}"),
        "generation": 4,
    });
    if let Some(members) = members {
        reply["membersReference"] = members;
    }
    reply
}

#[test]
fn an_omitted_and_an_empty_member_list_are_two_facts() {
    // An expanded reply leaves out the items of an empty collection.
    let empty = json!({"link": "https://localhost/mgmt/tm/ltm/pool/~P~empty/members", "isSubcollection": true});
    let (archive, rest) = pools(
        "ltm pool /P/empty {\n    members none\n}\nltm pool /P/omitted { }\n",
        vec![
            (
                "/mgmt/tm/ltm/pool/~P~empty",
                pool_reply("empty", Some(empty)),
            ),
            ("/mgmt/tm/ltm/pool/~P~omitted", pool_reply("omitted", None)),
        ],
    );
    for view in [&archive, &rest] {
        let empty = ObjectRef::new("ltm/pool", "/P/empty");
        let omitted = ObjectRef::new("ltm/pool", "/P/omitted");
        assert_eq!(
            field(view, &empty, &["members"]).value(),
            Some(&Value::List(vec![]))
        );
        assert_eq!(field(view, &omitted, &["members"]), &FieldState::Unset);
    }
}

#[test]
fn a_member_list_stated_twice_proves_nothing() {
    let (archive, _) = pools(
        "ltm pool /P/empty {\n    members { /P/a:80 { } }\n    members { }\n}\n\
         ltm pool /P/omitted {\n    members { /P/a:80 { } /P/a:80 { } }\n}\n",
        vec![],
    );
    for name in ["/P/empty", "/P/omitted"] {
        let pool = ObjectRef::new("ltm/pool", name);
        assert!(
            matches!(field(&archive, &pool, &["members"]), FieldState::Opaque(_)),
            "{name}"
        );
        assert_eq!(archive.observation(&pool).unwrap().parts.len(), 1);
    }
}

#[test]
fn an_unfamiliar_property_is_kept_under_its_native_name() {
    let mut reply = pool_reply("empty", None);
    reply["futureSetting"] = json!(7);
    let (archive, rest) = pools(
        "ltm pool /P/empty {\n    future-setting 7\n}\nltm pool /P/omitted { }\n",
        vec![("/mgmt/tm/ltm/pool/~P~empty", reply)],
    );
    let pool = ObjectRef::new("ltm/pool", "/P/empty");
    assert_eq!(
        field(&archive, &pool, &["future-setting"]),
        &FieldState::Opaque("7".into())
    );
    assert_eq!(
        field(&rest, &pool, &["futureSetting"]),
        &FieldState::Opaque("7".into())
    );
    // A kept field is not a fact, so the two views still agree.
    assert!(
        archive
            .observation(&pool)
            .unwrap()
            .same_facts(rest.observation(&pool).unwrap())
    );
}

#[test]
fn a_number_that_rest_gives_as_text_is_a_number() {
    let member = |name: &str, ratio: Json| json!({"name": name, "fullPath": format!("/P/{name}"), "ratio": ratio});
    let members = json!({
        "link": "https://localhost/mgmt/tm/ltm/pool/~P~empty/members",
        "isSubcollection": true,
        "items": [member("a:80", json!(2)), member("b:80", json!("2")), member("c:80", json!("x"))],
    });
    let (_, rest) = pools(
        "",
        vec![(
            "/mgmt/tm/ltm/pool/~P~empty",
            pool_reply("empty", Some(members)),
        )],
    );
    let pool = ObjectRef::new("ltm/pool", "/P/empty");
    let ratio = |part: &str| field(&rest, &pool, &[part, "ratio"]).clone();
    assert_eq!(ratio("/P/a:80").value(), Some(&Value::Integer(2)));
    // REST gives some numbers as a string, such as the timeout of a
    // persistence profile.
    assert_eq!(ratio("/P/b:80").value(), Some(&Value::Integer(2)));
    assert_eq!(ratio("/P/c:80"), FieldState::Opaque("x".into()));
}

/// REST gives such a number as a string, as the field can also be a word.
#[test]
fn a_number_with_a_word_in_its_place_can_be_a_string() {
    let key = ObjectRef::new("ltm/persistence/cookie", "/P/c");
    let state = |timeout: &str| {
        let reply = json!({"name": "c", "fullPath": "/P/c", "timeout": timeout});
        let path = "/mgmt/tm/ltm/persistence/cookie/~P~c".to_owned();
        let source = Bound::Codec(Arc::new(RestCodec::new(Replies(BTreeMap::from([(
            path, reply,
        )])))));
        let view = load(&Call::new(), "east-a", &source, &Read::key(key.clone())).unwrap();
        bigip_adaptor::check(view.observation(&key).unwrap()).unwrap();
        field(&view, &key, &["timeout"]).clone()
    };
    assert_eq!(state("300").value(), Some(&Value::Integer(300)));
    assert_eq!(state("indefinite").value(), Some(&"indefinite".into()));
    assert_eq!(state("soon"), FieldState::Opaque("soon".into()));
}

/// A saved configuration leaves out the mask and the source of a virtual server
/// for one IPv6 host, and gives those for IPv4.
#[test]
fn a_saved_ipv6_virtual_server_has_the_ipv6_mask_and_source() {
    let read = |destination: &str| {
        let view = archive(&format!(
            "#TMSH-VERSION: 21.1.0\n\nltm virtual /P/vs {{\n    destination {destination}\n}}\n"
        ));
        ["mask", "source"].map(|name| {
            let state = field(&view, &keys()[0], &[name]);
            state.value().map(ToString::to_string)
        })
    };
    assert_eq!(
        read("/P/2001:db8::10.80"),
        [
            Some("ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff".into()),
            Some("::/0".into())
        ]
    );
    assert_eq!(read("/P/192.0.2.10:80"), [None, None]);
}

/// In the root folder, tmsh prints the option as disabled and names the hidden
/// profile that holds it.
#[test]
fn the_hidden_profile_of_the_acme_challenge_is_the_option() {
    let read = |hidden: &str| {
        let text = format!(
            "ltm virtual P/vs {{\n    acmev2-challenge disabled\n    destination P/10.0.0.1:80\n    profiles {{\n{hidden}        Common/http {{\n            context all\n        }}\n        Common/tcp {{\n            context all\n        }}\n    }}\n}}\n"
        );
        let plan = ReadPlan {
            names: vec![keys()[0].clone()],
            ..ReadPlan::default()
        };
        read_text(&text, "/", &plan, "tmsh").inputs.remove(0).input
    };
    let with = read("        Common/acme-http01 {\n            context clientside\n        }\n");
    let without = read("");
    assert_eq!(&*with.words["acmev2-challenge"], "enabled");
    assert_eq!(&*without.words["acmev2-challenge"], "disabled");
    let names = |input: &Input| -> Vec<_> { input.parts.iter().map(|p| p.name.clone()).collect() };
    assert_eq!(names(&with), names(&without));
    assert_eq!(names(&with).len(), 2);
}

/// No source gives `tm-partition`: REST and tmsh write `partition`.
#[test]
fn the_partition_of_an_object_comes_from_its_name() {
    for (kind, name, want) in [
        ("gtm/pool/a", "/LAB27/web", "LAB27"),
        ("gtm/pool/a", "/LAB27/app/web", "LAB27"),
        ("gtm/wideip/a", "/Common/www.example", "Common"),
    ] {
        let key = ObjectRef::new(kind, name);
        let header = kind.replace('/', " ");
        let bytes = Arc::new(Bytes::new(
            "bigip.conf",
            format!("#TMSH-VERSION: 21.1.0\n\n{header} {name} {{ }}\n").into_bytes(),
        ));
        let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
        let view = load(&Call::new(), "east-a", &codec, &Read::keys([key.clone()])).unwrap();
        let state = field(&view, &key, &["tm-partition"]);
        assert_eq!(state.value(), Some(&Value::from(want)), "{key}");
    }
}

/// A device whose REST interface answers each read with 404 and this message.
struct Missing(&'static str);

impl HttpExchange for Missing {
    fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
        Ok(HttpReply {
            status: 404,
            headers: vec![],
            body: json!({"code": 404, "message": self.0})
                .to_string()
                .into_bytes(),
        })
    }
}

/// These objects are only in a service of the REST interface. A source without the
/// service does not know them.
#[test]
fn an_object_of_a_service_is_unknown_without_the_service() {
    let bytes = Arc::new(Bytes::new(
        "bigip.conf",
        b"#TMSH-VERSION: 21.1.0\n".to_vec(),
    ));
    let archive = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    let rest = |message| Bound::Codec(Arc::new(RestCodec::new(Missing(message))));
    let unregistered = rest("Public URI path not registered: /shared/any");
    let gone = rest("The requested object was not found.");
    for (kind, name) in [
        (
            "sys/iapps-lx-block",
            "/9ec8ded9-3d05-4822-92df-ae6b104a1854",
        ),
        ("sys/app-service", "/LAB/shop"),
    ] {
        let key = ObjectRef::new(kind, name);
        let presence = |source: &Bound| {
            let view = load(&Call::new(), "east-a", source, &Read::key(key.clone())).unwrap();
            view.observation(&key).unwrap().presence.clone()
        };
        assert!(matches!(presence(&archive), Presence::Unknown(_)), "{kind}");
        let no_service = presence(&unregistered);
        assert!(
            matches!(no_service, Presence::Unknown(_)),
            "{kind}: {no_service:?}"
        );
        // An application is absent only when a list confirms it.
        if kind == "sys/iapps-lx-block" {
            assert_eq!(presence(&gone), Presence::Absent);
        }
    }
}

/// A new DNS pool has the fallback address `any`, and the public reference says
/// `0.0.0.0`.
#[test]
fn a_dns_pool_without_a_fallback_address_has_any() {
    for kind in ["gtm/pool/a", "gtm/pool/aaaa"] {
        let known = bigip_adaptor::schema().get(&kind.into()).unwrap();
        let field = known.get("fallback-ip").unwrap();
        assert_eq!(field.omitted.as_deref(), Some("any"), "{kind}");
    }
}

/// The one object of a REST reply, or of a text of tmsh.
fn one(batch: &Batch) -> Observation {
    normalise("east-a", batch).remove(0)
}

fn from_rest(key: &ObjectRef, reply: &Json) -> Observation {
    one(&Batch {
        inputs: vec![native(&key.kind, reply).unwrap()],
        absent: vec![],
        epochs: BTreeMap::new(),
        source: "rest".into(),
        complete: true,
        supplied: true,
        reach: Reach::Kinds,
        activations: BTreeMap::new(),
        joined: Joined::default(),
    })
}

/// One word is a list with one entry, and an empty list is not a field that the
/// source leaves out. The order stays.
#[test]
fn a_list_of_words_is_the_same_from_each_source() {
    let mut fields = 0;
    let schema = bigip_adaptor::schema();
    for known in schema.kinds() {
        // The text of an entry is in the text of its owner.
        let path = known.kind.path();
        let owner = path
            .rsplit_once('/')
            .map(|(owner, _)| bigip_object::Kind::new(owner));
        if owner.is_some_and(|owner| schema.get(&owner).is_some()) {
            continue;
        }
        let lists = known
            .fields
            .iter()
            .filter(|field| matches!(field.form, Form::List(_)));
        for listed in lists {
            fields += 1;
            let key = ObjectRef::new(known.kind.as_str(), "/P/a");
            let header = key.kind.path().replace('/', " ");
            for (shown, reply) in [
                ("{ beta alpha }", json!(["beta", "alpha"])),
                ("{ alpha }", json!(["alpha"])),
                ("alpha", json!(["alpha"])),
                ("none", json!([])),
            ] {
                let what = format!("{key} {} {shown}", listed.name);
                let want = reply.as_array().unwrap().iter();
                let want = Value::List(want.map(|word| word.as_str().unwrap().into()).collect());
                let want = FieldState::explicit(want);
                let text = format!("{header} /P/a {{\n    {} {shown}\n}}\n", listed.name);
                let plan = ReadPlan {
                    names: vec![key.clone()],
                    ..ReadPlan::default()
                };
                let tmsh = one(&read_text(&text, "/P", &plan, "tmsh"));
                assert_eq!(tmsh.field(&listed.name), want, "tmsh: {what}");
                let bytes = Arc::new(Bytes::new("bigip.conf", text.into_bytes()));
                let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
                let read = Read::key(key.clone());
                let view = load(&Call::new(), "east-a", &codec, &read).unwrap();
                assert_eq!(
                    field(&view, &key, &[&*listed.name]),
                    &want,
                    "archive: {what}"
                );
                let mut item = json!({"fullPath": "/P/a"});
                item[&*listed.rest] = reply;
                let rest = from_rest(&key, &item);
                assert_eq!(rest.field(&listed.name), want, "rest: {what}");
            }
            let rest = from_rest(&key, &json!({"fullPath": "/P/a"}));
            let left_out = rest.field(&listed.name);
            assert_ne!(left_out, FieldState::explicit(Value::List(vec![])), "{key}");
        }
    }
    assert!(fields > 120, "{fields}");
}

/// A singleton with references, and the complete lists to which they refer.
fn snmp_replies(base: &str) -> BTreeMap<String, Json> {
    BTreeMap::from([
        (
            base.into(),
            json!({
                "kind": "tm:sys:snmp:snmpstate",
                "communitiesReference": {"link": "https://localhost/unused"},
                "trapsReference": {"link": "https://localhost/unused"},
                "usersReference": {"link": "https://localhost/unused"}
            }),
        ),
        (
            format!("{base}/communities"),
            json!({"items": [
                {"name": "one", "access": "rw", "generation": 12, "communityName": "synthetic-snmp-secret"},
                {"fullPath": "/Common/two", "access": "ro"}
            ]}),
        ),
        (
            format!("{base}/traps"),
            json!({"items": [
                {"name": "out", "port": 162},
                {"name": "old", "port": 162}
            ]}),
        ),
        (
            format!("{base}/users"),
            json!({"items": [
                {"name": "reader", "access": "rw"},
                {"name": "old", "access": "ro"}
            ]}),
        ),
    ])
}

/// The singleton may give links without the entries of its three lists.
/// Reads must recover the same entry keys that tmsh gives before planning an edit.
#[test]
fn snmp_entries_are_read_before_an_edit_or_delete() {
    use bigip_adaptor::{Source, port::ChangeSet};
    use bigip_planner::{Edit, FieldPath, plan_with};

    let key = ObjectRef::new("sys/snmp", "");
    let read = ReadPlan {
        names: vec![key.clone()],
        ..ReadPlan::default()
    };
    let base = "/mgmt/tm/sys/snmp";
    let replies = snmp_replies(base);
    let tmsh = "sys snmp {\n communities {\n one {\n access rw\n community-name synthetic-snmp-secret\n }\n two {\n access ro\n }\n }\n traps {\n out {\n port 162\n }\n old {\n port 162\n }\n }\n users {\n reader {\n access rw\n }\n old {\n access ro\n }\n }\n}\n";
    let rest = RestCodec::new(Replies(replies.clone()));
    let batch = rest.read(&Call::new(), &read).unwrap();
    assert_eq!(batch.inputs[0].revision, Some(12));
    let by_kind = ReadPlan {
        kinds: [key.kind.clone()].into(),
        ..ReadPlan::default()
    };
    let whole_kind = rest.read(&Call::new(), &by_kind).unwrap();
    assert_eq!(batch.inputs, whole_kind.inputs);
    // The full expanded response does not need another read.
    let mut expanded = replies.clone();
    for list in ["communities", "traps", "users"] {
        let collection = expanded.remove(&format!("{base}/{list}")).unwrap();
        expanded.get_mut(base).unwrap()[format!("{list}Reference")] = collection;
    }
    let expanded = RestCodec::new(Replies(expanded))
        .read(&Call::new(), &read)
        .unwrap();
    assert_eq!(batch.inputs, expanded.inputs);
    let observations = [
        normalise("east", &batch),
        normalise("east", &read_text(tmsh, "/", &read, "tmsh")),
    ];
    let entry = |list: &str, name: &str| key.clone().part(&*format!("sys/snmp/{list}"), name);
    let community = entry("communities", "/Common/one");
    let trap = entry("traps", "/Common/out");
    let user = entry("users", "/Common/reader");
    let edits = [
        Edit::Set {
            key: community.clone(),
            path: FieldPath::new(["access"]),
            value: "ro".into(),
        },
        Edit::Set {
            key: trap.clone(),
            path: FieldPath::new(["port"]),
            value: Value::Integer(1162),
        },
        Edit::Set {
            key: user.clone(),
            path: FieldPath::new(["access"]),
            value: "ro".into(),
        },
        Edit::Delete {
            key: entry("communities", "/Common/two"),
        },
        Edit::Delete {
            key: entry("traps", "/Common/old"),
        },
        Edit::Delete {
            key: entry("users", "/Common/old"),
        },
    ];
    let mut plans = vec![];
    for seen in observations {
        let owner = &seen[0];
        assert_eq!(owner.parts.len(), 6);
        assert!(!format!("{owner:?}").contains("synthetic-snmp-secret"));
        assert!(owner.parts.values().any(|part| part.key == community));
        assert!(owner.parts.values().any(|part| part.key == trap));
        assert!(owner.parts.values().any(|part| part.key == user));
        let baselines = BTreeMap::from([(key.clone(), owner.clone())]);
        let plan = plan_with(&baselines, &edits, Some(bigip_adaptor::schema()));
        assert_eq!(plan.blockers, []);
        assert_eq!(plan.operations.len(), 6);
        plans.push(plan.operations.clone());
        let change = ChangeSet {
            baselines: vec![owner.clone()],
            operations: plan.operations,
        };
        let rest = bigip_adaptor::codec::rest::units(&change).unwrap();
        let tmsh = bigip_adaptor::codec::tmsh::units(&change).unwrap();
        assert_eq!(rest.iter().map(|unit| unit.steps.len()).sum::<usize>(), 6);
        assert_eq!(tmsh.iter().map(|unit| unit.steps.len()).sum::<usize>(), 6);
    }
    assert_eq!(plans[0], plans[1]);

    // A list that was not read is not proof that its entries are absent.
    let mut incomplete = replies;
    incomplete.remove(&format!("{base}/users"));
    let rest = RestCodec::new(Replies(incomplete));
    assert!(rest.read(&Call::new(), &read).is_err());
}
