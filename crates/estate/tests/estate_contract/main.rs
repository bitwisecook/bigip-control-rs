// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod vectors;

use vectors::{Action, Call, Recorder, TraceMismatch};

#[test]
fn refused_waf_still_counts_an_unexpected_pool_write() {
    let mut recorder = Recorder::default();
    recorder.record(Call::Submit(Action::Http));
    recorder.record(Call::Submit(Action::Waf));
    // The attempted write must appear even if the device would refuse it.
    recorder.record(Call::NativeWrite {
        unit: Action::Shop,
        object: "/Commerce/shop-pool",
    });

    assert_eq!(
        recorder.verify(&[Call::Submit(Action::Http), Call::Submit(Action::Waf),]),
        Err(TraceMismatch {
            index: 2,
            expected: None,
            actual: Some(Call::NativeWrite {
                unit: Action::Shop,
                object: "/Commerce/shop-pool",
            }),
        })
    );
}

#[test]
fn vectors_load_all_three_oracles() {
    assert_eq!(
        vectors::Vectors::load(vectors::CASES).unwrap().counts(),
        (12, 30, 14)
    );
}

#[test]
fn vectors_reject_a_duplicate_identifier() {
    let bad = vectors::CASES.replacen("\"P02\"", "\"P01\"", 1);
    assert!(matches!(
        vectors::Vectors::load(&bad),
        Err(vectors::InvalidVectors::Duplicate(id)) if id == "P01"
    ));
}

#[test]
fn vectors_reject_unknown_fields_and_labels_and_missing_stop() {
    for (from, to) in [
        (
            "\"synthetic\": true",
            "\"synthetic\": true, \"unused\": false",
        ),
        (
            "\"synthetic\": true",
            "\"synthetic\": true, \"synthetic\": true",
        ),
        ("\"http\",\"waf\"", "\"noop\",\"waf\""),
        ("\"inject\":\"none\"", "\"inject\":\"waf.skip\""),
        (",\"stop\":null", ""),
        ("\"t2\":\"1110\"", "\"t2\":\"11100\""),
        ("\"t2\":\"1110\"", "\"t2\":\"true\""),
    ] {
        let bad = vectors::CASES.replacen(from, to, 1);
        assert!(
            matches!(
                vectors::Vectors::load(&bad),
                Err(vectors::InvalidVectors::Json(_))
            ),
            "accepted {from} -> {to}"
        );
    }
}

#[test]
fn vectors_reject_repeated_or_misordered_submissions() {
    for trace in ["\"waf\",\"http\"", "\"http\",\"http\""] {
        let bad = vectors::CASES.replacen("\"http\",\"waf\"", trace, 1);
        assert!(matches!(
            vectors::Vectors::load(&bad),
            Err(vectors::InvalidVectors::Trace(id)) if id == "P01"
        ));
    }
}

#[test]
fn recorder_compares_logical_and_native_attempts_independently() {
    let vectors = vectors::Vectors::load(vectors::CASES).unwrap();
    let case = vectors.pair.iter().find(|case| case.id == "P05").unwrap();
    assert_eq!(case.result, vectors::Outcome::Failed);
    assert_eq!(case.stop, Some(vectors::Stop::Waf));
    let attempt = Call::NativeWrite {
        unit: Action::Http,
        object: "/Platform/http",
    };
    let mut recorder = Recorder::default();
    recorder.record(Call::Submit(Action::Http));
    recorder.record(attempt);
    recorder.record(Call::Submit(Action::Waf));

    assert_eq!(
        recorder.count(|call| matches!(
            call,
            Call::NativeWrite {
                unit: Action::Shop,
                ..
            }
        )),
        0
    );
    assert_eq!(
        recorder.count(|call| matches!(call, Call::Submit(_))),
        case.attempts.len()
    );
    assert_eq!(
        recorder.verify(&[
            Call::Submit(case.attempts[0]),
            attempt,
            Call::Submit(case.attempts[1]),
        ]),
        Ok(())
    );
}

#[test]
fn recorder_rejects_duplicate_allocation() {
    let allocation = Call::Allocate {
        slot: "east/public",
    };
    let mut recorder = Recorder::default();
    recorder.record(allocation);
    recorder.record(allocation);

    assert_eq!(recorder.count(|call| call == allocation), 2);
    assert_eq!(
        recorder.verify(&[allocation]),
        Err(TraceMismatch {
            index: 1,
            expected: None,
            actual: Some(allocation)
        })
    );
}

#[test]
fn recorder_rejects_peer_success_without_a_read_attempt() {
    let active = Call::PeerRead {
        member: "east-edge-a",
    };
    let standby = Call::PeerRead {
        member: "east-edge-b",
    };
    let mut recorder = Recorder::default();
    recorder.record(active);

    assert_eq!(
        recorder.verify(&[active, standby]),
        Err(TraceMismatch {
            index: 1,
            expected: Some(standby),
            actual: None
        })
    );
}

mod definitions;

mod composition;

mod inventory;

mod vendor;

mod placement;
