// SPDX-License-Identifier: MIT

//! Shows the interval and the timeout of a TCP monitor, and the revision of the monitor.

use std::{env, error::Error};

use bigip_object::{ObjectRef, Value};

#[path = "support/https.rs"]
mod https;

fn main() -> Result<(), Box<dyn Error>> {
    // Load one monitor from the device that the environment names.
    let path = env::args()
        .nth(1)
        .ok_or("supply the qualified TCP monitor path")?;
    let key = ObjectRef::new("ltm/monitor/tcp", &path);
    let view = https::load(&key)?;
    let monitor = view.get(&key).ok_or("the monitor was not read")?;
    // The value has a type. A monitor without a number here is an error.
    let seconds = |field| match monitor.value(field) {
        Some(Value::Integer(seconds)) => Ok(*seconds),
        _ => Err(format!("{path} has no {field}")),
    };
    // The revision changes each time that somebody changes the monitor.
    let revision = view.observation(&key).and_then(|m| m.provenance.revision);
    let revision = revision.ok_or("the monitor has no generation")?;
    println!(
        "{} {} {revision}",
        seconds("interval")?,
        seconds("timeout")?
    );
    Ok(())
}
