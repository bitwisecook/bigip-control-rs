// SPDX-License-Identifier: MIT

//! Shows how long each event of an iRule takes. It reads the statistics from a device.

use std::{env, error::Error, process::ExitCode};

use bigip_control::{Call, profile::Counter, stats::rest::RestSamples};

mod support;

// A counter that is not there is not a zero, so show a dash.
fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    // Connect to the device, and read the statistics one time.
    let rule = env::args().nth(1).ok_or("supply the rule path")?;
    let call = Call::new();
    let session = RestSamples::connect(&call, support::rest_from_env()?)?;
    let sample = session.rule_timing(&call, &rule.parse()?)?;
    // The sample names the device that gave it, and it can have a warning.
    println!(
        "{} {} {}",
        sample.device.member, sample.device.version, sample.device.build
    );
    println!("{}", sample.timing.warning.as_deref().unwrap_or("-"));
    // Show the event, how many times it ran, its shortest time in cycles, and how many times it
    // stopped.
    for row in sample.timing.events {
        println!(
            "{} {} {} {}",
            row.event,
            display(row.executions),
            display(row.min_cycles),
            display(row.aborts)
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        support::report_sample_error(error.as_ref());
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
