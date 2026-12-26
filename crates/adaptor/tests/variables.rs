// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Database variables from REST, tmsh and an archive. The variables with a
//! name that starts with `lab` do not exist on a device.

use std::sync::Arc;

use bigip_adaptor::codec::{archive::ArchiveCodec, rest, rest::RestCodec, tmsh, tmsh::TmshCodec};
use bigip_adaptor::port::{ChangeSet, Step, Unit, unchanged};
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

#[test]
fn a_metadata_file_has_keys_but_no_wire_names_or_live_values() {
    use variable::{
        DefinitionIssueKind as Issue, DefinitionRange as Range, DefinitionRealm, DefinitionType,
        FileValue, MetadataField as Field, VariableDefinitions,
    };

    let text = b"# About the synthetic number.\n[Lab.Max]\ntype=integer\nmax=16\ndefault=7\nrealm=Common\nscf_config=true\n\n[Lab.Large]\ntype=unsigned_integer\nmax=18446744073709551615\ndefault=18446744073709551615\nvalue=\n\n[Lab.Words]\ntype=enum\nenum=|Slow|FAST|none|\ndefault=FAST\nvalue=<null>\n\n[Lab.Capital]\ntype=Integer\ndefault=4\nvalue=1\n\n[Lab.Collision]\ntype=integer\ndefault=1\n[lab.collision]\ntype=integer\ndefault=2\n[Lab.Mixed]\ntype=string\ndefault=\n";
    let report = variable::definitions(text);
    assert_eq!(VariableDefinitions::FORMAT_REVISION, 1);
    assert!(!report.provenance_verified());
    let number = &report.entries["lab.max"];
    assert_eq!(number.key, "lab.max");
    assert_eq!(number.file_name, "Lab.Max");
    assert_eq!(number.native_name(), None);
    assert!(!report.entries.contains_key("Lab.Max"));
    assert_eq!(number.kind, Field::Known(DefinitionType::Integer));
    assert_eq!(
        number.range,
        Field::Known(Range::Integer {
            signed: true,
            min: None,
            max: Some(16)
        })
    );
    assert_eq!(number.default, Field::Known(VariableValue::Number(7)));
    assert_eq!(number.file_value, FileValue::Omitted);
    assert_eq!(number.realm, Field::Known(DefinitionRealm::Common));
    assert_eq!(number.scf_config, Field::Known(true));
    assert_eq!(number.description, Field::Protected);
    let large = &report.entries["lab.large"];
    assert_eq!(
        large.range,
        Field::Known(Range::Integer {
            signed: false,
            min: None,
            max: Some(i128::from(u64::MAX))
        })
    );
    assert_eq!(
        large.default,
        Field::Known(VariableValue::Number(i128::from(u64::MAX)))
    );
    assert_eq!(large.file_value, FileValue::Empty);
    let words = &report.entries["lab.words"];
    assert_eq!(
        words.range,
        Field::Known(Range::Words(vec![
            "Slow".into(),
            "FAST".into(),
            "none".into()
        ]))
    );
    assert_eq!(
        words.default,
        Field::Known(VariableValue::Word("FAST".into()))
    );
    assert_eq!(words.file_value, FileValue::Unset);
    assert_eq!(
        report.entries["lab.capital"].kind,
        Field::Known(DefinitionType::CapitalInteger)
    );
    assert_eq!(report.entries["lab.capital"].file_value, FileValue::Present);
    assert_eq!(
        report.entries["lab.mixed"].default,
        Field::Known(VariableValue::Text("".into()))
    );
    assert!(report.ambiguous.contains("lab.collision"));
    assert!(!report.entries.contains_key("lab.collision"));
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.kind == Issue::DuplicateName)
    );
}

