// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::env;

use bigip_control::{
    lifecycle::{ObjectId, Observation},
    managed::{Destination, ObjectPath, ReadConnection, ReadSession, RestConnection},
};
use serde_json::{Map, Value, json};

/// The fields of one object, in one observation.
fn read(
    session: &ReadSession,
    authority: &str,
    kind: &str,
    path: &ObjectPath,
    fields: &[&str],
) -> Result<Map<String, Value>, Box<dyn std::error::Error>> {
    let id = ObjectId::new(authority, kind, &path.to_string());
    let projection = fields.iter().map(|field| (field.to_string(), Value::Null));
    let property = fields.join(", ");
    match session.observe(None, &id, &Value::Object(projection.collect()))? {
        Observation::Present {
            value: Value::Object(value),
            ..
        } => Ok(value),
        Observation::Absent | Observation::VersionedAbsent { .. } => {
            Err(format!("{kind} {path} {property}: object absent").into())
        }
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
    session: &ReadSession,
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
    let host = env::var("BIGIP_HOST")?;
    let username = env::var("BIGIP_USERNAME")?;
    let password = env::var("BIGIP_PASSWORD")?;
    let connection = match env::var("BIGIP_TMSH_TRANSPORT").as_deref().unwrap_or("ssh") {
        #[cfg(feature = "ssh")]
        "ssh" => ReadConnection::Ssh(bigip_control::managed::SshConnection {
            host: host.clone(),
            username,
            password,
            known_hosts: env::var_os("BIGIP_KNOWN_HOSTS")
                .ok_or("set BIGIP_KNOWN_HOSTS")?
                .into(),
            port: env::var("BIGIP_SSH_PORT").map_or(Ok(22), |value| value.parse())?,
        }),
        #[cfg(not(feature = "ssh"))]
        "ssh" => return Err("enable the ssh feature or set BIGIP_TMSH_TRANSPORT=rest".into()),
        "rest" => ReadConnection::Rest(RestConnection {
            port: env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse())?,
            verify_tls: host != "127.0.0.1"
                || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1"),
            tmsh: true,
            ..RestConnection::new(&host, username, password)
        }),
        _ => return Err("BIGIP_TMSH_TRANSPORT must be ssh or rest".into()),
    };
    let session = ReadSession::open(connection)?;
    let path = env::args()
        .nth(1)
        .unwrap_or_else(|| "/Common/checkout".into());
    let virtual_server = ObjectPath::parse_qualified(&path)?;
    let virtual_fields = ["destination", "pool", "rule_paths"];
    let configuration = read(
        &session,
        &host,
        "ltm/virtual",
        &virtual_server,
        &virtual_fields,
    )?;
    let destination = configuration["destination"]
        .as_str()
        .ok_or("expected a destination")?;
    let destination = Destination::parse(destination)?;
    let pool = match configuration["pool"].as_str() {
        Some(pool) => Some(virtual_server.qualify_reference(pool)?),
        None => None,
    };
    let mut rules = Vec::new();
    for rule in linked(&virtual_server, &configuration["rule_paths"])? {
        let source = read(&session, &host, "ltm/rule", &rule, &["source"])?;
        rules.push(json!({"path": rule.to_string(), "source": source["source"]}));
    }
    let pool = pool
        .map(|pool| pool_topology(&session, &host, &pool))
        .transpose()?;
    println!(
        "{}",
        json!({
            "destination": {
                "address": destination.address.to_string(),
                "routeDomain": destination.route_domain.map(|route_domain| route_domain.id),
                "port": (!destination.port.spelling.is_empty()).then_some(destination.port.port),
            },
            "rules": rules,
            "pool": pool,
        })
    );
    Ok(())
}
