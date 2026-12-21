// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::Arc;

use bigip_adaptor::{
    codec::archive::{ArchiveCodec, ManagedArchive},
    projection::Projected,
};
use bigip_control::{Call, ObjectId, driver::archive::parse_format, transport::file::File};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: archive_topology scf|ucs|qkview path [folder]";
    let format = parse_format(&args.next().ok_or(usage)?)?;
    let path = args.next().ok_or(usage)?;
    let folder = args.next().unwrap_or_else(|| "/Tenant/App".to_owned());
    folder
        .split('/')
        .nth(1)
        .filter(|value| !value.is_empty())
        .ok_or("expected a partition-qualified folder")?;
    let codec = ArchiveCodec::new(Arc::new(File::new(path))).format(format);
    let archive = ManagedArchive::open(&Call::new(), &codec)?;
    let observe = |kind: &str, name: &str, fields: Value| {
        let id = ObjectId::new("snapshot", kind, &format!("{folder}/{name}"));
        archive.observe(&id, &fields)
    };
    let read = |kind, name: &str, fields| -> Result<Value, Box<dyn std::error::Error>> {
        match observe(kind, name, fields)? {
            Projected::Present { value, .. } => Ok(value),
            _ => Err(format!("{folder}/{name}: requested fields are unavailable").into()),
        }
    };
    let virtual_server = read(
        "ltm/virtual",
        "checkout",
        json!({"destination":null,"pool":null,"rule_paths":null}),
    )?;
    let pool = read(
        "ltm/pool",
        "backend",
        json!({"members":null,"member_endpoints":null,"monitor_policy":null}),
    )?;
    let rule = read("ltm/rule", "policy", json!({"source":null}))?;
    let monitor = read(
        "ltm/monitor/tcp",
        "check",
        json!({"type":null,"interval":null,"timeout":null}),
    )?;
    let wide_ip = read(
        "gtm/wideip/*",
        "checkout.example.test",
        json!({"pools":null,"record_type":null}),
    )?;
    let dns_pool = read(
        "gtm/pool/*",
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
    let omitted = match observe("ltm/virtual", "without-rules", json!({"rule_paths":null}))? {
        Projected::Present { .. } => "present",
        Projected::Unknown => "unknown",
        Projected::Absent => {
            return Err("unexpected observation for omitted iRule attachments".into());
        }
    };
    println!("{omitted}");
    Ok(())
}
