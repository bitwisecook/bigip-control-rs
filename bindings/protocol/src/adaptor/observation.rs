// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Binds the managed observation wire format to a connected reader.

use std::sync::Arc;

use bigip_adaptor::codec::{
    archive::{ArchiveCodec, ManagedArchive},
    rest::ManagedReads,
    tmsh::managed_read,
};
use bigip_control::{
    Call, Class, DeviceIdentity, ObjectId, Problem, driver::rest::RestDriver,
    estate::lifecycle::Observation, transport::shell_over_rest::ShellOverRest,
};
use bigip_transport::HttpExchange;
use serde_json::Value;

pub(crate) enum Observer {
    Tmsh(super::session::Session),
    Rest(ManagedReads<Arc<dyn HttpExchange>>),
    Archive(ManagedArchive),
    Shell {
        carrier: ShellOverRest<Arc<dyn HttpExchange>>,
        identity: DeviceIdentity,
    },
    #[cfg(feature = "ssh")]
    Ssh(bigip_control::transport::ssh::SshConnection),
}

impl Observer {
    pub(crate) fn rest(exchange: impl HttpExchange + 'static) -> Result<Self, Problem> {
        Ok(Self::Rest(ManagedReads::connect(
            &Call::new(),
            Arc::new(exchange) as Arc<dyn HttpExchange>,
        )?))
    }

    pub(crate) fn shell(exchange: impl HttpExchange + 'static) -> Result<Self, Problem> {
        let wire: Arc<dyn HttpExchange> = Arc::new(exchange);
        let driver = RestDriver::new(wire);
        let identity = driver.appliance_identity(&Call::new())?;
        Ok(Self::Shell {
            carrier: ShellOverRest::new(driver),
            identity,
        })
    }

    pub(crate) fn archive(codec: &ArchiveCodec) -> Result<Self, Problem> {
        ManagedArchive::open(&Call::new(), codec)
            .map(Self::Archive)
            .map_err(|problem| {
                Problem::new(problem.class, "bigip.read.failed", problem.message)
                    .delivered(problem.delivery)
            })
    }

    pub(crate) fn writer(&self) -> Option<&str> {
        match self {
            Self::Rest(reader) => Some(reader.writer()),
            Self::Tmsh(session) => session.writer(),
            Self::Archive(_) => None,
            Self::Shell { identity, .. } => Some(&identity.member),
            #[cfg(feature = "ssh")]
            Self::Ssh(connection) => Some(&connection.host),
        }
    }

    pub(crate) fn observe(
        &self,
        writer: Option<&str>,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, Problem> {
        if let (Some(expected), Some(actual)) = (writer, self.writer())
            && expected != actual
        {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.read.failed",
                "the driver is bound to a different writer",
            ));
        }
        match self {
            Self::Archive(reader) => reader.observe(id, projection).map(Observation::from),
            Self::Tmsh(session) => Ok(session.observe(writer, id, projection)?),
            Self::Rest(reader) => reader
                .observe(&Call::new(), writer, id, projection)
                .map(Observation::from),
            Self::Shell { carrier, identity } => {
                let call = Call::new();
                carrier
                    .driver()
                    .verify_appliance(&call, identity, id.name())?;
                let projected = managed_read(&call, carrier, id, projection)?;
                carrier
                    .driver()
                    .verify_appliance(&call, identity, id.name())?;
                Ok(projected.into())
            }
            #[cfg(feature = "ssh")]
            Self::Ssh(carrier) => {
                managed_read(&Call::new(), carrier, id, projection).map(Observation::from)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bigip_control::http::Uri;
    use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
    use serde_json::json;

    use crate::{Code, invoke_value_over};

    struct Device {
        member_reads: AtomicUsize,
        moves: bool,
    }

    impl HttpExchange for Device {
        fn exchange(
            &self,
            _: &bigip_control::Call,
            request: &HttpRequest,
        ) -> Result<HttpReply, bigip_control::Problem> {
            let uri: Uri = request.path.parse().unwrap();
            assert_eq!(request.method, "GET");
            let body = match uri.path() {
                "/mgmt/tm/sys/version" => {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}
                    }}}}})
                }
                "/mgmt/tm/cm/device" => {
                    let visits = self.member_reads.fetch_add(1, Ordering::Relaxed);
                    let member = if self.moves && visits >= 2 {
                        "west"
                    } else {
                        "east"
                    };
                    json!({"items": [{"selfDevice": true, "machineId": member}]})
                }
                "/mgmt/tm/ltm/virtual/~Common~frontend" => {
                    assert_eq!(uri.query(), Some("expandSubcollections=true"));
                    json!({"kind": "tm:ltm:virtual:virtualstate", "fullPath": "/Common/frontend",
                           "generation": 9, "rules": ["/Common/first", "/Common/second"]})
                }
                path => panic!("unexpected path {path}"),
            };
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[test]
    fn managed_observe_preserves_field_spelling_and_the_exact_software_revision() {
        let input = json!({
            "id": bigip_control::ObjectId::new("site", "ltm/virtual", "/Common/frontend"),
            "fields": ["rule_paths"], "writer": "machineId:east"
        });
        let invoke = |moves| {
            invoke_value_over(
                "managed_observe",
                input.clone(),
                Device {
                    member_reads: AtomicUsize::new(0),
                    moves,
                },
            )
        };
        let observed = invoke(false).unwrap();
        assert_eq!(observed["writer"], "machineId:east");
        assert_eq!(
            observed["observation"]["revision"],
            "machineId:east:21.1.0.4:0.0.3:9"
        );
        assert_eq!(
            observed["observation"]["value"],
            json!({
                "rule_paths": ["/Common/first", "/Common/second"]
            })
        );
        assert_eq!(invoke(true).unwrap_err().code, Code::WrongDevice);
    }
}
