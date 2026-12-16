// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed iControl REST protocol operations over any transport.

mod changes;
mod tasks;
mod transactions;
mod uploads;

use std::collections::BTreeSet;
use std::io::Write;
use std::time::{Duration, SystemTime};

use bigip_model::lifecycle::QueueReceipt;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ureq::http::header::{ACCEPT, CONTENT_RANGE, CONTENT_TYPE, HeaderMap, HeaderValue};
use ureq::http::{Method, Request, Response};

pub use self::{
    changes::{Change, CommandResult},
    tasks::Task,
    transactions::TransactionCommand,
};
#[doc(hidden)]
pub use crate::response::Evidence;
pub use crate::response::{ApplianceError, AuthenticationIssue, Class, McpdCode};
use crate::{
    managed::TmshList,
    transport::{self, Delivery, Transport},
};

pub use bigip_model::observe::DeviceIdentity;
use bigip_profiler::{
    CONNECTION_STATS_KIND, ConnectionSnapshot, RULE_STATS_KIND, RuleTiming, decode_connections,
    decode_timing,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Transport(#[from] transport::Error),
    #[error(transparent)]
    Appliance(#[from] Box<ApplianceError>),
    #[error("invalid iControl REST response: {0}")]
    Response(String),
    #[error("file transfer writer failed: {0}")]
    Write(#[source] std::io::Error),
    #[error("file transfer reader failed: {0}")]
    Read(#[source] std::io::Error),
}

impl Error {
    pub(crate) fn response(fault: impl Into<String>) -> Self {
        Self::Response(fault.into())
    }

    #[must_use]
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::Transport(error) => error.delivery(),
            Self::Appliance(error) => error.delivery,
            Self::Read(_) => Delivery::NotSent,
            Self::Response(_) | Self::Write(_) => Delivery::Answered,
        }
    }

    #[must_use]
    pub fn class(&self) -> Option<Class> {
        match self {
            Self::Appliance(error) | Self::Transport(transport::Error::Authentication(error)) => {
                Some(error.class)
            }
            Self::Response(_) => Some(Class::Unrecognised),
            Self::Transport(_) | Self::Write(_) | Self::Read(_) => None,
        }
    }

    pub(crate) fn authorization_refused(&self) -> bool {
        matches!(self, Self::Appliance(error) if matches!(error.status.as_u16(), 401 | 403))
    }
}

pub struct Api<T> {
    transport: T,
}

/// An HTTP POST constructed by the iControl REST driver for a read-only operation.
pub struct ReadOnlyPost(Request<Vec<u8>>);

impl ReadOnlyPost {
    #[must_use]
    pub fn into_request(self) -> Request<Vec<u8>> {
        self.0
    }
}

impl<T: Transport> Api<T> {
    #[must_use]
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub(crate) fn fixture_identity(&self) -> Option<&str> {
        self.transport.fixture_identity()
    }

    pub(crate) fn fixture_if_match(&self) -> bool {
        self.transport.fixture_if_match()
    }

    /// Read the running version, build and the local HA member's identity.
    ///
    /// # Errors
    /// Returns an error when the response cannot identify exactly one member.
    pub fn device_identity(&self) -> Result<DeviceIdentity, Error> {
        let (version, build) = self.version()?;
        let device = self.json(
            Method::GET,
            "/mgmt/tm/cm/device",
            None,
            HeaderMap::new(),
            |value| member_identity(value).is_some(),
        )?;
        let member = member_identity(device.body())
            .ok_or_else(|| Error::Response("local HA member is missing".into()))?;
        Ok(DeviceIdentity {
            member,
            version,
            build,
        })
    }

    /// Read the running version and build from system statistics.
    ///
    /// # Errors
    /// Returns transport or appliance errors if version or build is missing.
    pub fn version(&self) -> Result<(String, String), Error> {
        let response = self.json(
            Method::GET,
            "/mgmt/tm/sys/version",
            None,
            HeaderMap::new(),
            |value| build_fields(value).is_some(),
        )?;
        build_fields(response.body())
            .map(|(version, build)| (version.into(), build.into()))
            .ok_or_else(|| Error::Response("system version is missing".into()))
    }

    /// Read legacy per-event timing counters without resetting them.
    ///
    /// # Errors
    /// Returns transport, role, or stats response errors.
    pub fn rule_timing(&self, rule: &str) -> Result<RuleTiming, Error> {
        const RULES: &str = "/mgmt/tm/ltm/rule";
        let path = format!("{}/stats", object_path(RULES, rule));
        let response = self.stats(&path, RULE_STATS_KIND, |value| {
            value
                .get("selfLink")
                .and_then(Value::as_str)
                .and_then(|link| self.transport.page_path(link).ok())
                .is_some_and(|link| link.split('?').next() == Some(path.as_str()))
        })?;
        decode_timing(response.body(), rule, api_warning(&response))
            .ok_or_else(|| Error::Response(format!("unexpected rule timing rows for {rule}")))
    }

    /// Read a connection snapshot filtered by the client-side server port.
    ///
    /// # Errors
    /// Returns transport, role, or connection response errors.
    pub fn connections(&self, port: u16) -> Result<ConnectionSnapshot, Error> {
        let path = format!("/mgmt/tm/sys/connection?options=cs-server-port,{port},all-properties");
        let response = self.stats(&path, CONNECTION_STATS_KIND, |_| true)?;
        decode_connections(response.body(), port, api_warning(&response))
            .ok_or_else(|| Error::Response("unexpected connection statistics rows".into()))
    }

    fn stats(
        &self,
        path: &str,
        kind: &str,
        matches: impl FnOnce(&Value) -> bool,
    ) -> Result<Response<Value>, Error> {
        self.json(Method::GET, path, None, HeaderMap::new(), |value| {
            value.get("kind").and_then(Value::as_str) == Some(kind)
                && value.get("entries").is_some_and(Value::is_object)
                && matches(value)
        })
    }

    /// Read or write one object and check its identity.
    ///
    /// # Errors
    /// Returns transport or appliance errors, including unrecognised bodies.
    pub fn object(&self, request: ObjectRequest<'_>) -> Result<Response<Value>, Error> {
        self.json(
            request.method,
            request.path,
            request.payload,
            HeaderMap::new(),
            |value| {
                let kind = value.get("kind").and_then(Value::as_str);
                let full_path = value.get("fullPath").and_then(Value::as_str);
                (kind == Some(request.kind) || (kind.is_none() && request.projected))
                    && full_path.is_some()
                    && request
                        .full_path
                        .is_none_or(|expected| full_path == Some(expected))
            },
        )
    }

    /// Reads all pages of a collection. A partial result is an error.
    ///
    /// BIG-IP gives the paging fields only for a request that limits the page.
    /// A reply without them is the full collection. An empty collection can have
    /// no `items`. Some services give the total with the full collection.
    ///
    /// A few shared services give no `kind`. Use an empty `kind` for them.
    ///
    /// To read a collection that is larger than the response limit of the
    /// client, put the size of a page in the query, for example `?$top=500`.
    ///
    /// # Errors
    /// Returns a transport or appliance error if a page or a link is not valid.
    /// A service that limits the page and gives no paging fields is also an
    /// error, because other items can be missing.
    pub fn collection(&self, path: &str, kind: &str) -> Result<Collection, Error> {
        let mut path = self.transport.page_path(path)?;
        let resource = path.split('?').next().unwrap_or_default().to_owned();
        let mut seen = BTreeSet::new();
        let mut collection = Collection {
            items: Vec::new(),
            warnings: Vec::new(),
        };
        let mut total = None;
        for _ in 0..1024 {
            if !seen.insert(path.clone()) {
                break;
            }
            let first = total.is_none();
            let response = self.json(Method::GET, &path, None, HeaderMap::new(), |value| {
                value["kind"].as_str().unwrap_or_default() == kind
                    && (is_page(value) || first && is_full_collection(value))
            })?;
            if let Some(warning) = response.headers().get("x-f5-api-status") {
                collection.warnings.push(warning.clone());
            }
            if !is_page(response.body()) {
                if is_cut(&path, response.body()) {
                    break;
                }
                if let Some(Value::Array(items)) = response.into_body().get_mut("items") {
                    collection.items.append(items);
                }
                return Ok(collection);
            }
            let page: CollectionPage = decode(response)?;
            // Some services start an empty collection at zero.
            if first && page.total_items == 0 && page.items.is_empty() {
                return Ok(collection);
            }
            let previous = u64::try_from(collection.items.len()).unwrap_or(u64::MAX);
            if *total.get_or_insert(page.total_items) != page.total_items
                || page.start_index != previous.saturating_add(1)
                || u64::try_from(page.items.len()).unwrap_or(u64::MAX) > page.items_per_page
            {
                break;
            }
            collection.items.extend(page.items);
            let received = u64::try_from(collection.items.len()).unwrap_or(u64::MAX);
            match page.next_link {
                None if received == page.total_items => return Ok(collection),
                Some(link) if received < page.total_items && received > previous => {
                    path = self.transport.page_path(&link)?;
                    if path.split('?').next() != Some(resource.as_str()) {
                        break;
                    }
                }
                _ => break,
            }
        }
        Err(Error::Response(
            "collection paging did not account for every item".into(),
        ))
    }

    /// Fetch decoded LTM log output. An empty range returns no text.
    ///
    /// # Errors
    /// Returns transport or appliance errors.
    pub fn ltm_log(&self, query: &str) -> Result<Option<String>, Error> {
        let path = format!("/mgmt/tm/sys/log/ltm/stats{query}");
        let output = |value: &Value| {
            value
                .pointer("/apiRawValues/apiAnonymous")
                .and_then(Value::as_str)
                .is_some()
        };
        let result = self.json(Method::GET, &path, None, HeaderMap::new(), |value| {
            value.get("kind").and_then(Value::as_str) == Some("tm:sys:log:logstats")
                && output(value)
        });
        match result {
            Ok(response) => Ok(response
                .body()
                .pointer("/apiRawValues/apiAnonymous")
                .and_then(Value::as_str)
                .map(str::to_owned)),
            Err(error) if error.class() == Some(Class::Empty) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn json(
        &self,
        method: Method,
        path: &str,
        payload: Option<&Value>,
        headers: HeaderMap,
        accepts: impl FnOnce(&Value) -> bool,
    ) -> Result<Response<Value>, Error> {
        let response = self.request(method.clone(), path, payload, "application/json", headers)?;
        Self::checked_json(method, path, response, accepts)
    }

    fn checked_json(
        method: Method,
        path: &str,
        response: Response<Vec<u8>>,
        accepts: impl FnOnce(&Value) -> bool,
    ) -> Result<Response<Value>, Error> {
        let value = serde_json::from_slice::<Value>(response.body()).ok();
        if response.status().is_success()
            && let Some(value) = value.as_ref()
            && !error_envelope(value)
            && accepts(value)
        {
            return Ok(response.map(|_| value.clone()));
        }
        Err(Box::new(ApplianceError::from_response(
            method,
            path,
            &response,
            value.as_ref(),
        ))
        .into())
    }

    /// Run one validated tmsh list command through iControl REST.
    pub(crate) fn tmsh_list(&self, list: &TmshList<'_>) -> Result<String, Error> {
        const PATH: &str = "/mgmt/tm/util/bash";
        const TRAILER: &str = "__tcl_lsp_tmsh_status=";
        let command = list.shell_command();
        let arguments = format!(
            "-c \"if {command} 2>&1; then printf '\\n{TRAILER}ok\\n'; else printf '\\n{TRAILER}failed\\n'; fi\""
        );
        let request = Request::post(PATH)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .body(
                json!({"command": "run", "utilCmdArgs": arguments})
                    .to_string()
                    .into_bytes(),
            )
            .map_err(|error| transport::Error::Request(error.to_string()))?;
        let response = self.exchange(&request, &mut false, |transport, request| {
            transport.send_read_only_post(ReadOnlyPost(request))
        })?;
        let response = Self::checked_json(Method::POST, PATH, response, |value| {
            value.get("kind").and_then(Value::as_str) == Some("tm:util:bash:runstate")
                && value.get("command").and_then(Value::as_str) == Some("run")
                && value.get("commandResult").is_some_and(Value::is_string)
        })?;
        let result = response.body()["commandResult"]
            .as_str()
            .ok_or_else(|| Error::Response("Bash command result is missing".into()))?;
        let (output, status) = result
            .rsplit_once(&format!("\n{TRAILER}"))
            .ok_or_else(|| Error::Response("tmsh command exit status is missing".into()))?;
        match status.trim_end() {
            "ok" => Ok(output.into()),
            "failed" => {
                let diagnostic = output.trim().chars().take(512).collect::<String>();
                Err(Error::Response(format!("tmsh list failed: {diagnostic}")))
            }
            _ => Err(Error::Response(
                "tmsh command status trailer is malformed".into(),
            )),
        }
    }

    /// Initiate a UCS save by name.
    ///
    /// # Errors
    /// Returns transport or appliance errors.
    pub fn save_ucs(&self, name: &str) -> Result<(), Error> {
        self.json(
            Method::POST,
            "/mgmt/tm/sys/ucs",
            Some(&json!({"command": "save", "name": name})),
            HeaderMap::new(),
            |value| {
                value.get("kind").and_then(Value::as_str) == Some("tm:sys:ucs:savestate")
                    && value.get("command").and_then(Value::as_str) == Some("save")
                    && value.get("name").and_then(Value::as_str) == Some(name)
                    && value
                        .get("commandResult")
                        .and_then(Value::as_str)
                        .is_none_or(str::is_empty)
                    && value
                        .pointer("/apiRawValues/apiAnonymous")
                        .and_then(Value::as_str)
                        .is_none_or(str::is_empty)
            },
        )?;
        Ok(())
    }

    /// Stream a file-transfer resource in validated chunks.
    ///
    /// # Errors
    /// Returns REST, range-validation, size-budget or writer errors. The
    /// writer may contain earlier verified chunks when a later chunk fails.
    pub fn download(
        &self,
        path: &str,
        writer: &mut impl Write,
        size_limit: u64,
    ) -> Result<u64, Error> {
        const CHUNK: u64 = 1024 * 1024;
        let (discovery, _) = self.download_chunk(path, "0-0/0")?;
        if discovery.start != 0 || discovery.end != 0 || discovery.total > size_limit {
            return Err(Error::Response(
                "file transfer exceeds its budget or returned an invalid discovery range".into(),
            ));
        }
        let total = discovery.total;
        let mut start = 0;
        while start < total {
            let end = start + (total - start).min(CHUNK) - 1;
            let (range, bytes) = self.download_chunk(path, &format!("{start}-{end}/{total}"))?;
            if (range.start, range.end, range.total) != (start, end, total) {
                return Err(Error::Response(
                    "file transfer returned a different range or total".into(),
                ));
            }
            writer.write_all(&bytes).map_err(Error::Write)?;
            start = end + 1;
        }
        Ok(total)
    }

    fn download_chunk(&self, path: &str, range: &str) -> Result<(FileRange, Vec<u8>), Error> {
        let mut headers = HeaderMap::new();
        headers.insert(
            CONTENT_RANGE,
            HeaderValue::from_str(range)
                .map_err(|error| transport::Error::Request(error.to_string()))?,
        );
        let response =
            self.request(Method::GET, path, None, "application/octet-stream", headers)?;
        let detail = serde_json::from_slice::<Value>(response.body()).ok();
        if response.status().as_u16() == 200
            && !detail.as_ref().is_some_and(error_envelope)
            && let Some(range) = response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|header| header.to_str().ok())
                .and_then(FileRange::parse)
            && u64::try_from(response.body().len()).ok() == Some(range.end - range.start + 1)
        {
            return Ok((range, response.into_body()));
        }
        Err(Box::new(ApplianceError::from_response(
            Method::GET,
            path,
            &response,
            detail.as_ref(),
        ))
        .into())
    }

    /// Open an iControl REST transaction. Its identifier is kept available for recovery.
    ///
    /// # Errors
    /// Returns request or response errors.
    pub fn begin(&self) -> Result<TransactionId, Error> {
        self.json(
            Method::POST,
            TRANSACTIONS,
            Some(&json!({})),
            HeaderMap::new(),
            |value| valid_transaction(value, None),
        )
        .and_then(decode::<Transaction>)
        .map(|transaction| transaction.id)
    }

    /// Queue an operation with an explicit transaction identifier. Use a null
    /// payload for DELETE.
    ///
    /// # Errors
    /// Returns request or response errors.
    pub fn enqueue(
        &self,
        transaction: TransactionId,
        method: Method,
        path: &str,
        payload: &Value,
        headers: HeaderMap,
    ) -> Result<(), Error> {
        self.enqueue_with_receipt(transaction, method, path, payload, headers)
            .map(|_| ())
    }

    /// Queue a command and retain the appliance's order acknowledgement. Use a
    /// null payload for DELETE.
    ///
    /// # Errors
    /// Returns transport or appliance errors if the queued command cannot be verified.
    pub fn enqueue_with_receipt(
        &self,
        transaction: TransactionId,
        method: Method,
        path: &str,
        payload: &Value,
        mut headers: HeaderMap,
    ) -> Result<QueuedCommand, Error> {
        headers.insert(
            "x-f5-rest-coordination-id",
            HeaderValue::from(transaction.0),
        );
        let payload = (!payload.is_null()).then_some(payload);
        let response = self.json(method, path, payload, headers, |value| {
            value.get("evalOrder").and_then(Value::as_u64).is_some()
                && value.get("commandId").and_then(Value::as_u64).is_some()
                && (payload.is_none() || value.get("body").is_some_and(Value::is_object))
        })?;
        let body = response.body();
        let evaluation_order = body["evalOrder"]
            .as_u64()
            .ok_or_else(|| Error::Response("queued command order is missing".into()))?;
        let command_id = body["commandId"]
            .as_u64()
            .ok_or_else(|| Error::Response("queued command identifier is missing".into()))?;
        Ok(QueuedCommand {
            transaction,
            evaluation_order,
            command_id,
        })
    }

    /// Submit the transaction for validation and commit.
    ///
    /// # Errors
    /// An exchange error leaves the submitted state unknown. Read the transaction to reconcile.
    pub fn commit(&self, id: TransactionId) -> Result<Transaction, Error> {
        self.transaction(Method::PATCH, id, Some(&json!({"state": "VALIDATING"})))
    }

    /// Read the transaction without a coordination header.
    ///
    /// # Errors
    /// Returns request or response errors.
    pub fn transaction_state(&self, id: TransactionId) -> Result<Transaction, Error> {
        self.transaction(Method::GET, id, None)
    }

    /// Deletes a transaction. An absent transaction is not an error.
    ///
    /// The appliance keeps a transaction that completed or failed until its time
    /// limit. If you delete it, the configuration does not change.
    ///
    /// # Errors
    /// Returns a request or appliance error.
    pub fn discard(&self, id: TransactionId) -> Result<(), Error> {
        let result = self.json(
            Method::DELETE,
            &id.path(),
            None,
            HeaderMap::new(),
            |value| *value == json!({}) || valid_transaction(value, Some(id)),
        );
        match result {
            Ok(_) => Ok(()),
            Err(error) if error.class() == Some(Class::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn transaction(
        &self,
        method: Method,
        id: TransactionId,
        payload: Option<&Value>,
    ) -> Result<Transaction, Error> {
        decode(
            self.json(method, &id.path(), payload, HeaderMap::new(), |value| {
                valid_transaction(value, Some(id))
            })?,
        )
    }

    pub(crate) fn request(
        &self,
        method: Method,
        path: &str,
        payload: Option<&Value>,
        accept: &'static str,
        headers: HeaderMap,
    ) -> Result<Response<Vec<u8>>, Error> {
        let mut request = Request::builder().method(method).uri(path);
        *request
            .headers_mut()
            .ok_or_else(|| transport::Error::Request("invalid HTTP path".into()))? = headers;
        request = request.header(ACCEPT, accept);
        if payload.is_some() {
            request = request.header(CONTENT_TYPE, "application/json");
        }
        let body = payload.map_or_else(Vec::new, |value| value.to_string().into_bytes());
        let request = request
            .body(body)
            .map_err(|error| transport::Error::Request(error.to_string()))?;
        let read = request.method() == Method::GET;
        let mut refreshed = false;
        for _ in 0..2 {
            match self.exchange(&request, &mut refreshed, T::send) {
                Err(transport::Error::Connect(_)) if read => {}
                Ok(response) if read && !response.status().is_success() => {
                    let detail = serde_json::from_slice::<Value>(response.body()).ok();
                    let error = ApplianceError::from_response(
                        request.method().clone(),
                        path,
                        &response,
                        detail.as_ref(),
                    );
                    let Some(delay) = busy_delay(&error) else {
                        return Ok(response);
                    };
                    if delay > Duration::from_secs(5) {
                        return Ok(response);
                    }
                    std::thread::sleep(delay);
                }
                result => return Ok(result?),
            }
        }
        Ok(self.exchange(&request, &mut refreshed, T::send)?)
    }

    fn exchange(
        &self,
        request: &Request<Vec<u8>>,
        refreshed: &mut bool,
        send: impl Fn(&T, Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error>,
    ) -> Result<Response<Vec<u8>>, transport::Error> {
        let response = send(&self.transport, request.clone())?;
        if *refreshed || response.status().as_u16() != 401 {
            return Ok(response);
        }
        let detail = serde_json::from_slice::<Value>(response.body()).ok();
        let error = ApplianceError::from_response(
            request.method().clone(),
            &request.uri().to_string(),
            &response,
            detail.as_ref(),
        );
        if error.authentication_issue == Some(AuthenticationIssue::InvalidOrExpiredToken)
            && self.transport.refresh_rejected_token()?
        {
            *refreshed = true;
            return send(&self.transport, request.clone());
        }
        Ok(response)
    }
}

impl Api<transport::Client> {
    /// Revoke the current managed token.
    ///
    /// # Errors
    /// Returns an error when the revocation could not be verified.
    pub fn close(&mut self) -> Result<(), transport::Error> {
        self.transport.close()
    }
}

#[derive(Debug)]
pub struct Collection {
    pub items: Vec<Value>,
    pub warnings: Vec<HeaderValue>,
}

fn is_page(value: &Value) -> bool {
    let is_number = |field| value[field].is_u64();
    // A resource that has only statistics gives a total, but no items.
    (value["items"].is_array() || value.get("items").is_none() && value["totalItems"] == 0)
        && ["totalItems", "startIndex", "itemsPerPage"]
            .into_iter()
            .all(is_number)
}

fn is_full_collection(value: &Value) -> bool {
    let items = value.get("items");
    let count = items.and_then(Value::as_array).map_or(0, Vec::len);
    items.is_none_or(Value::is_array)
        && value
            .get("totalItems")
            .is_none_or(|total| total.as_u64() == u64::try_from(count).ok())
        && ["startIndex", "itemsPerPage", "nextLink"]
            .into_iter()
            .all(|field| value.get(field).is_none())
}

/// Returns true if the query can be the reason that a reply without a total has
/// no more items.
fn is_cut(path: &str, value: &Value) -> bool {
    let option = |name: &str| {
        path.split_once('?')?.1.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key.strip_prefix('$').or_else(|| key.strip_prefix("%24"))? == name).then_some(value)
        })
    };
    let count = value["items"].as_array().map_or(0, Vec::len);
    // A count above the limit shows that the service ignores the limit.
    value.get("totalItems").is_none()
        && (option("skip").is_some_and(|skip| skip != "0")
            || option("top").is_some_and(|top| top.parse() == Ok(count)))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CollectionPage {
    #[serde(default)]
    items: Vec<Value>,
    items_per_page: u64,
    start_index: u64,
    total_items: u64,
    next_link: Option<String>,
}

struct FileRange {
    start: u64,
    end: u64,
    total: u64,
}

impl FileRange {
    fn parse(value: &str) -> Option<Self> {
        let (bounds, total) = value
            .strip_prefix("bytes ")
            .unwrap_or(value)
            .split_once('/')?;
        let (start, end) = bounds.split_once('-')?;
        let range = Self {
            start: start.parse().ok()?,
            end: end.parse().ok()?,
            total: total.parse().ok()?,
        };
        (range.start <= range.end && range.end < range.total).then_some(range)
    }
}

fn api_warning(response: &Response<Value>) -> Option<String> {
    response
        .headers()
        .get("x-f5-api-status")?
        .to_str()
        .ok()
        .map(str::to_owned)
}

fn build_fields(value: &Value) -> Option<(&str, &str)> {
    let entries = value.get("entries")?.as_object()?;
    let mut entries = entries.values();
    let data = entries.next()?.pointer("/nestedStats/entries")?;
    if entries.next().is_some() {
        return None;
    }
    let version = data
        .pointer("/Version/description")?
        .as_str()
        .filter(|value| !value.is_empty())?;
    let build = data
        .pointer("/Build/description")?
        .as_str()
        .filter(|value| !value.is_empty())?;
    Some((version, build))
}

fn member_identity(value: &Value) -> Option<String> {
    let mut local = value.get("items")?.as_array()?.iter().filter(|member| {
        let field = member.get("selfDevice");
        field.and_then(Value::as_bool) == Some(true)
            || field.and_then(Value::as_str) == Some("true")
    });
    let device = local.next()?;
    if local.next().is_some() {
        return None;
    }
    ["machineId", "baseMac"].into_iter().find_map(|field| {
        device
            .get(field)?
            .as_str()
            .filter(|id| !id.is_empty())
            .map(|id| format!("{field}:{id}"))
    })
}

fn busy_delay(error: &ApplianceError) -> Option<Duration> {
    if error.class != Class::Busy {
        return None;
    }
    error
        .retry_after
        .as_deref()
        .map_or(Some(Duration::from_millis(250)), |value| {
            value.parse().map(Duration::from_secs).ok().or_else(|| {
                httpdate::parse_http_date(value)
                    .ok()
                    .map(|date| date.duration_since(SystemTime::now()).unwrap_or_default())
            })
        })
}

/// Expected identity and projection of a single object exchange.
pub struct ObjectRequest<'a> {
    pub method: Method,
    pub path: &'a str,
    pub payload: Option<&'a Value>,
    pub kind: &'a str,
    pub full_path: Option<&'a str>,
    pub projected: bool,
}

fn error_envelope(value: &Value) -> bool {
    value.get("kind").and_then(Value::as_str) == Some(":resterrorresponse")
        || value
            .get("code")
            .and_then(Value::as_u64)
            .is_some_and(|code| code >= 400)
        || value.get("apiError").is_some()
}

fn valid_transaction(value: &Value, id: Option<TransactionId>) -> bool {
    serde_json::from_value::<Transaction>(value.clone()).is_ok_and(|transaction| {
        transaction.state != TransactionState::Unknown && id.is_none_or(|id| id == transaction.id)
    })
}

fn decode<R: DeserializeOwned>(response: Response<Value>) -> Result<R, Error> {
    serde_json::from_value(response.into_body()).map_err(|error| Error::Response(error.to_string()))
}

const TRANSACTIONS: &str = "/mgmt/tm/transaction";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(transparent)]
pub struct TransactionId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueuedCommand {
    pub transaction: TransactionId,
    pub evaluation_order: u64,
    pub command_id: u64,
}

impl From<QueuedCommand> for QueueReceipt {
    fn from(command: QueuedCommand) -> Self {
        Self {
            transaction: command.transaction.0,
            evaluation_order: command.evaluation_order,
            command_id: command.command_id,
        }
    }
}

impl TransactionId {
    fn path(self) -> String {
        format!("{TRANSACTIONS}/{}", self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransactionState {
    Started,
    Updating,
    Validating,
    Committing,
    Completed,
    Failed,
    RollingBack,
    RolledBack,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Transaction {
    #[serde(rename = "transId")]
    pub id: TransactionId,
    pub state: TransactionState,
    #[serde(rename = "failureReason", default)]
    pub failure_reason: Option<String>,
}

/// Address one object in an iControl REST collection.
#[must_use]
pub fn object_path(collection: &str, name: &str) -> String {
    format!("{collection}/{}", object_id(name))
}

/// Encode a BIG-IP object name as one URI segment.
#[must_use]
pub fn object_id(name: &str) -> String {
    crate::routes::encode_component(name, name.starts_with('/'))
}
