// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use tcl_bigip_rest::managed::{
    MonitorPolicy, ObjectPath, ReadConnection, ReadSession, ltm::LtmRead,
};

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let path = args.next().ok_or("supply the qualified pool path")?;
    let with_monitor = match args.next().as_deref() {
        None => false,
        Some("--with-monitor") if args.next().is_none() => true,
        _ => return Err("usage: pool_members QUALIFIED_POOL [--with-monitor]".into()),
    };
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
    let ltm = session.ltm("site");
    let (members, configuration) = if with_monitor {
        let LtmRead::Present { value, revision } = ltm.pool_configuration(&path)? else {
            return Err("pool configuration could not be established".into());
        };
        (value.members, Some((revision, value.monitor_policy)))
    } else {
        let LtmRead::Present { value, .. } = ltm.pool_members(&path)? else {
            return Err("pool membership could not be established".into());
        };
        (value, None)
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
    if let Some((revision, policy)) = configuration {
        let (label, paths) = match policy {
            MonitorPolicy::Inherit => ("inherit".into(), Vec::new()),
            MonitorPolicy::Disabled => ("disabled".into(), Vec::new()),
            MonitorPolicy::AllOf(paths) => ("all_of".into(), paths),
            MonitorPolicy::AtLeast { minimum, monitors } => {
                (format!("at_least:{minimum}"), monitors)
            }
        };
        println!("policy {label}");
        println!("revision {revision}");
        for path in paths {
            println!("monitor {path}");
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
