// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One targeted diagnostic with an explicitly supplied runner.
//!
//! The application supplies the runner and authorises the origin and destination.
//! A probe gives point-in-time evidence. It does not open a configuration run
//! or prove that a service will continue to work.

use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};

use crate::{Call, Class, Delivery, Problem, clock::Instant};

const MAX_TIME: Duration = Duration::from_secs(30);
const MAX_HOPS: u8 = 32;
const MAX_ANSWERS: usize = 16;

/// The plane from which a device runner must send a probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DevicePlane {
    /// The device management plane.
    Management,
    /// The device traffic plane at one source and route domain.
    Traffic {
        /// The route domain of the traffic source.
        route_domain: u16,
        /// The traffic source address.
        source: IpAddr,
    },
}

/// The origin to which the runner must bind the probe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProbeOrigin {
    /// The process host, using its local route.
    Host,
    /// One registered device and one of its planes.
    Device {
        /// The adaptor's authority for the device.
        authority: Box<str>,
        /// The plane selected by the caller.
        plane: DevicePlane,
    },
}

/// The single DNS record type to query.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddressRecord {
    /// IPv4 addresses.
    A,
    /// IPv6 addresses.
    Aaaa,
}

/// The transport for a single HTTP HEAD request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HttpScheme {
    /// Cleartext HTTP.
    Http,
    /// HTTPS with peer verification.
    Https,
}

/// The target and operation for one diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ProbeKind {
    /// One ICMP Echo Request to an IP address.
    Icmp(IpAddr),
    /// A trace to one IP address, with one request at each hop.
    Trace {
        /// The destination.
        address: IpAddr,
        /// The hop limit, from 1 to 32.
        max_hops: u8,
    },
    /// One DNS address query to an explicit resolver.
    Dns {
        /// The resolver and its port.
        resolver: SocketAddr,
        /// The absolute query name, with optional final dot.
        name: Box<str>,
        /// The requested address record.
        record: AddressRecord,
    },
    /// One HEAD request to an explicit address. No redirects, credentials or body.
    HttpHead {
        /// The endpoint and its port.
        endpoint: SocketAddr,
        /// The HTTP Host name and the HTTPS verification name, where applicable.
        name: Box<str>,
        /// A path starting with one slash, with no query or fragment.
        path: Box<str>,
        /// The transport of this request.
        scheme: HttpScheme,
    },
    /// One verified TLS handshake with an explicit endpoint and name.
    TlsHandshake {
        /// The endpoint and its port.
        endpoint: SocketAddr,
        /// The name for SNI and peer certificate verification.
        name: Box<str>,
    },
}

/// A validated request with a separate time limit for the probe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProbeRequest {
    kind: ProbeKind,
    limit: Duration,
}

impl ProbeRequest {
    /// Checks the target and operation. The time limit must be greater than
    /// zero and at most 30 seconds. An earlier caller deadline takes priority.
    ///
    /// # Errors
    ///
    /// Returns an invalid request problem for an invalid limit, address, name or path.
    pub fn new(kind: ProbeKind, limit: Duration) -> Result<Self, Problem> {
        let endpoint = |address: SocketAddr| unicast(address.ip()) && address.port() != 0;
        let valid = match &kind {
            ProbeKind::Icmp(address) => unicast(*address),
            ProbeKind::Trace { address, max_hops } => {
                unicast(*address) && (1..=MAX_HOPS).contains(max_hops)
            }
            ProbeKind::Dns { resolver, name, .. } => endpoint(*resolver) && valid_name(name),
            ProbeKind::HttpHead {
                endpoint: address,
                name,
                path,
                ..
            } => endpoint(*address) && valid_name(name) && valid_path(path),
            ProbeKind::TlsHandshake {
                endpoint: address,
                name,
            } => endpoint(*address) && valid_name(name),
        };
        if !valid || limit.is_zero() || limit > MAX_TIME {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.diagnostic.request",
                "the diagnostic target, name, path or limit is invalid",
            ));
        }
        Ok(Self { kind, limit })
    }
}

