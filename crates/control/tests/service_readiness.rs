// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::baseline::services::{Purpose, Service, ServiceReadiness, ServiceState};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Error, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_fixture::{BASE_MAC, LIST_DEVICES, list_devices};
use serde_json::json;

const READY: &str = "sys ready {\n config-ready yes\n license-ready yes\n provision-ready yes\n}\n";

struct Shell {
    ready: &'static str,
    rows: &'static [(&'static str, &'static str)],
    refuse: Option<&'static str>,
}

impl TmshCarrier for Shell {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(request.input.is_none());
        let command = request.command.as_deref().unwrap();
        let mut reply = TmshReply {
            exit: Some(0),
            ..TmshReply::default()
        };
        match command {
            "show /sys mcp-state" => {
                reply.stdout = "Sys::MCP State\nRunning Phase  running\n".into();
            }
            "show /sys ready field-fmt" => reply.stdout = self.ready.into(),
            "cd / ; list auth user watcher partition-access shell" => {
                reply.stdout = "auth user watcher {\n partition-access {\n all-partitions {\n role operator\n }\n }\n shell tmsh\n}\n".into();
            }
            LIST_DEVICES => reply.stdout = list_devices(BASE_MAC),
            _ => {
                let name = command.strip_prefix("show /sys service ").unwrap();
                if self.refuse == Some(name) {
                    reply.exit = Some(1);
                    reply.stderr = "Data Input Error: not permitted".into();
                } else {
                    let row = self.rows.iter().find(|(service, _)| *service == name);
                    reply.stdout = row.expect("unexpected service").1.into();
                }
            }
        }
        Ok(reply)
    }
}

fn device(drivers: impl Into<Driver>) -> Device {
    Adaptor::open([("edge", drivers.into())], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

fn shell(ready: &'static str, rows: &'static [(&'static str, &'static str)]) -> Driver {
    Driver::from(TmshDriver::new(Connection::tmsh(Shell {
        ready,
        rows,
        refuse: None,
    })))
}

fn read(ready: &'static str, purpose: Purpose, rows: &'static [(&str, &str)]) -> ServiceReadiness {
    device(shell(ready, rows))
        .service_readiness(&Call::new(), purpose)
        .unwrap()
}

#[test]
fn each_purpose_reads_only_its_services_and_needs_all_of_them() {
    let report = read(
        READY,
        Purpose::Extensions,
        &[
            ("mcpd", "mcpd         run (pid 5912) 3 days\n"),
            ("httpd", "httpd        run (pid 7001) 3 days, 2 starts\n"),
            ("restjavad", "restjavad    run (pid 6100) 40 days\n"),
            ("restnoded", "restnoded    down 12 seconds, normally up\n"),
        ],
    );
    assert!(report.baseline.configuration_ready());
    assert_eq!(report.services[&Service::Restnoded], ServiceState::Down);
    assert_eq!(report.waiting(), [Service::Restnoded]);
    assert!(!report.ready());

    let report = read(
        READY,
        Purpose::Traffic,
        &[
            ("mcpd", "mcpd run (pid 5912) 3 days\n"),
            ("tmm", "tmm run (pid 8000) 3 days\n"),
        ],
    );
    assert_eq!(report.services.len(), 2);
    assert!(report.ready());
}

#[test]
fn running_services_cannot_replace_the_configuration_gate() {
    let report = read(
        "sys ready {\n config-ready no\n license-ready yes\n provision-ready yes\n}\n",
        Purpose::Configuration,
        &[("mcpd", "mcpd run (pid 5912) 3 days\n")],
    );
    assert_eq!(report.waiting(), []);
    assert!(!report.ready());
}

#[test]
fn unrecognised_and_ambiguous_rows_stay_unknown() {
    for row in [
        "",
        "mcpd\n",
        "mcpd run\n",
        "mcpd run (pid none) 3 days\n",
        "mcpd run (pid 0) 3 days\n",
        "mcpd running\n",
        "tmm run (pid 12) 3 days\n",
        "mcpd run (pid 12) 3 days\nmcpd down 1 seconds\n",
    ] {
        let rows: &'static [(&str, &str)] = Box::leak(Box::new([("mcpd", row)]));
        let report = read(READY, Purpose::Configuration, rows);
        assert_eq!(
            report.services[&Service::Mcpd],
            ServiceState::Unknown,
            "{row:?}"
        );
        assert!(!report.ready());
    }
}

#[test]
fn a_refused_service_read_is_an_error_and_not_a_state() {
    let driver = Driver::from(TmshDriver::new(Connection::tmsh(Shell {
        ready: READY,
        rows: &[],
        refuse: Some("mcpd"),
    })));
    let error = device(driver)
        .service_readiness(&Call::new(), Purpose::Configuration)
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Refused);
}

struct Rest;

impl HttpExchange for Rest {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let entries = match request.path.as_str() {
            "/mgmt/tm/sys/mcp-state" => json!({"phase": {"description": "running"}}),
            "/mgmt/tm/sys/ready" => json!({
                "configReady": {"description": "yes"},
                "licenseReady": {"description": "yes"},
                "provisionReady": {"description": "yes"}
            }),
            "/mgmt/tm/cm/device?$select=selfDevice,baseMac" | "/mgmt/tm/sys/hardware" => json!({}),
            path => panic!("unexpected path {path}"),
        };
        let row = format!("https://localhost{}/0", request.path);
        let body = json!({"entries": {(row): {"nestedStats": {"entries": entries}}}});
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

#[test]
fn rest_supplies_the_gate_and_needs_a_shell_for_services() {
    let rest = || Driver::from(RestDriver::new(Connection::exchange(Rest)));
    let call = Call::new();
    let error: Error = device(rest())
        .service_readiness(&call, Purpose::Traffic)
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Unsupported);

    let both = device([
        rest(),
        shell(
            "",
            &[
                ("mcpd", "mcpd run (pid 5912) 3 days\n"),
                ("tmm", "tmm run (pid 8000) 3 days\n"),
            ],
        ),
    ]);
    assert!(
        both.service_readiness(&call, Purpose::Traffic)
            .unwrap()
            .ready()
    );
}

/// REST after a module change: no connection, or a proxy without its service.
struct NoRest(bool);

impl HttpExchange for NoRest {
    fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
        if self.0 {
            return Ok(HttpReply {
                status: 503,
                headers: vec![],
                body: b"Service Unavailable".to_vec(),
            });
        }
        Err(Problem::new(
            Class::Unavailable,
            "bigip.transport.not-sent",
            "refused",
        ))
    }
}

