// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! No read shows the value of a secret, also in a nested block, in a property
//! that the catalogue does not describe, and in an archive.

use std::fmt::Write as _;
use std::sync::Arc;

use bigip_adaptor::{
    Bound, Read, ReadPlan, View, assemble, codec::archive::ArchiveCodec, codec::rest::native,
    codec::tmsh::read_text, load, schema,
};
use bigip_call::{Call, secret::is_secret};
use bigip_object::{Form, Kind, Object, ObjectRef, Schema};
use bigip_planner::Edit;
use bigip_transport_file::Bytes;
use serde_json::{Value as Json, json};

const TEXT: &str = r#"ltm monitor http /P/m {
    defaults-from /Common/http
    new-block {
        entries {
            one {
                new-password hunter2
                note kept
            }
        }
    }
    new-secret "hunter2 with a space"
    password hunter2
}
ltm monitor snmp-dca /P/s {
    community hunter2
}
net ipsec manual-security-association /P/i {
    auth-key hunter2
    encrypt-key "hunter2"
}
sys snmp {
    communities {
        /P/c {
            community-name hunter2
            source default
        }
    }
    v1-traps {
        /P/t {
            community hunter2
            host 192.0.2.1
        }
    }
}
new module thing /P/x {
    api-key hunter2
}
"#;

fn show(object: Object<'_>, shown: &mut String) {
    writeln!(shown, "{:?}", object.reference()).unwrap();
    for field in &object.view().schema().get(object.kind()).unwrap().fields {
        writeln!(shown, "  {} {:?}", field.name, object.value(&field.name)).unwrap();
    }
    object.parts().for_each(|part| show(part, shown));
}

fn dump(view: &View) -> String {
    let mut shown = String::new();
    for object in view.objects() {
        writeln!(shown, "{:#?}", object.observation()).unwrap();
        if view.schema().get(object.kind()).is_some() {
            show(object, &mut shown);
        }
    }
    shown
}

fn check(view: &View, source: &str) {
    let shown = dump(view);
    let found: Vec<_> = shown
        .lines()
        .filter(|line| line.contains("hunter2"))
        .collect();
    assert!(found.is_empty(), "{source}: {found:#?}");
    assert!(shown.contains("note"), "{source}: {shown}");
}

#[test]
fn no_text_shows_a_secret() {
    let kinds = [
        "ltm/monitor/http",
        "ltm/monitor/snmp-dca",
        "net/ipsec/manual-security-association",
        "sys/snmp",
    ];
    let read = Read::all_of(kinds);
    let plan = ReadPlan {
        kinds: kinds.map(Kind::new).into(),
        ..ReadPlan::default()
    };
    let batch = read_text(TEXT, "/", &plan, "tmsh");
    check(&assemble("east", batch, &read).unwrap(), "tmsh");

    let bytes = Arc::new(Bytes::new("site.scf", TEXT.as_bytes().to_vec()));
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    check(
        &load(&Call::new(), "east", &codec, &read).unwrap(),
        "archive",
    );
}

#[test]
fn no_rest_reply_shows_a_secret() {
    let reply = json!({
        "fullPath": "/P/m", "generation": 1, "password": "hunter2",
        "newBlock": {"note": "kept", "newPassword": "hunter2", "list": [{"apiKey": "hunter2"}]},
        "newSecret": "hunter2",
    });
    let one = native(&Kind::new("ltm/monitor/http"), &reply).unwrap();
    let mut batch = read_text("", "/", &ReadPlan::default(), "rest");
    batch.inputs.push(one);
    let read = Read::kind("ltm/monitor/http");
    check(&assemble("east", batch, &read).unwrap(), "rest");
}

/// One way from an object to a secret in its parts and nested blocks.
struct Way {
    owner: Kind,
    /// The REST name and the tmsh name of each step, whether it is a list, and
    /// whether REST gives it as a collection of its own.
    steps: Vec<(Box<str>, Box<str>, bool, bool)>,
    /// The REST name and the tmsh name of the secret.
    secret: (Box<str>, Box<str>),
}

