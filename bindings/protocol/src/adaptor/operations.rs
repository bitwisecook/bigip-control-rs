// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The raw operations on one device.

use bigip_control::{Class, Problem};
use bigip_transport::HttpExchange;
use serde_json::Value;

use crate::{
    Code, Failure,
    driver::{declared, rest, tmsh},
};

/// Maps a REST observation failure to its protocol code.
pub(crate) fn rest_read_failure(problem: Problem) -> Failure {
    if problem.code == "bigip.device.identity-changed" {
        return Failure::new(Code::WrongDevice, problem.message);
    }
    let code = match problem.class {
        Class::Denied => Code::Denied,
        Class::Unauthenticated => Code::Unauthenticated,
        _ => return problem.into(),
    };
    Failure::new(code, problem.native.text.unwrap_or(problem.message))
}

/// Runs one operation over a transport of the caller.
pub(crate) fn invoke(
    operation: &str,
    input: Value,
    transport: impl HttpExchange + 'static,
) -> Result<Value, Failure> {
    match operation {
        "rest_inspect" => rest::inspect(input, transport),
        "rest_inventory" => rest::inventory(input, transport),
        "profile_timing_sample" => rest::timing(input, transport),
        "connection_sample" => rest::connections(input, transport),
        "connection_lookup" => rest::connection_lookup(input, transport),
        "rrd_history" => rest::rrd_history(input, transport),
        "declared_applications" => declared::applications(input, transport),
        "declared_application" => declared::application(input, transport),
        "declared_check" => declared::check(input, transport),
        "tmsh_read" => tmsh::read_message(input, transport),
        "tmsh_change" => tmsh::change_message(input, transport),
        _ => Err(Failure::invalid(format!(
            "{operation} does not accept a driver of the caller"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use bigip_control::{Call, Delivery};
    use bigip_transport::{HttpReply, HttpRequest};
    use serde_json::json;

    use super::*;
    use crate::{Code, invoke_value, invoke_value_over};

    #[derive(Clone, Default)]
    struct Device {
        reads: Arc<AtomicUsize>,
        offline: bool,
    }

    impl HttpExchange for Device {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            if self.offline {
                return Err(Problem::new(
                    Class::Unavailable,
                    "bigip.transport.failed",
                    "the driver failed",
                )
                .delivered(Delivery::MaybeDelivered));
            }
            assert_eq!(request.method, "GET");
            let body = match request.path.as_str() {
                "/mgmt/tm/sys/version" => {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
                    }}}}})
                }
                "/mgmt/tm/cm/device" => {
                    json!({"items": [{"selfDevice": true, "machineId": "lab"}]})
                }
                "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition&%24filter=partition%20eq%20Common&%24top=2&%24skip=0" =>
                {
                    json!({"kind": "tm:ltm:monitor:http:httpcollectionstate", "totalItems": 1, "items": [{
                        "partition": "Common", "name": "probe", "fullPath": "/Common/probe",
                        "generation": 9_007_199_254_740_993_u64, "interval": 5,
                    }]})
                }
                path => panic!("unexpected request for {path}"),
            };
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: body.to_string().into_bytes(),
            })
        }
    }

    fn inspect() -> Value {
        json!({"method": "GET", "route": "/mgmt/tm/sys/version"})
    }

    #[test]
    fn a_driver_of_the_caller_reads() {
        let device = Device::default();
        let reply = invoke_value_over("rest_inspect", inspect(), device.clone()).unwrap();
        assert_eq!(reply["status"], 200);
        assert!(device.reads.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn a_projection_keeps_generation_and_selected_fields() {
        let input = json!({
            "authority": "site", "kind": "ltm/monitor/http", "partition": "Common",
            "fields": ["interval"], "page_size": 2, "max_rows": 2
        });
        let result = invoke_value_over("rest_inventory", input.clone(), Device::default()).unwrap();
        let imported = crate::projected_inventory::read_document(&result.to_string()).unwrap();
        assert_eq!(crate::projected_inventory::document(&imported), result);
        let mut older = result.clone();
        older["observations"][0]
            .as_object_mut()
            .unwrap()
            .remove("blocks");
        assert!(crate::projected_inventory::read_document(&older.to_string()).is_ok());
        assert!(!imported.observations[0].provenance.complete);
        assert_eq!(result["member"], "machineId:lab");
        assert_eq!(result["observations"][0]["revision"], "9007199254740993");
        assert_eq!(
            result["observations"][0]["fields"],
            json!({"interval": {"state": "known", "value": {"type": "integer", "value": "5"}}})
        );
        let offline = invoke_value("rest_inventory", input).unwrap_err();
        assert!(offline.message.contains("needs a driver"));
    }

    #[test]
    fn the_retired_secret_write_never_calls_the_driver_or_echoes_its_input() {
        let input = json!({
            "target": {"component": "ltm monitor http", "object": "/Common/probe", "field": "password"},
            "token": {"secret": "checkout-probe"},
            "value": "sentinel-hunter2"
        });
        let device = Device::default();
        let local = invoke_value("secret_write", input.clone()).unwrap_err();
        let over = invoke_value_over("secret_write", input, device.clone()).unwrap_err();
        assert_eq!(local.code, Code::UnknownOperation);
        assert_eq!(over.code, Code::InvalidRequest);
        for error in [local, over] {
            assert!(!serde_json::to_string(&error).unwrap().contains("sentinel"));
        }
        assert_eq!(device.reads.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_driver_of_the_caller_can_fail() {
        let device = Device {
            offline: true,
            ..Device::default()
        };
        let failure = invoke_value_over("rest_inspect", inspect(), device).unwrap_err();
        assert_eq!(failure.code, Code::DriverError);
        assert!(failure.message.contains("the driver failed"), "{failure}");
    }

    #[test]
    fn a_connected_operation_needs_a_driver_and_takes_no_settings() {
        let settings = json!({"kind": "rest", "host": "unused.example", "password": "hunter2"});
        let mut input = inspect();
        input["driver"] = settings;
        let device = Device::default();
        let over = invoke_value_over("rest_inspect", input.clone(), device.clone()).unwrap_err();
        assert_eq!(over.code, Code::InvalidRequest, "{over}");
        assert_eq!(device.reads.load(Ordering::Relaxed), 0);
        let alone = invoke_value("rest_inspect", input).unwrap_err();
        assert_eq!(alone.code, Code::InvalidRequest, "{alone}");
        assert!(alone.message.contains("needs a driver"), "{alone}");
        for error in [over, alone] {
            assert!(!serde_json::to_string(&error).unwrap().contains("hunter2"));
        }
    }
}
