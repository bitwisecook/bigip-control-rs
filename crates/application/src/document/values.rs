// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The values that occur in more than one class.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// An address, with a route domain and a prefix if they are there, such as
/// `192.0.2.5%1/24`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Address {
    pub ip: IpAddr,
    pub route_domain: Option<u16>,
    /// The number of bits. A mask such as `255.255.255.0` also gives it.
    pub prefix: Option<u8>,
}

impl From<IpAddr> for Address {
    fn from(ip: IpAddr) -> Self {
        Self {
            ip,
            route_domain: None,
            prefix: None,
        }
    }
}

impl From<Address> for String {
    fn from(address: Address) -> Self {
        address.to_string()
    }
}

impl TryFrom<String> for Address {
    type Error = NotAnAddress;

    fn try_from(text: String) -> Result<Self, NotAnAddress> {
        text.parse()
    }
}

/// The text is not an address. The error does not show the text.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("expected an address, such as 192.0.2.5%1/24")]
pub struct NotAnAddress;

impl FromStr for Address {
    type Err = NotAnAddress;

    fn from_str(text: &str) -> Result<Self, NotAnAddress> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let (ip, domain) = match address.split_once('%') {
            Some((ip, domain)) => (ip, Some(domain)),
            None => (address, None),
        };
        let ip: IpAddr = ip.parse().map_err(|_| NotAnAddress)?;
        let route_domain = domain.map(str::parse).transpose();
        Ok(Self {
            ip,
            route_domain: route_domain.map_err(|_| NotAnAddress)?,
            prefix: prefix
                .map(|text| bits(ip, text).ok_or(NotAnAddress))
                .transpose()?,
        })
    }
}

fn bits(ip: IpAddr, text: &str) -> Option<u8> {
    let most = if ip.is_ipv4() { 32 } else { 128 };
    if let Ok(bits) = text.parse::<u8>() {
        return (bits <= most).then_some(bits);
    }
    let (ones, zeros) = match (ip, text.parse().ok()?) {
        (IpAddr::V4(_), IpAddr::V4(mask)) => {
            let mask = u32::from(mask);
            (mask.leading_ones(), mask.trailing_zeros())
        }
        (IpAddr::V6(_), IpAddr::V6(mask)) => {
            let mask = u128::from(mask);
            (mask.leading_ones(), mask.trailing_zeros())
        }
        _ => return None,
    };
    (ones + zeros == u32::from(most)).then_some(u8::try_from(ones).ok()?)
}

impl fmt::Display for Address {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.ip)?;
        if let Some(domain) = self.route_domain {
            write!(formatter, "%{domain}")?;
        }
        if let Some(prefix) = self.prefix {
            write!(formatter, "/{prefix}")?;
        }
        Ok(())
    }
}

/// A secret of the document. Its debug text does not show it.
#[derive(Clone, Eq, PartialEq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    /// The secret itself.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for Secret {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(hidden)")
    }
}

/// A value with a secret in it. Its debug text does not show it.
#[derive(Clone, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Hidden<T>(pub T);

impl<T> std::ops::Deref for Hidden<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> std::ops::DerefMut for Hidden<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> From<T> for Hidden<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

impl<T> fmt::Debug for Hidden<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Hidden(..)")
    }
}
