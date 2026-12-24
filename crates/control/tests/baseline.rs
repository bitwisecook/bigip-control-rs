// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod unproven;

use bigip_control::blocking::{Adaptor, Driver, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use serde_json::{Value as Json, json};

struct TmshFixture {
    mcp: &'static str,
    ready: &'static str,
}

impl TmshCarrier for TmshFixture {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(request.input.is_none());
        assert!(!request.secret);
        let stdout = match request.command.as_deref() {
            Some("show /sys mcp-state") => self.mcp,
            Some("show /sys ready field-fmt") => self.ready,
            command => panic!("unexpected command: {command:?}"),
        };
        Ok(TmshReply {
            stdout: stdout.into(),
            exit: Some(0),
            ..TmshReply::default()
        })
    }
}

fn fixture_device(mcp: &'static str, ready: &'static str) -> bigip_control::blocking::Device {
    let driver = TmshDriver::new(Connection::tmsh(TmshFixture { mcp, ready }));
    let adaptor = Adaptor::open([("edge", Drivers::from(driver))], Providers::in_memory()).unwrap();
    adaptor.device("edge").unwrap()
}

const MCP: &str = "/mgmt/tm/sys/mcp-state";
const READY: &str = "/mgmt/tm/sys/ready";

struct RestFixture {
    replies: std::sync::Mutex<std::collections::VecDeque<(&'static str, u16, Json)>>,
    protected: bool,
}

impl HttpExchange for RestFixture {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let (path, status, body) = self.replies.lock().unwrap().pop_front().unwrap();
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, path);
        assert_eq!(request.body, [] as [u8; 0]);
        Ok(HttpReply {
            status,
            headers: Vec::new(),
            body: serde_json::to_vec(&body).unwrap(),
        })
    }

    fn protects_secrets(&self) -> bool {
        self.protected
    }
}

