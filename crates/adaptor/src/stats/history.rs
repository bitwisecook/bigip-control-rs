// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded performance history from one member and one stable snapshot.

use std::io::{self, Write};
use std::num::{NonZeroU32, NonZeroUsize};

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use serde::{Deserialize, Serialize};

use crate::files::Digest;

/// A device-wide series. Its ID never identifies a path or a virtual server.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistorySource {
    DeviceThroughput,
    DeviceConnections,
}

/// One metric in the portable projection of a source.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryMetric {
    IngressBitsPerSecond,
    EgressBitsPerSecond,
    ActiveConnections,
    NewConnectionsPerSecond,
}

/// A device-wide source and its portable metric definitions.
///
/// Native observations describe one reviewed build. The provider reports the
/// actual interval and available metrics for each portable snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistorySourceInfo {
    pub id: HistorySource,
    pub metrics: &'static [HistoryMetric],
    /// Metadata observed in a scoped native inventory.
    pub native_observations: &'static [NativeHistoryObservation],
    /// Builds for which this SDK provides a built-in raw RRD route.
    pub native_builds: &'static [(&'static str, &'static str)],
}

/// One confirmed RRD file header and archive layout on an exact build.
/// This evidence does not establish a consistent snapshot or qualify a carrier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeHistoryObservation {
    pub version: &'static str,
    pub build: &'static str,
    pub basename: &'static str,
    /// The observed four-character RRD header version.
    pub header_version: &'static str,
    /// File size at the time of the inventory, in bytes.
    pub observed_bytes: u64,
    pub primary_step_seconds: u32,
    pub average_archives: &'static [RrdArchiveObservation],
}

/// One observed AVERAGE archive. Its interval is the primary step multiplied
/// by the primary data points per row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RrdArchiveObservation {
    pub primary_points_per_row: u32,
    pub rows: u32,
}

const DEVICE_AVERAGE_ARCHIVES: &[RrdArchiveObservation] = &[
    RrdArchiveObservation {
        primary_points_per_row: 1,
        rows: 1080,
    },
    RrdArchiveObservation {
        primary_points_per_row: 3,
        rows: 2880,
    },
    RrdArchiveObservation {
        primary_points_per_row: 6,
        rows: 10080,
    },
    RrdArchiveObservation {
        primary_points_per_row: 60,
        rows: 4320,
    },
];

/// Sources with documented BIG-IP device-level performance history.
pub const SOURCES: &[HistorySourceInfo] = &[
    HistorySourceInfo {
        id: HistorySource::DeviceThroughput,
        metrics: &[
            HistoryMetric::IngressBitsPerSecond,
            HistoryMetric::EgressBitsPerSecond,
        ],
        native_observations: &[NativeHistoryObservation {
            version: "21.1.0.4",
            build: "0.0.3",
            basename: "throughput",
            header_version: "0003",
            observed_bytes: 3_686_368,
            primary_step_seconds: 10,
            average_archives: DEVICE_AVERAGE_ARCHIVES,
        }],
        native_builds: &[],
    },
    HistorySourceInfo {
        id: HistorySource::DeviceConnections,
        metrics: &[
            HistoryMetric::ActiveConnections,
            HistoryMetric::NewConnectionsPerSecond,
        ],
        native_observations: &[NativeHistoryObservation {
            version: "21.1.0.4",
            build: "0.0.3",
            basename: "connections",
            header_version: "0003",
            observed_bytes: 2_506_912,
            primary_step_seconds: 10,
            average_archives: DEVICE_AVERAGE_ARCHIVES,
        }],
        native_builds: &[],
    },
];

/// The requested or returned representation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryFormat {
    /// A native RRD file, for which there is currently no qualified built-in route.
    NativeRrd,
    /// The JSON representation of [`PortableHistory`].
    PortableJsonV1,
}

/// An inclusive start and exclusive end, in UTC Unix seconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryWindow {
    pub start: u64,
    pub end: u64,
}

/// One history request with a maximum size for the encoded reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistoryRequest {
    pub source: HistorySource,
    pub format: HistoryFormat,
    pub window: HistoryWindow,
    pub max_bytes: NonZeroUsize,
}

/// The authority and exact member/build on which the operation is pinned.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoryOrigin {
    pub authority: String,
    pub device: DeviceIdentity,
}

/// How the provider established the snapshot's consistency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotConsistency {
    Consistent,
    Changed,
    Unverified,
}

/// The provider's evidence for the bytes it wrote to the bounded output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotReceipt {
    pub origin: HistoryOrigin,
    pub source: HistorySource,
    pub format: HistoryFormat,
    pub consistency: SnapshotConsistency,
    pub length: usize,
    pub digest: Digest,
}

/// A trusted, explicitly supplied provider on one pinned member.
///
/// An implementation must resolve only the typed source, operate read-only,
/// honour the request bounds, check the call and report the origin observed
/// on the same connection. Report `Unverified` unless the bytes came from a
/// consistent snapshot. Matching file names or lengths do not prove this.
pub trait HistoryProvider: Send + Sync {
    /// Identifies the member and exact software of this provider's connection.
    ///
    /// # Errors
    /// The connection or member could not be verified.
    fn origin(&self, call: &Call) -> Result<HistoryOrigin, Problem>;

