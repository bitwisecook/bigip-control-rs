// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One named secret field, written by tmsh as input over a carrier that
//! protects it. The public catalogue has no capability for this route yet, as
//! no live device has shown it, so these tests admit the preview without
//! `qualify`; the last test shows that the gate stays closed.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::secret::{SecretLookup, SecretToken};
use bigip_call::{Call, Class};
use bigip_execution::{Executor, MemoryStore, RunRecord, RunState, Store as _};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::{Bare, Device, Point, Shown};

const POOL: &str = "/P/checkout";
const PROBE: &str = "/P/probe";
const VALUE: &str = "dummy-one";

/// A device, its appliance through tmsh alone, and a count of the values that
/// the resolver gave.
struct Bench {
    device: Device,
    appliance: Appliance,
    resolved: Arc<AtomicUsize>,
}

fn bench_of(device: Device, value: Option<&'static str>) -> Bench {
    bench_with(device, value, None)
}

/// A bench that, from the send of the secret on, loses the transaction at
/// `lost` and cannot read the fence. The resolver starts the faults, as it
/// runs just before the send.
fn bench_with(device: Device, value: Option<&'static str>, lost: Option<Point>) -> Bench {
    device.add_monitor(PROBE, 5);
    let resolved = Arc::new(AtomicUsize::new(0));
    let count = resolved.clone();
    let faulty = device.clone();
    let source = Arc::new(move |_: &SecretLookup| {
        count.fetch_add(1, Ordering::SeqCst);
        if let Some(point) = lost {
            faulty.fault_at("TMSH", "submit cli transaction", point);
            for _ in 0..20 {
                faulty.fault_at("TMSH", "list ltm data-group", Point::BeforeSend);
            }
        }
        Ok(value.map(|value| value.to_owned().into()))
    });
    let codec = Arc::new(TmshCodec::new(device.clone()).with_secrets(source));
    Bench {
        appliance: appliance(codec),
        device,
        resolved,
    }
}

fn bench(value: Option<&'static str>) -> Bench {
    bench_of(Device::with_pool(POOL, &[]).verified(), value)
}

fn appliance(codec: Arc<TmshCodec<Device>>) -> Appliance {
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    Appliance::new("east-a", Bound::Codec(codec), Some(writes))
}

fn monitor() -> ObjectRef {
    ObjectRef::new("ltm/monitor/http", PROBE)
}

fn secret_edit() -> Edit {
    Edit::Secret {
        key: monitor(),
        path: FieldPath::new(["password"]),
        token: SecretToken::new("probe-v1").unwrap(),
        recorded: None,
    }
}

impl Bench {
    fn drive_with(&self, store: &MemoryStore, edits: &[Edit]) -> RunRecord {
        let call = Call::new();
        let view = self.appliance.load(&call, &[monitor()]).unwrap();
        let preview = self.appliance.preview(&view, edits);
        assert!(!format!("{preview:?}").contains(VALUE));
        let executor = Executor::new(store, &self.appliance);
        let run = executor.admit("req-1", &preview, edits).unwrap();
        executor.drive(&call, &run).unwrap()
    }

    fn drive(&self) -> RunRecord {
        self.drive_with(&MemoryStore::default(), &[secret_edit()])
    }

    fn password(&self) -> Option<String> {
        self.device.state().monitors[PROBE].password.clone()
    }

    fn resolved(&self) -> usize {
        self.resolved.load(Ordering::SeqCst)
    }

    /// The transactions that the device got with the option in them.
    fn sends(&self) -> Vec<String> {
        let state = self.device.state();
        let secret =
            |text: &str| text.contains("submit cli transaction") && text.contains("password");
        let log = state.log.iter();
        log.filter(|(method, text)| method == "TMSH" && secret(text))
            .map(|(_, text)| text.clone())
            .collect()
    }
}

/// The class of the error that a program gets for a run that did not commit,
/// after a check that no program sends it again by itself.
fn class(record: &RunRecord) -> Class {
    let problem = bigip_execution::problem_of(record).unwrap();
    assert!(!problem.retryable(), "{problem:?}");
    problem.class
}

/// The code of a run that ended, after a check that nothing in the record
/// shows the value.
fn code(record: &RunRecord) -> &str {
    assert!(!format!("{record:?}").contains(VALUE), "{record:#?}");
    record.cause.as_ref().map_or("", |(code, _)| code)
}

