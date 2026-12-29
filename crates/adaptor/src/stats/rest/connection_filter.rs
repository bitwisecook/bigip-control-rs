// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::BTreeMap, net::IpAddr, num::NonZeroUsize, time::SystemTime};

use bigip_call::{Class, Delivery, DeviceIdentity, Problem};
use bigip_conf_tree::value::IPAddress;
use serde::{Deserialize, Serialize};

use super::{Connection, Endpoint};

/// The endpoint's role on the connection's client or origin leg.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionEnd {
    /// The external source (client-side client).
    Client,
    /// The device listener (client-side server).
    Listener,
    /// The appliance source after translation (server-side client).
    TranslatedSource,
    /// The selected origin (server-side server).
    Origin,
}

impl ConnectionEnd {
    fn native(self) -> &'static str {
        match self {
            Self::Client => "cs-client",
            Self::Listener => "cs-server",
            Self::TranslatedSource => "ss-client",
            Self::Origin => "ss-server",
        }
    }

    fn endpoint(self, row: &Connection) -> Option<&Endpoint> {
        match self {
            Self::Client => Some(&row.client),
            Self::Listener => Some(&row.listener),
            Self::TranslatedSource => row.appliance.as_ref(),
            Self::Origin => row.origin.as_ref(),
        }
    }
}

/// Matches one endpoint by address, port, or both. An explicit route domain
/// must appear in the evidence. Without one, the SDK keeps the domain of every
/// returned row and does not infer coverage across route domains.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum EndpointMatch {
    Address {
        ip: IpAddr,
        route_domain: Option<u32>,
    },
    Port {
        port: u16,
    },
    Socket {
        ip: IpAddr,
        route_domain: Option<u32>,
        port: u16,
    },
}

impl EndpointMatch {
    fn address(self) -> Option<IPAddress> {
        match self {
            Self::Address { ip, route_domain }
            | Self::Socket {
                ip, route_domain, ..
            } => Some(IPAddress::new(ip, route_domain)),
            Self::Port { .. } => None,
        }
    }

    fn port(self) -> Option<u16> {
        match self {
            Self::Port { port } | Self::Socket { port, .. } => Some(port),
            Self::Address { .. } => None,
        }
    }

    fn matches(self, endpoint: &Endpoint) -> bool {
        self.port().is_none_or(|port| endpoint.port == Some(port))
            && self.address().is_none_or(|address| {
                address.addr == endpoint.address.addr
                    && address
                        .route_domain
                        .is_none_or(|id| endpoint.address.route_domain == Some(id))
            })
    }
}

/// A bounded, conjunctive connection lookup on one device.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionLookup {
    endpoints: BTreeMap<ConnectionEnd, EndpointMatch>,
    max_rows: NonZeroUsize,
}

impl ConnectionLookup {
    /// Starts a lookup with one endpoint filter and a positive row budget.
    #[must_use]
    pub fn new(end: ConnectionEnd, filter: EndpointMatch, max_rows: NonZeroUsize) -> Self {
        Self {
            endpoints: BTreeMap::from([(end, filter)]),
            max_rows,
        }
    }

    /// Sets the filter for another endpoint role, or replaces that role's filter.
    #[must_use]
    pub fn with_endpoint(mut self, end: ConnectionEnd, filter: EndpointMatch) -> Self {
        self.endpoints.insert(end, filter);
        self
    }

    /// The endpoint filters, each of which must hold.
    #[must_use]
    pub fn endpoints(&self) -> &BTreeMap<ConnectionEnd, EndpointMatch> {
        &self.endpoints
    }

    /// The maximum number of rows accepted from the device.
    #[must_use]
    pub fn max_rows(&self) -> NonZeroUsize {
        self.max_rows
    }

    /// Validates the filter before any request, including session identification.
    /// # Errors
    /// A missing selector or a zero port.
    pub fn validate(&self) -> Result<(), Problem> {
        if self.endpoints.is_empty()
            || self
                .endpoints
                .values()
                .any(|filter| filter.port() == Some(0))
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                "a connection lookup needs a filter and any port must be positive",
            )
            .delivered(Delivery::NotSent));
        }
        Ok(())
    }

    pub(super) fn options(&self) -> String {
        let mut words = Vec::with_capacity(self.endpoints.len() * 4 + 1);
        for (&end, &filter) in &self.endpoints {
            if let Some(address) = filter.address() {
                words.push(format!("{}-addr", end.native()));
                words.push(address.to_string());
            }
            if let Some(port) = filter.port() {
                words.push(format!("{}-port", end.native()));
                words.push(port.to_string());
            }
        }
        words.push("all-properties".into());
        words.join(",")
    }

    pub(super) fn matches(&self, row: &Connection) -> bool {
        self.endpoints.iter().all(|(end, filter)| {
            end.endpoint(row)
                .is_some_and(|endpoint| filter.matches(endpoint))
        })
    }
}

/// One device's response, attributable to its physical member and exact filter.
/// `read_started_at` is the caller's clock. An empty table is a no-match
/// observation within the queried scope. A warning can limit what it proves.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConnectionLookupSample {
    pub device: DeviceIdentity,
    pub query: ConnectionLookup,
    pub read_started_at: SystemTime,
    pub connections: Vec<Connection>,
    pub warning: Option<String>,
}
