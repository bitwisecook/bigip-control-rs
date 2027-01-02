// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Database variables from REST, tmsh and an archive. The variables with a
//! name that starts with `lab` do not exist on a device.

use std::sync::Arc;

use bigip_adaptor::codec::{archive::ArchiveCodec, rest, rest::RestCodec, tmsh, tmsh::TmshCodec};
use bigip_adaptor::port::{BeforeImage, ChangeSet, Step, Unit, baseline_digest, unchanged};
use bigip_adaptor::{Bound, Read, Source, View, load, lock, variable};
use bigip_call::{Call, Class, Problem};
use bigip_object::{
    FieldState, Fit, ObjectRef, Observation, Presence, UnreadReason, Value, ValueRange,
    VariableValue,
};
use bigip_planner::{Edit, FieldPath, plan_with, variables};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_file::Bytes;
use flate2::{Compression, write::GzEncoder};
use serde_json::json;

const SECRET: &str = "hunter2";
/// tmsh shows this text as it is, without a backslash before a quote.
const TEXT: &str = r#"a "b" c\d ? {e} \\ "f""#;

type Variables = [[&'static str; 4]; 6];

/// The name, the range, the value and the default of each variable.
const VARIABLES: Variables = [
    ["lab.count", "integer min:0 max:16", "4", "2"],
    ["lab.mode", "fast none slow", "none", "fast"],
    ["lab.password", "string", SECRET, "<null>"],
    ["lab.password.length", "integer min:6 max:255", "8", "6"],
    ["lab.switch", "disable enable", "enable", "disable"],
    ["lab.text", "string", TEXT, "<null>"],
];

struct Device(Variables);

impl HttpExchange for Device {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let one = path.strip_prefix("/mgmt/tm/sys/db/");
        assert!(one.is_some() || path == "/mgmt/tm/sys/db", "{path}");
        let items = self.0.map(|[name, range, value, default]| {
            json!({"kind": "tm:sys:db:dbstate", "name": name, "fullPath": name,
                "generation": 1, "defaultValue": default, "scfConfig": "true",
                "selfLink": format!("https://localhost/mgmt/tm/sys/db/{name}?ver=21.1.0.4"),
                "value": value, "valueRange": range})
        });
        let one = one.and_then(|name| items.iter().find(|item| item["name"] == name));
        let all = json!({"kind": "tm:sys:db:dbcollectionstate", "items": items,
            "selfLink": "https://localhost/mgmt/tm/sys/db?ver=21.1.0.4"});
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: one.unwrap_or(&all).to_string().into_bytes(),
        })
    }
}