fn rest_fixture(replies: impl IntoIterator<Item = (&'static str, u16, Json)>) -> Driver {
    Driver::from(RestDriver::new(Connection::exchange(RestFixture {
        replies: std::sync::Mutex::new(replies.into_iter().collect()),
        protected: true,
    })))
}

mod license {
    use super::*;
    use bigip_control::baseline::LicenseStatus;

    const ROUTE: &str = "/mgmt/tm/sys/license";
    const SECRET: &str = "fixture-secret-registration-key";
    const REPORT: &str = r#"sys license {
        license-end-date "2027/01/06"
        licensed-version "21.1.0"
        platform-id "Z100k"
        registration-key "fixture-secret-registration-key"
        service-check-date "2026/07/30"
    }"#;

    struct TmshLicense {
        stdout: &'static str,
        stderr: &'static str,
        protected: bool,
    }

    impl TmshCarrier for TmshLicense {
        fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
            assert!(self.protected);
            assert_eq!(
                request.command.as_deref(),
                Some("show /sys license field-fmt")
            );
            assert!(request.input.is_none());
            let reply = TmshReply {
                stdout: self.stdout.into(),
                stderr: self.stderr.into(),
                exit: Some(i32::from(!self.stderr.is_empty())),
            };
            assert!(!format!("{reply:?}").contains(SECRET));
            Ok(reply)
        }

        fn protects_replies(&self) -> bool {
            self.protected
        }
    }

    fn tmsh(stdout: &'static str, stderr: &'static str, protected: bool) -> Driver {
        Driver::from(TmshDriver::new(Connection::tmsh(TmshLicense {
            stdout,
            stderr,
            protected,
        })))
    }

    fn status(drivers: impl Into<Drivers>) -> Result<LicenseStatus, bigip_control::Error> {
        Adaptor::open([("edge", drivers.into())], Providers::in_memory())
            .unwrap()
            .device("edge")
            .unwrap()
            .license_status(&Call::new())
    }

    fn body() -> Json {
        statistics(
            ROUTE,
            &json!({
                "licensedVersion": {"description": "21.1.0"},
                "platformId": {"description": "Z100k"},
                "licenseEndDate": {"description": "2027/01/06"},
                "serviceCheckDate": {"description": "2026/07/30"},
                "registrationKey": {"description": SECRET}
            }),
        )
    }

    #[test]
    fn both_live_codecs_project_the_same_status_without_registration_data() {
        let rest = status(rest_fixture([(ROUTE, 200, body())])).unwrap();
        let tmsh = status(tmsh(REPORT, "", true)).unwrap();
        assert_eq!(rest, tmsh);
        assert_eq!(rest.licensed_version.as_deref(), Some("21.1.0"));
        assert_eq!(rest.platform_id.as_deref(), Some("Z100k"));
        assert_eq!(rest.license_end_date.as_deref(), Some("2027/01/06"));
        assert_eq!(rest.service_check_date.as_deref(), Some("2026/07/30"));
        assert!(!serde_json::to_string(&rest).unwrap().contains(SECRET));
    }

    #[test]
    fn missing_and_ambiguous_evidence_is_preserved_as_unknown() {
        let mut reply = body();
        let licence = reply["entries"].as_object_mut().unwrap();
        licence.insert("https://localhost/mgmt/tm/sys/license/1".into(), json!({}));
        assert_eq!(
            status(rest_fixture([(ROUTE, 200, reply)])).unwrap(),
            LicenseStatus::default()
        );
        assert_eq!(
            status(tmsh("", "Can't load license, may not be operational", true)).unwrap(),
            LicenseStatus::default()
        );
        assert_eq!(
            status(tmsh(
                "Can't load license, may not be operational\n",
                "",
                true
            ))
            .unwrap(),
            LicenseStatus::default()
        );
        let partial = status(tmsh(
            "sys license {\n platform-id Z100k\n licensed-version 21.1.0\n licensed-version 20.0\n}\n",
            "",
            true,
        ))
        .unwrap();
        assert_eq!(partial.platform_id.as_deref(), Some("Z100k"));
        assert_eq!(partial.licensed_version, None);
        assert_eq!(partial.license_end_date, None);
    }

    #[test]
    fn a_missing_route_allows_fallback_and_a_denial_does_not() {
        let missing = rest_fixture([(ROUTE, 404, json!({}))]);
        let shell = tmsh(REPORT, "", true);
        assert_eq!(
            status([missing, shell])
                .unwrap()
                .licensed_version
                .as_deref(),
            Some("21.1.0")
        );
        let denied = rest_fixture([(ROUTE, 403, json!({"code": 403, "message": SECRET}))]);
        let must_not_run = tmsh("", "", false);
        let error = status([denied, must_not_run]).unwrap_err();
        assert_eq!(error.problem().class, Class::Denied);
        assert_eq!(error.problem().native.status, Some(403));
        assert!(!format!("{error:?} {error}").contains(SECRET));

        let error = status(tmsh("", SECRET, true)).unwrap_err();
        assert_eq!(error.problem().class, Class::Refused);
        assert!(!format!("{error:?} {error}").contains(SECRET));
    }

    #[test]
    fn no_licence_read_uses_an_unprotected_carrier() {
        let clear_rest = RestFixture {
            replies: std::sync::Mutex::default(),
            protected: false,
        };
        let rest = Driver::from(RestDriver::new(Connection::exchange(clear_rest)));
        for driver in [rest, tmsh("", "", false)] {
            let error = status(driver).unwrap_err();
            assert_eq!(error.problem().code, "bigip.secret.not-allowed");
        }
    }
}

fn statistics(route: &str, entries: &Json) -> Json {
    json!({ "entries": {
        (format!("https://localhost{route}/0")): { "nestedStats": { "entries": entries } }
    } })
}

fn rest_mcp(phase: &str) -> Json {
    statistics(MCP, &json!({ "phase": { "description": phase } }))
}

#[test]
fn rest_reads_each_baseline_flag_and_the_mcp_phase() {
    let rest = rest_fixture([
        (MCP, 200, rest_mcp("running")),
        (
            READY,
            200,
            statistics(
                READY,
                &json!({
                    "configReady": { "description": "yes" },
                    "licenseReady": { "description": "no" },
                    "provisionReady": { "description": "yes" }
                }),
            ),
        ),
    ]);
    let adaptor = Adaptor::open([("edge", Drivers::from(rest))], Providers::in_memory()).unwrap();
    let report = adaptor
        .device("edge")
        .unwrap()
        .baseline_readiness(&Call::new())
        .unwrap();
    assert_eq!(report.mcp_phase.as_deref(), Some("running"));
    assert_eq!(report.config, Some(true));
    assert_eq!(report.license, Some(false));
    assert_eq!(report.provision, Some(true));
    assert!(report.configuration_ready());
}

