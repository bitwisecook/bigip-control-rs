// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One verified TLS handshake to a literal serving address.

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
use rustls::{ClientConfig, ClientConnection, HandshakeKind, RootCertStore};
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
    let name =
        DnsName::try_from(verification_name.to_owned()).map_err(|_| Error::VerificationName)?;
    let mut roots = RootCertStore::empty();
    let mut fingerprints = Vec::<[u8; 32]>::new();
    for certificate in authorities.0.iter() {
        let der = certificate.der();
        roots.add(CertificateDer::from(der)).map_err(Error::Setup)?;
        fingerprints.push(Sha256::digest(der).into());
    }
    fingerprints.sort_unstable();
    fingerprints.dedup();
    let mut trust = Sha256::new();
    for fingerprint in fingerprints {
        trust.update(fingerprint);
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
    Ok(Observation {
        endpoint,
        started_at,
        verified_name: verification_name.to_owned(),
        sni,
        trust_roots_sha256: trust.finalize().into(),
        leaf_der: leaf.to_vec(),
    })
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
