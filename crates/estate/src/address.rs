// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{fmt, net::IpAddr, str::FromStr};

use bigip_object::Address;

use ipnet::IpNet;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// An address, its route domain and its port, such as `10.0.0.1%2:443`. The
/// port is optional, because a flow or a target can name only an address.
///
/// The address is the [`Address`] value of `bigip-object`, so an endpoint in an
/// estate compares equal to the same endpoint in a view.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Endpoint {
    /// The address and its route domain. A route domain of `None` means the
    /// default route domain of the partition, which can be different from `%0`.
    pub address: Address,
    pub port: Option<u16>,
}

impl Endpoint {
    #[must_use]
    pub const fn new(address: IpAddr, port: Option<u16>) -> Self {
        Self {
            address: Address {
                ip: address,
                route_domain: None,
            },
            port,
        }
    }

    /// The IP address, without its route domain.
    #[must_use]
    pub const fn ip(&self) -> IpAddr {
        self.address.ip
    }

    /// The endpoint of a view, if this endpoint has a port.
    #[must_use]
    pub fn endpoint(&self) -> Option<bigip_object::Endpoint> {
        Some(bigip_object::Endpoint {
            address: self.address,
            port: self.port?,
        })
    }
}

impl From<IpAddr> for Endpoint {
    fn from(address: IpAddr) -> Self {
        Self::new(address, None)
    }
}

impl From<Address> for Endpoint {
    fn from(address: Address) -> Self {
        Self {
            address,
            port: None,
        }
    }
}

impl From<bigip_object::Endpoint> for Endpoint {
    fn from(endpoint: bigip_object::Endpoint) -> Self {
        Self {
            address: endpoint.address,
            port: Some(endpoint.port),
        }
    }
}

impl PartialEq<bigip_object::Endpoint> for Endpoint {
    fn eq(&self, other: &bigip_object::Endpoint) -> bool {
        self.endpoint().as_ref() == Some(other)
    }
}

impl FromStr for Endpoint {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("{text:?} is not an address with an optional port");
        let (host, port) = if let Some(rest) = text.strip_prefix('[') {
            match rest.split_once(']').ok_or_else(bad)? {
                (host, "") => (host, None),
                (host, rest) => (host, Some(rest.strip_prefix(':').ok_or_else(bad)?)),
            }
        } else {
            match text.split_once(':') {
                Some((host, port)) if !port.contains(':') => (host, Some(port)),
                _ => (text, None),
            }
        };
        // The estate names an address by its digits, not by `any`.
        if host
            .split('%')
            .next()
            .is_some_and(|ip| ip.parse::<IpAddr>().is_err())
        {
            return Err(bad());
        }
        Ok(Self {
            address: host.parse().map_err(|_| bad())?,
            port: port.map(str::parse).transpose().map_err(|_| bad())?,
        })
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.port {
            Some(port) if self.address.ip.is_ipv6() => {
                write!(formatter, "[{}]:{port}", self.address)
            }
            Some(port) => write!(formatter, "{}:{port}", self.address),
            None => self.address.fmt(formatter),
        }
    }
}

/// A range of addresses: the [`bigip_object::Prefix`] value, with the text
/// form of an estate. A range of one address has no length in its text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Prefix(pub bigip_object::Prefix);

impl Prefix {
    /// The range as the type of the routing plane.
    pub(crate) fn net(&self) -> IpNet {
        IpNet::new(self.0.address, self.0.length).unwrap_or_else(|_| self.0.address.into())
    }

    /// The range holds every address of `range`.
    #[must_use]
    pub fn covers(&self, range: IpNet) -> bool {
        range.prefix_len() >= self.0.length && self.0.contains(range.network())
    }
}

impl FromStr for Prefix {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        text.parse().map(Self)
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl From<IpNet> for Prefix {
    fn from(prefix: IpNet) -> Self {
        Self(bigip_object::Prefix {
            address: prefix.addr(),
            length: prefix.prefix_len(),
        })
    }
}

impl From<IpAddr> for Prefix {
    fn from(address: IpAddr) -> Self {
        Self(bigip_object::Prefix::single(address))
    }
}

impl From<bigip_object::Prefix> for Prefix {
    fn from(prefix: bigip_object::Prefix) -> Self {
        Self(prefix)
    }
}

macro_rules! as_text {
    ($($name:ident),+) => {$(
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?
                    .parse()
                    .map_err(D::Error::custom)
            }
        }
    )+};
}
as_text!(Endpoint, Prefix);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_keep_their_text() {
        for text in [
            "10.0.0.1",
            "10.0.0.1:443",
            "10.0.0.1%2:443",
            "10.0.0.1%2",
            "10.0.0.1%0",
            "2001:db8::1",
            "[2001:db8::1%5]:443",
        ] {
            assert_eq!(text.parse::<Endpoint>().unwrap().to_string(), text);
        }
        for text in [
            "",
            "host:443",
            "10.0.0.1:",
            "10.0.0.1:99999",
            "[::1",
            "[::1]443",
            "10.0.0.1%x",
        ] {
            assert!(text.parse::<Endpoint>().is_err(), "{text}");
        }
    }
}
