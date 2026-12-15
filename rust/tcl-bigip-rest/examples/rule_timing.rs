// SPDX-License-Identifier: MIT

use std::{env, error::Error, fs, process::ExitCode};

use tcl_bigip_rest::profile::{Counter, parse_rule_timing};

fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    let rule = env::args().nth(1).ok_or("supply the rule path")?;
    let path = env::args_os().nth(2).ok_or("supply the stats file")?;
    let timing = parse_rule_timing(&rule, &fs::read_to_string(path)?)?;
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
