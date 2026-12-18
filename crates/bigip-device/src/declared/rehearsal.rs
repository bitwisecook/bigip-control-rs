// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    io,
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use ureq::http::{Method, Request, Response, StatusCode};

use super::{
    ApplicationPath, Applied, ApplyError, Check, Declaration, Plan,
    session::{APPLICATIONS, PARTITIONS},
};
use crate::{
    api::{Api, DeviceIdentity, object_path},
    appliance::{self, Appliance},
    transport::{self, Transport},
};

const NAME: &str = "rehearsal";
const VERSION: &str = "0.0.0";

/// What goes wrong when a [`Rehearsal`] gets a change.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Fault {
    /// The device refuses the change, and the application stays as it is.
    Refuse,
    /// The device makes the change, and its response does not arrive.
    LoseResponse,
}

/// A device in memory that has applications.
///
/// A plan runs here through the same requests, checks and reads as on a BIG-IP
/// device, so you can test what your program does with each result. The
/// rehearsal opens no connection. It accepts every declaration, so it does not
/// prove that a device does the same.
///
/// ```
/// use bigip_device::declared::{Declaration, Fault, Plan, Rehearsal};
///
/// let shop: Declaration = serde_json::from_str(r#"{
///     "name": "shop", "partition": "Common",
///     "resources": [{"kind": "tm:ltm:pool", "properties": {"name": "web"}}]
/// }"#)?;
/// let create = Plan::new(None, Some(shop))?;
///
/// let device = Rehearsal::new(None);
/// device.apply(&create)?;
/// device.apply(&create.inverse()?)?;
///
/// let refused = Rehearsal::new(None).with_fault(Fault::Refuse).apply(&create);
/// assert!(refused.is_err());
/// # Ok::<_, Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Default)]
pub struct Rehearsal {
    applications: RefCell<BTreeMap<ApplicationPath, Held>>,
    partitions: RefCell<BTreeSet<String>>,
    fault: Option<Fault>,
}

#[derive(Debug)]
struct Held {
    declaration: Declaration,
    generation: u64,
}

impl Rehearsal {
    /// Makes a device that has one application or none. Each partition exists.
    #[must_use]
    pub fn new(current: Option<Declaration>) -> Self {
        let held = current.map(|declaration| {
            let generation = 1;
            (
                declaration.application().clone(),
                Held {
                    declaration,
                    generation,
                },
            )
        });
        Self {
            applications: RefCell::new(held.into_iter().collect()),
            ..Self::default()
        }
    }

    /// Makes each change fail.
    #[must_use]
    pub fn with_fault(self, fault: Fault) -> Self {
        Self {
            fault: Some(fault),
            ..self
        }
    }

    /// Finds what prevents a plan, as [`Appliance::check_declared`] does. Each
    /// write is qualified here.
    ///
    /// # Errors
    /// Returns an error if the read fails.
    pub fn check(&self, plan: &Plan) -> Result<Check, appliance::Error> {
        self.device(plan).check_declared(plan)
    }

    /// Runs a plan, as [`Appliance::apply_declared`] does. The device keeps the
    /// result, so you can run another plan after it.
    ///
    /// # Errors
    /// Returns the same errors as [`Appliance::apply_declared`].
    pub fn apply(&self, plan: &Plan) -> Result<Applied, ApplyError> {
        self.device(plan).apply_declared(plan, true)
    }

    fn device(&self, plan: &Plan) -> Appliance<&Self> {
        let partition = plan.application().partition();
        self.partitions.borrow_mut().insert(partition.into());
        let identity = DeviceIdentity {
            member: format!("machineId:{NAME}"),
            version: VERSION.into(),
            build: VERSION.into(),
        };
        // This transport has no connection, so a write cannot leave the process.
        Appliance::for_test(Api::new(self), identity).with_test_writes()
    }

    fn read(&self, path: &str) -> Option<Value> {
        match path {
            "/mgmt/tm/sys/version" => Some(json!({"entries": {"version": {"nestedStats": {
                "entries": {
                    "Version": {"description": VERSION}, "Build": {"description": VERSION},
                },
            }}}})),
            "/mgmt/tm/cm/device" => {
                Some(json!({"items": [{"selfDevice": true, "machineId": NAME}]}))
            }
            PARTITIONS => Some(json!({
                "kind": "tm:auth:partition:partitioncollectionstate",
                "items": self.partitions.borrow().iter()
                    .map(|name| json!({"name": name})).collect::<Vec<_>>(),
            })),
            _ => {
                let applications = self.applications.borrow();
                if path == APPLICATIONS {
                    let entries = applications.keys().map(
                        |path| json!({"name": path.to_string(), "partition": path.partition()}),
                    );
                    return Some(entries.collect());
                }
                applications
                    .iter()
                    .find(|(application, _)| path == item(application))
                    .map(|(_, held)| held.response())
            }
        }
    }

