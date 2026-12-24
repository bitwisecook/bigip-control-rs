// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! No read shows the value of a secret, also in a nested block, in a property
//! that the catalogue does not describe, and in an archive.

use std::fmt::Write as _;
use std::sync::Arc;

use bigip_adaptor::{
    Bound, Read, ReadPlan, View, assemble, codec::archive::ArchiveCodec, codec::rest::native,
    codec::tmsh::read_text, load,
};
use bigip_call::Call;
use bigip_object::{Kind, Object};
use bigip_transport_file::Bytes;
use serde_json::json;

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