fn ways(
    schema: &Schema,
    owner: &Kind,
    kind: &Kind,
    steps: &[(Box<str>, Box<str>, bool, bool)],
    out: &mut Vec<Way>,
) {
    let Some(known) = schema.get(kind).filter(|_| steps.len() < 6) else {
        return;
    };
    for field in &known.fields {
        let names = (field.rest.clone(), field.tmsh.clone());
        let (inside, list, own) = match &field.form {
            Form::Parts(inside) => (inside, true, true),
            Form::Block(inside) => (inside, false, false),
            Form::Blocks(inside) => (inside, true, false),
            _ => {
                if !steps.is_empty() && is_secret(&kind.path(), &field.name) {
                    out.push(Way {
                        owner: owner.clone(),
                        steps: steps.to_vec(),
                        secret: names,
                    });
                }
                continue;
            }
        };
        let steps = [steps, &[(names.0, names.1, list, own)]].concat();
        ways(schema, owner, inside, &steps, out);
    }
}

impl Way {
    fn text(&self) -> String {
        let mut text = format!("{} hunter2", self.secret.1);
        for (_, name, list, _) in self.steps.iter().rev() {
            text = if *list {
                format!("{name} {{\n entry7 {{\n {text}\n description note\n }}\n }}")
            } else {
                format!("{name} {{\n {text}\n }}")
            };
        }
        format!("{} /P/one {{\n {text}\n}}\n", self.owner)
    }

    /// The REST reply, with a list of parts in the object or as a collection.
    fn reply(&self, collections: bool) -> Json {
        let mut value = json!({&*self.secret.0: "hunter2"});
        for (name, _, list, own) in self.steps.iter().rev() {
            if *list {
                value["name"] = "entry7".into();
                value["fullPath"] = "entry7".into();
                value = json!([value]);
            }
            value = if *own && collections {
                json!({format!("{name}Reference"): {"items": value}})
            } else {
                json!({&**name: value})
            };
        }
        value["name"] = "one".into();
        value["fullPath"] = "/P/one".into();
        value
    }
}

/// A secret of an entry, such as the community of SNMP, stays hidden in the
/// view and in each preview that has the object as its baseline.
#[test]
fn no_part_and_no_nested_block_shows_a_secret() {
    let schema = schema();
    let mut all = vec![];
    for known in schema.kinds() {
        ways(schema, &known.kind, &known.kind, &[], &mut all);
    }
    let mut checked = std::collections::BTreeSet::new();
    for way in &all {
        let kind = &way.owner;
        let read = Read::kind(&kind.path());
        let plan = ReadPlan {
            kinds: [kind.clone()].into(),
            ..ReadPlan::default()
        };
        let mut batches = vec![("tmsh", read_text(&way.text(), "/", &plan, "tmsh"))];
        for collections in [true, false] {
            let Ok(one) = native(kind, &way.reply(collections)) else {
                continue;
            };
            let mut batch = read_text("", "/", &ReadPlan::default(), "rest");
            batch.inputs.push(one);
            batches.push(("rest", batch));
        }
        for (source, batch) in batches {
            let what = format!("{source} {kind} {:?} {:?}", way.steps, way.secret);
            let view = match assemble("east", batch, &read) {
                Ok(view) => view,
                Err(problem) => {
                    assert!(!format!("{problem:?}").contains("hunter2"), "{what}");
                    continue;
                }
            };
            let shown = dump(&view);
            assert!(!shown.contains("hunter2"), "{what}: {shown}");
            let has_entry = way.steps.iter().any(|(_, _, list, _)| *list);
            assert!(!has_entry || shown.contains("entry7"), "{what}: {shown}");
            let edits = view
                .observations()
                .keys()
                .map(|key: &ObjectRef| Edit::Delete { key: key.clone() });
            let edits: Vec<_> = edits.collect();
            let preview = bigip_adaptor::appliance::preview(view.observations(), &edits, None);
            assert!(!format!("{preview:?}").contains("hunter2"), "{what}");
            checked.insert(what);
        }
    }
    assert!(!checked.is_empty());
}
