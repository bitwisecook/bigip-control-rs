// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use bigip_control::{
    Call,
    profile::Counter,
    stats::rest::{ConnectionQuery, RestSamples},
};

mod support;

fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    let listener_port = env::args()
        .nth(1)
        .ok_or("supply the listener port")?
        .parse()?;
    let call = Call::new();
    let session = RestSamples::connect(&call, support::rest_from_env()?)?;
    let sample = session.connections(&call, ConnectionQuery { listener_port })?;
    println!(
        "{} {} {}",
        sample.device.member, sample.device.version, sample.device.build
    );
    if let Some(warning) = sample.table.warning {
        println!("{warning}");
    }
    for row in sample.table.connections {
        println!(
            "{} {} {} {}",
            row.client.address.addr,
            row.client
                .address
                .route_domain
                .map_or_else(|| "-".into(), |domain| domain.to_string()),
            row.listener.address.addr,
            sample.table.query.listener_port
        );
        if let Some(origin) = row.origin {
            println!("{} {}", origin.address.addr, origin.port.is_some());
        }
        println!(
            "{} {} {}",
            display(row.client_leg.bytes_received),
            display(row.origin_leg.bytes_sent),
            display(row.origin_leg.packets_received)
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
