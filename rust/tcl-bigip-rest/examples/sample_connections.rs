// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use tcl_bigip_rest::{
    managed::{ConnectionQuery, ReadConnection, ReadSession},
    profile::Counter,
};

fn display(counter: Option<Counter>) -> String {
    counter.map_or_else(|| "-".into(), |value| value.0.to_string())
}

fn run() -> Result<(), Box<dyn Error>> {
    let listener_port = env::args()
        .nth(1)
        .ok_or("supply the listener port")?
        .parse()?;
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
    let sample = session.connection_sample(ConnectionQuery { listener_port })?;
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
        eprintln!("{error}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
