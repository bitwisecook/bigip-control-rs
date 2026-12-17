// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed iControl REST operations over any transport.

mod changes;
mod tasks;
mod transactions;
mod uploads;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;
use std::io::Write;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, SystemTime};

use bigip_model::{
    lifecycle::QueueReceipt,
    secret::{self, SecretToken, TokenError},
};
use bigip_secrets::{SecretError, SecretResolver, resolve};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use ureq::http::header::{ACCEPT, CONTENT_RANGE, CONTENT_TYPE, HeaderMap, HeaderValue};
use ureq::http::{Method, Request, Response};

pub use self::{
    changes::{Change, CommandResult},
    tasks::Task,
    transactions::TransactionCommand,
};
pub use crate::response::{ApplianceError, AuthenticationIssue, McpdCode};
use crate::{
    response::SecretSent,
    transport::{self, Delivery, Transport},
};

pub use bigip_model::observe::{Class, DeviceIdentity};
use bigip_profiler::{
    CONNECTION_STATS_KIND, ConnectionSnapshot, RULE_STATS_KIND, RuleTiming, decode_connections,
    decode_timing,
};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Transport(#[from] transport::Error),
    #[error(transparent)]
    Appliance(#[from] Box<ApplianceError>),
    #[error("invalid iControl REST response")]
    Response(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("file transfer writer failed")]
    Write(#[source] std::io::Error),
    #[error("file transfer reader failed")]
    Read(#[source] std::io::Error),
    /// The driver cannot get the value of a token in the payload.
    #[error(transparent)]
    Secret(#[from] Box<SecretError>),
    /// The payload has an incorrect token.
    #[error(transparent)]
    Token(#[from] TokenError),
    /// The appliance gives the commands of a transaction, with their values, to
    /// its user until the transaction is deleted.
    #[error("{0} has a secret, but a transaction keeps its commands on the appliance")]
    SecretInTransaction(String),
    /// The transport does not verify the certificate of the appliance, which
    /// is not on this host, so another host could read the secret.
    #[error(
        "{0} has a secret, but the connection does not verify the certificate of the appliance"
    )]
    SecretWithoutTls(String),
}

impl Error {
    pub(crate) fn response(fault: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Response(fault.into())
    }

    #[must_use]
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::Transport(error) => error.delivery(),
            Self::Appliance(error) => error.delivery,
            Self::Read(_)
            | Self::Secret(_)
            | Self::Token(_)
            | Self::SecretInTransaction(_)
            | Self::SecretWithoutTls(_) => Delivery::NotSent,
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
            _ => None,
        }
    }

    pub(crate) fn authorization_refused(&self) -> bool {
        matches!(self, Self::Appliance(error) if matches!(error.status.as_u16(), 401 | 403))
    }
}

/// Requests to one appliance.
///
/// After a request that contains the value of a secret, each error has no text
/// from the appliance. A later answer can repeat the value, for example when a
/// transaction fails. The status, the class and the codes stay in the error.
pub struct Api<T> {
    transport: T,
    sent_secret: AtomicBool,
    secrets: Option<Arc<dyn SecretResolver>>,
}

impl<T: fmt::Debug> fmt::Debug for Api<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Api")
            .field("transport", &self.transport)
            .field("has_secrets", &self.secrets.is_some())
            .finish_non_exhaustive()
    }
}