/// A DNS reply code this probe reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsStatus {
    /// The resolver handled the query, which can have zero address answers.
    Answered,
    /// The resolver reports NXDOMAIN.
    NameError,
    /// A different DNS error code.
    Error(u16),
}

/// Evidence returned by a runner. Raw payloads and certificate data are excluded.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ProbeEvidence {
    /// The measured round trip, or no Echo Reply observed.
    Icmp(Option<Duration>),
    /// Ordered hop replies. A missing reply does not prove that the hop is down.
    Trace {
        /// One entry per attempted hop. An empty entry records a missing reply.
        hops: Vec<Option<IpAddr>>,
        /// True if the destination answered.
        reached: bool,
    },
    /// A bounded DNS response.
    Dns {
        /// The response status.
        status: DnsStatus,
        /// Up to 16 addresses of the requested family.
        addresses: Vec<IpAddr>,
        /// True if the reply or the address list was truncated.
        truncated: bool,
    },
    /// The final response status, without headers or a body.
    HttpStatus(u16),
    /// The negotiated TLS protocol after peer verification.
    Tls(TlsVersion),
}

/// A TLS protocol version supported by this diagnostic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TlsVersion {
    /// TLS 1.2.
    V1_2,
    /// TLS 1.3.
    V1_3,
}

/// One completed diagnostic. Elapsed time is measured by the SDK.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct ProbeReceipt {
    /// The origin submitted to the runner.
    pub origin: ProbeOrigin,
    /// The validated target and operation.
    pub kind: ProbeKind,
    /// The bounded evidence from that runner.
    pub evidence: ProbeEvidence,
    /// Total elapsed time for this diagnostic.
    pub elapsed: Duration,
}

/// The context for one invocation of a [`ProbeRunner`].
#[derive(Debug)]
pub struct ProbeAttempt<'a> {
    origin: &'a ProbeOrigin,
    kind: &'a ProbeKind,
    call: &'a Call,
    start: Instant,
    limit: Duration,
}

impl ProbeAttempt<'_> {
    /// The origin to use.
    #[must_use]
    pub const fn origin(&self) -> &ProbeOrigin {
        self.origin
    }

    /// The single validated operation to perform.
    #[must_use]
    pub const fn kind(&self) -> &ProbeKind {
        self.kind
    }

    /// Time left until the earlier of the two limits.
    #[must_use]
    pub fn remaining(&self) -> Duration {
        let left = self.limit.saturating_sub(self.start.elapsed());
        self.call
            .remaining()
            .map_or(left, |caller| caller.min(left))
    }

    /// Checks the caller's cancellation and both time limits.
    ///
    /// # Errors
    ///
    /// Returns a cancellation or deadline problem without delivery evidence.
    /// A runner that has sent a request must add its delivery evidence.
    pub fn check(&self) -> Result<(), Problem> {
        self.call.check()?;
        if self.remaining().is_zero() {
            return Err(Problem::new(
                Class::Deadline,
                "bigip.diagnostic.deadline",
                "the diagnostic time limit expired",
            ));
        }
        Ok(())
    }
}

