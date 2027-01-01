// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bigip_control::blocking::{Adaptor, Driver, Providers};
use bigip_control::driver::{rest::RestDriver, tmctl::TmctlDriver, tmsh::TmshDriver};
use bigip_control::stats::rrd::{Dataset, Query};
use bigip_control::stats::{Connections, StatId};
use bigip_control::transport::Connection;
use bigip_control::{Call, ObjectRef, Problem, Read};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use serde_json::{Value as Json, json};

const KIND: &str = "ltm/virtual";
const NAME: &str = "/Common/service";
const ITEM: &str = "/mgmt/tm/ltm/virtual/~Common~service?expandSubcollections=true";
const STATS: &str = "/mgmt/tm/ltm/virtual/stats";

struct Rest {
    requests: Mutex<Vec<String>>,
    stats_status: u16,
}

impl HttpExchange for Rest {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        self.requests.lock().unwrap().push(request.path.clone());
        let (status, reply) = match request.path.as_str() {
            ITEM => (
                200,
                json!({"fullPath": NAME, "generation": 7, "description": "configuration"}),
            ),
            STATS if self.stats_status == 0 => {
                return Err(Problem::new(
                    bigip_call::Class::Unsupported,
                    "bigip.stats.unsupported",
                    "fixture driver cannot send statistics",
                ));
            }
            STATS => (self.stats_status, rest_stats()),
            _ => panic!("unexpected fixture path {}", request.path),
        };
        Ok(HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&reply).unwrap(),
        })
    }
}

fn rest_stats() -> Json {
    json!({"entries": {
        "service": {"nestedStats": {"entries": {
            "tmName": {"description": NAME},
            "clientside.bitsIn": {"value": 80},
            "clientside.pktsIn": {"value": 1},
            "clientside.pktsOut": {"description": "invalid"},
        }}},
        "unseen": {"nestedStats": {"entries": {
            "tmName": {"description": "/Common/not-in-view"}, "clientside.pktsIn": {"value": 6},
        }}},
    }})
}

#[derive(Default)]
struct Tmsh(AtomicUsize);

