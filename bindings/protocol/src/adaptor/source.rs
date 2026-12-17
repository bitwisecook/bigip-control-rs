// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The operations on one device, and the two ways to connect them to it.

use bigip_control::{
    api::Api,
    appliance::Appliance,
    load::{Load, load, load_over},
    managed::{ReadConnection, ReadError, ReadSession, RestConnection},
    object::View,
    secret::{SecretField, SecretState, SecretToken, SecretValue},
    transport::Transport,
};
use serde::de::Error as _;
use serde_json::Value;

use crate::{
    Failure,
    adaptor::native,
    driver::{declared, tmsh},
    model::ViewMessage,
    secret as secrets,
};

/// Connects one operation to its device.
pub(crate) trait Source {
    fn open(self) -> Result<ReadSession, Failure>;

    /// As `open`, for an operation that has no form in tmsh or in an archive.
    fn open_rest(self, operation: &str) -> Result<ReadSession, Failure>;

    fn load(self, request: &Load) -> Result<View, Failure>;

    fn write(
        self,
        target: &SecretField,
        token: &SecretToken,
        value: SecretValue,
    ) -> Result<SecretState, Failure>;

    fn change(self, request: tmsh::Request) -> Result<Value, Failure>;
}

/// A driver of the library, from its settings.
impl Source for ReadConnection {
    fn open(self) -> Result<ReadSession, Failure> {
        Ok(ReadSession::open(self)?)
    }

    fn open_rest(self, operation: &str) -> Result<ReadSession, Failure> {
        Ok(ReadSession::open(native_rest(self, operation)?)?)
    }

    fn load(self, request: &Load) -> Result<View, Failure> {
        Ok(load(self, request)?)
    }

    fn write(
        self,
        target: &SecretField,
        token: &SecretToken,
        value: SecretValue,
    ) -> Result<SecretState, Failure> {
        secrets::write(self, target, token, value)
    }

    fn change(self, request: tmsh::Request) -> Result<Value, Failure> {
        request.through(self)
    }
}

/// A driver of the caller.
pub(crate) struct Caller<T>(pub(crate) T);

impl<T: Transport> Caller<T> {
    fn connect(self) -> Result<Appliance<T>, ReadError> {
        Ok(Appliance::connect(Api::new(self.0))?)
    }
}

impl<T: Transport + Send + Sync + 'static> Source for Caller<T> {
    fn open(self) -> Result<ReadSession, Failure> {
        Ok(ReadSession::over(self.0)?)
    }

    fn open_rest(self, _: &str) -> Result<ReadSession, Failure> {
        self.open()
    }

    fn load(self, request: &Load) -> Result<View, Failure> {
        Ok(load_over(&self.connect()?, request)?)
    }

    fn write(
        self,
        target: &SecretField,
        token: &SecretToken,
        value: SecretValue,
    ) -> Result<SecretState, Failure> {
        secrets::write_over(self.connect()?, target, token, value)
    }

    fn change(self, request: tmsh::Request) -> Result<Value, Failure> {
        request.over(self.0)
    }
}

/// These operations have no form in tmsh or in an archive.
pub(crate) fn native_rest(
    driver: ReadConnection,
    operation: &str,
) -> Result<RestConnection, Failure> {
    match driver {
        ReadConnection::Rest(connection) if !connection.tmsh => Ok(connection),
        _ => Err(Failure::invalid(format!(
            "{operation} requires the native REST driver"
        ))),
    }
}

/// Takes the `driver` from the input of an operation.
pub(crate) fn take_driver(input: &mut Value) -> serde_json::Result<ReadConnection> {
    let driver = input
        .as_object_mut()
        .and_then(|fields| fields.remove("driver"))
        .ok_or_else(|| serde_json::Error::missing_field("driver"))?;
    serde_json::from_value(driver)
}

