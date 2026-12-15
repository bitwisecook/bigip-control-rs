// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use tcl_bigip_rest::{
    managed::{ReadConnection, ReadSession},
    profile::Counter,
};

fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    let rule = env::args().nth(1).ok_or("supply the rule path")?;
    let host = env::var("BIGIP_HOST")?;
    let verify_tls =
        host != "127.0.0.1" || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1");
    let port = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?;
    let session = ReadSession::open(ReadConnection::Rest {
        host,
        username: env::var("BIGIP_USERNAME")?,
        password: env::var("BIGIP_PASSWORD")?,
        port,
        verify_tls,
        timeout_seconds: 30.0,
        tmsh: false,
    })?;
    let sample = session.profile_timing(&rule)?;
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
        eprintln!("{error}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
