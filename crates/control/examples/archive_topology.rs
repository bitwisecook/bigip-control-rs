// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads a virtual server with its pool, monitors and iRules from an archive.

use std::error::Error;

use bigip_adaptor::projection::{MonitorPolicy, pool_monitor};
use bigip_control::{
    Call, Read,
    blocking::{Adaptor, Driver, Providers},
    driver::archive::{ArchiveDriver, parse_format},
    transport::Connection,
};
use bigip_object::{FieldState, ObjectRef, Observation, Value, View};

fn find<'v>(view: &'v View, kind: &str, name: &str) -> Result<&'v Observation, Box<dyn Error>> {
    let key = ObjectRef::new(kind, name);
    let found = view.observation(&key);
    Ok(found.ok_or_else(|| format!("{key} was not read"))?)
}

/// The text of a field. The view keeps the code of an iRule as the archive
/// wrote it.
fn text(object: &Observation, field: &str) -> Result<String, Box<dyn Error>> {
    match object.field(field) {
        FieldState::Known { value, .. } => Ok(value.to_string()),
        FieldState::Opaque(text) => Ok(text.into()),
        _ => Err(format!("{} has no {field}", object.key).into()),
    }
}

fn name(object: &Observation) -> &str {
    object.key.name.as_deref().unwrap_or_default()
}

/// Shows the mode of a wide IP or a DNS pool, and the names of its entries.
fn answers(object: &Observation, mode: &str) -> Result<(), Box<dyn Error>> {
    print!("{} {}", object.key.kind.path(), text(object, mode)?);
    for part in object.parts.values() {
        print!(" {}", name(part));
    }
    println!();
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: archive_topology scf|ucs|qkview PATH [FOLDER]";
    let format = parse_format(&args.next().ok_or(usage)?)?;
    let path = args.next().ok_or(usage)?;
    let folder = args.next().unwrap_or_else(|| "/Tenant/App".to_owned());
    // The archive takes the place of a device. The user gives its format.
    let driver = ArchiveDriver::new(Connection::file(path));
    let driver = Driver::archive(&driver, Some(format), None);
    let adaptor = Adaptor::open([("archive", driver)], Providers::in_memory())?;
    let device = adaptor.device("archive")?;
    let call = Call::new();

    // One load reads the virtual servers, and follows their links to the pools, the monitors and
    // the iRules.
    let read = Read::kind("ltm/virtual")
        .follow("default-pool.monitor")
        .follow("rules");
    let view = device.load(&call, read)?;
    // Show the virtual server, its pool and the code of its iRules.
    let server = find(&view, "ltm/virtual", &format!("{folder}/checkout"))?;
    println!("{}", text(server, "destination")?);
    let pool = find(&view, "ltm/pool", &text(server, "default-pool")?)?;
    println!("{}", name(pool));
    if let Some(Value::List(rules)) = server.field("rules").value() {
        for rule in rules {
            let rule = find(&view, "ltm/rule", &rule.to_string())?;
            println!("{}", name(rule));
            println!("{}", text(rule, "code")?);
        }
    }
    // Show each member with its node, and then the monitor rule of the pool.
    for member in pool.parts.values() {
        println!("{} {}", name(member), text(member, "node")?);
    }
    let policy = pool_monitor(&view, name(pool)).ok_or("the monitor policy was not read")?;
    let (mode, monitors) = match policy {
        MonitorPolicy::Inherit => ("inherit", Vec::new()),
        MonitorPolicy::Disabled => ("disabled", Vec::new()),
        MonitorPolicy::AllOf(monitors) => ("all_of", monitors),
        MonitorPolicy::AtLeast { monitors, .. } => ("at_least", monitors),
    };
    println!("{mode}");
    // A monitor name does not tell its kind.
    for monitor in view.observations().values() {
        let kind = monitor.key.kind.path();
        if let Some(kind) = kind.strip_prefix("ltm/monitor/")
            && monitors
                .iter()
                .any(|used| used.to_string() == name(monitor))
        {
            println!(
                "{kind} {} {}",
                text(monitor, "interval")?,
                text(monitor, "timeout")?
            );
        }
    }

    // DNS objects need a load of their own. Show the wide IP and the DNS pools.
    let wide_ip = format!("{folder}/checkout.example.test");
    let key = ObjectRef::new("gtm/wideip/a", &wide_ip);
    let dns = device.load(&call, Read::key(key))?;
    answers(find(&dns, "gtm/wideip/a", &wide_ip)?, "pool-lb-mode")?;
    let dns = device.load(&call, Read::kind("gtm/pool/a"))?;
    for object in dns.observations().values() {
        if object.key.kind.path() == "gtm/pool/a" {
            answers(object, "load-balancing-mode")?;
        }
    }

    // A QKView can leave data out. Then the field is unread.
    let omitted = find(&view, "ltm/virtual", &format!("{folder}/without-rules"))?;
    println!(
        "{}",
        match omitted.field("rules") {
            FieldState::Unset => "no rules",
            _ => "rules are unread",
        }
    );
    Ok(())
}
