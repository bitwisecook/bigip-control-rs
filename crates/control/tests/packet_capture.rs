// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{
    Call, Class, Delivery, Error, Problem,
    blocking::{Adaptor, Providers},
    files::FileName,
    packet_capture::{CaptureFilter, CaptureLimits, CaptureMember, CaptureRequest},
    transport::{Connection, HttpExchange, HttpReply, HttpRequest},
};

struct NoCarrier;

impl HttpExchange for NoCarrier {
    fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
        panic!("unqualified capture must not reach the device");
    }
}

#[test]
fn the_stock_device_refuses_unqualified_capture_before_io() -> Result<(), Error> {
    let adaptor = Adaptor::open(
        [("east", Connection::exchange(NoCarrier))],
        Providers::in_memory(),
    )?;
    let device = adaptor.device("east")?;
    let member = CaptureMember {
        authority: "east".into(),
        member: "ltm-a".into(),
        incarnation: "boot-1".into(),
    };
    let request = CaptureRequest::new(
        FileName::new("one.pcap")?,
        "/Common/vlan",
        CaptureFilter::Host("192.0.2.1".parse().unwrap()),
        CaptureLimits {
            seconds: 2,
            packets: 4,
            snapshot: 64,
        },
    )?;
    let error = device
        .capture_packets(&Call::new(), &member, request, None)
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Unsupported);
    assert_eq!(error.problem().code, "bigip.capture.carrier");
    assert_eq!(error.problem().delivery, Delivery::NotSent);
    Ok(())
}