impl TmshCarrier for Device {
    fn run(&self, _: &Call, _: &TmshRequest) -> Result<TmshReply, Problem> {
        let stanza = |[name, range, value, default]: [&str; 4]| {
            format!(
                "sys db {name} {{\n    default-value \"{default}\"\n    scf-config \"true\"\n    value \"{value}\"\n    value-range \"{range}\"\n}}\n"
            )
        };
        Ok(TmshReply {
            stdout: self.0.map(stanza).concat(),
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

fn read(source: impl Source + 'static) -> View {
    let source = Bound::Codec(Arc::new(source));
    load(&Call::new(), "east", &source, &Read::kind("sys/db")).unwrap()
}

fn live() -> [View; 2] {
    [
        read(RestCodec::new(Device(VARIABLES))),
        read(TmshCodec::new(Device(VARIABLES))),
    ]
}

fn saved() -> View {
    let text = VARIABLES
        .map(|[name, _, value, _]| format!("sys db {name} {{\n    value \"{value}\"\n}}\n"))
        .concat();
    read(ArchiveCodec::new(Arc::new(Bytes::new(
        "lab.scf",
        text.into(),
    ))))
}

fn find<'v>(view: &'v View, name: &str) -> &'v Observation {
    view.observation(&ObjectRef::new("sys/db", name)).unwrap()
}

#[test]
fn rest_and_tmsh_give_the_same_variables() {
    let [rest, tmsh] = live();
    for [name, _, value, default] in VARIABLES {
        let known = |view| {
            let mut variable: Observation = find(view, name).clone();
            let unread = |state: &FieldState| matches!(state, FieldState::Unread(_));
            variable.fields.retain(|_, state| !unread(state));
            variable
        };
        let (a, b) = (&known(&rest), &known(&tmsh));
        assert_eq!(a.fields.len(), 4);
        assert!(a.same_facts(b), "{name}\n{a:#?}\n{b:#?}");
        let range = variables::range(a).unwrap();
        for (field, text) in [("value", value), ("default-value", default)] {
            if name != "lab.password" {
                assert_eq!(a.field(field).value(), Some(&Value::from(text)), "{name}");
                assert_eq!(range.check(text), Fit::Yes, "{name}");
            }
        }
    }
}

#[test]
fn an_archive_gives_the_value_and_no_range() {
    let view = saved();
    let mode = find(&view, "lab.mode");
    assert_eq!(mode.field("value").value(), Some(&Value::from("none")));
    assert_eq!(variables::range(mode), None);
    for field in ["value-range", "default-value"] {
        let unread = FieldState::Unread(UnreadReason::Unsupported);
        assert_eq!(mode.field(field), unread, "{field}");
    }
}

/// An archive with the files of the variables, and a value in only one of them.
fn whole_archive() -> View {
    let active = b"[Lab.Mode]\ndefault=fast\ntype=enum\nrealm=Common\nenum=|slow|none|fast|\nscf_config=true\nvalue=slow\n[Lab.Count]\ndefault=2\ntype=integer\nmin=0\nmax=16\nscf_config=false\n[Lab.Password]\ndefault=<null>\ntype=string\nscf_config=true\nvalue=hunter2\n";
    let defaults = b"# How the lab works.\n[Lab.Mode]\ndefault=fast\n\n[Lab.Count]\ndefault=2\n";
    let mut tar = tar::Builder::new(GzEncoder::new(vec![], Compression::fast()));
    for (path, bytes) in [
        ("config/bigip.conf", &b"ltm pool /Common/p { }\n"[..]),
        ("config/BigDB.dat", active),
        ("defaults/BigDB.dat.virtual", defaults),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        tar.append_data(&mut header, path, bytes).unwrap();
    }
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    read(ArchiveCodec::new(Arc::new(Bytes::new("lab.qkview", bytes))))
}

#[test]
fn the_files_of_an_archive_give_types_defaults_and_descriptions() {
    let view = whole_archive();
    let mode = find(&view, "lab.mode");
    for (field, text) in [
        ("value", "slow"),
        ("default-value", "fast"),
        ("value-range", "fast none slow"),
        ("scf-config", "true"),
        ("realm", "common"),
        ("description", "How the lab works."),
    ] {
        assert_eq!(
            mode.field(field).value(),
            Some(&Value::from(text)),
            "{field}"
        );
    }
    let count = find(&view, "lab.count");
    let range = variables::range(count).unwrap();
    assert_eq!(range, ValueRange::read("integer min:0 max:16"));
    for field in ["value", "realm", "description"] {
        let state = count.field(field);
        assert!(matches!(state, FieldState::Unread(_)), "{field}: {state:?}");
    }
    let password = find(&view, "lab.password").field("value");
    assert_eq!(password, FieldState::Opaque(bigip_adaptor::CLEAR.into()));
}

#[test]
fn an_archive_without_a_variable_does_not_show_that_it_is_absent() {
    let archive = ArchiveCodec::new(Arc::new(Bytes::new(
        "lab.scf",
        b"sys db lab.mode {\n    value \"none\"\n}\n".to_vec(),
    )));
    let source = Bound::Codec(Arc::new(archive));
    let key = ObjectRef::new("sys/db", "lab.count");
    let view = load(&Call::new(), "east", &source, &Read::key(key.clone())).unwrap();
    let presence = &view.observation(&key).unwrap().presence;
    assert!(matches!(presence, Presence::Unknown(_)), "{presence:?}");
    let whole = Read {
        whole: true,
        ..Read::kind("sys/db")
    };
    let view = load(&Call::new(), "east", &source, &whole).unwrap();
    assert!(!view.is_complete(&key.kind));
}

#[test]
fn a_name_needs_the_case_of_the_device() {
    let source = Bound::Codec(Arc::new(RestCodec::new(Device(VARIABLES))));
    let key = ObjectRef::new("sys/db", "Lab.Count");
    let refused = load(&Call::new(), "east", &source, &Read::key(key)).unwrap_err();
    assert_eq!(refused.code, "bigip.key.invalid");
    assert!(refused.message.contains("lab.count"));
}

#[test]
fn no_view_has_the_value_of_a_secret() {
    let [rest, tmsh] = live();
    for view in [rest, tmsh, saved()] {
        let state = find(&view, "lab.password").field("value");
        assert_eq!(state, FieldState::Opaque(bigip_adaptor::CLEAR.into()));
        assert!(!format!("{view:?}").contains(SECRET));
        let object = view
            .objects()
            .find(|object| object.name() == Some("lab.password"))
            .unwrap();
        assert!(!format!("{:?}", object.value("value")).contains(SECRET));
    }
}

#[test]
fn each_driver_writes_the_word_of_the_device() {
    let [view, _] = live();
    let edit = |name: &str, value: Option<Value>| {
        let key = ObjectRef::new("sys/db", name);
        let path = FieldPath::new([variables::VALUE]);
        match value {
            Some(value) => Edit::Set { key, path, value },
            None => Edit::Clear { key, path },
        }
    };
    let edits = [
        edit("lab.switch", Some(Value::Flag(false))),
        edit("lab.count", None),
        edit("lab.text", Some(r#"one "two" c\d"#.into())),
    ];
    let plan = plan_with(view.observations(), &edits, Some(bigip_adaptor::schema()));
    assert_eq!(plan.blockers, []);
    let change = ChangeSet {
        baselines: view.observations().values().cloned().collect(),
        operations: plan.operations,
    };
    let steps = |units: Result<Vec<Unit>, Problem>| {
        let units = units.unwrap();
        // A variable is in no folder, so its fence goes in `Common`.
        assert!(units.iter().all(|unit| unit.partition() == "Common"));
        assert!(
            units
                .iter()
                .all(|unit| lock::partition(&unit.key) == "Common")
        );
        let steps = units.iter().flat_map(|unit| &unit.steps);
        steps.map(Step::native).collect::<Vec<_>>()
    };
    assert_eq!(
        steps(tmsh::units(&change)),
        [
            "modify sys db lab.switch { value disable }",
            "modify sys db lab.count { value 2 }",
            r#"modify sys db lab.text { value "one \"two\" c\d" }"#,
        ]
    );
    assert_eq!(
        steps(rest::units(&change)),
        [
            r#"PATCH /mgmt/tm/sys/db/lab.switch {"value":"disable"}"#,
            r#"PATCH /mgmt/tm/sys/db/lab.count {"value":"2"}"#,
            r#"PATCH /mgmt/tm/sys/db/lab.text {"value":"one \\\"two\\\" c\\d"}"#,
        ]
    );
}

#[test]
fn a_range_or_a_default_that_changed_after_the_preview_stops_the_write() {
    let key = ObjectRef::new("sys/db", "lab.count");
    let path = FieldPath::new([variables::VALUE]);
    let value = Value::Integer(9);
    let edit = Edit::Set {
        key: key.clone(),
        path,
        value,
    };
    let source = |variables, tmsh| -> Box<dyn Source> {
        if tmsh {
            Box::new(TmshCodec::new(Device(variables)))
        } else {
            Box::new(RestCodec::new(Device(variables)))
        }
    };
    for (view, tmsh) in live().iter().zip([false, true]) {
        let plan = plan_with(
            view.observations(),
            std::slice::from_ref(&edit),
            Some(bigip_adaptor::schema()),
        );
        let change = ChangeSet {
            baselines: vec![find(view, "lab.count").clone()],
            operations: plan.operations,
        };
        let units = if tmsh {
            tmsh::units(&change)
        } else {
            rest::units(&change)
        }
        .unwrap();
        let check = |variables| unchanged(&*source(variables, tmsh), &Call::new(), &units[0]);
        check(VARIABLES).unwrap();
        for (column, text) in [(1, "integer min:0 max:8"), (3, "5")] {
            let mut variables = VARIABLES;
            variables[0][column] = text;
            let stopped = check(variables).unwrap_err();
            assert_eq!(stopped.class, Class::Stale, "{text}");
        }
    }
}

#[test]
fn a_second_before_image_is_checked_with_the_conflict_key_just_before_commit() {
    let [view, _] = live();
    let owner = find(&view, "lab.count");
    let other = find(&view, "lab.mode");
    let plan = plan_with(
        view.observations(),
        &[Edit::Set {
            key: owner.key.clone(),
            path: FieldPath::new([variables::VALUE]),
            value: Value::Integer(9),
        }],
        Some(bigip_adaptor::schema()),
    );
    let mut units = rest::units(&ChangeSet {
        baselines: vec![owner.clone()],
        operations: plan.operations,
    })
    .unwrap();
    let unit = &mut units[0];
    assert!(unit.to_json().get("additional_baseline").is_none());
    assert_eq!(Unit::from_json(&unit.to_json()).unwrap(), *unit);
    unit.additional_baseline = Some(BeforeImage {
        key: other.key.clone(),
        revision: other.provenance.revision,
        digest: baseline_digest(other),
    });
    let restored = Unit::from_json(&unit.to_json()).unwrap();
    assert_eq!(&restored, unit);
    let check = |variables| unchanged(&RestCodec::new(Device(variables)), &Call::new(), &restored);
    check(VARIABLES).unwrap();
    for (row, value) in [(0, "5"), (1, "slow")] {
        let mut variables = VARIABLES;
        variables[row][2] = value;
        let stopped = check(variables).unwrap_err();
        assert_eq!(stopped.class, Class::Stale);
        assert_eq!(
            stopped.target,
            Some(
                find(&view, variables[row][0])
                    .key
                    .to_string()
                    .into_boxed_str()
            )
        );
    }
}

#[test]
fn a_value_and_a_default_have_the_type_of_the_range() {
    use VariableValue::{Flag, Number, Text, Unset, Word};
    for view in &live() {
        for (name, value, default) in [
            ("lab.count", Number(4), Number(2)),
            ("lab.mode", Word("none".into()), Word("fast".into())),
            ("lab.switch", Flag(true), Flag(false)),
            ("lab.text", Text(TEXT.into()), Unset),
        ] {
            let found = find(view, name);
            assert_eq!(variable::value(found), Ok(value), "{name}");
            assert_eq!(variable::default_value(found), Ok(default), "{name}");
        }
        let secret = variable::value(find(view, "lab.password")).unwrap_err();
        assert!(!secret.message.contains(SECRET));
    }
    let saved = saved();
    let no_range = variable::value(find(&saved, "lab.count")).unwrap_err();
    assert_eq!(no_range.code, bigip_adaptor::field::NOT_PROVIDED);
}
