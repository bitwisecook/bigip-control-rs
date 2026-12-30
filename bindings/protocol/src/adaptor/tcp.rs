// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Connection evidence over one retained native tmsh connection.

use std::{collections::BTreeSet, net::IpAddr, time::SystemTime};

use bigip_control::{
    Call, DeviceIdentity,
    blocking::Providers,
    model::{Address, Endpoint},
    stats::tmsh::{
        TcpListenerOwnership, TcpListenerScope, TcpMatch, TcpOwnerScope, TcpTuple, TmshSamples,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ConnectedDriver, Failure};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    member: String,
    version: String,
    build: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExactEndpoint {
    ip: IpAddr,
    route_domain: u32,
    port: u16,
}

impl From<ExactEndpoint> for Endpoint {
    fn from(value: ExactEndpoint) -> Self {
        Self {
            address: Address {
                ip: value.ip,
                route_domain: Some(value.route_domain),
            },
            port: value.port,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerInput {
    group: String,
    local: String,
    members: Vec<String>,
}

impl TryFrom<OwnerInput> for TcpOwnerScope {
    type Error = Failure;

    fn try_from(value: OwnerInput) -> Result<Self, Failure> {
        let count = value.members.len();
        let members: BTreeSet<_> = value.members.into_iter().collect();
        if members.len() != count {
            return Err(Failure::invalid(
                "the reviewed member set contains a duplicate",
            ));
        }
        Ok(Self {
            group: value.group,
            local: value.local,
            members,
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Scope {
    Exact,
    Owner {
        owner: OwnerInput,
    },
    Listener {
        virtual_server: String,
        virtual_address: String,
        owner: Option<OwnerInput>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    expected: Identity,
    client: ExactEndpoint,
    listener: ExactEndpoint,
    scope: Scope,
}

fn tuple(value: TcpTuple) -> Value {
    json!({ "client": value.client.to_string(), "listener": value.listener.to_string() })
}

fn unix_nanos(time: SystemTime) -> String {
    let magnitude = |duration: std::time::Duration| {
        i128::from(duration.as_secs()) * 1_000_000_000 + i128::from(duration.subsec_nanos())
    };
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or_else(|error| -magnitude(error.duration()), magnitude)
        .to_string()
}

pub(crate) fn read(
    input: Value,
    driver: &ConnectedDriver,
    providers: &Providers,
    call: &Call,
) -> Result<Value, Failure> {
    let ConnectedDriver::Tmsh(connection) = driver else {
        return Err(Failure::invalid(
            "an exact TCP sample requires a native tmsh driver",
        ));
    };
    let input: Input = serde_json::from_value(input)?;
    let Identity {
        member,
        version,
        build,
    } = input.expected;
    let query = TcpTuple {
        client: input.client.into(),
        listener: input.listener.into(),
    };
    call.check()?;
    providers.configure_connection(connection);
    let sample = TmshSamples::pinned(
        connection.clone(),
        DeviceIdentity {
            member,
            version,
            build,
        },
    );
    let answer = match input.scope {
        Scope::Exact => sample.exact_tcp_connection(call, query)?,
        Scope::Owner { owner } => sample.owned_tcp_connection(call, query, &owner.try_into()?)?,
        Scope::Listener {
            virtual_server,
            virtual_address,
            owner,
        } => {
            let ownership = match owner {
                Some(owner) => TcpListenerOwnership::Floating(owner.try_into()?),
                None => TcpListenerOwnership::LocalOnly,
            };
            sample.listener_tcp_connection(
                call,
                query,
                &TcpListenerScope {
                    virtual_server,
                    virtual_address,
                    ownership,
                },
            )?
        }
    };
    let result = match answer.result {
        TcpMatch::Absent => json!({ "match": "absent", "count": 0 }),
        TcpMatch::Ambiguous { count } => json!({ "match": "ambiguous", "count": count }),
        TcpMatch::Unique(row) => json!({
            "match": "unique",
            "count": 1,
            "connection": {
                "client_side": tuple(row.client_side),
                "translated_source": row.translated_source.map(|value| value.to_string()),
                "origin": row.origin.map(|value| value.to_string()),
            },
        }),
    };
    Ok(json!({
        "device": answer.device,
        "query": tuple(answer.query),
        "observed_at_unix_ns": unix_nanos(answer.observed_at),
        "result": result,
    }))
}

#[cfg(test)]
mod tests {
    use bigip_control::{
        Problem,
        transport::{Connection, TmshCarrier, TmshReply, TmshRequest},
    };

    use super::*;

    struct NoSend;

    impl TmshCarrier for NoSend {
        fn run(&self, _: &Call, _: &TmshRequest) -> Result<TmshReply, Problem> {
            panic!("invalid or cancelled evidence lookup must send nothing")
        }
    }

    fn input(scope: &Value) -> Value {
        json!({
            "expected": {"member": "baseMac:02:00:00:00:00:01", "version": "21.1.0.4", "build": "0.0.3"},
            "client": {"ip": "192.0.2.1", "port": 51000, "route_domain": 0},
            "listener": {"ip": "192.0.2.2", "port": 443, "route_domain": 0},
            "scope": scope,
        })
    }

    #[test]
    fn cancelled_read_and_duplicate_members_never_dispatch() {
        let driver = ConnectedDriver::Tmsh(Connection::tmsh(NoSend));
        let providers = Providers::in_memory();
        let duplicates = input(&json!({
            "kind": "owner",
            "owner": {
                "group": "/Common/floating",
                "local": "/Common/local",
                "members": ["/Common/local", "/Common/local"],
            },
        }));
        let error = read(duplicates, &driver, &providers, &Call::new()).unwrap_err();
        assert!(error.message.contains("duplicate"));

        let call = Call::new();
        call.cancel();
        let error = read(input(&json!({"kind": "exact"})), &driver, &providers, &call).unwrap_err();
        assert_eq!(error.record()["code"], "bigip.call.cancelled");
    }

    #[test]
    fn tcp_requires_a_native_driver_and_preserves_signed_nanoseconds() {
        let error = crate::invoke_value("tmsh_tcp_connection", input(&json!({"kind": "exact"})))
            .unwrap_err();
        assert!(error.message.contains("needs a driver"));
        let time = SystemTime::UNIX_EPOCH - std::time::Duration::from_nanos(9_007_199_254_740_993);
        assert_eq!(unix_nanos(time), "-9007199254740993");
    }
}
