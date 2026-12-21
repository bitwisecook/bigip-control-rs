// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The operations on one device, and the two ways to connect them to it.

use std::sync::Arc;

use crate::ReadError;
use bigip_adaptor::{
    Bound, Read, Source as Codec, codec::archive::ArchiveCodec, codec::rest::RestCodec,
};
use bigip_control::{
    Call, Class, Problem,
    driver::{
        rest::Credentials,
        tmsh::query::{Output as TmshOutput, Query},
    },
};
use bigip_object::View;
use bigip_transport::HttpExchange;
use serde::de::Error as _;
use serde_json::Value;

use crate::{
    Code, Failure,
    adaptor::{
        native,
        observation::Observer,
        settings::{ArchiveSettings, ConnectionSettings, RestSettings},
    },
    driver::{declared, rest, tmsh},
    model::ViewMessage,
};

/// Connects one operation to its device.
pub(crate) trait Source {
    fn observer(self) -> Result<Observer, Problem>;

    fn rest_exchange(
        self,
        operation: &str,
        response_limit: Option<u64>,
    ) -> Result<impl HttpExchange, Failure>;

    /// Loads a read into a view, through the codec of the driver.
    fn load(self, authority: &str, read: &Read) -> Result<View, Failure>;

    fn read_tmsh(self, query: &Query) -> Result<TmshOutput, Failure>;

    fn change(self, request: tmsh::Request) -> Result<Value, Failure>;
}

/// A driver of the library, from its settings.
impl Source for ConnectionSettings {
    fn observer(self) -> Result<Observer, Problem> {
        match self {
            Self::Archive(file) => Observer::archive(&archive_codec(&file)),
            Self::Rest(connection) => {
                let exchange = https(&connection, Some(256 * 1024 * 1024)).map_err(|error| {
                    Problem::new(Class::Invalid, "bigip.transport.request", error.to_string())
                })?;
                if connection.tmsh {
                    Observer::shell(exchange)
                } else {
                    Observer::rest(exchange)
                }
            }
            #[cfg(feature = "ssh")]
            Self::Ssh(connection) => Ok(Observer::Ssh(connection)),
        }
    }

    fn rest_exchange(
        self,
        operation: &str,
        response_limit: Option<u64>,
    ) -> Result<impl HttpExchange, Failure> {
        https(&native_rest(self, operation)?, response_limit)
            .map_err(|error| Failure::invalid(error.to_string()))
    }

    fn load(self, authority: &str, read: &Read) -> Result<View, Failure> {
        // The SSH variant exists when any package enables the feature, so
        // this names only the two that load.
        let codec: Arc<dyn Codec> = if let ConnectionSettings::Archive(file) = &self {
            Arc::new(archive_codec(file))
        } else if let ConnectionSettings::Rest(connection) = &self
            && !connection.tmsh
        {
            let exchange =
                https(connection, None).map_err(|error| Failure::invalid(error.to_string()))?;
            Arc::new(RestCodec::new(exchange))
        } else {
            return Err(Failure::invalid(
                "a load of objects needs the native REST driver or an archive",
            ));
        };
        let bound = Bound::Codec(codec);
        Ok(bigip_adaptor::load(&Call::new(), authority, &bound, read)?)
    }

    fn read_tmsh(self, query: &Query) -> Result<TmshOutput, Failure> {
        match self {
            Self::Rest(connection) => {
                let wire = https(&connection, Some(256 * 1024 * 1024))
                    .map_err(|error| Failure::invalid(error.to_string()))?;
                query_shell(wire, query)
            }
            Self::Archive(_) => Err(ReadError::Unsupported {
                operation: "a tmsh query",
                driver: "a connection to a device",
            }
            .into()),
            #[cfg(feature = "ssh")]
            Self::Ssh(connection) => query
                .run(&Call::new(), &connection)
                .map_err(tmsh::read_failure),
        }
    }

    fn change(self, request: tmsh::Request) -> Result<Value, Failure> {
        request.through(self)
    }
}

/// A driver of the caller.
pub(crate) struct Caller<T>(pub(crate) T);

impl<T: HttpExchange + 'static> Source for Caller<T> {
    fn observer(self) -> Result<Observer, Problem> {
        Observer::rest(self.0)
    }

    fn rest_exchange(self, _: &str, _: Option<u64>) -> Result<impl HttpExchange, Failure> {
        Ok(self.0)
    }

    fn load(self, authority: &str, read: &Read) -> Result<View, Failure> {
        // The identity of the device must be the same before and after the
        // read, because an address can move to another device.
        let call = Call::new();
        let shared = Arc::new(self.0);
        let identity = bigip_driver_rest::RestDriver::new(shared.clone());
        let expected = identity
            .appliance_identity(&call)
            .map_err(rest_read_failure)?;
        let codec = Arc::new(RestCodec::new(shared));
        let view = bigip_adaptor::load(&call, authority, &Bound::Codec(codec), read);
        identity
            .verify_appliance(&call, &expected, authority)
            .map_err(rest_read_failure)?;
        Ok(view?)
    }

    fn read_tmsh(self, query: &Query) -> Result<TmshOutput, Failure> {
        query_shell(self.0, query)
    }

    fn change(self, request: tmsh::Request) -> Result<Value, Failure> {
        request.over(self.0)
    }
}

