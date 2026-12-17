// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the archive driver. An archive is read-only.

use std::sync::Arc;

use bigip_call::{Call, Class, Problem};
use bigip_transport::ByteSource;

use crate::{Batch, DeviceIdentity, ReadPlan, Source};

/// The archive codec over one byte source.
pub struct ArchiveCodec {
    bytes: Arc<dyn ByteSource>,
}

impl std::fmt::Debug for ArchiveCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveCodec")
            .field("source", &self.bytes.name())
            .finish()
    }
}

impl ArchiveCodec {
    /// A codec over the bytes of an archive.
    pub fn new(bytes: Arc<dyn ByteSource>) -> Self {
        Self { bytes }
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
        let opened = bigip_driver_archive::open(
            call,
            self.bytes.as_ref(),
            bigip_driver_archive::Open::default(),
        )?;
        Ok(crate::tmsh::read_text(
            &opened.set.text(),
            "/Common",
            plan,
            "archive",
        ))
    }
}