/// The text of a stopped `httpd` is from 21.1.0.4 (LAB-09).
#[test]
fn the_shell_names_the_service_that_keeps_rest_away() {
    for proxy in [false, true] {
        let alone = device(Driver::from(RestDriver::new(Connection::exchange(NoRest(
            proxy,
        )))));
        let error = alone
            .service_readiness(&Call::new(), Purpose::Rest)
            .unwrap_err();
        assert_eq!(error.problem().class, Class::Unavailable);
        let device = device([
            Driver::from(RestDriver::new(Connection::exchange(NoRest(proxy)))),
            shell(
                READY,
                &[
                    ("mcpd", "mcpd run (pid 5912) 3 days\n"),
                    ("httpd", "httpd down, normally up\n"),
                    ("restjavad", "restjavad run (pid 6100) 40 days\n"),
                ],
            ),
        ]);
        let report = device
            .service_readiness(&Call::new(), Purpose::Rest)
            .unwrap();
        assert!(report.baseline.configuration_ready());
        assert_eq!(report.waiting(), [Service::Httpd]);
        assert!(!report.ready());
    }
}

/// The replies of 21.1.0.4 build 0.0.3 in LAB-29.
#[test]
fn each_reply_of_the_device_has_one_state() {
    let report = read(
        READY,
        Purpose::Waf,
        &[
            ("mcpd", "mcpd         run (pid 5912) 3 days\n"),
            ("tmm", "tmm          run (pid 8000) 3 days\n"),
            ("asm", "asm          down, Not provisioned\n"),
        ],
    );
    assert_eq!(report.services[&Service::Asm], ServiceState::Down);
    assert_eq!(report.waiting(), [Service::Asm]);
    assert_eq!(report.refusal, None);

    for (row, expected) in [
        ("httpd (pid 7001) is running...\n", ServiceState::Running),
        ("httpd (pid ) is running...\n", ServiceState::Unknown),
        ("httpd (pid 7001) is stopped\n", ServiceState::Unknown),
    ] {
        let rows: &'static [(&str, &str)] = Box::leak(Box::new([
            ("mcpd", "mcpd run (pid 5912) 3 days\n"),
            ("httpd", row),
            ("restjavad", "restjavad run (pid 6100) 3 days\n"),
        ]));
        let report = read(READY, Purpose::Rest, rows);
        assert_eq!(report.services[&Service::Httpd], expected, "{row}");
    }
}

#[test]
fn a_role_without_root_rights_gives_a_diagnosis_and_no_state() {
    const ROOT: &str = "You must be root to run this command.\n";
    let connection = Connection::tmsh(Shell {
        ready: READY,
        rows: &[("mcpd", ROOT), ("tmm", ROOT)],
        refuse: None,
    });
    for (connection, role) in [
        (connection.clone(), "the role of the account"),
        (connection.with_account("watcher"), "the role operator"),
    ] {
        let report = device(Driver::from(TmshDriver::new(connection)))
            .service_readiness(&Call::new(), Purpose::Traffic)
            .unwrap();
        assert!(report.baseline.configuration_ready());
        assert_eq!(report.services[&Service::Mcpd], ServiceState::Unknown);
        assert_eq!(report.waiting(), [Service::Mcpd, Service::Tmm]);
        assert!(!report.ready());
        let refusal = report.refusal.unwrap();
        assert_eq!(refusal.class, Class::Denied);
        assert_eq!(refusal.code, "bigip.access.not-in-role");
        assert!(refusal.message.starts_with(role), "{}", refusal.message);
        assert!(refusal.message.contains("mcpd, tmm"));
    }
}
