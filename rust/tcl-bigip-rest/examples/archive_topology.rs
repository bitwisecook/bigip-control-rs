// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde_json::{Value, json};
use tcl_bigip_rest::{
    lifecycle::{Kind, ObjectId, Observation},
    managed::{ArchiveFormat, ReadConnection, ReadSession},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: archive_topology scf|ucs|qkview path [folder]";
    let format = match args.next().as_deref() {
        Some("scf") => ArchiveFormat::Scf,
        Some("ucs") => ArchiveFormat::Ucs,
        Some("qkview") => ArchiveFormat::Qkview,
        _ => return Err(usage.into()),
    };
    let path = args.next().ok_or(usage)?.into();
    let folder = args.next().unwrap_or_else(|| "/Tenant/App".to_owned());
    let partition = folder
        .split('/')
        .nth(1)
        .filter(|value| !value.is_empty())
        .ok_or("expected a partition-qualified folder")?;
    let session = ReadSession::open(ReadConnection::Archive {
        path,
        format,
        passphrase: None,
    })?;
    let observe = |kind, name: &str, fields: Value| {
        let id = ObjectId {
            authority: "snapshot".into(),
            partition: partition.into(),
            kind,
            name: format!("{folder}/{name}"),
        };
        session.observe(None, &id, &fields)
    };
    let read = |kind, name: &str, fields| -> Result<Value, Box<dyn std::error::Error>> {
        match observe(kind, name, fields)? {
            Observation::Present { value, .. } => Ok(value),
            _ => Err(format!("{folder}/{name}: requested fields are unavailable").into()),
        }
    };
    let virtual_server = read(
        Kind::Virtual,
        "checkout",
        json!({"destination":null,"pool":null,"rule_paths":null}),
    )?;
    let pool = read(
        Kind::Pool,
        "backend",
        json!({"members":null,"member_endpoints":null,"monitor_policy":null}),
    )?;
    let rule = read(Kind::Rule, "policy", json!({"source":null}))?;
    let monitor = read(
        Kind::Monitor,
        "check",
        json!({"type":null,"interval":null,"timeout":null}),
    )?;
    let wide_ip = read(
        Kind::WideIp,
        "checkout.example.test",
        json!({"pools":null,"record_type":null}),
    )?;
    let dns_pool = read(
        Kind::DnsPool,
        "dns",
        json!({"record_type":null,"members":null}),
    )?;

    for field in [
        &virtual_server["destination"],
        &virtual_server["pool"],
        &virtual_server["rule_paths"][0],
        &rule["source"],
        &pool["members"][0],
        &pool["member_endpoints"][0]["name"],
        &pool["member_endpoints"][0]["endpoint"],
        &pool["monitor_policy"]["mode"],
        &monitor["type"],
        &monitor["interval"],
        &monitor["timeout"],
        &wide_ip["pools"][0],
        &wide_ip["record_type"],
        &dns_pool["record_type"],
        &dns_pool["members"][0],
    ] {
        match field {
            Value::String(value) => println!("{value}"),
            Value::Number(value) => println!("{value}"),
            _ => return Err("snapshot projection has an unexpected value".into()),
        }
    }
    let omitted = match observe(Kind::Virtual, "without-rules", json!({"rule_paths":null}))? {
        Observation::Present { .. } => "present",
        Observation::Unknown => "unknown",
        _ => return Err("unexpected observation for omitted iRule attachments".into()),
    };
    println!("{omitted}");
    Ok(())
}
