// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Verify a host's joined TLS and protected listener attribution evidence.

use bigip_control::{
    Class, Problem,
    stats::tmsh::{TcpListenerOwnership, TcpListenerScope, TcpTuple},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Failure, tcp_evidence, tls_handshake};

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Listener {
    virtual_server: String,
    virtual_address: String,
    owner: Option<tcp_evidence::Owner>,
}

impl Listener {
    fn scope(&self) -> Result<TcpListenerScope, Failure> {
        let ownership = match &self.owner {
            None => TcpListenerOwnership::LocalOnly,
            Some(owner) => TcpListenerOwnership::Floating(owner.validate()?),
        };
        let scope = TcpListenerScope {
            virtual_server: self.virtual_server.clone(),
            virtual_address: self.virtual_address.clone(),
            ownership,
        };
        scope.validate()?;
        Ok(scope)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Review {
    handshake: tls_handshake::Review,
    expected: tcp_evidence::Identity,
    route_domain: u32,
    listener: Listener,
}

impl Review {
    fn validate(&self) -> Result<TcpListenerScope, Failure> {
        self.handshake.validate()?;
        if matches!(self.handshake.target.endpoint, std::net::SocketAddr::V6(address) if address.scope_id() != 0)
        {
            return Err(Failure::invalid(
                "the attribution listener cannot use a host IPv6 interface scope",
            ));
        }
        self.expected.validate()?;
        self.listener.scope()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Receipt {
    handshake: tls_handshake::Receipt,
    route_domain: u32,
    listener: Listener,
    sample: tcp_evidence::Sample,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    review: Review,
    receipt: Receipt,
}

fn mismatch(message: &str) -> Failure {
    Problem::new(Class::Integrity, "bigip.connection.evidence", message).into()
}

pub(crate) fn review(input: Value) -> Result<Value, Failure> {
    serde_json::from_value::<Review>(input)?.validate()?;
    Ok(Value::Null)
}

pub(crate) fn verify(input: Value) -> Result<Value, Failure> {
    let Import { review, receipt } = serde_json::from_value(input)?;
    check(&review, receipt)?;
    Ok(Value::Null)
}

fn check(review: &Review, receipt: Receipt) -> Result<(), Failure> {
    review.validate()?;
    tls_handshake::check(&review.handshake, &receipt.handshake)?;
    if review.listener != receipt.listener || review.route_domain != receipt.route_domain {
        return Err(mismatch("the attributed listener differs from the review"));
    }
    let handshake = receipt.handshake;
    let query = TcpTuple::from_sockets(handshake.local, handshake.peer, review.route_domain)?;
    let start = handshake.started_at_unix_ns.0;
    let end = (start + u128::from(review.handshake.target.timeout_ms) * 1_000_000)
        .min(*review.handshake.window().end());
    if !receipt.sample.is_unique() {
        return Err(mismatch(
            "the receipt does not identify a unique connection row",
        ));
    }
    receipt.sample.check(&review.expected, query, start..=end)
}

#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
pub(crate) fn capture(
    input: Value,
    driver: &crate::ConnectedDriver,
    providers: &bigip_control::blocking::Providers,
    call: &bigip_control::Call,
) -> Result<Value, Failure> {
    use std::time::Duration;

    use bigip_control::{
        files::Digest,
        tls::serving::{ListenerProbe, observe_listener},
        transport::https::handshake::Sni,
    };
    use serde_json::json;

    use crate::adaptor::tcp::{sample_value, unix_nanos};

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Capture {
        review: Review,
        ca_pem: String,
    }

    let crate::ConnectedDriver::Tmsh(management) = driver else {
        return Err(Failure::invalid(
            "TLS listener attribution requires a native tmsh driver",
        ));
    };
    call.check()?;
    let Capture { review, ca_pem } = serde_json::from_value(input)?;
    let listener = review.validate()?;
    let authorities = review.handshake.prepare_roots(&ca_pem)?;
    let target = &review.handshake.target;
    let leaf_pin = review
        .handshake
        .leaf_pin
        .as_ref()
        .map(|pin| Digest::from_sha256(pin.0));
    providers.configure_connection(management);
    let observed = observe_listener(
        call,
        management.clone(),
        ListenerProbe {
            endpoint: target.endpoint,
            verification_name: &target.verification_name,
            sni: match target.sni {
                tls_handshake::Sni::Send => Sni::Send,
                tls_handshake::Sni::Omit => Sni::Omit,
            },
            authorities: &authorities,
            timeout: Duration::from_millis(target.timeout_ms),
            leaf_pin: leaf_pin.as_ref(),
            route_domain: review.route_domain,
            expected: review.expected.clone().into(),
            listener: &listener,
        },
    )?;
    let handshake = observed.handshake;
    let receipt = json!({
        "handshake": {
            "target": target,
            "peer": observed.peer,
            "local": observed.local,
            "startedAtUnixNs": unix_nanos(handshake.started_at),
            "trustRootsSHA256": hex::encode(handshake.trust_roots_sha256),
            "leafSHA256": Digest::of(&handshake.leaf_der).as_str(),
            "leafDER": hex::encode(handshake.leaf_der),
        },
        "routeDomain": review.route_domain,
        "listener": review.listener,
        "sample": sample_value(observed.sample),
    });
    check(&review, serde_json::from_value(receipt.clone())?)?;
    Ok(receipt)
}
