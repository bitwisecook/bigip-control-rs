// SPDX-License-Identifier: MIT

//! Shows how long each event of an iRule takes. It reads the statistics from a file.

use std::{env, error::Error, fs, process::ExitCode};

use bigip_control::profile::{Counter, parse_rule_timing};

// A counter that is not there is not a zero, so show a dash.
fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    // Read the file, and find the iRule in it.
    let rule = env::args().nth(1).ok_or("supply the rule path")?;
    let path = env::args_os().nth(2).ok_or("supply the stats file")?;
    let timing = parse_rule_timing(&rule, &fs::read_to_string(path)?)?;
    // Show the event, how many times it ran, its shortest time in cycles, and how many times it
    // stopped.
    for row in timing.events {
        println!(
            "{} {} {} {}",
            row.event,
            display(row.executions),
            display(row.min_cycles),
            display(row.aborts),
        );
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