/// The explicitly supplied port for one blocking diagnostic.
pub trait ProbeRunner {
    /// Performs only the supplied operation. Use the exact origin, endpoint
    /// and limits. Return unsupported if the origin or operation is not
    /// available. Do not retry, follow redirects, select another resolver or
    /// destination, or disable peer verification. Treat DNS names as absolute.
    /// Check cancellation before dispatch and enforce the remaining time
    /// in I/O. The SDK cannot interrupt a runner that fails to return.
    ///
    /// # Errors
    ///
    /// Reports an unsupported route, a cancelled call, a timeout or a
    /// failure of the diagnostic. Redact native error text before returning it.
    fn run(&self, attempt: &ProbeAttempt<'_>) -> Result<ProbeEvidence, Problem>;
}

/// Runs one diagnostic from the program's host with the supplied runner.
///
/// # Errors
///
/// Returns cancellation, deadline, runner or invalid-evidence problems.
pub fn probe_host(
    call: &Call,
    runner: &dyn ProbeRunner,
    request: ProbeRequest,
) -> Result<ProbeReceipt, Problem> {
    execute(call, runner, ProbeOrigin::Host, request)
}

pub(crate) fn execute(
    call: &Call,
    runner: &dyn ProbeRunner,
    origin: ProbeOrigin,
    request: ProbeRequest,
) -> Result<ProbeReceipt, Problem> {
    if let ProbeOrigin::Device {
        plane: DevicePlane::Traffic { source, .. },
        ..
    } = &origin
        && !unicast(*source)
    {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.diagnostic.origin",
            "the diagnostic requires a unicast traffic source",
        ));
    }
    let start = Instant::now();
    let attempt = ProbeAttempt {
        origin: &origin,
        kind: &request.kind,
        call,
        start,
        limit: request.limit,
    };
    attempt.check()?;
    let evidence = runner.run(&attempt)?;
    attempt.check().map_err(|mut problem| {
        problem.delivery = Delivery::MaybeDelivered;
        problem
    })?;
    if !valid_evidence(&request, &evidence) {
        let mut problem = Problem::new(
            Class::Integrity,
            "bigip.diagnostic.evidence",
            "the runner evidence does not match the diagnostic or its limits",
        );
        problem.delivery = Delivery::MaybeDelivered;
        return Err(problem);
    }
    Ok(ProbeReceipt {
        origin,
        kind: request.kind,
        evidence,
        elapsed: start.elapsed(),
    })
}

fn unicast(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            !address.is_unspecified() && !address.is_multicast() && !address.is_broadcast()
        }
        IpAddr::V6(address) => address.to_ipv4_mapped().map_or_else(
            || !address.is_unspecified() && !address.is_multicast(),
            |mapped| unicast(mapped.into()),
        ),
    }
}