#[test]
fn a_secret_goes_once_as_input_and_no_record_shows_it() {
    let bench = bench(Some(VALUE));
    let store = MemoryStore::default();
    let edits = [
        Edit::Set {
            key: monitor(),
            path: FieldPath::new(["interval"]),
            value: Value::Integer(9),
        },
        secret_edit(),
    ];
    let record = bench.drive_with(&store, &edits);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!(code(&record), "");
    assert_eq!(bench.password().as_deref(), Some(VALUE));
    assert_eq!(bench.device.state().monitors[PROBE].interval, 9);
    assert_eq!(bench.resolved(), 1);

    // The value has a command of its own, after the plain settings.
    let sends = bench.sends();
    let [input] = sends.as_slice() else {
        panic!("expected one transaction: {sends:?}");
    };
    let lines: Vec<&str> = input.lines().filter(|l| l.contains("monitor")).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("interval 9") && !lines[0].contains(VALUE));
    assert_eq!(
        lines[1],
        format!("modify ltm monitor http {PROBE} {{ password {VALUE} }}")
    );
    // The option went first without the value.
    let log = bench.device.state().log.clone();
    let option = format!("modify ltm monitor http {PROBE} password");
    let probe = log.iter().position(|(_, text)| *text == option);
    let send = log.iter().position(|(_, text)| text == input);
    assert!(probe.is_some() && probe < send, "{log:?}");

    // The journal names the token.
    let stored = store.get(&record.id).unwrap().unwrap();
    let units = serde_json::to_string(&stored.units).unwrap();
    assert!(
        units.contains("probe-v1") && !units.contains(VALUE),
        "{units}"
    );
}

#[test]
fn an_unprotected_carrier_is_refused_before_the_secret_is_resolved() {
    let bench = bench_of(Device::with_pool(POOL, &[]), Some(VALUE));
    let record = bench.drive();
    assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
    assert_eq!(code(&record), "bigip.secret.not-allowed");
    assert_eq!(class(&record), Class::Denied);
    assert_eq!(bench.resolved(), 0);
    assert_eq!(bench.sends(), [""; 0]);
    assert_eq!(bench.password(), None);
}

#[test]
fn a_codec_without_a_resolver_sends_nothing() {
    let mut bench = bench(Some(VALUE));
    bench.appliance = appliance(Arc::new(TmshCodec::new(bench.device.clone())));
    let record = bench.drive();
    assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
    assert_eq!(code(&record), "bigip.secret.no-resolver");
    assert_eq!(class(&record), Class::MissingInput);
    assert_eq!(bench.sends(), [""; 0]);
}

#[test]
fn a_value_that_tmsh_cannot_take_is_not_sent() {
    for (value, expected) in [
        (None, "bigip.secret.not-found"),
        (Some("none"), "bigip.secret.invalid-value"),
        (
            Some("dummy-one\nsave sys config"),
            "bigip.secret.invalid-value",
        ),
    ] {
        let bench = bench(value);
        let record = bench.drive();
        assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
        assert_eq!(code(&record), expected);
        assert_eq!(bench.sends(), [""; 0]);
        assert_eq!(bench.password(), None);
    }
}

#[test]
fn quotes_and_separators_in_a_value_arrive_as_they_are() {
    for value in ["a 'b' c", "a;b{c}d", "$HOME #x", "[exec x]"] {
        let bench = bench(Some(value));
        let record = bench.drive();
        assert_eq!(record.state, RunState::Committed, "{value}: {record:#?}");
        assert_eq!(bench.password().as_deref(), Some(value));
    }
}

#[test]
fn a_value_that_the_device_would_change_is_not_sent() {
    for value in [r#"dummy"one"#, r"dummy\one"] {
        let bench = bench(Some(value));
        let record = bench.drive();
        assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
        assert_eq!(record.proof.as_deref(), Some("not-sent"));
        assert_eq!(code(&record), "bigip.secret.invalid-value");
        assert_eq!(class(&record), Class::Invalid);
        let (_, message) = record.cause.as_ref().unwrap();
        assert!(message.contains("double quote or a backslash"), "{message}");
        assert!(message.contains("probe-v1"), "{message}");
        let shown = format!("{record:?}");
        assert!(!shown.contains(value) && !shown.contains(&value.escape_debug().to_string()));
        assert_eq!(bench.sends(), [""; 0]);
        assert_eq!(bench.password(), None);
    }
}

#[test]
fn an_option_that_the_role_cannot_use_stops_before_the_value() {
    let bench = bench(Some(VALUE));
    bench.device.state().bare_password = Bare::Unexpected;
    let record = bench.drive();
    assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
    assert_eq!(code(&record), "bigip.secret.not-allowed");
    assert_eq!(class(&record), Class::Denied);
    assert_eq!(bench.resolved(), 0);
    assert_eq!(bench.sends(), [""; 0]);
}

/// The end of a run whose check of the option possibly changed the field: no
/// lookup, no send, and no claim that nothing changed.
fn assert_check_may_have_changed(bench: &Bench, record: &RunRecord) {
    assert_eq!(record.state, RunState::Refused, "{record:#?}");
    assert_eq!(record.proof, None);
    assert_eq!(code(record), "bigip.secret.refused");
    let (_, message) = record.cause.as_ref().unwrap();
    assert!(message.contains("may have changed the field"), "{message}");
    assert_eq!(bench.resolved(), 0);
    assert_eq!(bench.sends(), [""; 0]);
}

