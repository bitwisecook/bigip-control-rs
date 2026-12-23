// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fs;

use bigip_adaptor::{
    Read, ReadPlan, assemble,
    codec::{
        archive::ManagedArchive,
        tmsh::{TextFile, read_files, read_text},
    },
    kinds,
    projection::{MonitorPolicy, Projected},
};
use bigip_archive::open::{Limits, Options, Scope, open};
use bigip_call::Call;
use bigip_driver_archive::{ArchiveDriver, Format, Open};
use bigip_object::{ObjectId, ObjectRef, Presence, Value};
use bigip_transport::ByteSource;
use bigip_transport_file::{Bytes, File};
use flate2::{Compression, write::GzEncoder};
use serde_json::json;

const RULE: &str = "ltm rule test {
    when HTTP_REQUEST { log local0. test }
}
";
const VIRTUAL: &str = "ltm virtual /Tenant/checkout {
    destination /Tenant/192.0.2.1:443
    rules { /Tenant/test /Common/second }
}
";

fn tar_gzip(members: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (path, source) in members {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o600);
        header.set_size(source.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, path, source.as_bytes())
            .unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

fn id(kind: &str, partition: &str, name: &str) -> ObjectId {
    ObjectId::new("east", kind, &format!("/{partition}/{name}"))
}

fn open_archive(source: impl ByteSource, format: Format) -> bigip_driver_archive::Opened {
    ArchiveDriver::new(source)
        .open(
            &Call::new(),
            Open {
                format: Some(format),
                passphrase: None,
            },
        )
        .unwrap()
}

fn memory_archive(bytes: &[u8], format: Format) -> ManagedArchive {
    let opened = open_archive(Bytes::new("memory", bytes.to_vec()), format);
    ManagedArchive::from_set(&Call::new(), opened.set).unwrap()
}

fn inventory(reader: &ManagedArchive) -> Vec<(&bigip_object::Kind, &str)> {
    reader
        .view()
        .objects()
        .filter_map(|object| {
            bigip_adaptor::projection::exact(object.kind())?;
            Some((object.kind(), object.name()?))
        })
        .collect()
}

fn check_archive(format: Format, bytes: &[u8], partition: &str) {
    let file =
        std::env::temp_dir().join(format!("tcl-lsp-archive-{format:?}-{}", std::process::id()));
    fs::write(&file, bytes).unwrap();
    let opened = open_archive(File::new(&file), format);
    fs::remove_file(&file).unwrap();
    let memory = open_archive(Bytes::new("memory", bytes.to_vec()), format);
    assert_eq!(memory.name, "memory");
    assert_eq!(opened.name, file.display().to_string());
    assert_eq!(opened.set, memory.set);
    let revision = format!("archive:{}", opened.set.sha256);
    let reader = ManagedArchive::from_set(&Call::new(), opened.set).unwrap();
    let memory = ManagedArchive::from_set(&Call::new(), memory.set).unwrap();
    assert_eq!(inventory(&memory), inventory(&reader));
    let rule = id("ltm/rule", partition, "test");
    let fields = json!({"apiAnonymous": ""});
    for archive in [&reader, &memory] {
        assert!(matches!(archive.native(&rule, &fields),
            Projected::Present { value, revision: seen }
                if seen == revision && value["apiAnonymous"].as_str().unwrap().contains("HTTP_REQUEST")));
    }
    assert!(inventory(&reader).contains(&(rule.kind(), rule.name())));
    assert!(matches!(
        reader.native(&rule, &json!({"unrecorded":true})),
        Projected::Unknown
    ));
    assert!(matches!(
        reader.native(&id("ltm/rule", partition, "missing"), &fields),
        Projected::Unknown
    ));
    let virtual_server = id("ltm/virtual", "Tenant", "checkout");
    assert!(
        matches!(reader.native(&virtual_server, &json!({"rules": []})),
        Projected::Present { value, .. } if value["rules"] == json!(["/Tenant/test", "/Common/second"]))
    );
}

#[test]
fn scf_config_is_read_only() {
    check_archive(Format::Scf, format!("{RULE}{VIRTUAL}").as_bytes(), "Common");
}

#[test]
fn ucs_and_qkview_read_partition_config() {
    let bytes = tar_gzip(&[
        (
            "config/partitions/Tenant/bigip.conf",
            &format!("{RULE}{VIRTUAL}"),
        ),
        ("var/log/ltm", "excluded"),
        ("config/ssl/ssl.key/private.key", "excluded"),
    ]);
    check_archive(Format::Ucs, &bytes, "Tenant");
    check_archive(Format::Qkview, &bytes, "Tenant");
    let set = open(&bytes, &Options::default()).unwrap();
    let files: Vec<_> = set
        .files
        .iter()
        .map(|file| (file.scope, file.partition.as_str()))
        .collect();
    assert_eq!(
        files,
        [(Scope::Partition, "Tenant"), (Scope::Key, "Common")]
    );
    assert_eq!(set.files[1].bytes(), None);
}

#[test]
fn archive_reader_checks_layout_duplicates_and_size() {
    let limited = |config, expanded| Options {
        limits: Limits {
            config,
            expanded,
            ..Limits::default()
        },
        ..Options::default()
    };
    let unsupported = tar_gzip(&[("var/log/ltm", "partial diagnostic")]);
    assert!(open(&unsupported, &limited(4096, 65536)).is_err());
    let duplicate = tar_gzip(&[("config/bigip.conf", RULE), ("config/bigip.conf", VIRTUAL)]);
    assert!(open(&duplicate, &limited(4096, 65536)).is_err());
    let supported = tar_gzip(&[("config/bigip.conf", RULE)]);
    assert!(open(&supported, &limited(4096, 65536)).is_ok());
    assert!(open(&supported, &limited(2, 65536)).is_err());
    assert!(open(&supported, &limited(4096, 20)).is_err());
}

#[test]
fn managed_archive_normalises_monitor_policy_and_irule_names() {
    let path = std::env::temp_dir().join(format!("managed-monitor-{}.scf", std::process::id()));
    fs::write(
        &path,
        format!(
            "{RULE}{VIRTUAL}ltm pool /Tenant/web {{
    monitor min 2 of {{ /Tenant/tcp /Tenant/App/http /Common/icmp }}
}}
"
        ),
    )
    .unwrap();
    let opened = open_archive(File::new(&path), Format::Scf);
    fs::remove_file(path).unwrap();
    let driver = ManagedArchive::from_set(&Call::new(), opened.set).unwrap();
    let observe = |kind, partition, name, projection: &serde_json::Value| {
        driver
            .observe(&id(kind, partition, name), projection)
            .unwrap()
    };
    let monitor = json!({"mode":"at_least","minimum":2,
        "monitors":["/Tenant/tcp","/Tenant/App/http","/Common/icmp"]});
    assert!(matches!(
        observe("ltm/pool", "Tenant", "web", &json!({"monitor_policy":null})),
        Projected::Present { value, .. } if value["monitor_policy"] == monitor
    ));
    assert!(matches!(
        observe("ltm/virtual", "Tenant", "checkout", &json!({"rule_paths":[]})),
        Projected::Present { value, .. } if value["rule_paths"] == json!(["/Tenant/test", "/Common/second"])
    ));
    assert!(matches!(
        observe("ltm/rule", "Common", "test", &json!({"source":""})),
        Projected::Present { value, .. } if value["source"].as_str().unwrap().contains("HTTP_REQUEST")
    ));
    for (syntax, mode) in [
        ("default", "inherit"),
        ("none", "disabled"),
        ("/Common/tcp", "all_of"),
        ("/Common/http and /Common/icmp", "all_of"),
    ] {
        assert_eq!(
            syntax.parse::<MonitorPolicy>().unwrap().projection()["mode"],
            mode
        );
    }
    let quorum = "min 2 of { /Tenant/tcp /Tenant/App/http /Common/icmp }"
        .parse::<MonitorPolicy>()
        .unwrap();
    assert_eq!(quorum.projection(), monitor);
    assert_eq!(
        quorum.tmsh_expression().unwrap(),
        "min 2 of { /Tenant/tcp /Tenant/App/http /Common/icmp }"
    );
    for syntax in [
        "min 3 of { /Common/tcp }",
        "min 1 of { /Common/tcp } junk }",
        "tcp",
    ] {
        assert!(syntax.parse::<MonitorPolicy>().is_err());
    }
}

