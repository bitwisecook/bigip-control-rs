// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A network with the route domain of BIG-IP.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use bigip_object::{Address, Prefix};

/// An address and the number of its fixed bits, such as `10.0.0.0%5/8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Network {
    /// The address, with its route domain. It keeps the bits of a host.
    pub address: Address,
    /// The number of fixed bits.
    pub length: u8,
    /// Whether the text has no length, as in `10.0.0.1` and `any`. BIG-IP keeps `10.0.0.1` and
    /// `10.0.0.1/32` as two entries of a list, so they are not equal.
    pub bare: bool,
}

impl Network {
    /// The addresses without the route domain, for a test such as `contains`.
    #[must_use]
    pub fn prefix(&self) -> Prefix {
        Prefix {
            address: self.address.ip,
            length: self.length,
        }
    }
}

impl FromStr for Network {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("{text:?} is not a network");
        let (address, length) = match text.split_once('/') {
            Some((address, length)) => (address, Some(length)),
            None => (text, None),
        };
        let any = address
            .split('%')
            .next()
            .is_some_and(|ip| ip.starts_with("any"));
        let address: Address = address.parse()?;
        let most = Prefix::single(address.ip).length;
        let length = match length {
            Some(length) => length.parse().ok().filter(|length| *length <= most),
            None => Some(if any { 0 } else { most }),
        };
        Ok(Self {
            address,
            length: length.ok_or_else(bad)?,
            bare: !text.contains('/'),
        })
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let any = match self.address.ip {
            IpAddr::V4(ip) if ip.is_unspecified() => "any",
            IpAddr::V6(ip) if ip.is_unspecified() => "any6",
            _ => "",
        };
        if self.bare && self.length == Prefix::single(self.address.ip).length {
            return self.address.fmt(f);
        }
        if self.bare && self.length == 0 && !any.is_empty() {
            f.write_str(any)?;
            return self
                .address
                .route_domain
                .map_or(Ok(()), |id| write!(f, "%{id}"));
        }
        write!(f, "{}/{}", self.address, self.length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_keeps_its_text() {
        for text in [
            "10.1.0.0/16",
            "10.1.2.3%5/8",
            "::/0",
            "2001:db8::%2/32",
            "10.0.0.1",
            "10.0.0.1%5",
            "10.0.0.1/32",
            "0.0.0.0",
            "any",
            "any6%2",
        ] {
            let network: Network = text.parse().expect(text);
            assert_eq!(network.to_string(), text);
        }
        let one: Network = "10.0.0.1".parse().expect("one address");
        let same: Network = "10.0.0.1/32".parse().expect("the same address");
        assert_eq!(one.prefix(), same.prefix());
        assert_ne!(one, same);
        for text in ["", "10.0.0.0/33", "10.0.0.0/", "web/8"] {
            assert!(text.parse::<Network>().is_err(), "{text}");
        }
    }
}
