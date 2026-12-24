// SPDX-License-Identifier: MIT

use std::{env, error::Error};

use bigip_object::{ObjectRef, Value};

#[path = "support/https.rs"]
mod https;

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args()
        .nth(1)
        .ok_or("supply the qualified TCP monitor path")?;
    let key = ObjectRef::new("ltm/monitor/tcp", &path);
    let view = https::load(&key)?;
    let monitor = view.get(&key).ok_or("the monitor was not read")?;
    let seconds = |field| match monitor.value(field) {
        Some(Value::Integer(seconds)) => Ok(*seconds),
        _ => Err(format!("{path} has no {field}")),
    };
    let revision = view.observation(&key).and_then(|m| m.provenance.revision);
    let revision = revision.ok_or("the monitor has no generation")?;
    println!(
        "{} {} {revision}",
        seconds("interval")?,
        seconds("timeout")?
    );
    Ok(())
}
