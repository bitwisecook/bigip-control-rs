// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Common portable receipt wire values.

use std::time::Duration;

use serde::Deserialize;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub(crate) struct Digest(pub(crate) [u8; 32]);

impl TryFrom<String> for Digest {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let mut bytes = [0; 32];
        hex::decode_to_slice(&value, &mut bytes).map_err(|_| "expected a SHA-256 digest")?;
        Ok(Self(bytes))
    }
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct Nanos(pub(crate) u128);

impl TryFrom<String> for Nanos {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() > 29 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("expected unsigned decimal nanoseconds");
        }
        let nanos: u128 = value
            .parse()
            .map_err(|_| "expected unsigned decimal nanoseconds")?;
        if nanos > Duration::MAX.as_nanos() {
            return Err("nanoseconds exceed the supported range");
        }
        Ok(Self(nanos))
    }
}

impl Nanos {
    pub(crate) fn duration(&self) -> Duration {
        let seconds = u64::try_from(self.0 / 1_000_000_000).expect("decoded seconds fit in u64");
        let nanos = u32::try_from(self.0 % 1_000_000_000).expect("fraction fits in u32");
        Duration::new(seconds, nanos)
    }
}
