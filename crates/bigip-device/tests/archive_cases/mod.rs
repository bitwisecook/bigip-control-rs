// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fs;

use bigip_archive::open::{Limits, Options, Scope, open};
use bigip_archive_input::PassphraseOptions;
use bigip_device::archive::{ArchiveDriver, Format};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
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

fn id(kind: Kind, partition: &str, name: &str) -> ObjectId {
    ObjectId {
        authority: "east".into(),
        partition: partition.into(),
        kind,
        name: format!("/{partition}/{name}"),
    }
}

fn check_archive(format: Format, bytes: &[u8], partition: &str) {
    let file =
        std::env::temp_dir().join(format!("tcl-lsp-archive-{format:?}-{}", std::process::id()));
    fs::write(&file, bytes).unwrap();
    let driver = ArchiveDriver::open(&file, format, &PassphraseOptions::default());
    fs::remove_file(&file).unwrap();
    let driver = driver.unwrap();
    let memory = ArchiveDriver::from_bytes(bytes, format).unwrap();
    assert_eq!(memory.provenance().sha256, driver.provenance().sha256);
    assert_eq!(
        memory.inventory().collect::<Vec<_>>(),
        driver.inventory().collect::<Vec<_>>()
    );
    let rule = id(Kind::Rule, partition, "test");
    let reading = driver.observe(&rule, &json!({"apiAnonymous": ""}));
    assert!(
        matches!(&reading, Observation::Present { value, restorable: false, owner: None, .. }
        if value["apiAnonymous"].as_str().unwrap().contains("HTTP_REQUEST"))
    );
    assert_eq!(memory.observe(&rule, &json!({"apiAnonymous": ""})), reading);
    assert!(
        driver
            .inventory()
            .any(|(kind, path)| kind == rule.kind && path == rule.name)
    );
    assert_eq!(
        driver.observe(&rule, &json!({"unrecorded": true})),
        Observation::Unknown
    );
    assert_eq!(
        driver.observe(
            &id(Kind::Rule, partition, "missing"),
            &json!({"apiAnonymous": ""})
        ),
        Observation::Unknown
    );
    let virtual_server = id(Kind::Virtual, "Tenant", "checkout");
    assert!(
        matches!(driver.observe(&virtual_server, &json!({"rules": []})),
        Observation::Present { value, .. } if value["rules"] == json!(["/Tenant/test", "/Common/second"]))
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
    use bigip_device::managed::{MonitorPolicy, ReadDriver};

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
    let driver = ArchiveDriver::open(&path, Format::Scf, &PassphraseOptions::default());
    fs::remove_file(path).unwrap();
    let driver = driver.unwrap();
    let observe = |kind, partition, name, projection: &serde_json::Value| {
        ReadDriver::observe(&driver, "east", &id(kind, partition, name), projection).unwrap()
    };
    let monitor = json!({"mode":"at_least","minimum":2,
        "monitors":["/Tenant/tcp","/Tenant/App/http","/Common/icmp"]});
    assert!(matches!(
        observe(Kind::Pool, "Tenant", "web", &json!({"monitor_policy":null})),
        Observation::Present { value, .. } if value["monitor_policy"] == monitor
    ));
    assert!(matches!(
        observe(Kind::Virtual, "Tenant", "checkout", &json!({"rule_paths":[]})),
        Observation::Present { value, .. } if value["rule_paths"] == json!(["/Tenant/test", "/Common/second"])
    ));
    assert!(matches!(
        observe(Kind::Rule, "Common", "test", &json!({"source":""})),
        Observation::Present { value, .. } if value["source"].as_str().unwrap().contains("HTTP_REQUEST")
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
    use bigip_device::managed::{ArchiveFile, ObjectPath, ReadSession, ltm::LtmRead};

    let source = include_str!("../../../../fixtures/archive-objects.scf");
    let file = std::env::temp_dir().join(format!("typed-ltm-{}.qkview", std::process::id()));
    fs::write(&file, tar_gzip(&[("config/bigip.conf", source)])).unwrap();
    let session = ReadSession::open(ArchiveFile {
        path: file.clone(),
        format: Format::Qkview,
        passphrase: None,
    });
    fs::remove_file(file).unwrap();
    let session = session.unwrap();
    let ltm = session.ltm("snapshot");
    let virtual_server = ObjectPath::parse_qualified("/Tenant/App/without-rules").unwrap();
    assert!(matches!(
        ltm.virtual_destination(&virtual_server).unwrap(),
        LtmRead::Present { value, revision } if value.port.port == 443 && !revision.is_empty()
    ));
    assert!(matches!(
        ltm.virtual_pool(&virtual_server).unwrap(),
        LtmRead::Present { value: None, .. }
    ));
    assert_eq!(
        ltm.virtual_rules(&virtual_server).unwrap(),
        LtmRead::Unknown
    );
    let pool = ObjectPath::parse_qualified("/Tenant/App/unresolved").unwrap();
    assert!(matches!(
        ltm.pool_members(&pool).unwrap(),
        LtmRead::Present { value, .. }
            if value.len() == 2 && value[0].endpoint.is_some() && value[1].endpoint.is_none()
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
        let driver = ArchiveDriver::from_bytes(input, format).unwrap();
        assert!(matches!(
            driver.observe(&id(Kind::Pool, "Tenant", "App/empty"), &fields),
            Observation::Present { value, owner: None, restorable: false, .. }
                if value == json!({"members":[],"member_endpoints":[]})
        ));
        for name in [
            "App/omitted",
            "App/unqualified",
            "App/repeated",
            "App/duplicate",
        ] {
            assert_eq!(
                driver.observe(&id(Kind::Pool, "Tenant", name), &fields),
                Observation::Unknown,
                "{format:?} {name}"
            );
        }
    }
}

#[test]
fn a_whole_archive_proves_what_is_missing() {
    use bigip_device::{
        load::{Load, load},
        managed::ArchiveFile,
    };
    use bigip_model::object::{Kind, ObjectRef, Reason};

    let base = "net vlan /Common/external { }\n";
    let common = "ltm pool /Common/spare { }\nltm pool /Common/used { }\n";
    let tenant =
        "ltm virtual /Tenant/web {\n    pool /Tenant/gone\n    vlans { /Common/external }\n}\n";
    let script = "cli script /Common/drain {\nproc script::run {} { tmsh::modify ltm pool /Common/used }\n}\n";
    let bytes = tar_gzip(&[
        ("config/bigip_base.conf", base),
        ("config/bigip.conf", common),
        ("config/partitions/Tenant/bigip.conf", tenant),
        ("config/bigip_script.conf", script),
    ]);
    let file = std::env::temp_dir().join(format!("whole-archive-{}", std::process::id()));
    fs::write(&file, bytes).unwrap();
    let request = Load {
        authority: "east".into(),
        kind: Kind::new("ltm virtual"),
        follow: vec![],
        whole: false,
    };
    let open = |format| {
        let source = ArchiveFile {
            path: file.clone(),
            format,
            passphrase: None,
        };
        load(source, &request).unwrap()
    };
    let view = open(Format::Ucs);
    let get = |kind: &str, name: &str| view.get(&ObjectRef::new(kind, name)).unwrap();
    let server = get("ltm virtual", "/Tenant/web");
    assert_eq!(
        server.targets("vlans").unwrap(),
        [get("net vlan", "/Common/external")]
    );
    assert_eq!(
        server.link("default-pool").unwrap_err().reason,
        Reason::NotFound
    );
    // Only the script file names this pool, so this fails if the loader ignores
    // that file.
    assert_eq!(get("ltm pool", "/Common/used").used_by().count(), 1);
    let mut draft = view.draft();
    draft.delete(get("ltm pool", "/Common/spare")).unwrap();
    assert_eq!(draft.check(), Ok(()));
    draft.delete(get("ltm pool", "/Common/used")).unwrap();
    assert!(draft.check().is_err());
    // A QKView can be incomplete, so it does not prove that an object is
    // missing.
    let view = open(Format::Qkview);
    fs::remove_file(&file).unwrap();
    let server = view
        .get(&ObjectRef::new("ltm virtual", "/Tenant/web"))
        .unwrap();
    assert_eq!(
        server.link("default-pool").unwrap_err().reason,
        Reason::NotLoaded
    );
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
    let driver = ArchiveDriver::from_bytes(source.as_bytes(), Format::Scf).unwrap();
    let name = id(Kind::WideIp, "Common", "www.example.net");
    for (record_type, pool) in [("A", "/Common/ipv4"), ("AAAA", "/Common/ipv6")] {
        let fields = json!({"record_type": record_type, "pools": null});
        assert!(
            matches!(driver.observe(&name, &fields), Observation::Present { value, .. }
                if value == json!({"record_type": record_type, "pools": [pool]}))
        );
    }
    for fields in [json!({"pools": null}), json!({"record_type": "MX"})] {
        assert_eq!(driver.observe(&name, &fields), Observation::Unknown);
    }
}