#[test]
fn an_option_that_the_device_accepts_without_a_value_stops_the_run() {
    let bench = bench(Some(VALUE));
    {
        let mut state = bench.device.state();
        state.bare_password = Bare::Clears;
        state.monitors.get_mut(PROBE).unwrap().password = Some("earlier".into());
    }
    let store = MemoryStore::default();
    let record = bench.drive_with(&store, &[secret_edit()]);
    assert_check_may_have_changed(&bench, &record);
    assert_eq!(bench.password(), None, "the fixture cleared the field");
    // The run has ended: a recovery has nothing to do and changes no word.
    let reopened = Executor::new(&store, &bench.appliance);
    let recovered = reopened.recover(&Call::new(), Duration::ZERO).unwrap();
    assert!(recovered.iter().all(|run| *run == record), "{recovered:#?}");
    assert_check_may_have_changed(&bench, &store.get(&record.id).unwrap().unwrap());
}

#[test]
fn a_lost_answer_to_the_option_without_a_value_stops_the_run() {
    let bench = bench(Some(VALUE));
    for _ in 0..20 {
        let option = format!("{PROBE} password");
        bench.device.fault_at("TMSH", &option, Point::AfterApply);
    }
    let record = bench.drive();
    assert_check_may_have_changed(&bench, &record);
}

#[test]
fn a_refusal_that_repeats_the_value_does_not_reach_the_record() {
    let bench = bench(Some(VALUE));
    bench.device.state().refuse_passwords = true;
    let record = bench.drive();
    assert_eq!(record.state, RunState::Refused, "{record:#?}");
    assert_ne!(code(&record), "");
    assert_eq!(bench.sends().len(), 1);
    assert_eq!(bench.password(), None);
}

#[test]
fn a_connection_that_fails_before_the_send_leaves_the_field() {
    let bench = bench(Some(VALUE));
    bench
        .device
        .fault_at("TMSH", "submit cli transaction", Point::BeforeSend);
    let record = bench.drive();
    assert_ne!(record.state, RunState::Committed, "{record:#?}");
    code(&record);
    assert_eq!(bench.password(), None);
}

/// Loses the reply of the transaction and the first read of its fence, so the
/// result is unknown until a new executor recovers the run.
fn recovered(point: Point) -> (Bench, RunRecord) {
    let device = Device::with_pool(POOL, &[]).verified();
    let bench = bench_with(device, Some(VALUE), Some(point));
    let store = MemoryStore::default();
    let record = bench.drive_with(&store, &[secret_edit()]);
    assert_eq!(record.state, RunState::InDoubt, "{record:#?}");
    code(&record);
    assert_eq!(bench.resolved(), 1);
    bench.device.clear_faults();

    let reopened = Executor::new(&store, &bench.appliance);
    let recovered = reopened.recover(&Call::new(), Duration::ZERO).unwrap();
    let [record] = recovered.as_slice() else {
        panic!("expected one run: {recovered:#?}");
    };
    code(record);
    // Recovery reads. It neither resolves the secret nor sends it again.
    assert_eq!(bench.resolved(), 1);
    let record = record.clone();
    (bench, record)
}

#[test]
fn a_lost_reply_after_the_commit_does_not_send_the_secret_again() {
    let (bench, record) = recovered(Point::AfterApply);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!(bench.sends().len(), 1);
    assert_eq!(bench.password().as_deref(), Some(VALUE));
}

#[test]
fn a_request_lost_before_the_commit_is_not_sent_again() {
    let (bench, record) = recovered(Point::AfterSend);
    assert_ne!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!(bench.sends().len(), 1);
    assert_eq!(bench.password(), None);
}

#[test]
fn a_readback_in_clear_text_is_a_failure_and_a_masked_one_is_not_proof() {
    let clear = bench(Some(VALUE));
    clear.device.state().shown = Shown::Clear;
    let clear = clear.drive();
    code(&clear);
    let masked = bench(Some(VALUE));
    masked.device.state().shown = Shown::Masked;
    let masked = masked.drive();
    code(&masked);
    // Each committed; only the first shows a field that is not encrypted.
    assert_eq!(clear.state, RunState::Committed, "{clear:#?}");
    assert_eq!(masked.state, RunState::Committed, "{masked:#?}");
    assert!(!clear.clear.is_empty(), "{clear:#?}");
    assert!(masked.clear.is_empty(), "{masked:#?}");
}

#[test]
fn the_public_catalogue_does_not_qualify_the_route() {
    let bench = bench(Some(VALUE));
    let call = Call::new();
    let view = bench.appliance.load(&call, &[monitor()]).unwrap();
    let edits = [secret_edit()];
    let preview = bench.appliance.preview(&view, &edits);
    let refused = bench
        .appliance
        .qualify(&call, &preview, &edits)
        .unwrap_err();
    assert_eq!(refused.code, "bigip.qualify.capability");
    assert_eq!(bench.resolved(), 0);
}
