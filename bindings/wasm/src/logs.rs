// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Log evidence for an explicitly provisioned browser source.

use std::time::{Duration, SystemTime};

use bigip_control::{
    Class, DeviceIdentity, Problem,
    logs::{LogOrigin, LogReader, LogSource, MAX_FRAME_BYTES},
};
use bigip_control_protocol::logs::LogRow;
use wasm_bindgen::prelude::*;

fn invalid(message: &str) -> JsValue {
    let error = Problem::new(Class::Invalid, "bigip.wasm.argument", message).into();
    JsValue::from_str(&bigip_control::record::record(&error).to_string())
}

fn time(received_at_ms: u64) -> Result<SystemTime, JsValue> {
    SystemTime::UNIX_EPOCH
        .checked_add(Duration::from_millis(received_at_ms))
        .ok_or_else(|| invalid("log receipt time is outside the platform range"))
}

fn encode(rows: &[LogRow]) -> Result<String, JsValue> {
    serde_json::to_string(rows).map_err(|error| JsValue::from(JsError::new(&error.to_string())))
}

/// A native Wasm log reader. The host provides all bytes and source identity.
#[derive(Debug)]
#[wasm_bindgen]
pub struct NativeLogReader(LogReader);

#[wasm_bindgen]
impl NativeLogReader {
    /// Starts a reader at a newline-framed record boundary.
    ///
    /// # Errors
    /// The source and device identity must be supplied by the host.
    #[wasm_bindgen(constructor)]
    pub fn new(
        source: &str,
        authority: String,
        member: String,
        version: String,
        build: String,
    ) -> Result<NativeLogReader, JsValue> {
        let source = match source {
            "audit" => LogSource::Audit,
            "ltm" => LogSource::Ltm,
            _ => return Err(invalid("unknown log source")),
        };
        if [&authority, &member, &version, &build]
            .iter()
            .any(|value| value.is_empty() || value.contains('\0'))
        {
            return Err(invalid(
                "log origin fields require nonempty text without NUL",
            ));
        }
        Ok(Self(LogReader::new(LogOrigin {
            source,
            authority,
            device: DeviceIdentity {
                member,
                version,
                build,
            },
        })))
    }

    /// Returns wire evidence for one bounded chunk.
    ///
    /// # Errors
    /// A chunk over 16 KiB or an unrepresentable receipt time is refused before consumption.
    pub fn push(&mut self, data: &[u8], received_at_ms: u64) -> Result<String, JsValue> {
        if data.len() > MAX_FRAME_BYTES {
            return Err(invalid("log chunk exceeds 16 KiB"));
        }
        let mut rows = Vec::new();
        self.0
            .push(time(received_at_ms)?, data, |event| rows.push(event.into()));
        encode(&rows)
    }

    /// Discards an incomplete record and returns a single gap.
    ///
    /// # Errors
    /// The receipt time must be representable.
    pub fn interrupted(&mut self, received_at_ms: u64) -> Result<String, JsValue> {
        encode(&[self.0.interrupted(time(received_at_ms)?).into()])
    }
}
