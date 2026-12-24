// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A text with quotes and backslashes is the same value over REST, over tmsh
//! and in an archive, and a write of that value gives the same text again.

use std::sync::Arc;

use bigip_adaptor::content::content;
use bigip_adaptor::{
    Bound, Read, ReadPlan, View, assemble, codec::archive::ArchiveCodec, codec::rest::native,
    codec::tmsh::read_text, load,
};
use bigip_call::Call;
use bigip_object::{FieldState, Kind, Value, escape};
use bigip_transport_file::Bytes;
use serde_json::json;

const PLAIN: &str = r#"a "b" \ c?"#;
/// The same text as BIG-IP 21.1.0.4 shows it over REST, tmsh and in a file.
const SHOWN: &str = r#"a \"b\" \\ c\?"#;

/// The kind, the field, and its names in tmsh and in REST.
const FIELDS: [(&str, &str, &str, &str); 11] = [
    (
        "auth/partition",
        "description",
        "description",
        "description",
    ),
    ("ltm/pool", "description", "description", "description"),
    ("ltm/virtual", "description", "description", "description"),
    ("net/vlan", "description", "description", "description"),
    (
        "ltm/profile/http",
        "header-insert",
        "header-insert",
        "headerInsert",
    ),
    (
        "ltm/profile/http",
        "server-agent-name",
        "server-agent-name",
        "serverAgentName",
    ),
    (
        "sys/global-settings",
        "gui-security-banner-text",
        "gui-security-banner-text",
        "guiSecurityBannerText",
    ),
    ("sys/snmp", "sys-contact", "sys-contact", "sysContact"),
    ("sys/snmp", "sys-location", "sys-location", "sysLocation"),
    ("sys/sshd", "banner-text", "banner-text", "bannerText"),
    ("sys/syslog", "include", "include", "include"),
];

fn text(view: &View, field: &str, source: &str) -> String {
    let object = view.objects().next().unwrap().observation().unwrap();
    match &object.fields[field] {
        FieldState::Known {
            value: Value::Text(text),
            ..
        }
        | FieldState::Opaque(text) => text.to_string(),
        other => panic!("{source} {}#{field}: {other:?}", object.key),
    }
}

#[test]
fn a_text_with_quotes_is_the_same_from_each_source() {
    for (kind, field, tmsh, rest) in FIELDS {
        let read = Read::kind(kind);
        let (name, path) = match kind {
            "auth/partition" => ("P ", "P"),
            kind if kind.starts_with("sys/") => ("", ""),
            _ => ("/P/one ", "/P/one"),
        };
        let config = format!(
            "{} {name}{{\n    {tmsh} \"{SHOWN}\"\n}}\n",
            kind.replace('/', " ")
        );
        let plan = ReadPlan {
            kinds: [Kind::new(kind)].into(),
            ..ReadPlan::default()
        };
        let batch = read_text(&config, "/", &plan, "tmsh");
        let over_tmsh = assemble("east", batch, &read).unwrap();

        let bytes = Arc::new(Bytes::new("site.scf", config.into_bytes()));
        let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
        let archive = load(&Call::new(), "east", &codec, &read).unwrap();

        let reply = json!({"fullPath": path, "name": path, rest: SHOWN});
        let mut batch = read_text("", "/", &ReadPlan::default(), "rest");
        batch.inputs.push(native(&Kind::new(kind), &reply).unwrap());
        let over_rest = assemble("east", batch, &read).unwrap();

        for (view, source) in [
            (&over_tmsh, "tmsh"),
            (&archive, "archive"),
            (&over_rest, "rest"),
        ] {
            assert_eq!(text(view, field, source), PLAIN, "{source} {kind}#{field}");
        }
        content().check(kind, field, &PLAIN.into()).unwrap();
    }
    let member = "ltm pool /P/one {\n    members {\n        /P/a:80 {\n            description \"TEXT\"\n        }\n    }\n}\n";
    let plan = ReadPlan {
        kinds: [Kind::new("ltm/pool")].into(),
        ..ReadPlan::default()
    };
    let batch = read_text(&member.replace("TEXT", SHOWN), "/", &plan, "tmsh");
    let view = assemble("east", batch, &Read::kind("ltm/pool")).unwrap();
    let pool = view.objects().next().unwrap().observation().unwrap();
    let member = pool.parts.values().next().unwrap();
    assert_eq!(member.fields["description"], FieldState::explicit(PLAIN));
    // The write leaves out what the device adds: a backslash before `?`, and a
    // second one after a backslash that is alone.
    assert_eq!(escape(PLAIN), r#"a \"b\" \ c?"#);
    let other = content().check("ltm/profile/tcp", "congestion-control", &PLAIN.into());
    assert_eq!(&*other.unwrap_err().code, "bigip.content.quote");
}

/// REST gives the name of a record as it is, and tmsh and a file with a
/// backslash before each special character. The data follows the rule of a
/// description in all three.
#[test]
fn a_record_has_one_name_from_each_source() {
    const KIND: &str = "ltm/data-group/internal";
    let read = Read::kind(KIND);
    let names = [r"a \ c", r"a \\ c", "a c?", r#"a \"b\" \\ c"#, r#"a "b" c"#];
    let over_names = [
        r"a \\ c",
        r"a \\\\ c",
        r"a c\?",
        r#"a \\\"b\\\" \\\\ c"#,
        r#"a \"b\" c"#,
    ];
    let records = over_names
        .map(|name| format!("        \"{name}\" {{\n            data \"{SHOWN}\"\n        }}\n"))
        .concat();
    let config = format!(
        "ltm data-group internal /P/one {{\n    records {{\n{records}    }}\n    type string\n}}\n"
    );
    let plan = ReadPlan {
        kinds: [Kind::new(KIND)].into(),
        ..ReadPlan::default()
    };
    let over_tmsh = assemble("east", read_text(&config, "/", &plan, "tmsh"), &read).unwrap();
    let bytes = Arc::new(Bytes::new("site.scf", config.into_bytes()));
    let codec = Bound::Codec(Arc::new(ArchiveCodec::new(bytes)));
    let archive = load(&Call::new(), "east", &codec, &read).unwrap();
    let records = names.map(|name| json!({"name": name, "data": SHOWN}));
    let reply = json!({"fullPath": "/P/one", "name": "one", "type": "string", "records": records});
    let mut batch = read_text("", "/", &ReadPlan::default(), "rest");
    batch.inputs.push(native(&Kind::new(KIND), &reply).unwrap());
    let over_rest = assemble("east", batch, &read).unwrap();
    for (view, source) in [
        (&over_rest, "rest"),
        (&over_tmsh, "tmsh"),
        (&archive, "archive"),
    ] {
        let group = view.objects().next().unwrap().observation().unwrap();
        let found: Vec<_> = group.parts.keys().map(ToString::to_string).collect();
        let mut wanted = names.map(|name| format!("records/{name}"));
        wanted.sort();
        assert_eq!(found, wanted, "{source}");
        for part in group.parts.values() {
            assert_eq!(part.fields["data"], FieldState::explicit(PLAIN), "{source}");
        }
    }
}
