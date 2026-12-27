// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Provider {
    before: HistoryOrigin,
    after: HistoryOrigin,
    receipt: SnapshotReceipt,
    data: Vec<u8>,
    checks: AtomicUsize,
    exports: AtomicUsize,
}

impl Provider {
    fn new() -> Self {
        let origin = HistoryOrigin {
            authority: "lab".into(),
            device: DeviceIdentity {
                member: "machineId:lab".into(),
                version: "21.1.0.4".into(),
                build: "0.0.3".into(),
            },
        };
        let data = br#"{
          "window":{"start":100,"end":120},"step_seconds":10,
          "metrics":["active-connections","new-connections-per-second"],
          "consolidation":"average","last_update":123,"resampled":false,
          "rows":[[5.0,null],[7.0,2.0]]
        }"#
        .to_vec();
        let receipt = SnapshotReceipt {
            origin: origin.clone(),
            source: HistorySource::DeviceConnections,
            format: HistoryFormat::PortableJsonV1,
            consistency: SnapshotConsistency::Consistent,
            length: data.len(),
            digest: Digest::of(&data),
        };
        Self {
            before: origin.clone(),
            after: origin,
            receipt,
            data,
            checks: AtomicUsize::new(0),
            exports: AtomicUsize::new(0),
        }
    }

    fn request(&self) -> HistoryRequest {
        HistoryRequest {
            source: HistorySource::DeviceConnections,
            format: HistoryFormat::PortableJsonV1,
            window: HistoryWindow {
                start: 100,
                end: 120,
            },
            max_bytes: self.data.len().try_into().unwrap(),
        }
    }

    fn read(&self, request: HistoryRequest) -> Result<HistoryExport, Problem> {
        read(&Call::new(), &self.receipt.origin, request, self)
    }
}

impl HistoryProvider for Provider {
    fn origin(&self, _: &Call) -> Result<HistoryOrigin, Problem> {
        if self.checks.fetch_add(1, Ordering::SeqCst) == 0 {
            Ok(self.before.clone())
        } else {
            Ok(self.after.clone())
        }
    }

    fn export(
        &self,
        _: &Call,
        origin: &HistoryOrigin,
        request: HistoryRequest,
        output: &mut dyn Write,
    ) -> Result<SnapshotReceipt, Problem> {
        self.exports.fetch_add(1, Ordering::SeqCst);
        assert_eq!(*origin, self.before);
        assert_eq!(request.source, HistorySource::DeviceConnections);
        let (first, rest) = self.data.split_at(self.data.len() / 2);
        output.write_all(first).unwrap();
        // A provider that ignores the limit error still cannot produce a receipt.
        let _ = output.write_all(rest);
        Ok(self.receipt.clone())
    }
}

#[test]
fn read_preserves_unknowns_identity_interval_and_digest() {
    let provider = Provider::new();
    let export = provider.read(provider.request()).unwrap();
    assert!(export.covers_window);
    assert_eq!(export.history.step_seconds.get(), 10);
    assert_eq!(
        export.history.rows,
        [[Some(5.), None], [Some(7.), Some(2.)]]
    );
    assert_eq!(export.history.last_update, Some(123));
    assert_eq!(export.receipt, provider.receipt);
    assert_eq!(provider.checks.load(Ordering::SeqCst), 2);
    assert_eq!(provider.exports.load(Ordering::SeqCst), 1);
}

#[test]
fn read_reports_a_partial_window_and_resampling() {
    let mut provider = Provider::new();
    let mut history: PortableHistory = serde_json::from_slice(&provider.data).unwrap();
    history.resampled = true;
    provider.data = serde_json::to_vec(&history).unwrap();
    provider.receipt.digest = Digest::of(&provider.data);
    provider.receipt.length = provider.data.len();
    let request = HistoryRequest {
        window: HistoryWindow {
            start: 90,
            end: 130,
        },
        ..provider.request()
    };
    let export = provider.read(request).unwrap();
    assert!(!export.covers_window);
    assert!(export.history.resampled);
    assert_eq!(
        export.history.window,
        HistoryWindow {
            start: 100,
            end: 120
        }
    );
}