#[test]
fn configuration_readiness_cannot_supply_do_service_evidence() {
    const DO_INFO: &str = "/mgmt/shared/declarative-onboarding/info";
    let rest = rest_fixture([
        (MCP, 200, rest_mcp("running")),
        (
            READY,
            200,
            statistics(
                READY,
                &json!({
                    "configReady": { "description": "yes" },
                    "licenseReady": { "description": "yes" },
                    "provisionReady": { "description": "yes" }
                }),
            ),
        ),
        (DO_INFO, 404, json!({})),
        (DO_INFO, 200, json!({ "version": "1.47.0" })),
        (
            DO_INFO,
            200,
            json!({
                "version": "1.47.0",
                "schemaMinimum": "1.0.0",
                "schemaCurrent": "1.47.0"
            }),
        ),
    ]);
    let adaptor = Adaptor::open([("edge", Drivers::from(rest))], Providers::in_memory()).unwrap();
    let device = adaptor.device("edge").unwrap();
    let call = Call::new();
    let baseline = device.baseline_readiness(&call).unwrap();
    assert!(baseline.configuration_ready());
    assert_eq!(baseline.license, Some(true));
    assert_eq!(baseline.provision, Some(true));

    let unavailable = device.onboarding_extension(&call).unwrap_err();
    assert_eq!(unavailable.problem().native.status, Some(404));
    let incomplete = device.onboarding_extension(&call).unwrap_err();
    assert_eq!(incomplete.problem().class, Class::Integrity);

    let extension = device.onboarding_extension(&call).unwrap();
    assert_eq!(extension.version, "1.47.0");
    assert_eq!(extension.schema_minimum, "1.0.0");
    assert_eq!(extension.schema_current, "1.47.0");
}

#[test]
fn rest_does_not_qualify_from_an_ambiguous_row_or_an_unrecognised_flag() {
    let mut mcp = rest_mcp("running");
    mcp["entries"]["https://localhost/mgmt/tm/sys/mcp-state/1"] =
        json!({ "nestedStats": { "entries": { "phase": { "description": "platform" } } } });
    let rest = rest_fixture([
        (MCP, 200, mcp),
        (
            READY,
            200,
            statistics(
                READY,
                &json!({
                    "configReady": { "description": "yes" },
                    "licenseReady": { "description": "later" }
                }),
            ),
        ),
    ]);
    let adaptor = Adaptor::open([("edge", Drivers::from(rest))], Providers::in_memory()).unwrap();
    let report = adaptor
        .device("edge")
        .unwrap()
        .baseline_readiness(&Call::new())
        .unwrap();
    assert_eq!(report.mcp_phase, None);
    assert_eq!(report.config, Some(true));
    assert_eq!(report.license, None);
    assert_eq!(report.provision, None);
    assert!(!report.configuration_ready());
}

#[test]
fn rest_permission_denial_stops_fallback_to_tmsh() {
    let rest = rest_fixture([(MCP, 200, rest_mcp("running")), (READY, 403, json!({}))]);
    let tmsh = Driver::from(TmshDriver::new(Connection::tmsh(TmshFixture {
        mcp: RUNNING,
        ready: "sys bigip-ready {\n config-ready yes\n}\n",
    })));
    let adaptor = Adaptor::open(
        [("edge", Drivers::from([rest, tmsh]))],
        Providers::in_memory(),
    )
    .unwrap();
    let error = adaptor
        .device("edge")
        .unwrap()
        .baseline_readiness(&Call::new())
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Denied);
    assert_eq!(error.problem().native.status, Some(403));
}

const RUNNING: &str = "\
-----------------------
Sys::mcpd State:
-----------------------
Running Phase       running
";

#[test]
fn reads_mcp_phase_and_each_device_readiness_flag() {
    let device = fixture_device(
        RUNNING,
        "sys bigip-ready {\n config-ready yes\n license-ready no\n provision-ready yes\n}\n",
    );
    let report = device.baseline_readiness(&Call::new()).unwrap();
    assert_eq!(report.mcp_phase.as_deref(), Some("running"));
    assert_eq!(report.config, Some(true));
    assert_eq!(report.license, Some(false));
    assert_eq!(report.provision, Some(true));
    assert!(report.configuration_ready());
}

#[test]
fn missing_or_unrecognised_evidence_does_not_pass_the_configuration_gate() {
    let device = fixture_device(RUNNING, "sys bigip-ready {\n config-ready later\n}\n");
    let report = device.baseline_readiness(&Call::new()).unwrap();
    assert_eq!(report.config, None);
    assert_eq!(report.license, None);
    assert!(!report.configuration_ready());

    let device = fixture_device(
        "Sys::mcpd State:\nRunning Phase    platform\n",
        "sys bigip-ready {\n config-ready yes\n}\n",
    );
    let report = device.baseline_readiness(&Call::new()).unwrap();
    assert_eq!(report.config, Some(true));
    assert!(!report.configuration_ready());
}

