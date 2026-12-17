// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::env;

use bigip_control::managed::{
    MonitorPolicy, ObjectPath, ReadConnection, ReadSession, RestConnection, ltm::LtmRead,
};
use serde_json::json;

fn confirmed<T>(result: LtmRead<T>, property: &str) -> Result<T, String> {
    match result {
        LtmRead::Present { value, .. } => Ok(value),
        LtmRead::Absent { .. } => Err(format!("{property}: object absent")),
        LtmRead::Unknown => Err(format!("{property}: value unavailable")),
    }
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
    let ltm = session.ltm(&host);
    let path = env::args()
        .nth(1)
        .unwrap_or_else(|| "/Common/checkout".into());
    let virtual_server = ObjectPath::parse_qualified(&path)?;
    let destination = confirmed(ltm.virtual_destination(&virtual_server)?, "destination")?;
    let pool = confirmed(ltm.virtual_pool(&virtual_server)?, "default pool")?;
    let mut rules = Vec::new();
    for rule in confirmed(ltm.virtual_rules(&virtual_server)?, "attached rules")? {
        let source = confirmed(ltm.rule_source(&rule)?, "iRule source")?;
        rules.push(json!({"path": rule.to_string(), "source": source}));
    }
    let pool = if let Some(pool) = pool {
        let members = confirmed(ltm.pool_members(&pool)?, "pool members")?;
        let members = members
            .into_iter()
            .map(|member| {
                let address = member
                    .endpoint
                    .as_ref()
                    .map(|endpoint| endpoint.address.to_string());
                let port = member
                    .endpoint
                    .filter(|endpoint| !endpoint.port.spelling.is_empty())
                    .map(|endpoint| endpoint.port.port);
                json!({"name": member.name, "address": address, "port": port})
            })
            .collect::<Vec<_>>();
        let policy = confirmed(ltm.pool_monitor_policy(&pool)?, "monitor policy")?;
        let (mode, paths) = match policy {
            MonitorPolicy::Inherit => ("inherit", Vec::new()),
            MonitorPolicy::Disabled => ("disabled", Vec::new()),
            MonitorPolicy::AllOf(paths) => ("all_of", paths),
            MonitorPolicy::AtLeast { monitors, .. } => ("at_least", monitors),
        };
        let mut monitors = Vec::new();
        for path in paths {
            let kind = confirmed(ltm.monitor_kind(&path)?, "monitor kind")?;
            let interval = confirmed(ltm.monitor_interval(&path)?, "monitor interval")?;
            let timeout = confirmed(ltm.monitor_timeout(&path)?, "monitor timeout")?;
            monitors.push(json!({"path": path.to_string(), "type": kind, "interval": interval, "timeout": timeout}));
        }
        Some(json!({
            "path": pool.to_string(), "members": members, "monitorMode": mode, "monitors": monitors,
        }))
    } else {
        None
    };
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