#[test]
fn metadata_issues_do_not_copy_source_material_or_promote_an_unknown_rule() {
    use variable::{
        DefinitionIssueKind as Issue, DefinitionRange as Range, FileValue, MetadataField as Field,
    };

    let sentinel = "synthetic-B17-protected-value";
    let text = format!(
        "# {sentinel}\n[Lab.Password]\ntype=string\ndefault={sentinel}\nvalue={sentinel}\n\n[Lab.Unknown]\ntype={sentinel}\ndefault={sentinel}\n\n[Lab.Malformed]\ntype=integer\nmalformed {sentinel}\n[lab.malformed]\ntype=integer\ndefault=0\n\n[Lab.Min]\ntype=integer\nmin=-5\ndefault=0\n\n[Lab.Constraint]\ntype=integer\nmax=16\nnew_constraint={sentinel}\ndefault=7\n\n[Lab.Duplicate]\ntype=integer\nmax=8\nmax=16\ndefault=2\n\n[Lab.FreeText]\ntype=string\ndefault=a=b\n\n[Lab.NoDefault]\ntype=ipaddress\n\n[Lab.Unset]\ntype=ipaddress\ndefault=<null>\n\n[Lab.UnknownRealm]\ntype=integer\ndefault=0\nrealm={sentinel}\n\n[Lab.PasswordEnum]\ntype=enum\nenum=|{sentinel}|off|\ndefault={sentinel}\nvalue={sentinel}\n\n[Lab.MaxText]\ntype=string\nmax=12\ndefault=<null>\n\n[Lab.UnsetNoType]\ndefault=<null>\n"
    );
    let report = variable::definitions(text.as_bytes());
    let password = &report.entries["lab.password"];
    assert_eq!(password.default, Field::Protected);
    assert_eq!(password.file_value, FileValue::Protected);
    assert_eq!(password.description, Field::Protected);
    assert_eq!(report.entries["lab.unknown"].kind, Field::Unsupported);
    assert_eq!(report.entries["lab.unknown"].default, Field::Unsupported);
    assert!(report.ambiguous.contains("lab.malformed"));
    assert!(!report.entries.contains_key("lab.malformed"));
    assert_eq!(
        report.entries["lab.min"].range,
        Field::Known(Range::Integer {
            signed: true,
            min: Some(-5),
            max: None
        })
    );
    assert_eq!(report.entries["lab.constraint"].range, Field::Unsupported);
    assert_eq!(report.entries["lab.duplicate"].range, Field::Invalid);
    assert_eq!(report.entries["lab.freetext"].default, Field::Protected);
    assert_eq!(report.entries["lab.nodefault"].default, Field::Missing);
    assert_eq!(
        report.entries["lab.unset"].default,
        Field::Known(VariableValue::Unset)
    );
    assert_eq!(report.entries["lab.unknownrealm"].realm, Field::Unsupported);
    assert_eq!(report.entries["lab.passwordenum"].range, Field::Protected);
    assert_eq!(report.entries["lab.passwordenum"].default, Field::Protected);
    assert_eq!(
        report.entries["lab.maxtext"].range,
        Field::Known(Range::Text {
            min: None,
            max: Some(12)
        })
    );
    assert_eq!(report.entries["lab.unsetnotype"].range, Field::Missing);
    assert_eq!(
        report.entries["lab.unsetnotype"].default,
        Field::Known(VariableValue::Unset)
    );
    assert!(!format!("{report:?}").contains(sentinel));
    let malformed = variable::definitions(b"[Lab.Mode]\ntype=enum\nenum=|on||off|\ndefault=on\n");
    let mode = &malformed.entries["lab.mode"];
    assert_eq!(mode.range, Field::Invalid);
    assert_eq!(mode.default, Field::Invalid);

    let invalid = variable::definitions(b"[Lab.Invalid]\ndefault=\xff");
    assert!(invalid.entries.is_empty());
    assert_eq!(invalid.issues[0].kind, Issue::Encoding);
}

#[test]
fn the_synthetic_inventory_replays_the_reported_aggregate_shapes() {
    use std::fmt::Write as _;
    use variable::{
        DefinitionRange as Range, DefinitionType as Type, FileValue, MetadataField as Field,
    };

    // These are invented names and values. Only the aggregate type and missing
    // field counts come from the sanitised B17-D1a handoff.
    for (active, explicit) in [(true, 148), (false, 21)] {
        let groups = [
            ("enum", Type::Enum, 1092, "enum=|on|off|\ndefault=on\n"),
            (
                "unsigned_integer",
                Type::UnsignedInteger,
                834,
                "default=0\n",
            ),
            (
                "integer",
                Type::Integer,
                if active { 383 } else { 385 },
                "default=0\n",
            ),
            (
                "Integer",
                Type::CapitalInteger,
                if active { 2 } else { 0 },
                "default=0\n",
            ),
            ("string", Type::String, 189, "default=<null>\n"),
            ("ipaddress", Type::IpAddress, 8, "default=<null>\n"),
            (
                "ipaddress_mgmt",
                Type::ManagementAddress,
                1,
                "default=<null>\n",
            ),
            ("port_list", Type::PortList, 1, "default=<null>\n"),
        ];
        let mut text = String::new();
        let mut index = 0;
        for (name, _, count, default) in groups {
            for i in 0..count {
                writeln!(text, "[Synthetic.Entry{index}]\ntype={name}").unwrap();
                text.push_str(default);
                if name == "unsigned_integer" && i < 9 {
                    text.push_str("max=9\n");
                }
                if index < explicit {
                    text.push_str("value=on\n");
                }
                index += 1;
            }
        }
        let report = variable::definitions(text.as_bytes());
        assert_eq!(report.entries.len(), 2510);
        assert!(report.ambiguous.is_empty());
        assert_eq!(report.issues, []);
        assert_eq!(
            report
                .entries
                .values()
                .filter(|entry| entry.file_value == FileValue::Omitted)
                .count(),
            2510 - explicit
        );
        assert_eq!(
            report
                .entries
                .values()
                .filter(|entry| matches!(
                    entry.range,
                    Field::Known(Range::Integer {
                        min: None,
                        max: Some(_),
                        ..
                    })
                ))
                .count(),
            9
        );
        assert!(
            report
                .entries
                .values()
                .all(|entry| !matches!(entry.default, Field::Missing)
                    && entry.native_name().is_none())
        );
        for (_, kind, count, _) in groups {
            assert_eq!(
                report
                    .entries
                    .values()
                    .filter(|entry| entry.kind == Field::Known(kind))
                    .count(),
                count
            );
        }
        assert!(!report.provenance_verified());
    }
}
