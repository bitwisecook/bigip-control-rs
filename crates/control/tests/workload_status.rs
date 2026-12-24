// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bigip_control::application::native::{Document, Placement, Workload, compile};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::{
    archive::{ArchiveDriver, Format},
    rest::RestDriver,
    tmsh::TmshDriver,
};
use bigip_control::status::{NoStatus, ObjectStatus, State};
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use serde_json::{Value as Json, json};

const DOCUMENT: &str = r"
version: 1
application: checkout
owner: payments
components:
  probe:
    kind: ltm/monitor/http
    role: edge
    name: /P/probe
    spec: {interval: 5}
  service:
    kind: ltm/pool
    role: edge
    name: /P/web
    spec:
      members:
        '/P/web1:80': {ratio: 1}
        '/P/web2:80': {ratio: 1}
        '/P/web3:80': {ratio: 1}
  listener:
    kind: ltm/virtual
    role: edge
    name: /P/listener
    uses: {default-pool: service}
  old:
    kind: ltm/pool
    name: /P/shared
    management: borrowed
";

const POOL: &str = "/mgmt/tm/ltm/pool/~P~web";
const VIRTUAL: &str = "/mgmt/tm/ltm/virtual/~P~listener";
const MONITOR: &str = "/mgmt/tm/ltm/monitor/http/~P~probe";
const FOLDER: &str = "/mgmt/tm/sys/folder/~P";
const POOL_STATS: &str = "/mgmt/tm/ltm/pool/stats";
const MEMBER_STATS: &str = "/mgmt/tm/ltm/pool/~P~web/members/stats";
const VIRTUAL_STATS: &str = "/mgmt/tm/ltm/virtual/stats";

/// A device that answers only reads.
#[derive(Default)]
struct Reads {
    replies: Mutex<BTreeMap<&'static str, (u16, Json)>>,
    requests: Mutex<Vec<String>>,
}

impl HttpExchange for Reads {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let path = request.path.split('?').next().unwrap();
        self.requests.lock().unwrap().push(path.into());
        let (status, body) = self.replies.lock().unwrap().get(path).cloned().unwrap_or((
            404,
            json!({"code": 404, "message": "01020036:3: The requested object was not found."}),
        ));
        Ok(HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

fn status(keys: &[(&str, &str)], availability: &str, reason: &str) -> Json {
    let mut entries = json!({
        "status.availabilityState": {"description": availability},
        "status.enabledState": {"description": "enabled"},
        "status.statusReason": {"description": reason},
    });
    for (name, value) in keys {
        entries[*name] = json!({"description": value});
    }
    json!({"nestedStats": {"entries": entries}})
}

fn reads() -> Arc<Reads> {
    let member = |name: &str, address: &str| {
        json!({"name": format!("{name}:80"), "partition": "P",
            "fullPath": format!("/P/{name}:80"), "generation": 7, "address": address, "ratio": 1})
    };
    let device = Reads::default();
    *device.replies.lock().unwrap() = BTreeMap::from([
        (FOLDER, (200, json!({"fullPath": "/P"}))),
        (
            POOL,
            (
                200,
                json!({"fullPath": "/P/web", "generation": 7, "membersReference": {
                "isSubcollection": true,
                "items": [member("web1", "192.0.2.1"), member("web2", "192.0.2.2")]}}),
            ),
        ),
        (
            VIRTUAL,
            (
                200,
                json!({"fullPath": "/P/listener", "generation": 7, "pool": "/P/web"}),
            ),
        ),
        (
            MONITOR,
            (
                200,
                json!({"fullPath": "/P/probe", "generation": 7, "interval": 5}),
            ),
        ),
        (
            POOL_STATS,
            (
                200,
                json!({"entries": {
                    "web": status(&[("tmName", "/P/web")], "available", "The pool is available"),
                    "other": status(&[("tmName", "/P/other")], "offline", "Not of this workload"),
                }}),
            ),
        ),
        (
            MEMBER_STATS,
            (
                200,
                json!({"entries": {
                    "web1": status(&[("poolName", "/P/web"), ("addr", "192.0.2.1"), ("port", "80")],
                        "offline", "The monitor /P/probe got no answer"),
                    "web2": status(&[("poolName", "/P/web"), ("addr", "192.0.2.2"), ("port", "80")],
                        "unknown", "No monitor is assigned"),
                }}),
            ),
        ),
        (
            VIRTUAL_STATS,
            (
                200,
                json!({"entries": {"listener": status(&[("tmName", "/P/listener")], "available",
                "The virtual server is available")}}),
            ),
        ),
    ]);
    Arc::new(device)
}

fn device(reads: &Arc<Reads>) -> Device {
    let driver = RestDriver::new(Connection::exchange(Arc::clone(reads)));
    let adaptor = Adaptor::open([("east", driver)], Providers::in_memory()).unwrap();
    adaptor.device("east").unwrap()
}

fn workload(authority: &str) -> Workload {
    let document = Document::parse(DOCUMENT).unwrap();
    let placement = Placement::from([("edge".into(), authority.into())]);
    compile(&document, authority, &placement).unwrap()
}

fn find<'s>(report: &'s [ObjectStatus], name: &str) -> &'s ObjectStatus {
    let mut found = report
        .iter()
        .filter(|s| s.object.name.as_deref() == Some(name));
    let status = found.next().unwrap_or_else(|| panic!("no {name}"));
    assert!(found.next().is_none(), "one row for {name}");
    status
}

