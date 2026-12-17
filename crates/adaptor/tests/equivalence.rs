// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The equivalence cases for archives and REST: one configuration of the five
//! current kinds, as a saved configuration and as REST replies, gives one view.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::{Bound, View, archive::ArchiveCodec, load, rest::RestCodec};
use bigip_call::{Call, Class, Problem};
use bigip_object::{FieldState, ObjectRef, Value};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_file::Bytes;
use serde_json::{Value as Json, json};

/// The saved form, as BIG-IP writes it. The members are in another order than
/// in REST, a port is a service name, and a ratio is text.
const SAVED: &str = r#"ltm node /P/web1 {
    address 10.0.0.1
}
ltm node /P/web2 {
    address 10.0.0.2%2
    description "second node"
    ratio 4
}
ltm pool /P/web {
    load-balancing-mode least-connections-member
    members {
        /P/web2:8443 {
            address 10.0.0.2%2
            ratio 3
        }
        /P/web1:https {
            address 10.0.0.1
            session monitor-enabled
        }
    }
    monitor min 1 of { /Common/http /Common/tcp }
}
ltm rule /P/r {
when HTTP_REQUEST {
    pool /P/web
}
}
ltm virtual /P/vs {
    description "the shop"
    destination /P/10.0.0.10:https
    disabled
    ip-protocol tcp
    pool /P/web
    rules {
        /P/r
    }
    source 0.0.0.0/0
    vlans {
        /Common/internal
    }
    vlans-enabled
}
"#;

/// The REST replies for the same objects, with `expandSubcollections=true`.
fn replies(monitor: &str) -> BTreeMap<String, Json> {
    let member = |name: &str, address: &str, ratio: i64, session: &str| {
        json!({"kind": "tm:ltm:pool:members:membersstate", "name": name,
               "partition": "P", "fullPath": format!("/P/{name}"), "generation": 9,
               "address": address, "monitor": "default", "priorityGroup": 0,
               "ratio": ratio, "session": session, "state": "checking"})
    };
    BTreeMap::from([
        (
            "/mgmt/tm/ltm/node/~P~web1".into(),
            json!({"name": "web1", "fullPath": "/P/web1", "generation": 3,
                   "address": "10.0.0.1", "monitor": "default", "ratio": 1,
                   "session": "user-enabled", "state": "unchecked"}),
        ),
        (
            "/mgmt/tm/ltm/node/~P~web2".into(),
            json!({"name": "web2", "fullPath": "/P/web2", "generation": 4,
                   "address": "10.0.0.2%2", "description": "second node",
                   "monitor": "default", "ratio": 4}),
        ),
        (
            "/mgmt/tm/ltm/pool/~P~web".into(),
            json!({"name": "web", "fullPath": "/P/web", "generation": 8,
                   "loadBalancingMode": "least-connections-member",
                   "monitor": monitor,
                   "membersReference": {"link": "https://localhost/mgmt/tm/ltm/pool/~P~web/members",
                                        "isSubcollection": true,
                                        "items": [member("web1:443", "10.0.0.1", 1, "monitor-enabled"),
                                                  member("web2:8443", "10.0.0.2%2", 3, "user-enabled")]}}),
        ),
        (
            "/mgmt/tm/ltm/rule/~P~r".into(),
            json!({"name": "r", "fullPath": "/P/r", "generation": 2,
                   "apiAnonymous": "when HTTP_REQUEST {\n    pool /P/web\n}"}),
        ),
        (
            "/mgmt/tm/ltm/virtual/~P~vs".into(),
            json!({"name": "vs", "fullPath": "/P/vs", "generation": 10,
                   "description": "the shop", "destination": "/P/10.0.0.10:443",
                   "disabled": true, "ipProtocol": "tcp", "pool": "/P/web",
                   "rules": ["/P/r"], "source": "0.0.0.0/0",
                   "vlans": ["/Common/internal"], "vlansEnabled": true,
                   "policiesReference": {"link": "https://localhost/mgmt/tm/ltm/virtual/~P~vs/policies",
                                         "isSubcollection": true}}),
        ),
    ])
}

/// A device that answers GET from a table of replies.
struct Replies(BTreeMap<String, Json>);

impl HttpExchange for Replies {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let (status, body) = match self.0.get(path) {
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
    load(&Call::new(), "east-a", &codec, &keys()).unwrap()
}

fn rest(monitor: &str) -> View {
    let codec = Bound::Codec(Arc::new(RestCodec::new(Replies(replies(monitor)))));
    load(&Call::new(), "east-a", &codec, &keys()).unwrap()
}

const MONITOR: &str = "min 1 of { /Common/http /Common/tcp } ";

fn field<'v>(view: &'v View, key: &ObjectRef, path: &[&str]) -> &'v FieldState {
    let mut observation = view.get(key).unwrap();
    let (last, parts) = path.split_last().unwrap();
    for part in parts {
        observation = &observation.parts[*part];
    }
    &observation.fields[*last]
}

#[test]
fn an_archive_and_rest_give_the_same_view_of_the_five_kinds() {
    let (archive, rest) = (archive(SAVED), rest(MONITOR));
    for key in keys() {
        let (a, r) = (archive.get(&key).unwrap(), rest.get(&key).unwrap());
        assert!(a.same_facts(r), "{key}\narchive {a:#?}\nrest {r:#?}");
    }
    assert!(archive.same_facts(&rest));
}

#[test]
fn a_ratio_as_text_or_an_integer_in_any_order_is_one_value() {
    let (archive, rest) = (archive(SAVED), rest(MONITOR));
    let pool = ObjectRef::new("ltm/pool", "/P/web");
    for view in [&archive, &rest] {
        let ratio = field(view, &pool, &["/P/web2:8443", "ratio"]);
        assert_eq!(ratio.value(), Some(&Value::Integer(3)));
        let names: Vec<_> = view.get(&pool).unwrap().parts.keys().cloned().collect();
        assert_eq!(names, ["/P/web1:443".into(), "/P/web2:8443".into()]);
    }
    // The provenance stays visible.
    assert_eq!(&*archive.get(&pool).unwrap().provenance.source, "archive");
    assert_eq!(&*rest.get(&pool).unwrap().provenance.source, "rest");
    assert_eq!(rest.get(&pool).unwrap().provenance.revision, Some(9));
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
            .get(&pool)
            .unwrap()
            .same_facts(rest.get(&pool).unwrap())
    );
}

#[test]
fn one_address_in_two_route_domains_is_two_members() {
    let text = SAVED.replace(
        "        /P/web1:https {",
        "        /P/10.0.0.5%1:80 {\n            address 10.0.0.5%1\n        }\n        /P/10.0.0.5%2:80 {\n            address 10.0.0.5%2\n        }\n        /P/web1:https {",
    );
    let view = archive(&text);
    let pool = view.get(&ObjectRef::new("ltm/pool", "/P/web")).unwrap();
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
        let view = load(&call, "east-a", &bound, std::slice::from_ref(&key)).unwrap();
        assert_eq!(
            view.get(&key).unwrap().presence,
            bigip_object::Presence::Absent
        );
    }
    let _ = Class::NotFound;
}