#[test]
fn typed_ltm_preserves_unavailable_archive_fields() {
    let source = include_str!("../../../fixtures/archive-objects.scf");
    let file = std::env::temp_dir().join(format!("typed-ltm-{}.qkview", std::process::id()));
    fs::write(&file, tar_gzip(&[("config/bigip.conf", source)])).unwrap();
    let opened = open_archive(File::new(&file), Format::Qkview);
    fs::remove_file(file).unwrap();
    let archive = ManagedArchive::from_set(&Call::new(), opened.set).unwrap();
    let read = |kind, name, field: &str| {
        let id = ObjectId::new("snapshot", kind, name);
        archive.observe(&id, &json!({field: null})).unwrap()
    };
    let virtual_server = "/Tenant/App/without-rules";
    assert!(matches!(
        read("ltm/virtual", virtual_server, "destination"),
        Projected::Present { value, revision, .. }
            if value["destination"].as_str().is_some_and(|text| text.ends_with(":443"))
                && !revision.is_empty()
    ));
    assert!(matches!(
        read("ltm/virtual", virtual_server, "pool"),
        Projected::Unknown
    ));
    assert!(matches!(
        read("ltm/virtual", virtual_server, "rule_paths"),
        Projected::Unknown
    ));
    assert!(matches!(
        read("ltm/pool", "/Tenant/App/unresolved", "member_endpoints"),
        Projected::Present { value, .. }
            if value["member_endpoints"].as_array().is_some_and(|members| members.len() == 2
                && !members[0]["endpoint"].is_null() && members[1]["endpoint"].is_null())
    ));
}