fn query_shell(wire: impl HttpExchange, query: &Query) -> Result<TmshOutput, Failure> {
    let call = Call::new();
    let driver = bigip_driver_rest::RestDriver::new(wire);
    let identity = driver
        .appliance_identity(&call)
        .map_err(rest_read_failure)?;
    let carrier = bigip_control::transport::shell_over_rest::ShellOverRest::new(driver);
    let output = query.run(&call, &carrier).map_err(tmsh::read_failure)?;
    carrier
        .driver()
        .verify_appliance(&call, &identity, "tmsh query")
        .map_err(rest_read_failure)?;
    Ok(output)
}

pub(super) fn archive_codec(file: &ArchiveSettings) -> ArchiveCodec {
    let bytes = bigip_control::transport::file::File::new(&file.path);
    let codec = ArchiveCodec::new(Arc::new(bytes)).format(file.format);
    match &file.passphrase {
        Some(passphrase) => codec.passphrase(passphrase),
        None => codec,
    }
}

/// The HTTPS exchange of a REST connection, with its login.
pub(crate) fn https(
    connection: &RestSettings,
    response_limit: Option<u64>,
) -> Result<
    bigip_driver_rest::Session<bigip_control::transport::https::Https>,
    bigip_control::transport::https::Error,
> {
    let RestSettings { host, port, .. } = connection;
    let authority = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let defaults = bigip_control::transport::https::Options::default();
    let options = bigip_control::transport::https::Options {
        verify_tls: connection.verify_tls,
        timeout: Some(connection.timeout),
        connect_timeout: connection.timeout.min(defaults.connect_timeout),
        response_limit: response_limit.unwrap_or(defaults.response_limit),
    };
    let https = bigip_control::transport::https::Https::new(&authority, &options)?;
    let credentials = Credentials::Basic {
        user: connection.username.clone(),
        password: connection.password.clone(),
    };
    Ok(bigip_driver_rest::Session::new(https, credentials))
}

/// These operations have no form in tmsh or in an archive.
fn native_rest(driver: ConnectionSettings, operation: &str) -> Result<RestSettings, Failure> {
    match driver {
        ConnectionSettings::Rest(connection) if !connection.tmsh => Ok(connection),
        _ => Err(Failure::invalid(format!(
            "{operation} requires the native REST driver"
        ))),
    }
}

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

/// Takes the `driver` from the input of an operation.
pub(crate) fn take_driver(input: &mut Value) -> serde_json::Result<ConnectionSettings> {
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
        "rest_inspect" => rest::inspect(input, source),
        "profile_timing_sample" => rest::timing(input, source),
        "connection_sample" => rest::connections(input, source),
        "declared_applications" => declared::applications(input, source),
        "declared_application" => declared::application(input, source),
        "declared_check" => declared::check(input, source),
        "object_view" => {
            let view = native::object_view(input, source)?;
            Ok(serde_json::to_value(ViewMessage::new(&view))?)
        }
        "tmsh_read" => tmsh::read_message(input, source),
        "tmsh_change" => tmsh::change_message(input, source),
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

    use bigip_control::Delivery;
    use bigip_transport::{HttpReply, HttpRequest};
    use serde_json::json;

    use super::*;
    use crate::{Code, invoke_bytes_over, invoke_value, invoke_value_over};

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
    fn the_retired_secret_write_never_calls_the_driver_or_echoes_its_input() {
        let input = json!({
            "driver": {"kind": "rest", "host": "unused.example"},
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
    fn a_json_request_uses_a_driver_of_the_caller() {
        let invoke = |version: u32| -> Value {
            let request =
                json!({"version": version, "operation": "rest_inspect", "input": inspect()});
            let reply = invoke_bytes_over(request.to_string().as_bytes(), Device::default());
            serde_json::from_str(&reply.unwrap()).unwrap()
        };
        assert_eq!(invoke(1)["result"]["status"], 200);
        let rejected = invoke(2);
        assert_eq!(rejected["error"]["code"], "bigip.protocol.version");
        assert_eq!(rejected["error"]["code"], "bigip.protocol.version");
        assert_eq!(rejected["error"]["class"], "unsupported");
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
    fn an_operation_has_one_driver() {
        let mut input = inspect();
        input["driver"] = json!({"kind": "rest"});
        for (operation, input) in [("rest_inspect", input), ("estate_deploy", json!({}))] {
            let failure = invoke_value_over(operation, input, Device::default()).unwrap_err();
            assert_eq!(failure.code, Code::InvalidRequest, "{failure}");
        }
    }
}