impl TmshCarrier for Tmsh {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert_eq!(
            request.command.as_deref(),
            Some("cd / ; show ltm virtual raw field-fmt recursive")
        );
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(TmshReply {
            stdout: "ltm virtual /Common/service {\n    clientside.bits-in 80\n    clientside.pkts-in 1\n}\n".into(),
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

#[test]
fn rest_statistics_attach_to_this_views_object_and_keep_incomplete_evidence() {
    let rest = Arc::new(Rest {
        requests: Mutex::default(),
        stats_status: 200,
    });
    let connection = Connection::exchange(Arc::clone(&rest));
    let adaptor = Adaptor::open(
        [
            ("east", RestDriver::new(connection.clone())),
            ("west", RestDriver::new(connection)),
        ],
        Providers::in_memory(),
    )
    .unwrap();
    let call = Call::new();
    let east = adaptor.device("east").unwrap();
    let key = ObjectRef::new(KIND, NAME);
    let view = east.load(&call, Read::key(key.clone())).unwrap();
    let before = rest.requests.lock().unwrap().clone();
    let wrong = adaptor
        .device("west")
        .unwrap()
        .statistics(&call, &view, KIND)
        .unwrap_err();
    assert_eq!(wrong.problem().code, "bigip.key.invalid");
    assert_eq!(*rest.requests.lock().unwrap(), before);

    let facet = east.statistics(&call, &view, KIND).unwrap();
    assert_eq!(facet.view().authority(), "east");
    assert_eq!(facet.view().observation(&key), view.observation(&key));
    let [sample] = facet.samples(&key) else {
        panic!("expected one sample")
    };
    assert_eq!(sample.authority.as_ref(), "east");
    assert_eq!(sample.source.0.as_ref(), "rest");
    assert_eq!(sample.time, None);
    assert_eq!(sample.epoch, None);
    assert_eq!(
        sample.increase(sample, &StatId::new(KIND, "clientside.pkts-in")),
        None
    );
    assert_eq!(
        Connections::read(facet.samples(&key))[0]
            .clientside
            .as_ref()
            .unwrap()
            .bytes_in,
        Some(10)
    );
    assert_eq!(facet.unjoined().len(), 1);
    assert_eq!(facet.refused().len(), 1);
    assert_eq!(
        facet.refused()[0].statistic,
        StatId::new(KIND, "clientside.pkts-out")
    );
    assert_eq!(rest.requests.lock().unwrap()[before.len()..], [STATS]);
}

#[test]
fn tmsh_uses_the_same_object_identity_and_a_rest_refusal_stops_ordered_reads() {
    let rest = Arc::new(Rest {
        requests: Mutex::default(),
        stats_status: 403,
    });
    let tmsh = Arc::new(Tmsh::default());
    let rest_connection = Connection::exchange(Arc::clone(&rest));
    let tmsh_connection = Connection::tmsh(Arc::clone(&tmsh));
    let observed = Adaptor::open(
        [("east", RestDriver::new(rest_connection.clone()))],
        Providers::in_memory(),
    )
    .unwrap();
    let call = Call::new();
    let key = ObjectRef::new(KIND, NAME);
    let view = observed
        .device("east")
        .unwrap()
        .load(&call, Read::key(key.clone()))
        .unwrap();

    let shell = Adaptor::open(
        [("east", TmshDriver::new(tmsh_connection.clone()))],
        Providers::in_memory(),
    )
    .unwrap();
    let facet = shell
        .device("east")
        .unwrap()
        .statistics(&call, &view, KIND)
        .unwrap();
    let [sample] = facet.samples(&key) else {
        panic!("expected one sample")
    };
    assert_eq!(sample.source.0.as_ref(), "tmsh");
    assert_eq!(
        sample.number(&StatId::new(KIND, "clientside.bytes-in")),
        Some(10)
    );

    let ordered = Adaptor::open(
        [(
            "east",
            Driver::from([
                RestDriver::new(rest_connection).into(),
                TmshDriver::new(tmsh_connection).into(),
            ]),
        )],
        Providers::in_memory(),
    )
    .unwrap();
    let error = ordered
        .device("east")
        .unwrap()
        .statistics(&call, &view, KIND)
        .unwrap_err();
    assert_eq!(error.problem().delivery, bigip_call::Delivery::Answered);
    assert_eq!(tmsh.0.load(Ordering::Relaxed), 1);

    let unavailable = Arc::new(Rest {
        requests: Mutex::default(),
        stats_status: 0,
    });
    let fallback = Adaptor::open(
        [(
            "east",
            Driver::from([
                RestDriver::new(Connection::exchange(Arc::clone(&unavailable))).into(),
                TmshDriver::new(Connection::tmsh(Arc::clone(&tmsh))).into(),
            ]),
        )],
        Providers::in_memory(),
    )
    .unwrap();
    let facet = fallback
        .device("east")
        .unwrap()
        .statistics(&call, &view, KIND)
        .unwrap();
    assert_eq!(facet.samples(&key)[0].source.0.as_ref(), "tmsh");
    let attempts = unavailable.requests.lock().unwrap();
    assert!(!attempts.is_empty());
    assert!(attempts.iter().all(|path| path == STATS));
    assert_eq!(tmsh.0.load(Ordering::Relaxed), 2);
}

const ROLE: &str = "/mgmt/tm/auth/user/stat-reader";
const BASH: &str = "/mgmt/tm/util/bash";

struct TmctlOverRest {
    requests: Mutex<Vec<String>>,
    role: &'static str,
    partition: &'static str,
    output: &'static str,
}

impl HttpExchange for TmctlOverRest {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.requests.lock().unwrap().push(request.path.clone());
        let reply = match request.path.as_str() {
            ROLE => {
                assert_eq!(request.method, "GET");
                json!({"partitionAccess": [{"name": self.partition, "role": self.role}]})
            }
            BASH => {
                assert_eq!(request.method, "POST");
                let body: Json = serde_json::from_slice(&request.body).unwrap();
                assert_eq!(body["command"], "run");
                let args = body["utilCmdArgs"].as_str().unwrap();
                assert!(args.contains("( tmctl -c virtual_server_stat )"), "{args}");
                json!({
                    "kind": "tm:util:bash:runstate",
                    "commandResult": format!("{}
__bigip_shell_status=0
", self.output),
                })
            }
            _ => panic!("unexpected fixture path {}", request.path),
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: serde_json::to_vec(&reply).unwrap(),
        })
    }
}

#[test]
fn automatic_tmctl_selection_checks_its_own_login_and_keeps_configuration_on_rest() {
    for (role, partition, tmctl_first, expected, requests) in [
        ("admin", "all-partitions", true, "tmctl", &[ROLE, BASH][..]),
        ("manager", "Common", true, "rest", &[ROLE][..]),
        ("admin", "Common", true, "rest", &[ROLE][..]),
        ("admin", "all-partitions", false, "rest", &[][..]),
    ] {
        let shell = Arc::new(TmctlOverRest {
            requests: Mutex::default(),
            role,
            partition,
            output: "name,clientside.bytes_in
/Common/service,11
",
        });
        let shell_login = Connection::exchange(shell.clone()).with_account("stat-reader");
        let shell_connection = Connection::shell_over_rest(&shell_login).unwrap();
        let shell_driver = TmctlDriver::new(shell_connection);
        let rest = Arc::new(Rest {
            requests: Mutex::default(),
            stats_status: 200,
        });
        let rest_driver = RestDriver::new(Connection::exchange(rest.clone()));
        let drivers = if tmctl_first {
            [shell_driver.into(), rest_driver.into()]
        } else {
            [rest_driver.into(), shell_driver.into()]
        };
        let adaptor =
            Adaptor::open([("east", Driver::from(drivers))], Providers::in_memory()).unwrap();
        let device = adaptor.device("east").unwrap();
        let key = ObjectRef::new(KIND, NAME);
        let call = Call::new();
        let view = device.load(&call, Read::key(key.clone())).unwrap();
        assert_eq!(shell.requests.lock().unwrap().as_slice(), &[] as &[String]);
        let facet = device.statistics(&call, &view, KIND).unwrap();
        let [sample] = facet.samples(&key) else {
            panic!("the selected driver did not attach its sample");
        };
        assert_eq!(sample.source.0.as_ref(), expected);
        let bytes = if expected == "tmctl" { 11 } else { 10 };
        assert_eq!(
            sample.number(&StatId::new(KIND, "clientside.bytes-in")),
            Some(bytes)
        );
        assert_eq!(sample.time, None);
        assert_eq!(sample.epoch, None);
        assert_eq!(shell.requests.lock().unwrap().as_slice(), requests);
        assert_eq!(
            rest.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|path| path.as_str() == STATS)
                .count(),
            usize::from(expected == "rest")
        );
    }
}

#[test]
fn an_answered_tmctl_error_stops_fallback_and_the_rest_login_cannot_be_relabelled() {
    let shell = Arc::new(TmctlOverRest {
        requests: Mutex::default(),
        role: "admin",
        partition: "all-partitions",
        output: "name,clientside.bytes_in
/Common/service,11,surplus
",
    });
    let shell_login = Connection::exchange(shell.clone()).with_account("stat-reader");
    let shell_connection = Connection::shell_over_rest(&shell_login).unwrap();
    let rest = Arc::new(Rest {
        requests: Mutex::default(),
        stats_status: 200,
    });
    let config = || RestDriver::new(Connection::exchange(rest.clone()));
    let adaptor = Adaptor::open(
        [(
            "east",
            Driver::from([
                TmctlDriver::new(shell_connection.clone()).into(),
                config().into(),
            ]),
        )],
        Providers::in_memory(),
    )
    .unwrap();
    let device = adaptor.device("east").unwrap();
    let key = ObjectRef::new(KIND, NAME);
    let call = Call::new();
    let view = device.load(&call, Read::key(key)).unwrap();
    let error = device.statistics(&call, &view, KIND).unwrap_err();
    assert_eq!(error.problem().code, "bigip.tmctl.output");
    assert_eq!(error.problem().delivery, bigip_call::Delivery::Answered);
    assert_eq!(shell.requests.lock().unwrap().as_slice(), [ROLE, BASH]);
    assert!(
        rest.requests
            .lock()
            .unwrap()
            .iter()
            .all(|path| path == ITEM)
    );

    let error = Adaptor::open(
        [(
            "east",
            Driver::from([
                TmctlDriver::new(shell_connection.with_account("another-user")).into(),
                config().into(),
            ]),
        )],
        Providers::in_memory(),
    )
    .unwrap_err();
    assert_eq!(error.problem().code, "bigip.adaptor.drivers");
    assert_eq!(shell.requests.lock().unwrap().as_slice(), [ROLE, BASH]);
}

struct Lab;

impl HttpExchange for Lab {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        const LOG: &str = "/mgmt/tm/sys/log/ltm/stats?options=range,2026-12-24T15:00:05Z";
        if request.path == "/mgmt/tm/util/bash" {
            assert_eq!(request.method, "POST");
            let body: Json = serde_json::from_slice(&request.body).unwrap();
            assert!(
                body["utilCmdArgs"]
                    .as_str()
                    .unwrap()
                    .contains("rrdtool fetch /var/rrd/memory AVERAGE")
            );
            return Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: serde_json::to_vec(&json!({
                    "kind": "tm:util:bash:runstate",
                    "commandResult": "Rtmmmemory Rtmmused\n1700000040: 65536 32768\n\n__bigip_shell_status=0\n",
                })).unwrap(),
            });
        }
        assert_eq!(request.method, "GET");
        let body = match request.path.as_str() {
            "/mgmt/tm/sys/version" => json!({"entries": {"v": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.5"}
            }}}}}),
            "/mgmt/tm/cm/device" => json!({"items": [{"selfDevice": true, "machineId": "lab"}]}),
            LOG => {
                json!({"kind": "tm:sys:log:logstats", "apiRawValues": {"apiAnonymous": "record\n"}})
            }
            path => panic!("unexpected fixture path {path}"),
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

