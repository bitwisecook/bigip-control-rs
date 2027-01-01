// SPDX-License-Identifier: MIT

//! Shows the members of a pool with their addresses, and the monitors of the pool if the user
//! asks for them.

use std::{env, error::Error, process::ExitCode};

use bigip_adaptor::projection::MonitorPolicy;
use bigip_object::{Address, FieldState, ObjectRef, Observation, Value};

#[path = "support/https.rs"]
mod https;

/// The address of a member. The node has it in its name if the device does not
/// give the address.
fn address(member: &Observation) -> Option<Address> {
    if let Some(Value::Address(address)) = member.field("address").value() {
        return Some(*address);
    }
    let node = member.field("node").value()?.to_string();
    node.rsplit('/').next()?.parse().ok()
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let path = args.next().ok_or("supply the qualified pool path")?;
    let with_monitor = match args.next().as_deref() {
        None => false,
        Some("--with-monitor") if args.next().is_none() => true,
        _ => return Err("usage: pool_members QUALIFIED_POOL [--with-monitor]".into()),
    };
    // One load reads the pool with its members.
    let key = ObjectRef::new("ltm/pool", &path);
    let view = https::load(&key)?;
    let pool = view.observation(&key).ok_or("the pool was not read")?;
    // A list that the device did not give is an error. It is not an empty list.
    if !matches!(pool.field("members"), FieldState::Known { .. }) {
        return Err(format!("the member list of {path} is not known").into());
    }
    // Show the name, the address, the route domain and the port of each member.
    for member in pool.parts.values() {
        let name = member.key.name.as_deref().unwrap_or_default();
        let Some(address) = address(member) else {
            println!("{name} -");
            continue;
        };
        let domain = address.route_domain;
        let domain = domain.map_or_else(|| "-".into(), |id| id.to_string());
        let port = name.rsplit([':', '.']).next().unwrap_or_default();
        println!("{name} {} {domain} {port}", address.ip);
    }
    // The monitor rule tells which monitors must pass, and how many of them.
    if with_monitor {
        let expression = pool.field("monitor").value().map(ToString::to_string);
        let policy: MonitorPolicy = expression.as_deref().unwrap_or("default").parse()?;
        let (label, monitors) = match policy {
            MonitorPolicy::Inherit => ("inherit".into(), Vec::new()),
            MonitorPolicy::Disabled => ("disabled".into(), Vec::new()),
            MonitorPolicy::AllOf(monitors) => ("all_of".into(), monitors),
            MonitorPolicy::AtLeast { minimum, monitors } => {
                (format!("at_least:{minimum}"), monitors)
            }
        };
        println!("policy {label}");
        let revision = pool.provenance.revision;
        println!("revision {}", revision.ok_or("the pool has no generation")?);
        for monitor in monitors {
            println!("monitor {monitor}");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