#[test]
fn a_cancelled_read_does_not_contact_the_device() {
    let device = fixture_device(RUNNING, "");
    let call = Call::new();
    call.cancel();
    let error = device.baseline_readiness(&call).unwrap_err();
    assert_eq!(error.problem().class, Class::Cancelled);
}

#[test]
fn selects_a_driver_that_observes_the_baseline() {
    let rest = rest_fixture([(MCP, 404, json!({})), (MCP, 404, json!({}))]);
    let tmsh = Driver::from(TmshDriver::new(Connection::tmsh(TmshFixture {
        mcp: RUNNING,
        ready: "sys bigip-ready {\n config-ready yes\n}\n",
    })));
    let adaptor = Adaptor::open(
        [
            ("rest-only", Drivers::from(rest.clone())),
            ("combined", Drivers::from([rest, tmsh])),
        ],
        Providers::in_memory(),
    )
    .unwrap();
    let call = Call::new();
    let error = adaptor
        .device("rest-only")
        .unwrap()
        .baseline_readiness(&call)
        .unwrap_err();
    assert_eq!(&*error.problem().code, "bigip.baseline.readiness");
    let report = adaptor
        .device("combined")
        .unwrap()
        .baseline_readiness(&call)
        .unwrap();
    assert!(report.configuration_ready());
}

#[derive(Default)]
struct ProvisionFixture {
    level: std::sync::atomic::AtomicBool,
    configuration_unready: std::sync::atomic::AtomicBool,
    provisioning_unready: std::sync::atomic::AtomicBool,
    /// The reads of the readiness that fail after the change.
    restarting: std::sync::atomic::AtomicUsize,
    writes: std::sync::atomic::AtomicUsize,
    lose_reply: bool,
    drop_before_effect: bool,
}

impl TmshCarrier for ProvisionFixture {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        use std::sync::atomic::Ordering::SeqCst;

        let stdout = match request.command.as_deref() {
            Some("cd / ; list sys provision ltm all-properties") => {
                if self.level.load(SeqCst) {
                    "sys provision ltm {\n level nominal\n}\n"
                } else {
                    "sys provision ltm {\n level minimum\n}\n"
                }
            }
            Some("show /sys mcp-state") => RUNNING,
            Some("show /sys ready field-fmt") => {
                if self.level.load(SeqCst) && self.restarting.load(SeqCst) > 0 {
                    self.restarting.fetch_sub(1, SeqCst);
                    return Ok(TmshReply {
                        stderr: "The connection to mcpd has been lost, try again.".into(),
                        exit: Some(1),
                        ..TmshReply::default()
                    });
                }
                match (
                    self.configuration_unready.load(SeqCst),
                    self.provisioning_unready.load(SeqCst),
                ) {
                    (false, false) => {
                        "sys bigip-ready {
 config-ready yes
 provision-ready yes
}
"
                    }
                    (true, false) => {
                        "sys bigip-ready {
 config-ready no
 provision-ready yes
}
"
                    }
                    (_, true) => {
                        "sys bigip-ready {
 config-ready yes
 provision-ready no
}
"
                    }
                }
            }
            Some("show sys version") => {
                "Sys::Version\nMain Package\n  Version    21.1.0\n  Build    0.0.1\n"
            }
            Some("modify /sys provision ltm level nominal") => {
                self.writes.fetch_add(1, SeqCst);
                self.level.store(!self.drop_before_effect, SeqCst);
                if self.lose_reply {
                    return Err(
                        Problem::new(Class::Unavailable, "fixture.drop", "reply dropped")
                            .delivered(bigip_control::Delivery::MaybeDelivered),
                    );
                }
                ""
            }
            command => panic!("unexpected command: {command:?}"),
        };
        assert!(request.input.is_none());
        Ok(TmshReply {
            stdout: stdout.into(),
            exit: Some(0),
            ..TmshReply::default()
        })
    }
}

