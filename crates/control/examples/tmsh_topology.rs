// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads a virtual server with its pool, members, monitors and iRules through tmsh, and prints
//! them as JSON.

use std::env;

use bigip_adaptor::{codec::tmsh::managed_read, projection::Projected};
use bigip_conf_tree::value::{Destination, ObjectPath};
use bigip_control::{
    Call, ObjectId,
    driver::rest::{Credentials, RestDriver, Session},
    transport::{
        TmshReadCarrier,
        https::{CaCertificates, Https, Options},
        shell_over_rest::ShellOverRest,
    },
};
use serde_json::{Map, Value, json};

/// The fields of one object, in one observation.
fn read(
    session: &impl TmshReadCarrier,
    authority: &str,
    kind: &str,
    path: &ObjectPath,
    fields: &[&str],
) -> Result<Map<String, Value>, Box<dyn std::error::Error>> {
    let id = ObjectId::new(authority, kind, &path.to_string());
    let projection = fields.iter().map(|field| (field.to_string(), Value::Null));
    let property = fields.join(", ");
    match managed_read(
        &Call::new(),
        session,
        &id,
        &Value::Object(projection.collect()),
    )? {
        Projected::Present {
            value: Value::Object(value),
            ..
        } => Ok(value),
        Projected::Absent => Err(format!("{kind} {path} {property}: object absent").into()),
        _ => Err(format!("{kind} {path} {property}: value unavailable").into()),
    }
}

/// The full paths of names that an object gives.
fn linked(
    owner: &ObjectPath,
    names: &Value,
) -> Result<Vec<ObjectPath>, Box<dyn std::error::Error>> {
    let names = names.as_array().ok_or("expected a list of names")?;
    names
        .iter()
        .map(|name| {
            let name = name.as_str().ok_or("expected a name")?;
            Ok(owner.qualify_reference(name)?)
        })
        .collect()
}

/// The members and monitors of a pool.
fn pool_topology(
    session: &impl TmshReadCarrier,
    host: &str,
    pool: &ObjectPath,
) -> Result<Value, Box<dyn std::error::Error>> {
    let pool_fields = ["member_endpoints", "monitor_policy"];
    let configuration = read(session, host, "ltm/pool", pool, &pool_fields)?;
    let members = configuration["member_endpoints"]
        .as_array()
        .ok_or("expected pool members")?
        .iter()
        .map(|member| {
            let endpoint = member["endpoint"]
                .as_str()
                .map(Destination::parse)
                .transpose()?;
            let address = endpoint
                .as_ref()
                .map(|endpoint| endpoint.address.to_string());
            let port = endpoint
                .filter(|endpoint| !endpoint.port.spelling.is_empty())
                .map(|endpoint| endpoint.port.port);
            Ok(json!({"name": member["name"], "address": address, "port": port}))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let policy = &configuration["monitor_policy"];
    let mode = policy["mode"].as_str().ok_or("expected a monitor mode")?;
    let paths = match mode {
        "inherit" | "disabled" => Vec::new(),
        _ => linked(pool, &policy["monitors"])?,
    };
    let mut monitors = Vec::new();
    for path in paths {
        let fields = ["type", "interval", "timeout"];
        let monitor = read(session, host, "ltm/monitor/tcp", &path, &fields)?;
        monitors.push(json!({
            "path": path.to_string(), "type": monitor["type"],
            "interval": monitor["interval"], "timeout": monitor["timeout"],
        }));
    }
    Ok(json!({
        "path": pool.to_string(), "members": members, "monitorMode": mode, "monitors": monitors,
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The environment names the device and the way to it: SSH or iControl REST.
    let host = env::var("BIGIP_HOST")?;
    let username = env::var("BIGIP_USERNAME")?;
    let password = env::var("BIGIP_PASSWORD")?;
    let topology = match env::var("BIGIP_TMSH_TRANSPORT").as_deref().unwrap_or("ssh") {
        #[cfg(feature = "ssh")]
        "ssh" => topology(
            &bigip_control::transport::ssh::SshConnection {
                host: host.clone(),
                username,
                password,
                // The key of the device must be in this file.
                known_hosts: env::var_os("BIGIP_KNOWN_HOSTS")
                    .ok_or("set BIGIP_KNOWN_HOSTS")?
                    .into(),
                port: env::var("BIGIP_SSH_PORT").map_or(Ok(22), |value| value.parse())?,
            },
            &host,
        )?,
        #[cfg(not(feature = "ssh"))]
        "ssh" => return Err("enable the ssh feature or set BIGIP_TMSH_TRANSPORT=rest".into()),
        "rest" => {
            let port: u16 = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?;
            let endpoint = if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]:{port}")
            } else {
                format!("{host}:{port}")
            };
            // The certificate authority of your company or lab, if it is not a public one.
            let ca_file = env::var_os("BIGIP_CA_FILE").map(std::path::PathBuf::from);
            let options = Options {
                verify_tls: host != "127.0.0.1"
                    || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1"),
                ca: CaCertificates::from_options(ca_file.as_deref(), None)?,
                timeout: Some(std::time::Duration::from_secs(30)),
                ..Options::default()
            };
            let wire = Session::new(
                Https::new(&endpoint, &options)?,
                Credentials::Basic {
                    user: username,
                    password,
                },
            );
            let carrier = ShellOverRest::new(RestDriver::new(wire));
            let call = Call::new();
            // Make sure that the same device answers at the start and at the end.
            let identity = carrier.driver().appliance_identity(&call)?;
            let result = topology(&carrier, &host)?;
            carrier.driver().verify_appliance(&call, &identity, &host)?;
            result
        }
        _ => return Err("BIGIP_TMSH_TRANSPORT must be ssh or rest".into()),
    };
    println!("{topology}");
    Ok(())
}

fn topology(
    session: &impl TmshReadCarrier,
    host: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    // Read the virtual server, and only the properties that we need.
    let path = env::args()
        .nth(1)
        .unwrap_or_else(|| "/Common/checkout".into());
    let virtual_server = ObjectPath::parse_qualified(&path)?;
    let virtual_fields = ["destination", "pool", "rule_paths"];
    let configuration = read(
        session,
        host,
        "ltm/virtual",
        &virtual_server,
        &virtual_fields,
    )?;
    let destination = configuration["destination"]
        .as_str()
        .ok_or("expected a destination")?;
    let destination = Destination::parse(destination)?;
    // A name without a partition belongs to the folder of the virtual server.
    let pool = match configuration["pool"].as_str() {
        Some(pool) => Some(virtual_server.qualify_reference(pool)?),
        None => None,
    };
    // Read the code of each iRule, and then the pool.
    let mut rules = Vec::new();
    for rule in linked(&virtual_server, &configuration["rule_paths"])? {
        let source = read(session, host, "ltm/rule", &rule, &["source"])?;
        rules.push(json!({"path": rule.to_string(), "source": source["source"]}));
    }
    let pool = pool
        .map(|pool| pool_topology(session, host, &pool))
        .transpose()?;
    Ok(json!({
        "destination": {
            "address": destination.address.to_string(),
            "routeDomain": destination.route_domain.map(|route_domain| route_domain.id),
            "port": (!destination.port.spelling.is_empty()).then_some(destination.port.port),
        },
        "rules": rules,
        "pool": pool,
    }))
}
