// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::*;

const FILE: &[u8] = b"RRD\x000003\x00opaque-fixture-content";

fn origin() -> Origin {
    Origin {
        authority: "east".into(),
        device: DeviceIdentity {
            member: "machineId:lab".into(),
            version: "21.1.0.4".into(),
            build: "0.0.3".into(),
        },
        boot_id: "boot-1".into(),
    }
}

fn request(limit: usize) -> Request {
    Request {
        dataset: Dataset::Connections,
        max_bytes: NonZeroUsize::new(limit).unwrap(),
    }
}

struct Fixture {
    first: Origin,
    last: Origin,
    receipt: Receipt,
    data: &'static [u8],
    observations: AtomicUsize,
    copies: AtomicUsize,
    cancel: bool,
}

impl Fixture {
    fn new() -> Self {
        let origin = origin();
        Self {
            first: origin.clone(),
            last: origin.clone(),
            receipt: Receipt {
                origin,
                dataset: Dataset::Connections,
                consistency: Consistency::CoordinatedRead,
                length: FILE.len(),
                digest: Digest::of(FILE),
            },
            data: FILE,
            observations: AtomicUsize::new(0),
            copies: AtomicUsize::new(0),
            cancel: false,
        }
    }
}

impl Provider for Fixture {
    fn origin(&self, _: &Call) -> Result<Origin, Problem> {
        Ok(if self.observations.fetch_add(1, Relaxed) == 0 {
            self.first.clone()
        } else {
            self.last.clone()
        })
    }

    fn copy(
        &self,
        call: &Call,
        expected: &Origin,
        request: Request,
        output: &mut dyn Write,
    ) -> Result<Receipt, Problem> {
        assert_eq!(self.copies.fetch_add(1, Relaxed), 0);
        assert_eq!(*expected, self.first);
        assert_eq!(request.dataset, Dataset::Connections);
        for chunk in self.data.chunks(4) {
            // Deliberately ignore writer errors to test the SDK's own gate.
            let _ = output.write_all(chunk);
            if self.cancel {
                call.cancel();
            }
        }
        Ok(self.receipt.clone())
    }
}

#[test]
fn raw_bytes_are_returned_once_after_exact_receipt_and_origin_checks() {
    let provider = Fixture::new();
    let result = read(&Call::new(), &origin(), request(FILE.len()), &provider).unwrap();
    assert_eq!(result.bytes(), FILE);
    assert_eq!(result.receipt(), &provider.receipt);
    assert!(!format!("{result:?}").contains("opaque-fixture-content"));
    assert_eq!(result.into_bytes(), FILE);
    assert_eq!(provider.observations.load(Relaxed), 2);
    assert_eq!(provider.copies.load(Relaxed), 1);
}

#[test]
fn wrong_authority_member_build_or_boot_stops_before_copy() {
    for mutate in [
        (|found: &mut Origin| found.authority.push('2')) as fn(&mut Origin),
        |found| found.device.member.push('2'),
        |found| found.device.version.push('2'),
        |found| found.device.build.push('2'),
        |found| found.boot_id.push('2'),
    ] {
        let mut provider = Fixture::new();
        mutate(&mut provider.first);
        let error = read(&Call::new(), &origin(), request(FILE.len()), &provider).unwrap_err();
        assert_eq!(error.code, "bigip.device.identity-changed");
        assert_eq!(error.delivery, Delivery::NotSent);
        assert_eq!(provider.copies.load(Relaxed), 0);
    }
}

#[test]
fn a_reboot_or_mismatched_receipt_origin_cannot_publish() {
    let mut provider = Fixture::new();
    provider.last.boot_id.push('2');
    let error = read(&Call::new(), &origin(), request(FILE.len()), &provider).unwrap_err();
    assert_eq!(error.code, "bigip.device.identity-changed");
    assert_eq!(provider.copies.load(Relaxed), 1);

    let mut provider = Fixture::new();
    provider.receipt.origin.device.build.push('7');
    let error = read(&Call::new(), &origin(), request(FILE.len()), &provider).unwrap_err();
    assert_eq!(error.code, "bigip.device.identity-changed");
    assert_eq!(provider.copies.load(Relaxed), 1);
}

#[test]
fn oversize_output_cannot_publish_even_if_the_provider_ignores_the_writer() {
    let provider = Fixture::new();
    let error = read(&Call::new(), &origin(), request(FILE.len() - 1), &provider).unwrap_err();
    assert_eq!(error.code, "bigip.rrd.archive-size");
    assert_eq!(provider.copies.load(Relaxed), 1);
}

#[test]
fn rejects_inconsistent_wrong_source_partial_or_non_rrd_bytes() {
    for mutate in [
        (|f: &mut Fixture| f.receipt.consistency = Consistency::Unverified) as fn(&mut Fixture),
        |f| f.receipt.dataset = Dataset::Throughput,
        |f| f.receipt.length -= 1,
        |f| f.receipt.digest = Digest::of(b"other"),
        |f| {
            f.data = b"not an RRD database";
            f.receipt.digest = Digest::of(f.data);
            f.receipt.length = f.data.len();
        },
    ] {
        let mut provider = Fixture::new();
        mutate(&mut provider);
        let error = read(&Call::new(), &origin(), request(FILE.len()), &provider).unwrap_err();
        assert_eq!(error.code, "bigip.rrd.archive-receipt");
    }
}

#[test]
fn cancellation_before_or_during_copy_does_not_publish() {
    let mut provider = Fixture::new();
    let call = Call::new();
    call.cancel();
    assert!(read(&call, &origin(), request(FILE.len()), &provider).is_err());
    assert_eq!(provider.observations.load(Relaxed), 0);
    assert_eq!(provider.copies.load(Relaxed), 0);

    provider.cancel = true;
    let error = read(&Call::new(), &origin(), request(FILE.len()), &provider).unwrap_err();
    assert_eq!(error.class, Class::Cancelled);
    assert_eq!(provider.copies.load(Relaxed), 1);
    assert_eq!(provider.observations.load(Relaxed), 1);
}