    /// Copies one stable snapshot within the requested bounds.
    ///
    /// # Errors
    /// The provider cannot resolve, authenticate or export the source, the
    /// snapshot changes, or the output refuses a write.
    fn export(
        &self,
        call: &Call,
        origin: &HistoryOrigin,
        request: HistoryRequest,
        output: &mut dyn Write,
    ) -> Result<SnapshotReceipt, Problem>;
}

/// The consolidation function the provider used for the returned samples.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Consolidation {
    Average,
    Minimum,
    Maximum,
    Last,
}

/// A portable grid with one row per interval, in ascending time order.
///
/// The first row starts at `window.start`. Each row has one value per
/// metric in the declared order. An unknown sample has the JSON value `null`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortableHistory {
    pub window: HistoryWindow,
    pub step_seconds: NonZeroU32,
    pub metrics: Vec<HistoryMetric>,
    pub consolidation: Consolidation,
    pub last_update: Option<u64>,
    /// Whether the provider resampled the source to produce this grid.
    pub resampled: bool,
    pub rows: Vec<Vec<Option<f64>>>,
}

/// A checked export and its actual time coverage.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryExport {
    pub receipt: SnapshotReceipt,
    pub history: PortableHistory,
    /// True if the returned grid covers the requested interval. Individual
    /// cells can remain unknown.
    pub covers_window: bool,
}

/// Reads one history snapshot from an explicit provider.
///
/// # Errors
/// Invalid bounds and unsupported raw formats are refused before the
/// provider is used. A changed origin or snapshot, a byte limit violation,
/// or malformed portable data leaves no export.
pub fn read(
    call: &Call,
    expected: &HistoryOrigin,
    request: HistoryRequest,
    provider: &dyn HistoryProvider,
) -> Result<HistoryExport, Problem> {
    if request.format == HistoryFormat::NativeRrd {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.history.native-unqualified",
            "no built-in member-bound RRD snapshot route is qualified",
        ));
    }
    if request.window.start >= request.window.end
        || expected.authority.is_empty()
        || expected.device.member.is_empty()
        || expected.device.version.is_empty()
        || expected.device.build.is_empty()
    {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.history.request",
            "history requires one identified member/build and a non-empty time window",
        ));
    }
    let source = SOURCES
        .iter()
        .find(|source| source.id == request.source)
        .ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.history.source",
                "the history source is not registered",
            )
        })?;
    call.check()?;
    verify_origin(expected, &provider.origin(call)?)?;
    call.check()?;
    let mut output = BoundedBytes {
        bytes: Vec::new(),
        limit: request.max_bytes.get(),
        exceeded: false,
    };
    let receipt = provider.export(call, expected, request, &mut output);
    if output.exceeded {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.history.byte-limit",
            "the snapshot exceeds the encoded byte limit",
        )
        .delivered(Delivery::Answered));
    }
    let receipt = receipt?;
    call.check()
        .map_err(|problem| problem.delivered(Delivery::Answered))?;
    verify_origin(expected, &receipt.origin)?;
    verify_origin(expected, &provider.origin(call)?)?;
    call.check()
        .map_err(|problem| problem.delivered(Delivery::Answered))?;
    if receipt.consistency != SnapshotConsistency::Consistent {
        return Err(integrity(
            "bigip.history.snapshot",
            "the provider did not establish a consistent snapshot",
        ));
    }
    if receipt.source != request.source
        || receipt.format != request.format
        || receipt.length != output.bytes.len()
        || receipt.digest != Digest::of(&output.bytes)
    {
        return Err(integrity(
            "bigip.history.receipt",
            "the snapshot receipt does not match the requested source and returned bytes",
        ));
    }
    let portable_error = || {
        integrity(
            "bigip.history.portable",
            "the portable snapshot has an invalid time grid or metric",
        )
    };
    let history: PortableHistory =
        serde_json::from_slice(&output.bytes).map_err(|_| portable_error())?;
    let window = history.window;
    let distinct_metrics = history.metrics.iter().enumerate().all(|(index, metric)| {
        source.metrics.contains(metric) && !history.metrics[..index].contains(metric)
    });
    let span = u64::try_from(history.rows.len())
        .ok()
        .and_then(|rows| rows.checked_mul(u64::from(history.step_seconds.get())));
    if window.start >= window.end
        || window.start < request.window.start
        || window.end > request.window.end
        || window.end.checked_sub(window.start) != span
        || history.metrics.is_empty()
        || !distinct_metrics
        || history
            .rows
            .iter()
            .any(|row| row.len() != history.metrics.len())
    {
        return Err(portable_error());
    }
    Ok(HistoryExport {
        receipt,
        covers_window: window == request.window,
        history,
    })
}

fn verify_origin(expected: &HistoryOrigin, observed: &HistoryOrigin) -> Result<(), Problem> {
    if expected != observed {
        return Err(integrity(
            "bigip.history.origin",
            "the history provider answered for a different authority, member or build",
        ));
    }
    Ok(())
}

fn integrity(code: &str, message: &str) -> Problem {
    Problem::new(Class::Integrity, code, message).delivered(Delivery::Answered)
}

struct BoundedBytes {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl Write for BoundedBytes {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.exceeded || data.len() > self.limit - self.bytes.len() {
            self.exceeded = true;
            return Err(io::Error::other("history snapshot exceeded the byte limit"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