fn provisioning_device(
    fixture: std::sync::Arc<ProvisionFixture>,
) -> bigip_control::blocking::Device {
    let driver = TmshDriver::new(Connection::tmsh(fixture));
    Adaptor::open([("edge", Drivers::from(driver))], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

#[test]
fn provisioning_previews_the_baseline_effect_and_requires_capability_evidence() {
    use bigip_control::baseline::ProvisionLevel;
    use std::sync::{Arc, atomic::Ordering::SeqCst};

    let fixture = Arc::new(ProvisionFixture::default());
    let device = provisioning_device(fixture.clone());
    let call = Call::new();
    let mut transaction = device
        .provisioning("ltm", ProvisionLevel::Nominal, None)
        .unwrap();
    let unread = transaction.preview();
    assert_eq!(unread.requirements.len(), 1);
    assert_eq!(
        unread.to_json()["requirements"],
        serde_json::json!(["sys provision ltm"])
    );
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    assert!(preview.to_json().get("requirements").is_none());
    unproven::check(&preview);
    assert_eq!(preview.units.len(), 1);
    assert_eq!(
        preview.units[0].native,
        "modify /sys provision ltm level nominal"
    );
    assert_eq!(preview.units[0].writes, ["device.provisioning"]);
    assert_eq!(preview.units[0].guarantee, "per-step");
    assert!(preview.irreversible[0].message.contains("restart services"));
    transaction.accept_irreversible();
    let error = transaction.submit(&call).unwrap_err();
    assert_eq!(&*error.problem().code, "bigip.qualify.capability");
    assert_eq!(fixture.writes.load(SeqCst), 0);
}

#[test]
fn provisioning_does_not_mix_with_workload_edits() {
    use bigip_control::baseline::ProvisionLevel;
    let device = provisioning_device(std::sync::Arc::new(ProvisionFixture::default()));
    assert!(
        device
            .provisioning("ltm ; save sys config", ProvisionLevel::Nominal, None)
            .is_err()
    );

    let mut transaction = device
        .provisioning("ltm", ProvisionLevel::Nominal, None)
        .unwrap();
    let pool = device.key("ltm/pool", "/Common/web").unwrap();
    transaction.set(&pool, &["description"], "workload edit".into());
    assert!(!transaction.preview().is_ready());
    let preview = transaction.preview();
    assert_eq!(preview.blockers[0].code, "bigip.preview.changed");
    assert_eq!(preview.units.len(), 0);
}

#[derive(Default)]
struct ProvisionReceipt(std::sync::Mutex<Option<bigip_adaptor::port::Receipt>>);

impl bigip_adaptor::port::Recorder for ProvisionReceipt {
    fn receipt(
        &self,
        _attempt: &str,
        receipt: &bigip_adaptor::port::Receipt,
    ) -> Result<(), Problem> {
        *self.0.lock().unwrap() = Some(receipt.clone());
        Ok(())
    }
}

#[test]
fn lost_provisioning_reply_is_recovered_by_readback_without_replay() {
    use bigip_adaptor::{
        codec::tmsh::TmshCodec,
        port::{Outcome, Transactions},
    };
    use bigip_control::baseline::ProvisionLevel;
    use std::sync::{Arc, atomic::Ordering::SeqCst};

    for drop_before_effect in [false, true] {
        let fixture = Arc::new(ProvisionFixture {
            lose_reply: true,
            drop_before_effect,
            ..ProvisionFixture::default()
        });
        let call = Call::new();
        let device = provisioning_device(fixture.clone());
        let mut transaction = device
            .provisioning("ltm", ProvisionLevel::Nominal, None)
            .unwrap();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let [unit] = preview.units_for_execution() else {
            panic!("wrong provisioning preview: {preview:?}");
        };

        let codec = TmshCodec::new(fixture.clone());
        let record = ProvisionReceipt::default();
        assert!(matches!(
            codec.submit(&call, unit, "run", "attempt", &record),
            Outcome::InDoubt { .. }
        ));
        let receipt = record.0.lock().unwrap().clone().unwrap();
        assert!(receipt.sent());
        assert!(codec.revoke(&call, unit, Some(&receipt)).is_err());
        for _ in 0..2 {
            let outcome = codec.resolve(&call, unit, "run", "attempt", Some(&receipt));
            if drop_before_effect {
                assert!(
                    matches!(outcome, Outcome::InDoubt { receipt: Some(ref saved), .. } if saved == &receipt)
                );
            } else {
                assert!(matches!(outcome, Outcome::Satisfied { .. }), "{outcome:?}");
            }
        }
        assert_eq!(fixture.writes.load(SeqCst), 1);
    }
}

#[test]
fn acknowledged_provisioning_waits_for_applied_level_and_configuration_readiness() {
    use bigip_adaptor::{
        codec::tmsh::TmshCodec,
        port::{Outcome, Receipt, Transactions},
    };
    use bigip_control::baseline::ProvisionLevel;
    use std::sync::{Arc, atomic::Ordering::SeqCst};

    let fixture = Arc::new(ProvisionFixture {
        drop_before_effect: true,
        ..ProvisionFixture::default()
    });
    let device = provisioning_device(fixture.clone());
    let call = Call::new();
    let mut transaction = device
        .provisioning("ltm", ProvisionLevel::Nominal, None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let unit = &preview.units_for_execution()[0];
    let record = ProvisionReceipt::default();
    let codec = TmshCodec::new(fixture.clone());
    let brief = Call::within(std::time::Duration::from_millis(50));
    let initial = codec.submit(&brief, unit, "run", "attempt", &record);
    let Some(Receipt::Provisioning {
        sent: true,
        acknowledged: true,
    }) = record.0.lock().unwrap().as_ref().cloned()
    else {
        panic!("native acknowledgement was not recorded");
    };
    let receipt =
        Receipt::from_json(&record.0.lock().unwrap().as_ref().unwrap().to_json()).unwrap();
    assert!(
        matches!(initial, Outcome::InDoubt { receipt: Some(ref saved), .. } if saved == &receipt)
    );
    drop(codec);

    let reopened = TmshCodec::new(fixture.clone());
    fixture.level.store(true, SeqCst);
    fixture.configuration_unready.store(true, SeqCst);
    assert!(matches!(
        reopened.resolve(&call, unit, "run", "attempt", Some(&receipt)),
        Outcome::InDoubt { receipt: Some(ref saved), .. } if saved == &receipt
    ));
    fixture.configuration_unready.store(false, SeqCst);
    fixture.provisioning_unready.store(true, SeqCst);
    assert!(matches!(
        reopened.resolve(&call, unit, "run", "attempt", Some(&receipt)),
        Outcome::InDoubt { receipt: Some(ref saved), .. } if saved == &receipt
    ));

    fixture.provisioning_unready.store(false, SeqCst);
    let result = reopened.resolve(&call, unit, "run", "attempt", Some(&receipt));
    assert!(
        matches!(result, Outcome::Committed { ref attempt, ref readback } if attempt == "attempt" && readback.drift.is_empty()),
        "{result:?}"
    );
    let legacy = Receipt::Single {
        step: 1,
        sent: true,
    };
    assert!(matches!(
        reopened.resolve(&call, unit, "run", "attempt", Some(&legacy)),
        Outcome::Satisfied { .. }
    ));
    assert_eq!(fixture.writes.load(SeqCst), 1);
}

#[test]
fn a_module_change_waits_while_the_device_restarts_services() {
    use bigip_adaptor::{
        codec::tmsh::TmshCodec,
        port::{Outcome, Transactions},
    };
    use bigip_control::baseline::ProvisionLevel;
    use std::sync::{Arc, atomic::Ordering::SeqCst};

    let fixture = Arc::new(ProvisionFixture {
        restarting: 2.into(),
        ..ProvisionFixture::default()
    });
    let call = Call::new();
    let mut transaction = provisioning_device(fixture.clone())
        .provisioning("ltm", ProvisionLevel::Nominal, None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let outcome = TmshCodec::new(fixture.clone()).submit(
        &call,
        &preview.units_for_execution()[0],
        "run",
        "attempt",
        &ProvisionReceipt::default(),
    );
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    assert_eq!(fixture.restarting.load(SeqCst), 0);
    assert_eq!(fixture.writes.load(SeqCst), 1);
}

struct RestProvisioning;

impl bigip_transport::HttpExchange for RestProvisioning {
    fn exchange(
        &self,
        _call: &Call,
        request: &bigip_transport::HttpRequest,
    ) -> Result<bigip_transport::HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        if request.path == "/mgmt/tm/sys/version" {
            return Err(Problem::new(
                bigip_call::Class::Unavailable,
                "test.version",
                "this device does not tell its version",
            ));
        }
        assert_eq!(
            request.path,
            "/mgmt/tm/sys/provision/ltm?expandSubcollections=true"
        );
        Ok(bigip_transport::HttpReply {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: br#"{"name":"ltm","level":"dedicated"}"#.to_vec(),
        })
    }
}

#[test]
fn provisioning_plans_use_the_write_carriers_baseline_in_a_mixed_adaptor() {
    use bigip_control::baseline::ProvisionLevel;

    let rest = Driver::from(RestDriver::new(Connection::exchange(RestProvisioning)));
    let tmsh = Driver::from(TmshDriver::new(Connection::tmsh(
        ProvisionFixture::default(),
    )));
    let adaptor = Adaptor::open(
        [
            ("rest-only", Drivers::from(rest.clone())),
            ("combined", Drivers::from([rest, tmsh])),
        ],
        Providers::in_memory(),
    )
    .unwrap();
    let call = Call::new();
    let rest_only = adaptor.device("rest-only").unwrap();
    let mut transaction = rest_only
        .provisioning("ltm", ProvisionLevel::Dedicated, None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    assert!(preview.units.is_empty(), "REST already observed dedicated");

    let combined = adaptor.device("combined").unwrap();
    let mut transaction = combined
        .provisioning("ltm", ProvisionLevel::Dedicated, None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    unproven::check(&preview);
    assert_eq!(
        preview.units[0].native,
        "modify /sys provision ltm level dedicated"
    );
}

#[test]
fn provisioning_checks_for_changes_again_before_sending() {
    use bigip_adaptor::{
        codec::tmsh::TmshCodec,
        port::{Outcome, Proof, Transactions},
    };
    use bigip_control::baseline::ProvisionLevel;
    use std::sync::{Arc, atomic::Ordering::SeqCst};

    let fixture = Arc::new(ProvisionFixture::default());
    let device = provisioning_device(fixture.clone());
    let call = Call::new();
    let mut transaction = device
        .provisioning("ltm", ProvisionLevel::Nominal, None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let [unit] = preview.units_for_execution() else {
        panic!("wrong provisioning preview: {preview:?}");
    };
    fixture.level.store(true, SeqCst);
    let codec = TmshCodec::new(fixture.clone());
    let record = ProvisionReceipt::default();
    assert!(matches!(
        codec.submit(&call, unit, "run", "attempt", &record),
        Outcome::NotCommitted {
            proof: Proof::Stale,
            ..
        }
    ));
    assert!(record.0.lock().unwrap().is_none());
    assert_eq!(fixture.writes.load(SeqCst), 0);
}

/// A run that revision 81b1add stored after it lost the reply. Its key is
/// `/ltm`.
const OLD_RUN: &str = "run-267d294ad2fe2618";
const OLD_JOURNAL: &str = include_str!("provision_journal/run-267d294ad2fe2618.json");

#[test]
fn a_run_with_the_old_module_name_recovers_without_a_send_and_blocks_a_new_run() {
    use bigip_adaptor::{Appliance, Bound, Writes, codec::tmsh::TmshCodec};
    use bigip_call::RunRef;
    use bigip_control::baseline::ProvisionLevel;
    use bigip_execution::{Executor, FileStore, RunState};
    use std::sync::{Arc, atomic::Ordering::SeqCst};

    let call = Call::new();
    for (applied, expected) in [(true, RunState::Satisfied), (false, RunState::InDoubt)] {
        let path =
            std::env::temp_dir().join(format!("bigip-provision-{}-{applied}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join(format!("{OLD_RUN}.json")), OLD_JOURNAL).unwrap();
        let fixture = Arc::new(ProvisionFixture::default());
        fixture.level.store(applied, SeqCst);
        let codec = Arc::new(TmshCodec::new(fixture.clone()));
        let appliance = Appliance::new(
            "edge",
            Bound::Codec(codec.clone()),
            Some(Writes {
                source: codec.clone(),
                transactions: codec,
            }),
        );
        for _ in 0..2 {
            let store = FileStore::open(&path).unwrap();
            let run = Executor::new(&store, &appliance)
                .drive(&call, &RunRef(OLD_RUN.into()))
                .unwrap();
            assert_eq!(run.state, expected, "{run:?}");
        }

        // A settled run does not block, so only the other case has a new run.
        if !applied {
            let mut new = provisioning_device(fixture.clone())
                .provisioning("ltm", ProvisionLevel::Nominal, Some("again"))
                .unwrap();
            new.load(&call).unwrap();
            let edits: Vec<_> = new.edits().cloned().collect();
            assert_eq!(edits[0].key().name.as_deref(), Some("ltm"));
            let store = FileStore::open(&path).unwrap();
            let executor = Executor::new(&store, &appliance);
            let run = executor.admit("again", &new.preview(), &edits).unwrap();
            let held = executor.drive(&call, &run).unwrap_err();
            assert_eq!(held.code, "bigip.lock.held");
            assert!(held.message.contains(OLD_RUN), "{}", held.message);
        }
        assert_eq!(fixture.writes.load(SeqCst), 0);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn a_module_key_is_bare_and_a_name_with_a_partition_is_refused() {
    let device = provisioning_device(std::sync::Arc::new(ProvisionFixture::default()));
    for name in ["ltm", "/ltm"] {
        let key = device.key("sys/provision", name).unwrap();
        assert_eq!(key.name.as_deref(), Some("ltm"));
    }
    for name in ["/Common/ltm", "Common/ltm", "/"] {
        let error = device.key("sys/provision", name).unwrap_err();
        assert_eq!(error.problem().code, "bigip.key.invalid", "{name}");
    }
}

#[test]
fn a_waf_signature_has_a_bare_name_and_a_policy_needs_its_partition() {
    let device = provisioning_device(std::sync::Arc::new(ProvisionFixture::default()));
    for kind in ["asm/signatures", "asm/signature-sets"] {
        let key = device.key(kind, "Shop SQL injection").unwrap();
        assert_eq!(key.name.as_deref(), Some("Shop SQL injection"), "{kind}");
    }
    for kind in ["asm/policy", "ltm/pool"] {
        let error = device.key(kind, "shop").unwrap_err();
        assert_eq!(error.problem().code, "bigip.key.invalid", "{kind}");
    }
}

/// A claim that revision 81b1add stored under the key `/ltm`.
const OLD_CLAIM: &str = "claim-a9982cbd1303b3f24886090abd4e581d.json";
const OLD_CLAIM_TEXT: &str =
    include_str!("provision_journal/claim-a9982cbd1303b3f24886090abd4e581d.json");

#[test]
fn a_claim_with_the_old_module_name_still_protects_the_module() {
    use bigip_control::blocking::Adoption;
    use bigip_object::ObjectRef;
    use std::sync::{Arc, atomic::Ordering::SeqCst};

    let path = std::env::temp_dir().join(format!("bigip-provision-claim-{}", std::process::id()));
    std::fs::create_dir_all(path.join("claims")).unwrap();
    let file = path.join("claims").join(OLD_CLAIM);
    std::fs::write(&file, OLD_CLAIM_TEXT).unwrap();
    let fixture = Arc::new(ProvisionFixture::default());
    let device = Adaptor::open(
        [(
            "edge",
            Drivers::from(TmshDriver::new(Connection::tmsh(fixture.clone()))),
        )],
        Providers::journal(&path).unwrap(),
    )
    .unwrap()
    .device("edge")
    .unwrap();
    let call = Call::new();
    let key = |name: &str| ObjectRef::new("sys/provision", name);
    let adoption = |owner: &str| Adoption {
        owner: owner.into(),
        managed: vec!["level".into()],
        actor: "operator".into(),
        approval: "CHG-2".into(),
    };

    for owner in [None, Some("billing"), Some("shop")] {
        let mut tx = device.transaction(None);
        tx.set(&key("ltm"), &["level"], "nominal".into());
        if let Some(owner) = owner {
            tx.set_owner(owner);
        }
        tx.load(&call).unwrap();
        let refused = tx
            .preview()
            .blockers
            .iter()
            .any(|blocker| blocker.code == "bigip.ownership.other");
        assert_eq!(refused, owner != Some("shop"), "{owner:?}");
    }
    for name in ["ltm", "/ltm"] {
        let claims = device.claims(&[key(name)]).unwrap();
        assert_eq!(claims[0].as_ref().unwrap().owner, "shop");
        for error in [
            device.adopt(&call, &[key(name)], &adoption("billing"), None),
            device.relinquish(&[key(name)], &adoption("billing")),
        ] {
            assert_eq!(
                error.unwrap_err().problem().code,
                "bigip.ownership.other",
                "{name}"
            );
        }
    }
    // Only the owner replaces or ends the claim, and there is one claim.
    assert_eq!(std::fs::read_to_string(&file).unwrap(), OLD_CLAIM_TEXT);
    device
        .adopt(&call, &[key("ltm")], &adoption("shop"), None)
        .unwrap();
    device.relinquish(&[key("ltm")], &adoption("shop")).unwrap();
    assert!(!file.exists());
    assert_eq!(device.claims(&[key("/ltm")]).unwrap(), [None]);
    assert_eq!(fixture.writes.load(SeqCst), 0);
    std::fs::remove_dir_all(path).unwrap();
}
