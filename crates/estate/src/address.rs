// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    str::FromStr,
};

use ipnet::IpNet;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// An address, its route domain and its port, such as `10.0.0.1%2:443`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Endpoint {
    pub address: IpAddr,
    /// `None` if the text has no `%`. The address is then in the default route
    /// domain of its partition, which can be different from `%0`.
    pub route_domain: Option<u32>,
    pub port: Option<u16>,
}

impl Endpoint {
    #[must_use]
    pub const fn new(address: IpAddr, port: Option<u16>) -> Self {
        Self {
            address,
            route_domain: None,
            port,
        }
    }
}

impl From<IpAddr> for Endpoint {
    fn from(address: IpAddr) -> Self {
        Self::new(address, None)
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
        let (address, domain) = match host.split_once('%') {
            Some((address, domain)) => (address, Some(domain)),
            None => (host, None),
        };
        Ok(Self {
            address: address.parse().map_err(|_| bad())?,
            route_domain: domain.map(str::parse).transpose().map_err(|_| bad())?,
            port: port.map(str::parse).transpose().map_err(|_| bad())?,
        })
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            address,
            route_domain,
            ..
        } = self;
        let host = match route_domain {
            Some(id) => format!("{address}%{id}"),
            None => address.to_string(),
        };
        match self.port {
            Some(port) if self.address.is_ipv6() => write!(formatter, "[{host}]:{port}"),
            Some(port) => write!(formatter, "{host}:{port}"),
            None => formatter.write_str(&host),
        }
    }
}

/// A range of addresses. A range of one address has no length in its text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Prefix(pub IpNet);

impl FromStr for Prefix {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let address = text.parse::<IpAddr>().map(IpNet::from);
        address
            .or_else(|_| text.parse())
            .map(Self)
            .map_err(|_| format!("{text:?} is not a prefix or an address"))
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.prefix_len() == self.0.max_prefix_len() {
            self.0.addr().fmt(formatter)
        } else {
            self.0.fmt(formatter)
        }
    }
}

impl From<IpNet> for Prefix {
    fn from(prefix: IpNet) -> Self {
        Self(prefix)
    }
}

impl From<IpAddr> for Prefix {
    fn from(address: IpAddr) -> Self {
        Self(address.into())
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

/// Moves an address from one range to the same place in another range. The two
/// ranges must have the same size.
pub(crate) fn translate(address: IpAddr, from: IpNet, to: IpNet) -> IpAddr {
    let offset = bits(address).wrapping_sub(bits(from.network()));
    let moved = bits(to.network()).wrapping_add(offset);
    match to {
        IpNet::V4(_) => {
            u32::try_from(moved).map_or(address, |bits| Ipv4Addr::from_bits(bits).into())
        }
        IpNet::V6(_) => Ipv6Addr::from_bits(moved).into(),
    }
}

/// How many bits of an address are free in a range.
pub(crate) fn host_bits(prefix: IpNet) -> u8 {
    prefix.max_prefix_len() - prefix.prefix_len()
}

fn bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => address.to_bits().into(),
        IpAddr::V6(address) => address.to_bits(),
    }
}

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

    #[test]
    fn a_translation_keeps_the_place_in_the_range() {
        let moved = |address: &str, from: &str, to: &str| {
            translate(
                address.parse().unwrap(),
                from.parse().unwrap(),
                to.parse().unwrap(),
            )
            .to_string()
        };
        assert_eq!(
            moved("203.0.113.10", "203.0.113.0/28", "10.0.0.0/28"),
            "10.0.0.10"
        );
        assert_eq!(
            moved("2001:db8::a", "2001:db8::/124", "10.0.0.16/28"),
            "10.0.0.26"
        );
        assert_eq!(
            moved("255.255.255.255", "255.255.255.0/24", "10.0.0.0/24"),
            "10.0.0.255"
        );
    }
}
