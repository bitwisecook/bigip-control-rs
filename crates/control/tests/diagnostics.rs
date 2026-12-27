// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{cell::RefCell, time::Duration};

use bigip_control::blocking::{Adaptor, Estate, Providers};
use bigip_control::diagnostics::{
    DevicePlane, ProbeAttempt, ProbeEvidence, ProbeKind, ProbeOrigin, ProbeRequest, ProbeRunner,
};
use bigip_control::transport::{Connection, HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Error, Problem};

struct NoCarrier;

impl HttpExchange for NoCarrier {
    fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
        panic!("probe must not use a configuration connection");
    }
}

#[derive(Default)]
struct Fixture(RefCell<Vec<ProbeOrigin>>);

impl ProbeRunner for Fixture {
    fn run(&self, attempt: &ProbeAttempt<'_>) -> Result<ProbeEvidence, Problem> {
        self.0.borrow_mut().push(attempt.origin().clone());
        Ok(ProbeEvidence::Icmp(None))
    }
}

#[test]
fn an_estate_probe_selects_one_authority_and_keeps_its_plane() -> Result<(), Error> {
    let adaptor = Adaptor::open(
        [
            ("east", Connection::exchange(NoCarrier)),
            ("west", Connection::exchange(NoCarrier)),
        ],
        Providers::in_memory(),
    )?;
    let estate = Estate::new(adaptor, vec![]);
    let call = Call::new();
    let runner = Fixture::default();
    let request = ProbeRequest::new(
        ProbeKind::Icmp("192.0.2.1".parse().unwrap()),
        Duration::from_secs(2),
    )?;
    let plane = DevicePlane::Traffic {
        route_domain: 10,
        source: "192.0.2.2".parse().unwrap(),
    };

    let unknown = estate
        .probe(&call, &runner, "other", plane, request.clone())
        .unwrap_err();
    assert_eq!(unknown.problem().code, "bigip.adaptor.authority");
    assert!(runner.0.borrow().is_empty());

    let receipt = estate.probe(&call, &runner, "east", plane, request.clone())?;
    let expected = ProbeOrigin::Device {
        authority: "east".into(),
        plane,
    };
    assert_eq!(receipt.origin, expected);
    assert_eq!(&*runner.0.borrow(), std::slice::from_ref(&expected));

    let west = estate.adaptor().device("west")?;
    let receipt = west.probe(&call, &runner, DevicePlane::Management, request)?;
    assert_eq!(
        &*runner.0.borrow(),
        &[
            expected,
            ProbeOrigin::Device {
                authority: "west".into(),
                plane: DevicePlane::Management
            },
        ]
    );
    assert_eq!(receipt.origin, runner.0.borrow()[1]);
    Ok(())
}

#[test]
fn history_uses_the_device_authority_before_exporting() -> Result<(), Error> {
    use bigip_control::stats::history::{
        HistoryFormat, HistoryOrigin, HistoryProvider, HistoryRequest, HistorySource,
        HistoryWindow, SnapshotReceipt,
    };

    struct History(HistoryOrigin);

    impl HistoryProvider for History {
        fn origin(&self, _: &Call) -> Result<HistoryOrigin, Problem> {
            Ok(self.0.clone())
        }

        fn export(
            &self,
            _: &Call,
            _: &HistoryOrigin,
            _: HistoryRequest,
            _: &mut dyn std::io::Write,
        ) -> Result<SnapshotReceipt, Problem> {
            panic!("a provider for another authority must not get an export request");
        }
    }

    let adaptor = Adaptor::open(
        [("east", Connection::exchange(NoCarrier))],
        Providers::in_memory(),
    )?;
    let member = bigip_call::DeviceIdentity {
        member: "machineId:lab".into(),
        version: "21.1.0.4".into(),
        build: "0.0.3".into(),
    };
    let provider = History(HistoryOrigin {
        authority: "west".into(),
        device: member.clone(),
    });
    let request = HistoryRequest {
        source: HistorySource::DeviceThroughput,
        format: HistoryFormat::PortableJsonV1,
        window: HistoryWindow {
            start: 100,
            end: 200,
        },
        max_bytes: 4096.try_into().unwrap(),
    };
    let error = adaptor
        .device("east")?
        .read_history_with(&Call::new(), member, request, &provider)
        .unwrap_err();
    assert_eq!(error.problem().code, "bigip.history.origin");
    assert_eq!(error.problem().native.device.as_deref(), Some("east"));
    Ok(())
}