fn valid_name(name: &str) -> bool {
    let labels = name.strip_suffix('.').unwrap_or(name);
    labels.len() <= 253
        && labels.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn valid_path(path: &str) -> bool {
    path.len() <= 1_024
        && path.starts_with('/')
        && !path.starts_with("//")
        && path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/-._~".contains(&c))
}

fn valid_evidence(request: &ProbeRequest, evidence: &ProbeEvidence) -> bool {
    match (&request.kind, evidence) {
        (ProbeKind::Icmp(_), ProbeEvidence::Icmp(round_trip)) => {
            round_trip.is_none_or(|time| time <= request.limit)
        }
        (ProbeKind::Trace { address, max_hops }, ProbeEvidence::Trace { hops, reached }) => {
            hops.len() <= usize::from(*max_hops)
                && hops
                    .iter()
                    .flatten()
                    .all(|hop| hop.is_ipv4() == address.is_ipv4())
                && (!reached || hops.last() == Some(&Some(*address)))
        }
        (
            ProbeKind::Dns { record, .. },
            ProbeEvidence::Dns {
                status, addresses, ..
            },
        ) => {
            addresses.len() <= MAX_ANSWERS
                && (*status == DnsStatus::Answered || addresses.is_empty())
                && addresses
                    .iter()
                    .all(|ip| ip.is_ipv4() == (*record == AddressRecord::A))
                && !matches!(status, DnsStatus::Error(0 | 3))
        }
        (ProbeKind::HttpHead { .. }, ProbeEvidence::HttpStatus(status)) => {
            (200..=599).contains(status)
        }
        (ProbeKind::TlsHandshake { .. }, ProbeEvidence::Tls(_)) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, net::Ipv4Addr};

    use super::*;

    const TARGET: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const LIMIT: Duration = Duration::from_secs(2);

    struct Fixture {
        origin: ProbeOrigin,
        result: ProbeEvidence,
        calls: Cell<usize>,
    }

    impl ProbeRunner for Fixture {
        fn run(&self, attempt: &ProbeAttempt<'_>) -> Result<ProbeEvidence, Problem> {
            assert_eq!(attempt.origin(), &self.origin);
            assert!(attempt.remaining() <= LIMIT);
            self.calls.set(self.calls.get() + 1);
            Ok(self.result.clone())
        }
    }

    #[test]
    fn one_bounded_result_for_each_kind() {
        let endpoint = SocketAddr::new(TARGET, 443);
        let cases = [
            (ProbeKind::Icmp(TARGET), ProbeEvidence::Icmp(None)),
            (
                ProbeKind::Trace {
                    address: TARGET,
                    max_hops: 2,
                },
                ProbeEvidence::Trace {
                    hops: vec![None, Some(TARGET)],
                    reached: true,
                },
            ),
            (
                ProbeKind::Dns {
                    resolver: SocketAddr::new(TARGET, 53),
                    name: "app.example.".into(),
                    record: AddressRecord::A,
                },
                ProbeEvidence::Dns {
                    status: DnsStatus::Answered,
                    addresses: vec![TARGET],
                    truncated: false,
                },
            ),
            (
                ProbeKind::HttpHead {
                    endpoint,
                    name: "app.example".into(),
                    path: "/ready".into(),
                    scheme: HttpScheme::Https,
                },
                ProbeEvidence::HttpStatus(302),
            ),
            (
                ProbeKind::TlsHandshake {
                    endpoint,
                    name: "app.example".into(),
                },
                ProbeEvidence::Tls(TlsVersion::V1_3),
            ),
        ];
        for (kind, result) in cases {
            let runner = Fixture {
                origin: ProbeOrigin::Host,
                result,
                calls: Cell::new(0),
            };
            let request = ProbeRequest::new(kind.clone(), LIMIT).unwrap();
            let receipt = probe_host(&Call::new(), &runner, request).unwrap();
            assert_eq!(receipt.origin, runner.origin);
            assert_eq!(receipt.kind, kind);
            assert_eq!(receipt.evidence, runner.result);
            assert_eq!(runner.calls.get(), 1);
        }
    }

    #[test]
    fn invalid_targets_and_limits_do_not_construct_requests() {
        let endpoint = SocketAddr::new(TARGET, 443);
        for kind in [
            ProbeKind::Icmp(Ipv4Addr::BROADCAST.into()),
            ProbeKind::Icmp("::ffff:224.1.2.3".parse().unwrap()),
            ProbeKind::Trace {
                address: TARGET,
                max_hops: 33,
            },
            ProbeKind::Dns {
                resolver: SocketAddr::new(TARGET, 0),
                name: "app.example".into(),
                record: AddressRecord::A,
            },
            ProbeKind::TlsHandshake {
                endpoint,
                name: "app..example".into(),
            },
            ProbeKind::HttpHead {
                endpoint,
                name: "app.example".into(),
                path: "//wrong.example/?secret".into(),
                scheme: HttpScheme::Http,
            },
        ] {
            assert_eq!(
                ProbeRequest::new(kind, LIMIT).unwrap_err().class,
                Class::Invalid
            );
        }
        for limit in [Duration::ZERO, Duration::from_secs(31)] {
            assert!(ProbeRequest::new(ProbeKind::Icmp(TARGET), limit).is_err());
        }
    }

    #[test]
    fn caller_and_origin_refusals_precede_dispatch() {
        let runner = Fixture {
            origin: ProbeOrigin::Host,
            result: ProbeEvidence::Icmp(None),
            calls: Cell::new(0),
        };
        let request = ProbeRequest::new(ProbeKind::Icmp(TARGET), LIMIT).unwrap();
        let aborted = Call::new();
        aborted.cancel();
        for (call, class) in [
            (aborted, Class::Cancelled),
            (Call::within(Duration::ZERO), Class::Deadline),
        ] {
            let problem = probe_host(&call, &runner, request.clone()).unwrap_err();
            assert_eq!(problem.class, class);
            assert_eq!(problem.delivery, Delivery::NotSent);
        }
        let problem = execute(
            &Call::new(),
            &runner,
            ProbeOrigin::Device {
                authority: "east".into(),
                plane: DevicePlane::Traffic {
                    route_domain: 10,
                    source: Ipv4Addr::UNSPECIFIED.into(),
                },
            },
            request,
        )
        .unwrap_err();
        assert_eq!(problem.code, "bigip.diagnostic.origin");
        assert_eq!(runner.calls.get(), 0);
    }

    #[test]
    fn inconsistent_evidence_is_never_returned_as_a_receipt() {
        let kind = ProbeKind::Dns {
            resolver: SocketAddr::new(TARGET, 53),
            name: "app.example".into(),
            record: AddressRecord::A,
        };
        let request = ProbeRequest::new(kind, LIMIT).unwrap();
        for result in [
            ProbeEvidence::Icmp(None),
            ProbeEvidence::Dns {
                status: DnsStatus::Answered,
                addresses: vec![TARGET; 17],
                truncated: true,
            },
            ProbeEvidence::Dns {
                status: DnsStatus::Answered,
                addresses: vec!["2001:db8::1".parse().unwrap()],
                truncated: false,
            },
            ProbeEvidence::Dns {
                status: DnsStatus::NameError,
                addresses: vec![TARGET],
                truncated: false,
            },
        ] {
            let runner = Fixture {
                origin: ProbeOrigin::Host,
                result,
                calls: Cell::new(0),
            };
            let problem = probe_host(&Call::new(), &runner, request.clone()).unwrap_err();
            assert_eq!(problem.class, Class::Integrity);
            assert_eq!(problem.delivery, Delivery::MaybeDelivered);
            assert_eq!(runner.calls.get(), 1);
        }
    }

    #[test]
    fn the_probe_limit_applies_even_with_no_caller_deadline() {
        let start = Instant::now().checked_sub(Duration::from_secs(3)).unwrap();
        let kind = ProbeKind::Icmp(TARGET);
        let call = Call::new();
        let attempt = ProbeAttempt {
            origin: &ProbeOrigin::Host,
            kind: &kind,
            call: &call,
            start,
            limit: LIMIT,
        };
        assert_eq!(attempt.remaining(), Duration::ZERO);
        assert_eq!(
            attempt.check().unwrap_err().code,
            "bigip.diagnostic.deadline"
        );
    }

    #[test]
    fn caller_budget_and_cancellation_remain_visible_to_the_runner() {
        struct Cancel(Call);

        impl ProbeRunner for Cancel {
            fn run(&self, attempt: &ProbeAttempt<'_>) -> Result<ProbeEvidence, Problem> {
                assert!(attempt.remaining() <= Duration::from_secs(1));
                assert_eq!(attempt.kind(), &ProbeKind::Icmp(TARGET));
                self.0.cancel();
                assert_eq!(attempt.check().unwrap_err().class, Class::Cancelled);
                Ok(ProbeEvidence::Icmp(None))
            }
        }

        let call = Call::within(Duration::from_secs(1));
        let request = ProbeRequest::new(ProbeKind::Icmp(TARGET), LIMIT).unwrap();
        let problem = probe_host(&call, &Cancel(call.clone()), request).unwrap_err();
        assert_eq!(problem.class, Class::Cancelled);
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);
    }

    #[test]
    fn unsupported_origin_is_not_retried_or_replaced() {
        struct Refuse;
        impl ProbeRunner for Refuse {
            fn run(&self, attempt: &ProbeAttempt<'_>) -> Result<ProbeEvidence, Problem> {
                assert_eq!(
                    attempt.origin(),
                    &ProbeOrigin::Device {
                        authority: "east".into(),
                        plane: DevicePlane::Traffic {
                            route_domain: 10,
                            source: TARGET
                        },
                    }
                );
                Err(Problem::new(
                    Class::Unsupported,
                    "test.no-route",
                    "no traffic route",
                ))
            }
        }
        let origin = ProbeOrigin::Device {
            authority: "east".into(),
            plane: DevicePlane::Traffic {
                route_domain: 10,
                source: TARGET,
            },
        };
        let request = ProbeRequest::new(ProbeKind::Icmp(TARGET), LIMIT).unwrap();
        let problem = execute(&Call::new(), &Refuse, origin, request).unwrap_err();
        assert_eq!(problem.code, "test.no-route");
        assert_eq!(problem.delivery, Delivery::NotSent);
    }
}