    fn write(&self, method: &Method, path: &str, body: &[u8]) -> Result<(), StatusCode> {
        let mut applications = self.applications.borrow_mut();
        let current = applications
            .keys()
            .find(|application| path == item(application))
            .cloned();
        if *method == Method::DELETE {
            let current = current.ok_or(StatusCode::NOT_FOUND)?;
            applications.remove(&current);
            return Ok(());
        }
        let declaration: Declaration =
            serde_json::from_slice(body).map_err(|_| StatusCode::BAD_REQUEST)?;
        let application = declaration.application().clone();
        let generation = match (method, current) {
            (&Method::POST, None) if applications.contains_key(&application) => {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            (&Method::POST, None) if path == APPLICATIONS => 1,
            (&Method::PUT, Some(current)) if current == application => {
                applications[&current].generation + 1
            }
            (&Method::PUT, None) => return Err(StatusCode::NOT_FOUND),
            _ => return Err(StatusCode::BAD_REQUEST),
        };
        let held = Held {
            declaration,
            generation,
        };
        applications.insert(application, held);
        Ok(())
    }
}

impl Held {
    /// Returns the response for an application. It has the folder of the
    /// application and the read-only fields, as the response of a device has.
    fn response(&self) -> Value {
        let application = self.declaration.application();
        let resource = |kind: &str, path: &str, properties: &Map<String, Value>| {
            let mut properties = properties.clone();
            properties.insert("fullPath".into(), path.into());
            properties.insert("generation".into(), self.generation.into());
            json!({"kind": kind, "name": path, "properties": properties})
        };
        let folder = application.to_string();
        let mut response = json!(self.declaration.settings());
        response["name"] = folder.clone().into();
        response["partition"] = application.partition().into();
        response["resources"] =
            std::iter::once(resource("tm:sys:folder", &folder, &Map::default()))
                .chain(self.declaration.resources().iter().map(|held| {
                    let path = format!("{folder}/{}", held.name());
                    resource(held.kind(), &path, held.properties())
                }))
                .collect();
        response
    }
}

fn item(application: &ApplicationPath) -> String {
    object_path(APPLICATIONS, &application.to_string())
}

fn response(status: StatusCode, body: &Value) -> Result<Response<Vec<u8>>, transport::Error> {
    let body = if body.is_null() {
        Vec::new()
    } else {
        body.to_string().into_bytes()
    };
    Response::builder()
        .status(status)
        .body(body)
        .map_err(transport::Error::request)
}

fn refusal(status: StatusCode) -> Result<Response<Vec<u8>>, transport::Error> {
    let message = match status {
        StatusCode::NOT_FOUND => "rehearsal: requested application instance (it) was not found",
        StatusCode::UNPROCESSABLE_ENTITY => "the application already exists",
        _ => "the rehearsal refused the change",
    };
    response(
        status,
        &json!({"code": status.as_u16(), "message": message}),
    )
}

impl Transport for &Rehearsal {
    /// A rehearsal sends nothing out of this process.
    fn protects_secrets(&self) -> bool {
        true
    }

    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        let path = request.uri().path();
        if *request.method() == Method::GET {
            return match self.read(path) {
                Some(body) => response(StatusCode::OK, &body),
                None => refusal(StatusCode::NOT_FOUND),
            };
        }
        if self.fault == Some(Fault::Refuse) {
            return refusal(StatusCode::BAD_REQUEST);
        }
        if let Err(status) = self.write(request.method(), path, request.body()) {
            return refusal(status);
        }
        if self.fault == Some(Fault::LoseResponse) {
            let lost = io::Error::other("the rehearsal lost the response");
            return Err(transport::Error::Exchange(lost.into()));
        }
        // The response to a change repeats the request.
        let echo = serde_json::from_slice(request.body()).unwrap_or_default();
        response(StatusCode::OK, &echo)
    }
}
