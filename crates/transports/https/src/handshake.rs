// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Verified TLS handshakes and scoped inspection at a literal serving address.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bigip_call::{
    Class, Problem,
    clock::{Instant, wall_time},
};
use rustls::client::Resumption;
use rustls::pki_types::{CertificateDer, DnsName};
use rustls::{ClientConfig, ClientConnection, HandshakeKind, RootCertStore, StreamOwned};
use sha2::{Digest, Sha256};

use crate::CaCertificates;

/// Whether the probe sends its verification name in the TLS SNI extension.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sni {
    /// Send the name to exercise SNI selection.
    Send,
    /// Omit SNI to exercise the listener's default selection.
    Omit,
}

/// Evidence from a fresh, chain- and name-verified TLS handshake.
#[derive(Clone, Debug)]
pub struct Observation {
    /// The literal address reached. A shared address does not identify a physical member.
    pub endpoint: SocketAddr,
    /// The time immediately before starting the connection.
    pub started_at: SystemTime,
    /// The DNS name verified by rustls.
    pub verified_name: String,
    /// Whether the probe sent the verification name as SNI.
    pub sni: Sni,
    /// SHA-256 over the sorted, deduplicated SHA-256 fingerprints of the trusted CA DER.
    pub trust_roots_sha256: [u8; 32],
    /// The DER encoding of the serving leaf.
    pub leaf_der: Vec<u8>,
}

/// Failure to obtain verified handshake evidence.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The verification name is not a DNS hostname.
    #[error("invalid DNS verification name")]
    VerificationName,
    /// The timeout must be positive and representable.
    #[error("invalid handshake timeout")]
    Timeout,
    /// The handshake could not be configured.
    #[error("TLS setup failed: {0}")]
    Setup(#[source] rustls::Error),
    /// The connection or handshake did not finish, including trust or name failures.
    #[error("TLS handshake failed: {0}")]
    Handshake(#[from] io::Error),
    /// The connection did not provide a fresh peer certificate.
    #[error("missing fresh peer certificate")]
    NoFreshCertificate,
}

impl Error {
    /// Classify the failed observation for a binding or an SDK consumer.
    #[must_use]
    pub fn problem(&self) -> Problem {
        let (class, code) = match self {
            Self::VerificationName | Self::Timeout => (Class::Invalid, "bigip.tls.probe-input"),
            Self::Setup(_) => (Class::Internal, "bigip.tls.probe-setup"),
            Self::NoFreshCertificate => (Class::Integrity, "bigip.tls.probe-no-fresh-leaf"),
            Self::Handshake(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                (Class::Deadline, "bigip.tls.probe-timeout")
            }
            Self::Handshake(error)
                if matches!(
                    error
                        .get_ref()
                        .and_then(|cause| cause.downcast_ref::<rustls::Error>()),
                    Some(rustls::Error::InvalidCertificate(_))
                ) =>
            {
                (Class::Integrity, "bigip.transport.certificate")
            }
            Self::Handshake(_) => (Class::Unavailable, "bigip.tls.probe-handshake"),
        };
        let problem = Problem::new(class, code, self.to_string());
        match self {
            Self::Handshake(error) => problem.os_error(error.kind()),
            _ => problem,
        }
    }
}

/// SHA-256 over the sorted, deduplicated SHA-256 fingerprints of the CA DER.
#[must_use]
pub fn trust_roots_fingerprint(authorities: &CaCertificates) -> [u8; 32] {
    let mut fingerprints: Vec<[u8; 32]> = authorities
        .0
        .iter()
        .map(|certificate| Sha256::digest(certificate.der()).into())
        .collect();
    fingerprints.sort_unstable();
    fingerprints.dedup();
    let mut trust = Sha256::new();
    for fingerprint in fingerprints {
        trust.update(fingerprint);
    }
    trust.finalize().into()
}

/// Open one TCP connection and verify the serving certificate against the explicit
/// authorities and DNS name. Both SNI modes verify the name. The probe disables
/// session resumption and sends no application data or client credentials.
///
/// # Errors
/// Returns an error for an invalid input, connection or verification failure,
/// deadline expiry, or missing fresh peer certificate.
pub fn verify(
    endpoint: SocketAddr,
    verification_name: &str,
    sni: Sni,
    authorities: &CaCertificates,
    timeout: Duration,
) -> Result<Observation, Error> {
    open(endpoint, verification_name, sni, authorities, timeout).map(|(observation, _)| observation)
}

/// The verified connection borrowed for one inspection.
///
/// The local/peer pair comes from the same socket as the TLS evidence. Use it
/// to correlate a live client-side flow and establish physical member identity.
/// Data sent during inspection is chosen by the caller. TLS reads and writes
/// share the original connection deadline.
pub struct LiveConnection<'a> {
    stream: &'a mut StreamOwned<ClientConnection, DeadlineSocket>,
    observation: &'a Observation,
    local_addr: SocketAddr,
    peer_addr: SocketAddr,
}

impl fmt::Debug for LiveConnection<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveConnection")
            .field("local_addr", &self.local_addr)
            .field("peer_addr", &self.peer_addr)
            .finish_non_exhaustive()
    }
}