/// Runs one operation on one device. The input has no `driver`.
pub(crate) fn invoke(operation: &str, input: Value, source: impl Source) -> Result<Value, Failure> {
    match operation {
        "managed_observe" => native::observe(input, source),
        "rest_inspect" => native::inspect(input, source),
        "profile_timing_sample" => native::profile_timing(input, source),
        "connection_sample" => native::connection_sample(input, source),
        "declared_applications" => declared::applications(input, source),
        "declared_application" => declared::application(input, source),
        "declared_check" => declared::check(input, source),
        "object_view" => {
            let view = native::object_view(input, source)?;
            Ok(serde_json::to_value(ViewMessage::new(&view))?)
        }
        "secret_write" => secrets::write_message(input, source),
        "tmsh_read" => tmsh::read_message(input, source),
        "tmsh_change" => tmsh::change_message(input, source),
        _ => Err(Failure::invalid(format!(
            "{operation} does not accept a driver of the caller"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use bigip_control::{
        http::{Method, Request, Response},
        transport::Error,
    };
    use serde_json::json;

    use super::*;
    use crate::{Code, invoke_bytes_over, invoke_value_over};

    const MONITOR: &str = "/mgmt/tm/ltm/monitor/http/~Common~probe";

    /// A device with one monitor. It keeps the body of each change.
    #[derive(Clone, Default)]
    struct Device {
        changes: Arc<Mutex<Vec<Vec<u8>>>>,
        offline: bool,
        /// The driver does not say that it verifies the appliance.
        unverified: bool,
    }

    impl Transport for Device {
        /// The device is in this process.
        fn protects_secrets(&self) -> bool {
            !self.unverified
        }

        fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
            if self.offline {
                return Err(Error::Other("the driver failed".into()));
            }
            let mut changes = self.changes.lock().unwrap();
            let body = match request.uri().path() {
                "/mgmt/tm/sys/version" => {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.1"}, "Build": {"description": "0.0.26"},
                    }}}}})
                }
                "/mgmt/tm/cm/device" => {
                    json!({"items": [{"selfDevice": true, "machineId": "lab"}]})
                }
                MONITOR => {
                    if request.method() == Method::PATCH {
                        changes.push(request.into_body());
                    }
                    let mut monitor = json!({
                        "kind": "tm:ltm:monitor:http:httpstate",
                        "name": "probe", "fullPath": "/Common/probe",
                    });
                    if !changes.is_empty() {
                        monitor["password"] = json!("$M$ab$sealed");
                    }
                    monitor
                }
                path => panic!("unexpected request for {path}"),
            };
            Ok(Response::new(body.to_string().into_bytes()))
        }
    }

    fn inspect() -> Value {
        json!({"method": "GET", "route": "/mgmt/tm/sys/version"})
    }

    fn write() -> Value {
        json!({
            "target": {"component": "ltm monitor http", "object": "/Common/probe", "field": "password"},
            "token": {"secret": "checkout-probe"}, "value": "hunter2",
        })
    }

    #[test]
    fn a_driver_of_the_caller_reads_and_writes() {
        let device = Device::default();
        let read = invoke_value_over("rest_inspect", inspect(), device.clone()).unwrap();
        assert_eq!(read["status"], 200);
        let written = invoke_value_over("secret_write", write(), device.clone()).unwrap();
        assert_eq!(written, json!({"state": "encrypted"}));
        let changes = device.changes.lock().unwrap();
        assert_eq!(*changes, [br#"{"password":"hunter2"}"#]);
    }

    /// A secret goes only through a driver that says that it verifies the
    /// appliance.
    #[test]
    fn a_driver_that_does_not_verify_gets_no_secret() {
        let device = Device {
            unverified: true,
            ..Device::default()
        };
        let error = invoke_value_over("secret_write", write(), device.clone()).unwrap_err();
        assert!(!error.to_string().contains("hunter2"), "{error}");
        assert!(device.changes.lock().unwrap().is_empty());
    }

    #[test]
    fn a_json_request_uses_a_driver_of_the_caller() {
        let invoke = |version: u32| -> Value {
            let request =
                json!({"version": version, "operation": "rest_inspect", "input": inspect()});
            let reply = invoke_bytes_over(request.to_string().as_bytes(), Device::default());
            serde_json::from_str(&reply.unwrap()).unwrap()
        };
        assert_eq!(invoke(1)["result"]["status"], 200);
        assert_eq!(invoke(2)["error"]["code"], "unsupported_version");
    }

    #[test]
    fn a_driver_of_the_caller_can_fail() {
        let device = Device {
            offline: true,
            ..Device::default()
        };
        for (operation, input) in [("rest_inspect", inspect()), ("secret_write", write())] {
            let failure = invoke_value_over(operation, input, device.clone()).unwrap_err();
            assert_eq!(failure.code, Code::DriverError);
            assert!(failure.message.contains("the driver failed"), "{failure}");
        }
    }

    #[test]
    fn an_operation_has_one_driver() {
        let mut input = inspect();
        input["driver"] = json!({"kind": "rest"});
        for (operation, input) in [
            ("rest_inspect", input),
            ("declared_apply", json!({})),
            ("estate_deploy", json!({})),
        ] {
            let failure = invoke_value_over(operation, input, Device::default()).unwrap_err();
            assert_eq!(failure.code, Code::InvalidRequest, "{failure}");
        }
    }
}
