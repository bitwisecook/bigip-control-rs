// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A network with the route domain of BIG-IP.

use std::fmt;
use std::str::FromStr;

use bigip_object::{Address, Prefix};

/// An address and the number of its fixed bits, such as `10.0.0.0%5/8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Network {
    /// The address, with its route domain. It keeps the bits of a host.
    pub address: Address,
    /// The number of fixed bits.
    pub length: u8,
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
        })
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_keeps_its_route_domain() {
        for text in ["10.1.0.0/16", "10.1.2.3%5/8", "::/0", "2001:db8::%2/32"] {
            let network: Network = text.parse().expect(text);
            assert_eq!(network.to_string(), text);
        }
        assert_eq!("any".parse(), "0.0.0.0/0".parse::<Network>());
        assert_eq!("10.0.0.1".parse(), "10.0.0.1/32".parse::<Network>());
        for text in ["", "10.0.0.0/33", "10.0.0.0/", "web/8"] {
            assert!(text.parse::<Network>().is_err(), "{text}");
        }
    }
}