#[test]
fn an_open_device_gives_samples_and_the_log_with_its_rest_login() {
    let since = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_798_124_405);
    let call = Call::new();
    let rest = RestDriver::new(Connection::exchange(Arc::new(Lab)));
    let adaptor = Adaptor::open([("east", rest)], Providers::in_memory()).unwrap();
    let device = adaptor.device("east").unwrap();
    let samples = device.samples(&call).unwrap();
    assert_eq!(samples.ltm_log(&call, since).unwrap(), "record\n");

    let window = Query::new(Dataset::Memory, 1_700_000_000, 1_700_000_060, 60).unwrap();
    let history = device.rrd_history(&call, window).unwrap();
    assert_eq!(history.device.member, "machineId:lab");
    assert_eq!(
        history.history.rows[0].values,
        [Some(65_536.), Some(32_768.)]
    );

    let source = Arc::new(bigip_adaptor::codec::rest::RestCodec::new(Lab));
    let entry = bigip_control::blocking::Entry::Driver(source);
    adaptor.add_source("east", entry, bigip_control::blocking::Place::Any);
    device.samples(&call).unwrap();

    let ssh = TmshDriver::new(Connection::tmsh(Arc::new(Tmsh(AtomicUsize::new(0)))));
    let adaptor = Adaptor::open([("west", ssh)], Providers::in_memory()).unwrap();
    let error = adaptor.device("west").unwrap().samples(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.connection.carrier");
    assert_eq!(error.problem().native.device.as_deref(), Some("west"));
}