#[test]
fn a_workload_reports_the_words_of_the_device_for_each_object_and_entry() {
    let reads = reads();
    let device = device(&reads);
    let report = device
        .workload_status(&Call::new(), &workload("east"))
        .unwrap();
    assert_eq!(report.len(), 6, "{report:#?}");

    let pool = find(&report, "/P/web");
    assert_eq!(pool.state, State::Available);
    assert_eq!(pool.enabled.as_deref(), Some("enabled"));
    assert_eq!(pool.reason.as_deref(), Some("The pool is available"));
    assert_eq!(find(&report, "/P/listener").state, State::Available);

    let down = find(&report, "/P/web1:80");
    assert_eq!(down.state, State::Offline);
    assert_eq!(
        down.reason.as_deref(),
        Some("The monitor /P/probe got no answer")
    );
    let untested = find(&report, "/P/web2:80");
    assert_eq!(untested.state, State::Unknown(NoStatus::Other));
    assert_eq!(untested.availability.as_deref(), Some("unknown"));
    assert_eq!(find(&report, "/P/web3:80").state, State::Absent);

    let monitor = find(&report, "/P/probe");
    assert_eq!(monitor.state, State::Unknown(NoStatus::Unsupported));
    assert!(
        report
            .iter()
            .all(|s| s.object.name.as_deref() != Some("/P/shared"))
    );
}

#[test]
fn a_missing_row_a_hidden_object_and_a_refused_report_stay_unknown() {
    let refused = || {
        (
            403,
            json!({"code": 403, "message": "Operation is not allowed"}),
        )
    };
    let reads = reads();
    let device = device(&reads);
    let call = Call::new();
    let workload = workload("east");
    {
        let mut replies = reads.replies.lock().unwrap();
        replies.insert(POOL_STATS, (200, json!({"entries": {}})));
        replies.insert(MEMBER_STATS, refused());
        replies.insert(VIRTUAL, refused());
        replies.remove(MONITOR);
    }
    let report = device.workload_status(&call, &workload).unwrap();
    let state = |name| find(&report, name).state;
    assert_eq!(state("/P/web"), State::Unknown(NoStatus::NotReported));
    assert_eq!(state("/P/web1:80"), State::Unknown(NoStatus::Denied));
    assert_eq!(state("/P/web3:80"), State::Absent);
    assert_eq!(state("/P/listener"), State::Unknown(NoStatus::Denied));
    assert_eq!(state("/P/probe"), State::Absent);

    reads
        .replies
        .lock()
        .unwrap()
        .insert(POOL_STATS, (503, json!({"code": 503, "message": "busy"})));
    let error = device.workload_status(&call, &workload).unwrap_err();
    assert_eq!(error.problem().class, Class::Unavailable);
}

