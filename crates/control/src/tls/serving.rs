// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Produce rollout evidence from one verified, independently attributed socket.

use std::{
    io,
    net::SocketAddr,
    time::{Duration, UNIX_EPOCH},
};

use super::rollout::{HandshakeProof, LeafIdentity, Rollout, Selector, ServingPath};
use crate::files::Digest;
use crate::transport::https::{
    CaCertificates,
    handshake::{self, InspectionError, LiveConnection, Sni},
};

/// Independent evidence from the appliance about the exact live socket.
#[derive(Clone, Debug)]
pub struct Attribution {
    /// Physical member identified by the inspector's connection and ownership checks.
    pub member: Option<String>,
    /// Current selector and selection-input digest read from the appliance.
    pub selector_digest: Option<Digest>,
}

/// Trust revision for a rollout that uses these explicit CA roots.
#[must_use]
pub fn trust_revision(authorities: &CaCertificates) -> Digest {
    Digest::from_sha256(handshake::trust_roots_fingerprint(authorities))
}

/// Collect one fresh handshake proof for a path in a reviewed rollout.
///
/// Supply the enrolled literal listener address and the rollout's explicit CA
/// roots. The inspector must attribute the actual socket and read the current
/// selector while the connection is still open. Its external calls should use
/// the remaining connection budget. An unknown member or selector stays unknown.
/// The receipt records the native trust-root fingerprint as the trust revision.
/// Use [`trust_revision`] to record those roots in the reviewed rollout.
///
/// # Errors
/// Rejects an absent or ambiguous selection, unsupported SNI/name pairing, an
/// unverified handshake, a failed or late inspector, or invalid leaf or time data.
pub fn observe(
    rollout: &Rollout,
    path: &ServingPath,
    endpoint: SocketAddr,
    authorities: &CaCertificates,
    timeout: Duration,
    inspect: impl FnOnce(&mut LiveConnection<'_>) -> io::Result<Attribution>,
) -> Result<HandshakeProof, InspectionError<io::Error>> {
    let invalid =
        |message| InspectionError::Inspection(io::Error::new(io::ErrorKind::InvalidInput, message));
    let mut matching = rollout
        .required
        .iter()
        .filter(|required| &required.path == path);
    let required = matching
        .next()
        .ok_or_else(|| invalid("path is outside the reviewed rollout"))?;
    if matching.next().is_some() {
        return Err(invalid(
            "path occurs more than once in the reviewed rollout",
        ));
    }
    let sni = match (&path.selector, path.server_name.as_deref()) {
        (Selector::DefaultProfile | Selector::IRule(_) | Selector::LtmPolicy(_), None) => Sni::Omit,
        (Selector::Sni | Selector::IRule(_) | Selector::LtmPolicy(_), Some(name))
            if !name.is_empty() && name == required.verification_name =>
        {
            Sni::Send
        }
        _ => {
            return Err(invalid(
                "selection does not match the probe's SNI and verification name",
            ));
        }
    };

    let (observed, attribution) = handshake::with_verified_connection(
        endpoint,
        &required.verification_name,
        sni,
        authorities,
        timeout,
        inspect,
    )?;
    let leaf = decode_leaf(&observed.leaf_der).map_err(InspectionError::Inspection)?;
    let observed_at = observed
        .started_at
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            InspectionError::Inspection(io::Error::new(io::ErrorKind::InvalidData, error))
        })?
        .as_secs();

    Ok(HandshakeProof {
        generation: rollout.generation.clone(),
        scope_revision: rollout.scope_revision.clone(),
        path: path.clone(),
        serving_member: attribution.member,
        observed_at,
        fresh_handshake: true,
        leaf: Some(leaf),
        selector_digest: attribution.selector_digest,
        chain_verified: true,
        trust_revision: Some(Digest::from_sha256(observed.trust_roots_sha256)),
        verified_name: Some(observed.verified_name),
    })
}

fn decode_leaf(der: &[u8]) -> io::Result<LeafIdentity> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid DER serving leaf");
    let (remaining, certificate) =
        x509_parser::parse_x509_certificate(der).map_err(|_| invalid())?;
    if !remaining.is_empty() || certificate.raw_serial().is_empty() {
        return Err(invalid());
    }
    let encoded = hex::encode(certificate.raw_serial());
    let serial = encoded.trim_start_matches('0');
    Ok(LeafIdentity {
        serial: if serial.is_empty() { "0" } else { serial }.into(),
        sha256: Digest::of(der),
    })
}

/// Approved TLS target and the independently enrolled native listener scope.
#[derive(Debug)]
pub struct ListenerProbe<'a> {
    pub endpoint: SocketAddr,
    pub verification_name: &'a str,
    pub sni: Sni,
    pub authorities: &'a CaCertificates,
    pub timeout: Duration,
    pub leaf_pin: Option<&'a Digest>,
    pub route_domain: u32,
    pub expected: crate::DeviceIdentity,
    pub listener: &'a crate::stats::tmsh::TcpListenerScope,
}

