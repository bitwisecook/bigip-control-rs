// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Managed responses of the native iControl REST driver.

use bigip_adaptor::{Batch, Reach, Read};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use bigip_model::object::{ObjectRef, View};
use bigip_model::observe::Class;
use serde_json::Value;

use crate::{
    api::{self, Collection, DeviceIdentity, ObjectRequest},
    appliance::Appliance,
    http::{HeaderMap, Method, Response},
    routes::{EndpointPath, bind_catalogued},
    transport::Transport,
};

use super::{
    MonitorPolicy, ReadError,
    view::{Options, Revision},
};

/// The form that the response from an endpoint must have.
#[derive(Clone, Copy, Debug)]
pub enum ReadShape<'a> {
    /// One object, with this native kind and full path.
    Object {
        kind: &'a str,
        full_path: &'a str,
        projected: bool,
    },
    /// All pages of a collection, with correct counts and links to the same
    /// origin.
    Collection { kind: &'a str },
    /// One page of a collection. The result can be incomplete.
    CollectionPage { kind: &'a str },
    /// Statistics of this native kind, with entries.
    Statistics { kind: &'a str },
    /// Any other JSON document of this native kind.
    Document { kind: &'a str },
}

#[derive(Debug)]
pub struct EndpointRead {
    pub device: DeviceIdentity,
    pub value: ReadValue,
}

#[derive(Debug)]
pub enum ReadValue {
    Document(Response<Value>),
    Collection(Collection),
}

impl<T: Transport> Appliance<T> {
    /// Reads the monitor policy of a pool. Returns `None` if it is not known.
    ///
    /// # Errors
    /// Returns an error if the route or the response is not valid.
    pub fn pool_monitor_policy(&self, name: &str) -> Result<Option<MonitorPolicy>, ReadError> {
        let id = ObjectId::new("appliance", "ltm/pool", name);
        let Some((_, view)) = self.view_of(&id)? else {
            return Ok(None);
        };
        Ok(super::view::pool_monitor(&view, name))
    }

    /// Reads the managed fields of an object through the view of the adaptor.
    pub(super) fn observe_rest(
        &self,
        writer: &str,
        id: &ObjectId,
        fields: &Value,
    ) -> Result<Observation, ReadError> {
        self.check_target(writer, id)?;
        if !super::view::reads(id.kind(), fields) {
            return Ok(Observation::Unknown);
        }
        let Some((device, view)) = self.view_of(id)? else {
            return Ok(Observation::Unknown);
        };
        let device = format!("{}:{}:{}", device.member, device.version, device.build);
        let options = Options {
            revision: Revision::Generation(device),
            implicit_empty_rules: true,
        };
        Ok(super::view::observe_in(&view, id, fields, &options))
    }

    /// The view of one object, from one GET with its subcollections, while
    /// the device keeps its identity. `None` for a kind that REST does not
    /// read here.
    fn view_of(&self, id: &ObjectId) -> Result<Option<(DeviceIdentity, View)>, ReadError> {
        let Some((template, kind, state)) = route(id.kind()) else {
            return Ok(None);
        };
        let endpoint = bind_catalogued(&template, &[id.name()])?
            .with_query(&[("expandSubcollections", "true")]);
        let key = ObjectRef::new(kind, id.name());
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            epochs: std::collections::BTreeMap::new(),
            source: "rest".into(),
            complete: true,
            supplied: true,
            reach: Reach::Kinds,
            activations: std::collections::BTreeMap::new(),
            joined: bigip_adaptor::Joined::default(),
        };
        let shape = ReadShape::Object {
            kind: &state,
            full_path: id.name(),
            projected: false,
        };
        let device = match self.read_endpoint(&endpoint, shape) {
            Ok(EndpointRead {
                device,
                value: ReadValue::Document(response),
            }) => {
                let native = bigip_adaptor::codec::rest::native(&key.kind, response.body());
                batch.inputs.push(native?);
                device
            }
            Ok(_) => return Err(api::Error::response("expected one object").into()),
            Err(error) if error.class() == Some(Class::NotFound) => {
                batch.absent.push(key.clone());
                self.verify_device(id.name())?.clone()
            }
            Err(error) => return Err(error),
        };
        let view = bigip_adaptor::assemble(&id.authority, batch, &Read::key(key))?;
        Ok(Some((device, view)))
    }

    /// Reads a catalogued endpoint and makes sure that the response has the
    /// given form.
    ///
    /// # Errors
    /// Returns a REST error, or an error if the appliance changed.
    pub fn read_endpoint(
        &self,
        endpoint: &EndpointPath,
        shape: ReadShape<'_>,
    ) -> Result<EndpointRead, ReadError> {
        let path = endpoint.as_str();
        let api = self.api();
        let (device, value) = self.on_same_device(path, || {
            match shape {
                ReadShape::Object {
                    kind,
                    full_path,
                    projected,
                } => api
                    .object(ObjectRequest {
                        method: Method::GET,
                        path,
                        payload: None,
                        kind,
                        full_path: Some(full_path),
                        projected,
                    })
                    .map(ReadValue::Document),
                ReadShape::Collection { kind } => {
                    api.collection(path, kind).map(ReadValue::Collection)
                }
                ReadShape::CollectionPage { kind }
                | ReadShape::Statistics { kind }
                | ReadShape::Document { kind } => api
                    .json(Method::GET, path, None, HeaderMap::new(), |value| {
                        let shape_matches = match shape {
                            ReadShape::CollectionPage { .. } => value["items"].is_array(),
                            ReadShape::Statistics { .. } => value["entries"].is_object(),
                            _ => true,
                        };
                        shape_matches && value["kind"] == kind
                    })
                    .map(ReadValue::Document),
            }
            .map_err(ReadError::from)
        })?;
        Ok(EndpointRead { device, value })
    }
}

/// The catalogued route and the REST kind of a kind that the view reader
/// knows, from the catalogue. BIG-IP names the REST kind after the route, as
/// in `tm:ltm:monitor:tcp:tcpstate`.
fn route(kind: &Kind) -> Option<(String, Kind, String)> {
    let exact = super::view::exact(kind)?;
    let kind = Kind::new(exact);
    let entry = bigip_adaptor::catalogue()
        .kinds()
        .into_iter()
        .find(|entry| Kind::new(&entry.id) == kind)?;
    let route = entry.rest.as_deref()?;
    let state = entry.tm.as_deref().map_or_else(
        || {
            let path = route.strip_prefix("/mgmt/tm/").unwrap_or(route);
            let last = path.rsplit('/').next().unwrap_or(path);
            format!("tm:{}:{last}state", path.replace('/', ":"))
        },
        str::to_owned,
    );
    Some((format!("{route}/{{resource-id}}"), kind, state))
}