#[test]
fn a_workload_of_another_device_is_refused_before_a_read() {
    let reads = reads();
    let error = device(&reads)
        .workload_status(&Call::new(), &workload("west"))
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Invalid);
    assert!(reads.requests.lock().unwrap().is_empty());
}

struct Show;

impl TmshCarrier for Show {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().unwrap();
        let stdout = match command.strip_prefix("cd / ; show ltm ") {
            Some("pool raw field-fmt recursive") => {
                "ltm pool P/web {\n    status.availability-state available\n    \
                 status.enabled-state disabled\n    status.status-reason The pool is available\n}\n"
            }
            Some("pool raw field-fmt recursive members") => {
                "ltm pool P/web {\n    members {\n        P/web1:80 {\n            addr 192.0.2.1\n            \
                 port 80\n            status.availability-state offline\n        }\n    }\n}\n"
            }
            Some("virtual raw field-fmt recursive") => {
                "ltm virtual P/listener {\n    status.availability-state available\n}\n"
            }
            _ => panic!("{command}"),
        };
        Ok(TmshReply {
            stdout: stdout.into(),
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

/// Serves the configuration, and no statistics.
struct Configuration(Arc<Reads>);

impl HttpExchange for Configuration {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if request.path.ends_with("/stats") {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.stats.unsupported",
                "this carrier sends no statistics",
            ));
        }
        self.0.exchange(call, request)
    }
}

/// An archive has the configuration, and not the state of the running system.
#[test]
fn an_archive_shows_an_absent_object_and_no_status() {
    let text = "ltm pool /P/web {\n    members {\n        /P/web1:80 {\n            address 192.0.2.1\n        }\n    }\n}\n";
    let driver = ArchiveDriver::new(Connection::bytes("archive", text.as_bytes().to_vec()));
    let driver = Driver::archive(&driver, Some(Format::Scf), None);
    let adaptor = Adaptor::open([("east", driver)], Providers::in_memory()).unwrap();
    let report = adaptor
        .device("east")
        .unwrap()
        .workload_status(&Call::new(), &workload("east"))
        .unwrap();
    let state = |name| find(&report, name).state;
    assert_eq!(state("/P/web"), State::Unknown(NoStatus::Unsupported));
    assert_eq!(state("/P/web1:80"), State::Unknown(NoStatus::Unsupported));
    assert_eq!(state("/P/web2:80"), State::Absent);
    assert_eq!(state("/P/listener"), State::Absent);
}

#[test]
fn tmsh_gives_the_same_report() {
    let rest = RestDriver::new(Connection::exchange(Arc::new(Configuration(reads()))));
    let tmsh = TmshDriver::new(Connection::tmsh(Arc::new(Show)));
    let drivers = bigip_control::blocking::Drivers::from([rest.into(), tmsh.into()]);
    let adaptor = Adaptor::open([("east", drivers)], Providers::in_memory()).unwrap();
    let report = adaptor
        .device("east")
        .unwrap()
        .workload_status(&Call::new(), &workload("east"))
        .unwrap();
    let pool = find(&report, "/P/web");
    assert_eq!(pool.state, State::Available);
    assert_eq!(pool.enabled.as_deref(), Some("disabled"));
    assert_eq!(pool.reason.as_deref(), Some("The pool is available"));
    assert_eq!(find(&report, "/P/web1:80").state, State::Offline);
    assert_eq!(
        find(&report, "/P/web2:80").state,
        State::Unknown(NoStatus::NotReported)
    );
}
