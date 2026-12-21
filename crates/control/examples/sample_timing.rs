// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use bigip_control::{Call, profile::Counter, stats::rest::RestSamples};

mod support;

fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    let rule = env::args().nth(1).ok_or("supply the rule path")?;
    let call = Call::new();
    let session = RestSamples::connect(&call, support::rest_from_env()?)?;
    let sample = session.rule_timing(&call, &rule.parse()?)?;
    println!(
        "{} {} {}",
        sample.device.member, sample.device.version, sample.device.build
    );
    println!("{}", sample.timing.warning.as_deref().unwrap_or("-"));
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
