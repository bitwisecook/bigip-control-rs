// SPDX-License-Identifier: MIT

//! Shows the connections to one port of a device, with the counters of the two sides.

use std::{env, error::Error, process::ExitCode};

use bigip_control::{
    Call,
    profile::Counter,
    stats::rest::{ConnectionQuery, RestSamples},
};

mod support;

// A counter that is not there is not a zero, so show a dash.
fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    // Connect to the device, and read its connections to this port one time.
    let listener_port = env::args()
        .nth(1)
        .ok_or("supply the listener port")?
        .parse()?;
    let call = Call::new();
    let session = RestSamples::connect(&call, support::rest_from_env()?)?;
    let sample = session.connections(&call, ConnectionQuery { listener_port })?;
    // The sample names the device that gave it.
    println!(
        "{} {} {}",
        sample.device.member, sample.device.version, sample.device.build
    );
    // The device can have more connections than it shows. Then the sample has a warning.
    if let Some(warning) = sample.table.warning {
        println!("{warning}");
    }
    // Show the client, the address of the virtual server and the pool member.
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