#[test]
fn archive_pool_members_require_an_explicit_unambiguous_block() {
    let source = "
ltm pool /Tenant/App/empty {
    members { }
}
ltm pool /Tenant/App/omitted {
    monitor /Tenant/tcp
}
ltm pool /Tenant/App/unqualified {
    members none
}
ltm pool /Tenant/App/repeated {
    members { /Tenant/App/192.0.2.1:443 { } }
    members { }
}
ltm pool /Tenant/App/duplicate {
    members {
        /Tenant/App/192.0.2.1:443 { }
        /Tenant/App/192.0.2.1:443 { }
    }
}
";
    let archived = tar_gzip(&[("config/partitions/Tenant/bigip.conf", source)]);
    let fields = json!({"members":null,"member_endpoints":null});
    for (format, input) in [
        (Format::Scf, source.as_bytes()),
        (Format::Ucs, archived.as_slice()),
        (Format::Qkview, archived.as_slice()),
    ] {
        let driver = memory_archive(input, format);
        // `members none` states an empty list, as an empty block does.
        for name in ["App/empty", "App/unqualified"] {
            assert!(matches!(
                driver.native(&id("ltm/pool", "Tenant", name), &fields),
                Projected::Present { value, .. }
                    if value == json!({"members":[],"member_endpoints":[]})
            ));
        }
        for name in ["App/omitted", "App/repeated", "App/duplicate"] {
            assert!(
                matches!(
                    driver.native(&id("ltm/pool", "Tenant", name), &fields),
                    Projected::Unknown
                ),
                "{format:?} {name}"
            );
        }
    }
}

#[test]
fn a_dns_name_can_have_two_record_types() {
    let source = "\
gtm wideip a /Common/www.example.net {
    pools {
        /Common/ipv4 { }
    }
}
gtm wideip aaaa /Common/www.example.net {
    pools {
        /Common/ipv6 { }
    }
}
";
    let driver = memory_archive(source.as_bytes(), Format::Scf);
    let name = id("gtm/wideip/*", "Common", "www.example.net");
    for (record_type, pool) in [("A", "/Common/ipv4"), ("AAAA", "/Common/ipv6")] {
        let fields = json!({"record_type": record_type, "pools": null});
        assert!(
            matches!(driver.native(&name, &fields), Projected::Present { value, .. }
                if value == json!({"record_type": record_type, "pools": [pool]}))
        );
    }
    for fields in [json!({"pools": null}), json!({"record_type": "MX"})] {
        assert!(matches!(driver.native(&name, &fields), Projected::Unknown));
    }
}

const REPEATED: &str = "\
ltm pool /Common/blue {
    description first
    members {
        /Common/one:80 {
            address 192.0.2.1
        }
    }
}
ltm pool /Common/green {
    members { }
}
ltm pool /Common/blue {
    load-balancing-mode least-connections-member
    members {
        /Common/two:80 {
            address 192.0.2.2
        }
    }
}
";

/// `REPEATED`, with one member that has two settings: no rule of BIG-IP is
/// known for it.
fn unclear() -> String {
    REPEATED.replace("/Common/two:80", "/Common/one:80")
}

