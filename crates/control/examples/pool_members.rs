// SPDX-License-Identifier: MIT

use std::{env, error::Error, process::ExitCode};

use bigip_control::{
    lifecycle::{ObjectId, Observation},
    managed::{Destination, ObjectPath, ReadSession, RestConnection},
};
use serde::Deserialize;
use serde_json::json;

/// A pool member as the view reader gives it.
#[derive(Deserialize)]
struct Member {
    name: String,
    endpoint: Option<String>,
}

/// A monitor policy as the view reader gives it.
#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum Policy {
    Inherit,
    Disabled,
    AllOf {
        monitors: Vec<String>,
    },
    AtLeast {
        minimum: usize,
        monitors: Vec<String>,
    },
}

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
    let session = ReadSession::open(RestConnection {
        port,
        verify_tls,
        ..RestConnection::new(
            host,
            env::var("BIGIP_USERNAME")?,
            env::var("BIGIP_PASSWORD")?,
        )
    })?;
    let id = ObjectId::new("site", "ltm/pool", &path.to_string());
    let fields = if with_monitor {
        json!({"member_endpoints": null, "monitor_policy": null})
    } else {
        json!({"member_endpoints": null})
    };
    let Observation::Present {
        mut value,
        revision,
        ..
    } = session.observe(None, &id, &fields)?
    else {
        return Err(if with_monitor {
            "pool configuration could not be established".into()
        } else {
            "pool membership could not be established".into()
        });
    };
    let members: Vec<Member> = serde_json::from_value(value["member_endpoints"].take())?;
    for member in members {
        if let Some(endpoint) = member.endpoint {
            let endpoint = Destination::parse(&endpoint)?;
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
    if with_monitor {
        let policy: Policy = serde_json::from_value(value["monitor_policy"].take())?;
        let (label, names) = match policy {
            Policy::Inherit => ("inherit".into(), Vec::new()),
            Policy::Disabled => ("disabled".into(), Vec::new()),
            Policy::AllOf { monitors } => ("all_of".into(), monitors),
            Policy::AtLeast { minimum, monitors } => (format!("at_least:{minimum}"), monitors),
        };
        println!("policy {label}");
        println!("revision {revision}");
        for name in names {
            println!("monitor {}", path.qualify_reference(&name)?);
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