/// Evidence collected while a single verified TLS socket was open.
#[derive(Debug)]
pub struct ListenerObservation {
    pub handshake: handshake::Observation,
    pub local: SocketAddr,
    pub peer: SocketAddr,
    pub sample: crate::stats::tmsh::TcpSample,
}

fn listener_deadline() -> crate::Problem {
    crate::Problem::new(
        crate::Class::Deadline,
        "bigip.tls.probe-timeout",
        "TLS listener observation deadline passed",
    )
}

fn require_protected(
    management: &impl crate::transport::TmshCarrier,
) -> Result<(), crate::Problem> {
    if !management.protects_replies() {
        return Err(crate::Problem::new(
            crate::Class::Integrity,
            "bigip.connection.carrier",
            "TLS listener attribution requires protected device replies",
        )
        .delivered(crate::Delivery::NotSent));
    }
    Ok(())
}

/// Attribute an already open, verified TLS socket to a reviewed BIG-IP listener.
///
/// Call from a [verified connection inspector](handshake::with_verified_connection)
/// to keep application activity and connection evidence on the same socket.
/// The query uses the actual socket endpoints and the supplied route domain.
/// The management reads share the socket's remaining time and the caller's
/// cancellation. Success requires exactly one row on the pinned physical
/// member and the reviewed listener and ownership before and after the read.
///
/// # Errors
/// Refuses an unprotected carrier, invalid listener scope, missing or ambiguous
/// rows, mismatched member or listener evidence, cancellation, and deadline expiry.
pub fn attribute_listener<C: crate::transport::TmshCarrier>(
    call: &crate::Call,
    management: C,
    socket: &LiveConnection<'_>,
    expected: crate::DeviceIdentity,
    listener: &crate::stats::tmsh::TcpListenerScope,
    route_domain: u32,
) -> Result<crate::stats::tmsh::TcpSample, crate::Problem> {
    use crate::stats::tmsh::{TcpMatch, TcpTuple, TmshSamples};

    call.check()?;
    require_protected(&management)?;
    let query = TcpTuple::from_sockets(socket.local_addr(), socket.peer_addr(), route_domain)?;
    let scoped = call
        .fresh()
        .capped_within(socket.remaining().map_err(|_| listener_deadline())?);
    let sample = TmshSamples::pinned(management, expected)
        .listener_tcp_connection(&scoped, query, listener)?;
    scoped.check()?;
    socket.remaining().map_err(|_| listener_deadline())?;
    if !matches!(sample.result, TcpMatch::Unique(_)) {
        return Err(crate::Problem::new(
            crate::Class::Integrity,
            "bigip.connection.evidence",
            "the live socket did not match exactly one listener row",
        ));
    }
    Ok(sample)
}

/// Open one verified socket and attribute its actual tuple to a reviewed BIG-IP listener.
///
/// The protected management read checks the pinned member, listener binding, and
/// ownership on both sides of the tuple query. The read shares the socket's
/// remaining time and the caller's cancellation. This sends no TLS application data.
///
/// # Errors
/// Refuses unprotected management carriers, invalid scope, failed handshakes,
/// mismatched leaf pins, ambiguous or absent rows, and late or cancelled reads.
pub fn observe_listener<C: crate::transport::TmshCarrier>(
    call: &crate::Call,
    management: C,
    probe: ListenerProbe<'_>,
) -> Result<ListenerObservation, crate::Problem> {
    use crate::{Class, Problem};

    call.check()?;
    probe.listener.validate()?;
    if probe.endpoint.ip().is_unspecified()
        || probe.endpoint.ip().is_multicast()
        || probe.endpoint.port() == 0
        || matches!(probe.endpoint, SocketAddr::V6(address) if address.scope_id() != 0)
    {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.tls.probe-input",
            "expected a concrete unscoped TLS listener",
        ));
    }

    require_protected(&management)?;

    let timeout = call
        .remaining()
        .map_or(probe.timeout, |left| left.min(probe.timeout));
    let (observed, (local, peer, sample)) = handshake::with_verified_connection(
        probe.endpoint,
        probe.verification_name,
        probe.sni,
        probe.authorities,
        timeout,
        |socket| {
            let local = socket.local_addr();
            let peer = socket.peer_addr();
            if peer != probe.endpoint
                || probe
                    .leaf_pin
                    .is_some_and(|pin| pin != &Digest::of(&socket.observation().leaf_der))
            {
                return Err(Problem::new(
                    Class::Integrity,
                    "bigip.tls.probe-evidence",
                    "the TLS peer or serving leaf differs from the review",
                ));
            }
            let sample = attribute_listener(
                call,
                management,
                socket,
                probe.expected,
                probe.listener,
                probe.route_domain,
            )?;
            Ok((local, peer, sample))
        },
    )
    .map_err(|error| match error {
        InspectionError::Probe(cause) => cause.problem(),
        InspectionError::Inspection(cause) => cause,
        InspectionError::Deadline => listener_deadline(),
        _ => Problem::new(
            Class::Internal,
            "bigip.protocol.internal",
            "unknown TLS listener observation failure",
        ),
    })?;
    call.check()?;
    Ok(ListenerObservation {
        handshake: observed,
        local,
        peer,
        sample,
    })
}
