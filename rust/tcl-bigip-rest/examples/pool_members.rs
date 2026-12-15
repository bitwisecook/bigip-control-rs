// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use tcl_bigip_rest::managed::{ObjectPath, ReadConnection, ReadSession, ltm::LtmRead};

fn run() -> Result<(), Box<dyn Error>> {
    let path = env::args().nth(1).ok_or("supply the qualified pool path")?;
    let path = ObjectPath::parse_qualified(&path)?;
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
    let LtmRead::Present { value: members, .. } = session.ltm("site").pool_members(&path)? else {
        return Err("pool membership could not be established".into());
    };
    for member in members {
        if let Some(endpoint) = member.endpoint {
            let domain = endpoint
                .route_domain
                .map_or_else(|| "-".into(), |domain| domain.id.to_string());
            let port = if endpoint.port.spelling.is_empty() {
                "-".into()
            } else {
                endpoint.port.port.to_string()
            };
            println!("{} {} {domain} {port}", member.name, endpoint.address);
        } else {
            println!("{} -", member.name);
        }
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