#[test]
fn raw_rrd_export_uses_only_the_named_authoritys_provider() {
    use std::{io::Write, num::NonZeroUsize};

    use bigip_control::files::Digest;
    use bigip_control::stats::rrd::archive::{Consistency, Origin, Provider, Receipt, Request};

    const RAW: &[u8] = b"RRD\x000003\x00raw-snapshot";
    struct Snapshot {
        origin: Origin,
        reads: AtomicUsize,
    }

    impl Provider for Snapshot {
        fn origin(&self, _: &Call) -> Result<Origin, Problem> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            Ok(self.origin.clone())
        }

        fn copy(
            &self,
            _: &Call,
            expected: &Origin,
            request: Request,
            output: &mut dyn Write,
        ) -> Result<Receipt, Problem> {
            assert_eq!(expected, &self.origin);
            output.write_all(RAW).unwrap();
            Ok(Receipt {
                origin: self.origin.clone(),
                dataset: request.dataset,
                consistency: Consistency::ImmutableSnapshot,
                length: RAW.len(),
                digest: Digest::of(RAW),
            })
        }
    }

    let rest = RestDriver::new(Connection::exchange(Arc::new(Rest {
        requests: Mutex::new(Vec::new()),
        stats_status: 0,
    })));
    let adaptor = Adaptor::open([("east", rest)], Providers::in_memory()).unwrap();
    let device = adaptor.device("east").unwrap();
    let expected = Origin {
        authority: "east".into(),
        device: bigip_call::DeviceIdentity {
            member: "machineId:lab".into(),
            version: "21.1.0.4".into(),
            build: "0.0.5".into(),
        },
        boot_id: "boot-1".into(),
    };
    let provider = Snapshot {
        origin: expected.clone(),
        reads: AtomicUsize::new(0),
    };
    let request = Request {
        dataset: Dataset::Throughput,
        max_bytes: NonZeroUsize::new(RAW.len()).unwrap(),
    };
    let mut foreign = expected.clone();
    foreign.authority = "west".into();
    let error = device
        .rrd_archive_with(&Call::new(), &foreign, request, &provider)
        .unwrap_err();
    assert_eq!(error.problem().code, "bigip.device.identity-changed");
    assert_eq!(provider.reads.load(Ordering::Relaxed), 0);
    let export = device
        .rrd_archive_with(&Call::new(), &expected, request, &provider)
        .unwrap();
    assert_eq!(export.receipt().origin, expected);
    assert_eq!(export.bytes(), RAW);
    assert_eq!(provider.reads.load(Ordering::Relaxed), 2);
}
