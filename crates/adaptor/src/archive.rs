// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the archive driver. An archive is read-only.

use std::sync::Arc;

use bigip_call::{Call, Class, Problem};
use bigip_driver_archive::{Format, PassphraseProvider};
use bigip_transport::ByteSource;

use crate::{Batch, DeviceIdentity, Reach, ReadPlan, Source};

/// The archive codec over one byte source.
pub struct ArchiveCodec {
    bytes: Arc<dyn ByteSource>,
    format: Option<Format>,
    passphrase: Option<String>,
}

impl std::fmt::Debug for ArchiveCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveCodec")
            .field("source", &self.bytes.name())
            .field("format", &self.format)
            .field("passphrase", &self.passphrase.is_some())
            .finish()
    }
}

impl ArchiveCodec {
    /// A codec over the bytes of an archive.
    pub fn new(bytes: Arc<dyn ByteSource>) -> Self {
        Self {
            bytes,
            format: None,
            passphrase: None,
        }
    }

    /// The format that the caller expects. Without it, the driver finds it.
    #[must_use]
    pub fn format(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    /// The passphrase of an encrypted UCS.
    #[must_use]
    pub fn passphrase(mut self, passphrase: &str) -> Self {
        self.passphrase = Some(passphrase.to_owned());
        self
    }
}

impl Source for ArchiveCodec {
    fn identity(&self, _call: &Call) -> Result<DeviceIdentity, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.archive.identity",
            "an archive has no live identity",
        ))
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let passphrase = self.passphrase.clone();
        let give = move || Ok(passphrase.clone().unwrap_or_default());
        let open = bigip_driver_archive::Open {
            format: self.format,
            passphrase: self
                .passphrase
                .is_some()
                .then_some(&give as &PassphraseProvider<'_>),
        };
        let opened = bigip_driver_archive::open(call, self.bytes.as_ref(), open)?;
        // The text holds every object of the configuration, so a read of
        // kinds gives all of them, and the links between them.
        let mut plan = plan.clone();
        if !plan.kinds.is_empty() {
            plan.kinds = crate::schema()
                .kinds()
                .map(|known| known.kind.clone())
                .collect();
        }
        let mut batch = crate::tmsh::read_text(&opened.set.text(), "/Common", &plan, "archive");
        batch.reach = match opened.set.format {
            _ if plan.kinds.is_empty() => Reach::Kinds,
            Format::Ucs => Reach::Archive,
            _ => Reach::Text,
        };
        Ok(batch)
    }
}
