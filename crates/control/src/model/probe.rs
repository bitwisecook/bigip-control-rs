// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Where a monitor sends its probes.

use std::fmt;
use std::str::FromStr;

use bigip_object::Address;

/// Where a monitor sends its probes, such as `*:80` or `192.0.2.5:*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProbeTarget {
    /// The address, or `None` for the address of the member or the node that uses the monitor.
    pub address: Option<Address>,
    /// The port, or `None` for the port of the member, and for a monitor without ports.
    pub port: Option<u16>,
    /// Whether the text has no port, as in `*` and `192.0.2.5`. A monitor such as `icmp` has such
    /// a text, and no port.
    pub bare: bool,
}

impl ProbeTarget {
    /// A target with a port in its text.
    #[must_use]
    pub const fn new(address: Option<Address>, port: Option<u16>) -> Self {
        Self {
            address,
            port,
            bare: false,
        }
    }

    /// A target of a monitor without ports.
    #[must_use]
    pub const fn host(address: Option<Address>) -> Self {
        Self {
            address,
            port: None,
            bare: true,
        }
    }
}

impl FromStr for ProbeTarget {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let found: bigip_object::ProbeTarget = text.parse()?;
        let leaf = text.rsplit('/').next().unwrap_or(text);
        Ok(Self {
            address: found.address,
            port: found.port,
            bare: leaf == "*" || leaf.parse::<Address>().is_ok(),
        })
    }
}

impl fmt::Display for ProbeTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.address {
            Some(address) => address.fmt(f)?,
            None => f.write_str("*")?,
        }
        if self.bare {
            return Ok(());
        }
        let six = self.address.is_some_and(|address| address.ip.is_ipv6());
        f.write_str(if six { "." } else { ":" })?;
        match self.port {
            Some(port) => port.fmt(f),
            None => f.write_str("*"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_keeps_its_parts() {
        for text in [
            "*:*",
            "*:80",
            "*",
            "192.0.2.5",
            "192.0.2.5%2:*",
            "192.0.2.5:443",
            "2001:db8::5.443",
            "2001:db8::5.*",
            "2001:db8::5",
        ] {
            let target: ProbeTarget = text.parse().expect(text);
            assert_eq!(target.to_string(), text);
        }
        let six: ProbeTarget = "*.80".parse().expect("the IPv6 form");
        assert_eq!(six, ProbeTarget::new(None, Some(80)));
        for text in ["", "web", "*:http", "192.0.2.5:70000"] {
            assert!(text.parse::<ProbeTarget>().is_err(), "{text}");
        }
    }
}