/// A POST that only reads. Only the iControl REST driver can make one.
#[derive(Debug)]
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
        Self {
            transport,
            sent_secret: AtomicBool::new(false),
            secrets: None,
        }
    }

    /// Gives the driver the resolver for the secrets in its changes.
    ///
    /// A payload then has a [`SecretToken`] in place of each secret. The driver
    /// gets the value immediately before it sends the request, so the code
    /// above the driver never has it:
    ///
    /// ```no_run
    /// use bigip_device::{api::{Api, Change}, http::HeaderMap, routes::bind_catalogued};
    /// use bigip_device::transport::{Access, Authentication, Client, Options};
    /// use bigip_secrets::EnvSecretResolver;
    /// use serde_json::json;
    ///
    /// # let password = "";
    /// let client = Client::new(
    ///     "bigip.shop.example:443",
    ///     Authentication::Basic { user: "deploy", password },
    ///     &Options { access: Access::ReadWrite, ..Options::default() },
    /// )?;
    /// let api = Api::new(client).with_secrets(EnvSecretResolver::new());
    /// let monitor = bind_catalogued("/mgmt/tm/ltm/monitor/http/{id}", &["~Common~probe"])?;
    /// // The value is in the environment variable CHECKOUT_PROBE.
    /// let change = json!({"username": "probe", "password": {"secret": "checkout-probe"}});
    /// api.change(&monitor, Change::Modify(&change), HeaderMap::new())?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_secrets(mut self, resolver: impl SecretResolver + 'static) -> Self {
        self.secrets = Some(Arc::new(resolver));
        self
    }

    /// Makes sure that the driver can get a secret now. This gets the value and
    /// discards it. It sends nothing to the appliance.
    ///
    /// # Errors
    /// Returns an error if the resolver does not give a permitted value.
    pub fn check_secret(&self, token: &SecretToken) -> Result<(), SecretError> {
        resolve(self.resolver(token)?, token).map(drop)
    }

    fn resolver(&self, token: &SecretToken) -> Result<&dyn SecretResolver, SecretError> {
        self.secrets
            .as_deref()
            .ok_or_else(|| SecretError::NoResolver {
                kind: None,
                token: token.clone(),
            })
    }

    /// Puts the value of each secret in its field.
    fn with_values<'a>(
        &self,
        payload: &'a Value,
        headers: &HeaderMap,
    ) -> Result<Cow<'a, Value>, Error> {
        let found = secret::find(payload)?;
        // A value that the caller wrote in place of a token is a secret too.
        if let Some(field) = found
            .value
            .as_ref()
            .or_else(|| found.tokens.first().map(|(field, _)| field))
        {
            if headers.contains_key(TRANSACTION_HEADER) {
                return Err(Error::SecretInTransaction(field.clone()));
            }
            if !self.transport.protects_secrets() {
                return Err(Error::SecretWithoutTls(field.clone()));
            }
        }
        let mut payload = Cow::Borrowed(payload);
        for (field, token) in &found.tokens {
            let value = self
                .resolver(token)
                .and_then(|resolver| resolve(resolver, token))
                .map_err(Box::new)?;
            let text = value
                .reveal_text()
                .map_err(|_| Box::new(SecretError::Value(token.clone())))?;
            if let Some(slot) = payload.to_mut().pointer_mut(field) {
                *slot = text.into();
            }
        }
        if found.value.is_some() || !found.tokens.is_empty() {
            self.sent_secret.store(true, Ordering::Relaxed);
        }
        Ok(payload)
    }

    /// Reads the running version and build, and the identity of the local
    /// device.
    ///
    /// # Errors
    /// Returns an error if the response does not identify exactly one local
    /// device.
    pub fn device_identity(&self) -> Result<DeviceIdentity, Error> {
        let Release { version, build } = self.version()?;
        let device = self.json(
            Method::GET,
            "/mgmt/tm/cm/device",
            None,
            HeaderMap::new(),
            |value| member_identity(value).is_some(),
        )?;
        let member = member_identity(device.body())
            .ok_or_else(|| Error::response("local HA member is missing"))?;
        Ok(DeviceIdentity {
            member,
            version,
            build,
        })
    }

    /// Reads the running version and build from the system statistics.
    ///
    /// # Errors
    /// Returns a transport or appliance error, or an error if a value is
    /// missing.
    pub fn version(&self) -> Result<Release, Error> {
        let response = self.json(
            Method::GET,
            "/mgmt/tm/sys/version",
            None,
            HeaderMap::new(),
            |value| release(value).is_some(),
        )?;
        release(response.body()).ok_or_else(|| Error::response("system version is missing"))
    }

    /// Reads the timing counters of each event in an iRule, and does not reset
    /// them.
    ///
    /// # Errors
    /// Returns a transport or role error, or an error if the statistics are not
    /// valid.
    pub fn rule_timing(&self, rule: &str) -> Result<RuleTiming, Error> {
        const RULES: &str = "/mgmt/tm/ltm/rule";
        let path = format!("{}/stats", object_path(RULES, rule));
        let response = self.stats(&path, RULE_STATS_KIND, |value| {
            value["selfLink"]
                .as_str()
                .and_then(|link| self.transport.page_path(link).ok())
                .is_some_and(|link| link.split('?').next() == Some(path.as_str()))
        })?;
        decode_timing(response.body(), rule, api_warning(&response))
            .ok_or_else(|| Error::response(format!("unexpected rule timing rows for {rule}")))
    }

    /// Reads the connections whose client-side server port is `port`.
    ///
    /// # Errors
    /// Returns a transport or role error, or an error if the rows are not
    /// valid.
    pub fn connections(&self, port: u16) -> Result<ConnectionSnapshot, Error> {
        let path = format!("/mgmt/tm/sys/connection?options=cs-server-port,{port},all-properties");
        let response = self.stats(&path, CONNECTION_STATS_KIND, |_| true)?;
        decode_connections(response.body(), port, api_warning(&response))
            .ok_or_else(|| Error::response("unexpected connection statistics rows"))
    }

    fn stats(
        &self,
        path: &str,
        kind: &str,
        matches: impl FnOnce(&Value) -> bool,
    ) -> Result<Response<Value>, Error> {
        self.json(Method::GET, path, None, HeaderMap::new(), |value| {
            value["kind"] == kind && value["entries"].is_object() && matches(value)
        })
    }

    /// Reads or writes one object, and compares the identity in the response.
    ///
    /// # Errors
    /// Returns a transport or appliance error. A response with an unexpected
    /// body is also an error.
    pub fn object(&self, request: ObjectRequest<'_>) -> Result<Response<Value>, Error> {
        self.json(
            request.method,
            request.path,
            request.payload,
            HeaderMap::new(),
            |value| {
                let kind = value["kind"].as_str();
                let full_path = value["fullPath"].as_str();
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
        Err(Error::response(
            "collection paging did not account for every item",
        ))
    }

    /// Reads text from the LTM log. Returns `None` if the range is empty.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn ltm_log(&self, query: &str) -> Result<Option<String>, Error> {
        let path = format!("/mgmt/tm/sys/log/ltm/stats{query}");
        let output = |value: &Value| {
            value
                .pointer("/apiRawValues/apiAnonymous")
                .and_then(Value::as_str)
                .is_some()
        };
        let result = self.json(Method::GET, &path, None, HeaderMap::new(), |value| {
            value["kind"] == "tm:sys:log:logstats" && output(value)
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
        let value = match serde_json::from_slice::<Value>(response.body()) {
            Ok(value)
                if response.status().is_success() && !error_envelope(&value) && accepts(&value) =>
            {
                return Ok(response.map(|_| value));
            }
            value => value.ok(),
        };
        Err(Box::new(ApplianceError::from_response(
            method,
            path,
            &response,
            value.as_ref(),
        ))
        .into())
    }

    /// Runs a shell script that only reads, and returns its output.
    ///
    /// The script is the text in double quotes. The utility removes a backslash
    /// in it only before a quote or a backslash.
    pub(crate) fn read_with_shell(&self, script: &str) -> Result<String, Error> {
        self.with_shell(script, |transport, request| {
            transport.send_read_only_post(ReadOnlyPost(request))
        })
    }

    /// Runs a shell script that can change the appliance, and returns its
    /// output. The HTTPS client refuses this request.
    pub(crate) fn change_with_shell(&self, script: &str) -> Result<String, Error> {
        self.with_shell(script, T::send)
    }

    fn with_shell(
        &self,
        script: &str,
        send: impl Fn(&T, Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error>,
    ) -> Result<String, Error> {
        const PATH: &str = "/mgmt/tm/util/bash";
        let request = Request::post(PATH)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .body(
                json!({"command": "run", "utilCmdArgs": format!("-c \"{script}\"")})
                    .to_string()
                    .into_bytes(),
            )
            .map_err(transport::Error::request)?;
        let response = self.exchange(&request, &mut false, send)?;
        let response = Self::checked_json(Method::POST, PATH, response, |value| {
            value["kind"] == "tm:util:bash:runstate"
                && value["command"] == "run"
                && value["commandResult"].is_string()
        })?;
        response.body()["commandResult"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::response("Bash command result is missing"))
    }

    /// Saves a UCS archive on the appliance with this name, and encrypts it with
    /// the passphrase.
    ///
    /// The archive contains private keys and stays on the appliance, so an
    /// archive without a passphrase is not possible here.
    ///
    /// # Errors
    /// Returns a transport or appliance error. Returns an error if the
    /// passphrase is empty, before the request.
    pub fn save_ucs(&self, name: &str, passphrase: &str) -> Result<(), Error> {
        if passphrase.is_empty() {
            return Err(transport::Error::request("a UCS archive must have a passphrase").into());
        }
        self.json(
            Method::POST,
            "/mgmt/tm/sys/ucs",
            Some(&json!({
                "command": "save",
                "name": name,
                "options": [{"passphrase": passphrase}],
            })),
            HeaderMap::new(),
            |value| {
                value["kind"] == "tm:sys:ucs:savestate"
                    && value["command"] == "save"
                    && value["name"] == name
                    && value["commandResult"].as_str().is_none_or(str::is_empty)
                    && value
                        .pointer("/apiRawValues/apiAnonymous")
                        .and_then(Value::as_str)
                        .is_none_or(str::is_empty)
            },
        )?;
        Ok(())
    }

    /// Writes a file from the appliance to `writer` in chunks, and returns its
    /// size in bytes.
    ///
    /// `size_limit` is also in bytes.
    ///
    /// # Errors
    /// Returns an error if a request or the writer fails, a range is wrong, or
    /// the file is larger than the limit. If a later chunk fails, the writer
    /// already contains the chunks before it.
    pub fn download(
        &self,
        path: &str,
        mut writer: impl Write,
        size_limit: u64,
    ) -> Result<u64, Error> {
        const CHUNK: u64 = 1024 * 1024;
        let (discovery, _) = self.download_chunk(path, "0-0/0")?;
        if discovery.start != 0 || discovery.end != 0 || discovery.total > size_limit {
            return Err(Error::response(
                "file transfer exceeds its budget or returned an invalid discovery range",
            ));
        }
        let total = discovery.total;
        let mut start = 0;
        while start < total {
            let end = start + (total - start).min(CHUNK) - 1;
            let (range, bytes) = self.download_chunk(path, &format!("{start}-{end}/{total}"))?;
            if (range.start, range.end, range.total) != (start, end, total) {
                return Err(Error::response(
                    "file transfer returned a different range or total",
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
            HeaderValue::from_str(range).map_err(transport::Error::request)?,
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

    /// Opens an iControl REST transaction. Keep the ID, because recovery uses
    /// it.
    ///
    /// # Errors
    /// Returns a request or response error.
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

    /// Adds one command to a transaction, and returns its position in the
    /// queue. Use a null payload for DELETE.
    ///
    /// # Errors
    /// Returns a transport or appliance error, or an error if the receipt is
    /// not valid.
    pub fn enqueue(
        &self,
        transaction: TransactionId,
        method: Method,
        path: &str,
        payload: &Value,
        mut headers: HeaderMap,
    ) -> Result<QueueReceipt, Error> {
        headers.insert(TRANSACTION_HEADER, HeaderValue::from(transaction.0));
        let payload = (!payload.is_null()).then_some(payload);
        let response = self.json(method, path, payload, headers, |value| {
            value["evalOrder"].is_u64()
                && value["commandId"].is_u64()
                && (payload.is_none() || value["body"].is_object())
        })?;
        let body = response.body();
        let evaluation_order = body["evalOrder"]
            .as_u64()
            .ok_or_else(|| Error::response("queued command order is missing"))?;
        let command_id = body["commandId"]
            .as_u64()
            .ok_or_else(|| Error::response("queued command identifier is missing"))?;
        Ok(QueueReceipt {
            transaction: transaction.0,
            evaluation_order,
            command_id,
        })
    }

    /// Submits the transaction.
    ///
    /// # Errors
    /// After an exchange error, the state of the transaction is unknown. Read
    /// the transaction to find the result.
    pub fn commit(&self, id: TransactionId) -> Result<Transaction, Error> {
        self.transaction(Method::PATCH, id, Some(&json!({"state": "VALIDATING"})))
    }

    /// Reads the state of a transaction.
    ///
    /// # Errors
    /// Returns a request or response error.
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
        let payload = payload
            .map(|payload| self.with_values(payload, &headers))
            .transpose()?;
        let mut request = Request::builder().method(method).uri(path);
        *request
            .headers_mut()
            .ok_or_else(|| transport::Error::request("invalid HTTP path"))? = headers;
        request = request.header(ACCEPT, accept);
        if payload.is_some() {
            request = request.header(CONTENT_TYPE, "application/json");
        }
        let body = payload.map_or_else(Vec::new, |value| value.to_string().into_bytes());
        let request = request.body(body).map_err(transport::Error::request)?;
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
        let send = |request| {
            let mut response = send(&self.transport, request)?;
            if self.sent_secret.load(Ordering::Relaxed) {
                response.extensions_mut().insert(SecretSent);
            }
            Ok(response)
        };
        let response = send(request.clone())?;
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
            return send(request.clone());
        }
        Ok(response)
    }
}

impl Api<transport::Client> {
    /// Revokes the managed token.
    ///
    /// # Errors
    /// Returns an error if the appliance does not confirm that the token is
    /// revoked.
    pub fn close(&mut self) -> Result<(), transport::Error> {
        self.transport.close()
    }
}

/// The running software of an appliance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub version: String,
    pub build: String,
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

#[derive(Deserialize)]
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

fn release(value: &Value) -> Option<Release> {
    let entries = value.get("entries")?.as_object()?;
    let mut entries = entries.values();
    let data = entries.next()?.pointer("/nestedStats/entries")?;
    if entries.next().is_some() {
        return None;
    }
    let text = |name: &str| {
        let text = data[name]["description"].as_str()?;
        (!text.is_empty()).then(|| text.to_owned())
    };
    Some(Release {
        version: text("Version")?,
        build: text("Build")?,
    })
}

fn member_identity(value: &Value) -> Option<String> {
    let mut local = value
        .get("items")?
        .as_array()?
        .iter()
        .filter(|member| member["selfDevice"] == true || member["selfDevice"] == "true");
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

/// One object request, with the identity that the response must have.
///
/// If `projected` is true, the response can leave out its kind.
#[derive(Clone, Debug)]
pub struct ObjectRequest<'a> {
    pub method: Method,
    pub path: &'a str,
    pub payload: Option<&'a Value>,
    pub kind: &'a str,
    pub full_path: Option<&'a str>,
    pub projected: bool,
}

fn error_envelope(value: &Value) -> bool {
    value["kind"] == ":resterrorresponse"
        || value["code"].as_u64().is_some_and(|code| code >= 400)
        || value.get("apiError").is_some()
}

fn valid_transaction(value: &Value, id: Option<TransactionId>) -> bool {
    Transaction::deserialize(value).is_ok_and(|transaction| {
        transaction.state != TransactionState::Unknown && id.is_none_or(|id| id == transaction.id)
    })
}

fn decode<R: DeserializeOwned>(response: Response<Value>) -> Result<R, Error> {
    serde_json::from_value(response.into_body()).map_err(Error::response)
}

const TRANSACTIONS: &str = "/mgmt/tm/transaction";
const TRANSACTION_HEADER: &str = "x-f5-rest-coordination-id";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct TransactionId(pub u64);

impl fmt::Display for TransactionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl TransactionId {
    fn path(self) -> String {
        format!("{TRANSACTIONS}/{}", self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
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

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct Transaction {
    #[serde(rename = "transId")]
    pub id: TransactionId,
    pub state: TransactionState,
    #[serde(rename = "failureReason", default)]
    pub failure_reason: Option<String>,
}

/// Returns the path of one object in an iControl REST collection.
#[must_use]
pub fn object_path(collection: &str, name: &str) -> String {
    format!("{collection}/{}", encode_object_name(name))
}

/// Encodes a BIG-IP object name as one URI segment.
#[must_use]
pub fn encode_object_name(name: &str) -> String {
    crate::routes::encode_component(name, name.starts_with('/'))
}