impl LiveConnection<'_> {
    /// The client endpoint actually used by this connection.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The peer endpoint of this connection.
    #[must_use]
    pub fn peer_addr(&self) -> SocketAddr {
        self.peer_addr
    }

    /// Certificate evidence from this connection.
    #[must_use]
    pub fn observation(&self) -> &Observation {
        self.observation
    }

    /// The remaining budget for the inspection and its external reads.
    ///
    /// # Errors
    /// Returns `TimedOut` once the original deadline has elapsed.
    pub fn remaining(&self) -> io::Result<Duration> {
        remaining(self.stream.sock.deadline)
    }
}

impl Read for LiveConnection<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.remaining()?;
        self.stream.read(buf)
    }
}

impl Write for LiveConnection<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.remaining()?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.remaining()?;
        self.stream.flush()
    }
}

/// A verified connection could not be established or its inspection failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InspectionError<E> {
    /// The probe did not obtain valid evidence within the deadline.
    #[error(transparent)]
    Probe(#[from] Error),
    /// The caller could not establish the evidence required by the inspection.
    #[error("TLS connection inspection failed: {0}")]
    Inspection(#[source] E),
    /// The verified connection outlived its inspection deadline.
    #[error("TLS connection inspection deadline passed")]
    Deadline,
}

/// Verify one fresh TLS connection, then inspect it before the socket closes.
///
/// The inspector receives a borrowed connection and can use its exact socket
/// addresses to match an appliance connection row. The SDK keeps the socket
/// open during inspection and closes it on return, including on failure. The
/// inspector bounds external work using [`LiveConnection::remaining`]. The SDK
/// refuses a successful inspection that returns after the deadline.
///
/// The inspector may send reviewed application data on the same connection.
/// This function supplies no client credentials or application requests.
///
/// # Errors
/// Returns [`InspectionError::Probe`] for invalid input, timeout, or failed TLS
/// verification. Returns [`InspectionError::Inspection`] for an inspector error
/// and [`InspectionError::Deadline`] for an inspection outside the deadline.
pub fn with_verified_connection<T, E>(
    endpoint: SocketAddr,
    verification_name: &str,
    sni: Sni,
    authorities: &CaCertificates,
    timeout: Duration,
    inspect: impl FnOnce(&mut LiveConnection<'_>) -> Result<T, E>,
) -> Result<(Observation, T), InspectionError<E>> {
    let (observation, mut stream) = open(endpoint, verification_name, sni, authorities, timeout)?;
    let local_addr = stream.sock.stream.local_addr().map_err(Error::from)?;
    let peer_addr = stream.sock.stream.peer_addr().map_err(Error::from)?;
    let mut live = LiveConnection {
        stream: &mut stream,
        observation: &observation,
        local_addr,
        peer_addr,
    };
    live.remaining().map_err(|_| InspectionError::Deadline)?;
    let result = inspect(&mut live).map_err(InspectionError::Inspection)?;
    live.remaining().map_err(|_| InspectionError::Deadline)?;
    Ok((observation, result))
}

fn open(
    endpoint: SocketAddr,
    verification_name: &str,
    sni: Sni,
    authorities: &CaCertificates,
    timeout: Duration,
) -> Result<(Observation, StreamOwned<ClientConnection, DeadlineSocket>), Error> {
    let name =
        DnsName::try_from(verification_name.to_owned()).map_err(|_| Error::VerificationName)?;
    let mut roots = RootCertStore::empty();
    for certificate in authorities.0.iter() {
        roots
            .add(CertificateDer::from(certificate.der()))
            .map_err(Error::Setup)?;
    }
    let mut config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(Error::Setup)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    config.enable_sni = sni == Sni::Send;
    config.resumption = Resumption::disabled();
    let mut client = ClientConnection::new(Arc::new(config), name.into()).map_err(Error::Setup)?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .filter(|_| !timeout.is_zero())
        .ok_or(Error::Timeout)?;
    let started_at = wall_time();
    let stream = TcpStream::connect_timeout(&endpoint, remaining(deadline)?)?;
    let mut socket = DeadlineSocket { stream, deadline };
    while client.is_handshaking() || client.wants_write() {
        client.complete_io(&mut socket)?;
    }
    remaining(deadline)?;
    let leaf = client
        .peer_certificates()
        .and_then(|chain| chain.first())
        .filter(|_| {
            matches!(
                client.handshake_kind(),
                Some(HandshakeKind::Full | HandshakeKind::FullWithHelloRetryRequest)
            )
        })
        .ok_or(Error::NoFreshCertificate)?;
    let observation = Observation {
        endpoint,
        started_at,
        verified_name: verification_name.to_owned(),
        sni,
        trust_roots_sha256: trust_roots_fingerprint(authorities),
        leaf_der: leaf.to_vec(),
    };
    Ok((observation, StreamOwned::new(client, socket)))
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::from(io::ErrorKind::TimedOut));
    }
    Ok(remaining)
}

struct DeadlineSocket {
    stream: TcpStream,
    deadline: Instant,
}

impl Read for DeadlineSocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.stream.read(buf)
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream
            .set_write_timeout(Some(remaining(self.deadline)?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