#[test]
fn native_invalid_and_cancelled_requests_never_touch_the_provider() {
    let provider = Provider::new();
    assert!(SOURCES.iter().all(|source| source.native_builds.is_empty()));
    for (source, basename, bytes) in [
        (&SOURCES[0], "throughput", 3_686_368),
        (&SOURCES[1], "connections", 2_506_912),
    ] {
        let [observed] = source.native_observations else {
            panic!("expected one exact-build observation");
        };
        assert_eq!((observed.version, observed.build), ("21.1.0.4", "0.0.3"));
        assert_eq!(
            (observed.basename, observed.observed_bytes),
            (basename, bytes)
        );
        assert_eq!(observed.header_version, "0003");
        assert_eq!(
            observed
                .average_archives
                .iter()
                .map(|archive| observed.primary_step_seconds
                    * archive.primary_points_per_row
                    * archive.rows)
                .collect::<Vec<_>>(),
            [10_800, 86_400, 604_800, 2_592_000],
        );
    }
    let request = provider.request();
    let native = HistoryRequest {
        format: HistoryFormat::NativeRrd,
        ..request
    };
    let invalid = HistoryRequest {
        window: HistoryWindow { start: 42, end: 42 },
        ..request
    };
    for (request, code) in [
        (native, "bigip.history.native-unqualified"),
        (invalid, "bigip.history.request"),
    ] {
        let problem = provider.read(request).unwrap_err();
        assert_eq!(problem.code, code);
        assert_eq!(problem.delivery, Delivery::NotSent);
    }
    let call = Call::new();
    call.cancel();
    assert_eq!(
        read(&call, &provider.before, request, &provider)
            .unwrap_err()
            .class,
        Class::Cancelled
    );
    assert_eq!(provider.checks.load(Ordering::SeqCst), 0);
    assert_eq!(provider.exports.load(Ordering::SeqCst), 0);
}

#[test]
fn refuses_a_wrong_origin_before_export_and_a_change_after_export() {
    let mut provider = Provider::new();
    provider.before.device.build = "different".into();
    assert_eq!(
        provider.read(provider.request()).unwrap_err().code,
        "bigip.history.origin"
    );
    assert_eq!(provider.exports.load(Ordering::SeqCst), 0);

    let mut provider = Provider::new();
    provider.after.authority = "another-authority".into();
    assert_eq!(
        provider.read(provider.request()).unwrap_err().code,
        "bigip.history.origin"
    );
    assert_eq!(provider.exports.load(Ordering::SeqCst), 1);
}

#[test]
fn rejects_byte_overflow_changed_snapshots_and_mismatched_receipts() {
    let provider = Provider::new();
    let bounded = HistoryRequest {
        max_bytes: (provider.data.len() - 1).try_into().unwrap(),
        ..provider.request()
    };
    assert_eq!(
        provider.read(bounded).unwrap_err().code,
        "bigip.history.byte-limit"
    );

    for consistency in [
        SnapshotConsistency::Changed,
        SnapshotConsistency::Unverified,
    ] {
        let mut provider = Provider::new();
        provider.receipt.consistency = consistency;
        assert_eq!(
            provider.read(provider.request()).unwrap_err().code,
            "bigip.history.snapshot"
        );
    }
    for change in [
        |r: &mut SnapshotReceipt| r.digest = Digest::of(b"wrong"),
        |r: &mut SnapshotReceipt| r.source = HistorySource::DeviceThroughput,
        |r: &mut SnapshotReceipt| r.length -= 1,
        |r: &mut SnapshotReceipt| r.format = HistoryFormat::NativeRrd,
    ] {
        let mut provider = Provider::new();
        change(&mut provider.receipt);
        assert_eq!(
            provider.read(provider.request()).unwrap_err().code,
            "bigip.history.receipt"
        );
    }
}

#[test]
fn rejects_widened_inconsistent_and_mislabelled_grids() {
    for change in [
        |history: &mut PortableHistory| {
            history.window = HistoryWindow {
                start: 90,
                end: 110,
            }
        },
        |history: &mut PortableHistory| history.window.end += 1,
        |history: &mut PortableHistory| history.metrics[0] = HistoryMetric::IngressBitsPerSecond,
        |history: &mut PortableHistory| history.metrics[1] = HistoryMetric::ActiveConnections,
        |history: &mut PortableHistory| {
            history.rows[0].pop();
        },
    ] {
        let mut provider = Provider::new();
        let mut history: PortableHistory = serde_json::from_slice(&provider.data).unwrap();
        change(&mut history);
        provider.data = serde_json::to_vec(&history).unwrap();
        provider.receipt.digest = Digest::of(&provider.data);
        provider.receipt.length = provider.data.len();
        assert_eq!(
            provider.read(provider.request()).unwrap_err().code,
            "bigip.history.portable"
        );
    }
}
