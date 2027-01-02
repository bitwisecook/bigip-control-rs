// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded `NetBox` API 4.7 service reads on an authenticated route.

use std::fmt;

use bigip_orchestrator::estate::{
    contracts::ReadQuestion,
    definitions::Digest,
    endpoints::{
        Page, Query, Reader, SourceError, Visibility,
        netbox::{Client, ExplicitService, Object, Selection},
    },
    inventory::Time,
};

use super::read_http;
use crate::{
    Call,
    transport::{HttpExchange, HttpRequest},
};

/// The exact native selection and coverage certified by the provisioned grant.
#[derive(Clone, Debug)]
pub struct NetBoxScope {
    pub selection: Selection,
    pub visibility: Visibility,
    pub valid_until: Time,
}

/// Read the bound addresses of one `NetBox` 4.7 physical-device service. The
/// exchange authenticates the preselected server and provides scoped credentials.
#[derive(Debug)]
pub struct NetBoxHttp<'a> {
    reader: ExplicitService<ScopedHttp<'a>>,
}

impl<'a> NetBoxHttp<'a> {
    /// Associate this reader with a protected `NetBox` route and a single grant.
    /// # Errors
    /// The route cannot protect authentication or lacks an instance identity.
    pub fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        scope: NetBoxScope,
    ) -> Result<Self, SourceError> {
        if !exchange.protects_secrets() || scope.selection.instance.is_empty() {
            return Err(SourceError::Denied);
        }
        Ok(Self {
            reader: ExplicitService::new(ScopedHttp {
                call,
                exchange,
                scope,
            }),
        })
    }
}

impl Reader for NetBoxHttp<'_> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        self.reader.page(question, query, identity, next, max_rows)
    }
}

struct ScopedHttp<'a> {
    call: &'a Call,
    exchange: &'a dyn HttpExchange,
    scope: NetBoxScope,
}

impl fmt::Debug for ScopedHttp<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ScopedHttp").finish_non_exhaustive()
    }
}

impl Client for ScopedHttp<'_> {
    fn authorize(&self, selection: &Selection) -> Result<(Visibility, Time), SourceError> {
        if *selection != self.scope.selection {
            return Err(SourceError::Denied);
        }
        Ok((self.scope.visibility, self.scope.valid_until))
    }

    fn get(&mut self, object: Object) -> Result<Vec<u8>, SourceError> {
        let (collection, id, fields) = match object {
            Object::Device(id) => ("dcim/devices", id, "id,site,tenant,last_updated"),
            Object::Service(id) => (
                "ipam/services",
                id,
                "id,parent_object_id,parent_object_type,created,last_updated,port_mappings,ipaddresses",
            ),
            Object::Address(id) => (
                "ipam/ip-addresses",
                id,
                "id,address,vrf,tenant,status,assigned_object_type,assigned_object_id,created,last_updated",
            ),
            Object::Interface(id) => ("dcim/interfaces", id, "id,device,last_updated"),
        };
        let request = HttpRequest::new("GET", format!("/api/{collection}/{id}/?fields={fields}"))
            .header("Accept", "application/json")
            .header("Cache-Control", "no-cache");
        let reply = read_http(self.call, self.exchange, &request)?;
        let mut versions = reply
            .headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case("API-Version"));
        if versions.next().map(|(_, value)| value.as_str()) != Some("4.7")
            || versions.next().is_some()
        {
            return Err(SourceError::Unsupported);
        }
        Ok(reply.body)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;
    use crate::{Problem, transport::HttpReply};

    type RecordedReply = (String, Vec<(&'static str, &'static str)>);

    struct Exchange(Mutex<VecDeque<RecordedReply>>);

    impl HttpExchange for Exchange {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let (path, headers) = self.0.lock().unwrap().pop_front().unwrap();
            assert_eq!(request.path, path);
            assert_eq!(request.method, "GET");
            assert_eq!(request.header_value("Cache-Control"), Some("no-cache"));
            Ok(HttpReply {
                status: 200,
                headers: headers
                    .into_iter()
                    .map(|(key, value)| (key.into(), value.into()))
                    .collect(),
                body: b"{}".to_vec(),
            })
        }

        fn protects_secrets(&self) -> bool {
            true
        }
    }

    #[test]
    fn netbox_uses_exact_read_paths_and_requires_one_qualified_version() {
        let call = Call::new();
        let device = "/api/dcim/devices/77/?fields=id,site,tenant,last_updated";
        let address = "/api/ipam/ip-addresses/41/?fields=id,address,vrf,tenant,status,assigned_object_type,assigned_object_id,created,last_updated";
        let exchange = Exchange(Mutex::new(VecDeque::from([
            (device.into(), vec![("API-Version", "4.7")]),
            (device.into(), vec![("api-version", "4.6")]),
            (
                address.into(),
                vec![("API-Version", "4.7"), ("api-version", "4.7")],
            ),
        ])));
        let scope = NetBoxScope {
            selection: Selection {
                instance: "estate-netbox".into(),
                tenant: 12.try_into().unwrap(),
                site: 42.try_into().unwrap(),
                vrf: None,
                device: 77.try_into().unwrap(),
                service: 501.try_into().unwrap(),
            },
            visibility: Visibility::Filtered,
            valid_until: Time(60),
        };
        let mut transport = ScopedHttp {
            call: &call,
            exchange: &exchange,
            scope,
        };
        let selection = transport.scope.selection.clone();
        assert_eq!(
            transport.authorize(&selection),
            Ok((Visibility::Filtered, Time(60)))
        );
        assert_eq!(
            transport.get(Object::Device(selection.device)),
            Ok(b"{}".to_vec())
        );
        assert_eq!(
            transport.get(Object::Device(selection.device)),
            Err(SourceError::Unsupported)
        );
        assert_eq!(
            transport.get(Object::Address(41.try_into().unwrap())),
            Err(SourceError::Unsupported)
        );
        assert!(exchange.0.lock().unwrap().is_empty());
    }
}