#[test]
fn two_definitions_of_one_object_are_merged_in_load_order() {
    let blue = ObjectRef::new("ltm/pool", "/Common/blue");
    let read = Read::key(blue.clone());
    let plan = ReadPlan {
        names: read.names.clone(),
        ..ReadPlan::default()
    };
    let later = "ltm pool /Common/blue {\n    description later\n}\n";
    let file = |text, path| TextFile {
        text,
        folder: "/Common",
        path: Some(path),
    };
    let base = file(REPEATED, "config/bigip_base.conf");
    let main = file(later, "config/bigip.conf");
    for (files, description) in [
        (vec![base], "first"),
        (vec![base, main], "later"),
        (vec![main, base], "first"),
    ] {
        let view = assemble("text", read_files(&files, &plan, "text"), &read).unwrap();
        let seen = view.observation(&blue).unwrap();
        assert_eq!(seen.presence, Presence::Present);
        let field = |name| seen.fields[name].value().unwrap().to_string();
        assert_eq!(field("description"), description);
        assert_eq!(field("load-balancing-mode"), "least-connections-member");
        assert_eq!(seen.parts.len(), 2);
    }
    let text = REPEATED
        .replace("/Common/one:", "/Common/192.0.2.1:")
        .replace("/Common/two:", "/Common/192.0.2.2:");
    let archive = memory_archive(text.as_bytes(), Format::Scf);
    let pool = id("ltm/pool", "Common", "blue");
    let read = archive.native(&pool, &json!({"member_endpoints": []}));
    let Projected::Present { value, .. } = read else {
        panic!("{read:?}");
    };
    assert_eq!(value["member_endpoints"].as_array().unwrap().len(), 2);
}

#[test]
fn two_definitions_without_a_known_rule_are_ambiguous() {
    let unclear = unclear();
    let blue = ObjectRef::new("ltm/pool", "/Common/blue");
    let by_kind = Read::kind("ltm pool");
    let by_key = Read::key(blue.clone());
    for read in [by_kind, by_key] {
        let plan = ReadPlan {
            kinds: kinds(&read).unwrap(),
            names: read.names.clone(),
            ..ReadPlan::default()
        };
        let batch = read_text(&unclear, "/Common", &plan, "text");
        let view = assemble("text", batch, &read).unwrap();
        let seen = view.observation(&blue).unwrap();
        assert!(
            matches!(&seen.presence, Presence::Unknown(reason)
                if reason.to_string().contains("2 times")),
            "{:?}",
            seen.presence
        );
        // The first definition stays whole, in the fields and in the parts.
        assert_eq!(
            seen.fields["description"].value(),
            Some(&Value::Text("first".into()))
        );
        let mode = seen.fields["load-balancing-mode"].value();
        assert_ne!(mode, Some(&Value::Text("least-connections-member".into())));
        assert_eq!(seen.parts.len(), 1);
        let object = view.get(&blue).unwrap();
        assert_eq!(object.parts().count(), 1);
    }
    let archive = memory_archive(unclear.as_bytes(), Format::Scf);
    let fields = json!({"members": []});
    let read = |name| archive.native(&id("ltm/pool", "Common", name), &fields);
    assert!(matches!(read("blue"), Projected::Unknown));
    assert!(matches!(read("green"), Projected::Present { .. }));
}

#[test]
fn equal_definitions_of_one_object_are_one_definition() {
    let once = "ltm pool /Common/blue {\n    description first\n}\n";
    let archive = memory_archive(once.repeat(2).as_bytes(), Format::Scf);
    let blue = ObjectRef::new("ltm/pool", "/Common/blue");
    let seen = archive.view().observation(&blue).unwrap();
    assert_eq!(seen.presence, Presence::Present);
}

#[test]
fn an_object_that_only_the_second_definition_names_can_be_in_use() {
    let source = "\
ltm pool /Common/blue { }
ltm virtual /Common/web {
    destination /Common/192.0.2.1:80
}
ltm virtual /Common/web {
    destination /Common/192.0.2.1:80
    pool /Common/blue
}
";
    let archive = memory_archive(source.as_bytes(), Format::Scf);
    let blue = ObjectRef::new("ltm/pool", "/Common/blue");
    let blue = archive.view().get(&blue).unwrap();
    assert!(blue.used_by().next().is_some());
}
