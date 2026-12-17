// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Checked changes to the desired state of BIG-IP objects.

mod artefacts;

pub use artefacts::{UcsCleanup, UcsCollectionError, UcsName, UcsNameError, UcsReceipt};

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bigip_conf_tree::{
    schema::{
        CapabilityEvidence, CapabilityKey, DriverDialect, Operation, TargetDialect,
        default_registry,
    },
    value::{ListEdit, ListTransition, ObjectPath},
};
use bigip_model::{
    Report,
    lifecycle::{Kind, ObjectId, Observation},
};
use bigip_secrets::SecretResolver;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use ureq::http::Method;
use ureq::http::header::{ETAG, HeaderMap, HeaderValue, IF_MATCH};

use crate::api::{
    self, Api, Class, DeviceIdentity, ObjectRequest, Release, Transaction, TransactionId,
    TransactionState, object_path,
};
use crate::objects::ObjectKind;
use crate::transport::{Delivery, Transport};

const RULES: &str = "/mgmt/tm/ltm/rule";
const VIRTUALS: &str = "/mgmt/tm/ltm/virtual";

#[derive(Clone, Copy)]
struct Resource {
    collection: &'static str,
    kind: &'static str,
    field: &'static str,
    list: bool,
}

const RULE: Resource = Resource {
    collection: RULES,
    kind: "tm:ltm:rule:rulestate",
    field: "apiAnonymous",
    list: false,
};
const ATTACHMENTS: Resource = Resource {
    collection: VIRTUALS,
    kind: "tm:ltm:virtual:virtualstate",
    field: "rules",
    list: true,
};

#[derive(Clone, Debug)]
pub struct TransactionWait {
    pub timeout: Duration,
    pub poll_interval: Duration,
    pub cancellation: Cancellation,
}

impl Default for TransactionWait {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            poll_interval: Duration::from_millis(250),
            cancellation: Cancellation::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cancellation(Arc<(Mutex<bool>, Condvar)>);

impl Cancellation {
    pub fn cancel(&self) {
        let (cancelled, wake) = &*self.0;
        if let Ok(mut cancelled) = cancelled.lock() {
            *cancelled = true;
            wake.notify_all();
        }
    }

    /// Returns false if the caller cancelled before the end of `duration`.
    fn wait(&self, duration: Duration) -> bool {
        let (cancelled, wake) = &*self.0;
        let Ok(cancelled) = cancelled.lock() else {
            return false;
        };
        wake.wait_timeout_while(cancelled, duration, |cancelled| !*cancelled)
            .is_ok_and(|(cancelled, _)| !*cancelled)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot<T> {
    full_path: String,
    generation: Option<u64>,
    value: T,
    etag: Option<HeaderValue>,
    warning: Option<HeaderValue>,
    identity: Option<DeviceIdentity>,
    link_version: Option<String>,
}

impl<T> Snapshot<T> {
    #[must_use]
    pub fn full_path(&self) -> &str {
        &self.full_path
    }

    #[must_use]
    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    #[must_use]
    pub fn identity(&self) -> Option<&DeviceIdentity> {
        self.identity.as_ref()
    }

    #[must_use]
    pub fn link_version(&self) -> Option<&str> {
        self.link_version.as_deref()
    }

    #[must_use]
    pub fn warning(&self) -> Option<&HeaderValue> {
        self.warning.as_ref()
    }

    #[must_use]
    pub fn value(&self) -> &T {
        &self.value
    }
}

impl<T: PartialEq> Snapshot<T> {
    fn same_version(&self, other: &Self) -> bool {
        self.full_path == other.full_path
            && self.generation == other.generation
            && self.value == other.value
            && self.etag == other.etag
            && self.identity == other.identity
            && self.link_version == other.link_version
    }
}

pub type RuleSource = Snapshot<String>;
pub type Attachments = Snapshot<Vec<String>>;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The object already had the desired value.
    Unchanged,
    /// The transaction is complete, and the object has the desired value.
    Applied(TransactionId),
    /// The transaction is complete, but the object now has a different value.
    Superseded(TransactionId),
    /// The state of the transaction is not known, but the object has the
    /// desired value.
    Reconciled(TransactionId),
}

/// Why an appliance did not commit a transaction.
#[derive(Debug, thiserror::Error)]
pub enum Refusal {
    /// The transaction failed after the appliance started it.
    #[error("{}", .0.as_deref().unwrap_or("the appliance gave no reason"))]
    Transaction(Option<String>),
    /// The appliance refused the request to commit.
    #[error(transparent)]
    Response(#[from] api::Error),
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Api(#[from] api::Error),
    #[error("{0:?} is not a full object path")]
    InvalidPath(String),
    #[error("transaction was cancelled before submission")]
    Cancelled,
    #[error("the resource changed since it was read: {0}")]
    Conflict(String),
    #[error("the snapshot belongs to another device or build: {0}")]
    WrongDevice(String),
    #[error("no verified transactional write precondition for {0}")]
    Unprotected(String),
    #[error("transaction {id} was not submitted{}", left_open(discard.as_deref()))]
    Unsubmitted {
        id: TransactionId,
        #[source]
        cause: Box<Self>,
        /// The reason that the transaction is still open on the appliance.
        discard: Option<Box<api::Error>>,
    },
    #[error("transaction {id} was rejected{}", left_open(discard.as_deref()))]
    Rejected {
        id: TransactionId,
        #[source]
        refusal: Refusal,
        /// The reason that the transaction is still open on the appliance.
        discard: Option<Box<api::Error>>,
    },
    #[error("transaction {id} outcome is uncertain: {reason}")]
    Uncertain { id: TransactionId, reason: String },
}

/// Why the state of a submitted transaction is not known.
#[derive(Debug, thiserror::Error)]
enum WaitError {
    #[error(transparent)]
    Api(#[from] api::Error),
    #[error("the transaction did not finish in {0:?}")]
    Deadline(Duration),
    #[error("the wait for the transaction was cancelled")]
    Cancelled,
}

/// The appliance refused the user, so it did not start the transaction.
pub(crate) fn is_authorization_refusal(error: &api::Error) -> bool {
    matches!(error.class(), Some(Class::Denied | Class::Unauthenticated))
        || error.authorization_refused()
}

fn left_open(discard: Option<&api::Error>) -> &'static str {
    if discard.is_some() {
        ", and it is still open on the appliance"
    } else {
        ""
    }
}

impl Error {
    /// Returns the class of the response, if the appliance answered.
    #[must_use]
    pub fn class(&self) -> Option<Class> {
        match self {
            Self::Api(error) => error.class(),
            _ => None,
        }
    }

    /// Returns how far the request came, if that is known.
    #[must_use]
    pub fn delivery(&self) -> Option<Delivery> {
        match self {
            Self::Api(error) => Some(error.delivery()),
            Self::InvalidPath(_) | Self::Cancelled => Some(Delivery::NotSent),
            Self::Uncertain { .. } => Some(Delivery::MaybeDelivered),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Appliance<T> {
    api: Api<T>,
    identity: Option<DeviceIdentity>,
    tests_writes: bool,
}

impl<T: Transport> Appliance<T> {
    #[must_use]
    pub fn new(api: Api<T>) -> Self {
        Self {
            api,
            identity: None,
            tests_writes: false,
        }
    }

    /// Makes a session for a test in which a script answers. The script has this
    /// identity, so it does not have to answer the request for one.
    #[doc(hidden)]
    #[must_use]
    pub fn for_test(api: Api<T>, identity: DeviceIdentity) -> Self {
        Self {
            identity: Some(identity),
            ..Self::new(api)
        }
    }

    /// Opens the write path for a test. No device is qualified for it.
    #[doc(hidden)]
    #[must_use]
    pub fn with_test_writes(self) -> Self {
        Self {
            tests_writes: true,
            ..self
        }
    }

    /// Connects, and records the identity of the appliance in each later
    /// snapshot.
    ///
    /// # Errors
    /// Returns an error if the identity of the device is not clear.
    pub fn connect(api: Api<T>) -> Result<Self, Error> {
        let identity = Some(api.device_identity()?);
        Ok(Self {
            identity,
            ..Self::new(api)
        })
    }

    /// Reads the identity of the device on this connection, so that snapshots
    /// can be compared.
    ///
    /// # Errors
    /// Returns an error if the identity of the device is not clear.
    pub fn identify(self) -> Result<Self, Error> {
        Self::connect(self.api)
    }

    /// Reads the identity again, because it can change after the session
    /// starts.
    ///
    /// # Errors
    /// Returns an error if the response does not identify exactly one local
    /// device.
    pub fn current_identity(&self) -> Result<DeviceIdentity, api::Error> {
        self.api.device_identity()
    }

    /// Reads the running version and build.
    ///
    /// # Errors
    /// Returns a transport or appliance error, or an error if a value is
    /// missing.
    pub fn version(&self) -> Result<Release, api::Error> {
        self.api.version()
    }

    /// Reads the timing counters of each event in an iRule, and does not reset
    /// them.
    ///
    /// # Errors
    /// Returns a transport or role error, or an error if the statistics are not
    /// valid.
    pub fn rule_timing(&self, rule: &str) -> Result<bigip_profiler::RuleTiming, api::Error> {
        self.api.rule_timing(rule)
    }

    /// Reads the connections whose client-side server port is `port`.
    ///
    /// # Errors
    /// Returns a transport or role error, or an error if the rows are not
    /// valid.
    pub fn connections(&self, port: u16) -> Result<bigip_profiler::ConnectionSnapshot, api::Error> {
        self.api.connections(port)
    }

    /// Reads the LTM log for a tmsh date range. Returns `None` if the range has no
    /// messages.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn ltm_log_since(&self, since: &str) -> Result<Option<String>, api::Error> {
        self.api.ltm_log(&format!("?options=range,{since}"))
    }

    /// Reads one object.
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn pull_object(&self, kind: ObjectKind, full_path: &str) -> Result<Value, api::Error> {
        crate::objects::pull_object(&self.api, kind, full_path)
    }

    /// Creates one object.
    ///
    /// The HTTPS [`Client`](crate::transport::Client) sends this request only
    /// with [`Access::ReadWrite`](crate::transport::Access::ReadWrite).
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn create_object(&self, kind: ObjectKind, payload: &Value) -> Result<Value, api::Error> {
        crate::objects::create_object(&self.api, kind, payload)
    }

    /// Replaces one object that exists.
    ///
    /// The HTTPS [`Client`](crate::transport::Client) sends this request only
    /// with [`Access::ReadWrite`](crate::transport::Access::ReadWrite).
    ///
    /// # Errors
    /// Returns a transport or appliance error, or an error if the payload has no
    /// `fullPath` and no `name`.
    pub fn replace_object(&self, kind: ObjectKind, payload: &Value) -> Result<Value, api::Error> {
        crate::objects::replace_object(&self.api, kind, payload)
    }

    /// Returns the identity that the appliance had when this session connected.
    #[must_use]
    pub fn identity(&self) -> Option<&DeviceIdentity> {
        self.identity.as_ref()
    }

    /// Gives the driver the resolver for the secrets in its changes, as
    /// [`Api::with_secrets`] does.
    #[must_use]
    pub fn with_secrets(mut self, resolver: impl SecretResolver + 'static) -> Self {
        self.api = self.api.with_secrets(resolver);
        self
    }

    /// Returns the protocol operations on the same connection.
    #[must_use]
    pub fn api(&self) -> &Api<T> {
        &self.api
    }

    /// Reads the exact source of an iRule. `path` must be a full path.
    ///
    /// # Errors
    /// Returns a REST error, or an error if the response is for a different
    /// object.
    pub fn rule_source(&self, path: &str) -> Result<RuleSource, Error> {
        self.read(RULE, path)
    }

    /// Reads the iRules of a virtual server, in order. `path` must be a full
    /// path.
    ///
    /// # Errors
    /// Returns a REST error, or an error if the response is for a different
    /// object.
    pub fn attachments(&self, path: &str) -> Result<Attachments, Error> {
        self.read(ATTACHMENTS, path)
    }

    /// Reads iRule timing, and makes sure that the same appliance answers
    /// before and after.
    ///
    /// # Errors
    /// Returns an error if the appliance changed or the timing response is not
    /// valid.
    pub fn profile_timing(&self, rule: &str) -> Result<bigip_profiler::TimingSample, Error> {
        validate_path(rule)?;
        let (device, timing) =
            self.on_same_device(rule, || Ok::<_, Error>(self.api.rule_timing(rule)?))?;
        Ok(bigip_profiler::TimingSample { device, timing })
    }

    /// Runs a read, and makes sure that this session's appliance answers before
    /// and after it. An address can move to a different appliance at any time.
    pub(crate) fn on_same_device<R, E: From<Error>>(
        &self,
        subject: &str,
        read: impl FnOnce() -> Result<R, E>,
    ) -> Result<(DeviceIdentity, R), E> {
        self.verify_device(subject)?;
        let result = read()?;
        let device = self.verify_device(subject)?;
        Ok((device.clone(), result))
    }

    /// Makes sure that the appliance is still the one that the session first
    /// connected to.
    ///
    /// # Errors
    /// `WrongDevice` when the identity changed, or the error of the read.
    pub fn verify_device(&self, subject: &str) -> Result<&DeviceIdentity, Error> {
        let wrong_device = || Error::WrongDevice(subject.into());
        let device = self.identity.as_ref().ok_or_else(wrong_device)?;
        if self.api.device_identity()? != *device {
            return Err(wrong_device());
        }
        Ok(device)
    }

    /// Makes sure that the session has this writer, and that the name is a full
    /// path in its partition.
    pub(crate) fn check_target(&self, writer: &str, object: &ObjectId) -> Result<(), Error> {
        if !object.is_qualified() {
            return Err(Error::InvalidPath(object.name.clone()));
        }
        if self
            .identity
            .as_ref()
            .is_none_or(|own| own.member != writer)
        {
            return Err(Error::WrongDevice(object.name.clone()));
        }
        Ok(())
    }

    /// Reads a rule or a virtual server for an estate preview. Other kinds
    /// return `Unknown`.
    ///
    /// The result has no owner and is never restorable, because a separate
    /// inventory must supply those facts.
    ///
    /// # Errors
    /// Returns a REST error, or an error if the device is not the expected
    /// writer.
    pub fn estate_observation(
        &self,
        expected_writer: &str,
        object: &ObjectId,
    ) -> Result<Observation, Error> {
        let resource = match object.kind {
            Kind::Rule => RULE,
            Kind::Virtual => ATTACHMENTS,
            _ => return Ok(Observation::Unknown),
        };
        self.check_target(expected_writer, object)?;
        let (device, snapshot) = self.on_same_device(&object.name, || {
            match self.read::<Value>(resource, &object.name) {
                Err(error) if error.class() == Some(Class::NotFound) => Ok(None),
                result => result.map(Some),
            }
        })?;
        let Some(snapshot) = snapshot else {
            return Ok(Observation::Absent);
        };
        Ok(snapshot
            .generation
            .map_or(Observation::Unknown, |generation| Observation::Present {
                revision: device.revision(generation),
                owner: None,
                value: json!({ (resource.field): snapshot.value }),
                restorable: false,
            }))
    }

    /// Changes the source of an iRule that exists. If the source is already
    /// correct, nothing is written.
    ///
    /// `expected` is the snapshot on which the change depends.
    ///
    /// # Errors
    /// Returns an error if the object changed, the device has no qualified
    /// write precondition, or the transaction fails.
    pub fn ensure_rule_source(
        &self,
        expected: &RuleSource,
        desired: &str,
        wait: &TransactionWait,
    ) -> Result<Outcome, Error> {
        self.ensure(RULE, expected, desired, wait)
    }

    /// Gives a virtual server exactly this ordered list of iRules.
    ///
    /// # Errors
    /// Returns an error if the object changed, the device has no qualified
    /// write precondition, or the transaction fails.
    pub fn ensure_attachments(
        &self,
        expected: &Attachments,
        desired: &[String],
        wait: &TransactionWait,
    ) -> Result<Outcome, Error> {
        for path in desired {
            validate_path(path)?;
        }
        self.ensure(ATTACHMENTS, expected, desired, wait)
    }

    /// Plans a typed edit of the iRule list in a snapshot of a virtual server.
    ///
    /// Over REST, the edit and its inverse each replace the full ordered list.
    ///
    /// # Errors
    /// Returns an error if the snapshot is from a different device, or if an
    /// iRule path in the snapshot or the edit is not valid.
    pub fn plan_attachment_edit(
        &self,
        expected: &Attachments,
        edit: &ListEdit<ObjectPath>,
    ) -> Result<ListTransition<ObjectPath>, Error> {
        if expected.identity != self.identity {
            return Err(Error::WrongDevice(expected.full_path.clone()));
        }
        let entries = match edit {
            ListEdit::ReplaceAll(entries) | ListEdit::Add(entries) | ListEdit::Remove(entries) => {
                entries
            }
        };
        for entry in entries {
            typed_attachment_path(&entry.to_string())?;
        }
        let before = expected
            .value()
            .iter()
            .map(|path| typed_attachment_path(path))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(edit.plan(&before))
    }

    /// Returns the REST behaviour on record for the connected build. This does
    /// not qualify a write for the device or its credentials.
    #[must_use]
    #[doc(hidden)]
    pub fn operation_evidence(&self, key: CapabilityKey<'_>) -> CapabilityEvidence {
        self.identity
            .as_ref()
            .map_or(CapabilityEvidence::Capture, |identity| {
                default_registry().operation_evidence(
                    TargetDialect {
                        release: &identity.version,
                        build: Some(&identity.build),
                        driver: DriverDialect::Rest { api_version: None },
                    },
                    key,
                )
            })
    }

    /// Returns the evidence for the full replacement that a planned edit uses.
    #[must_use]
    #[doc(hidden)]
    pub fn attachment_edit_evidence(
        &self,
        plan: &ListTransition<ObjectPath>,
    ) -> CapabilityEvidence {
        self.operation_evidence(CapabilityKey {
            kind: "ltm_virtual",
            property: Some(ATTACHMENTS.field),
            operation: if plan.after.is_empty() {
                Operation::Clear
            } else {
                Operation::ReplaceAll
            },
        })
    }

    /// Applies a typed edit of the iRule list as a checked replacement.
    ///
    /// # Errors
    /// Returns an error if the plan is not valid, the object changed, the
    /// device has no qualified write precondition, or the transaction fails.
    pub fn edit_attachments(
        &self,
        expected: &Attachments,
        edit: &ListEdit<ObjectPath>,
        wait: &TransactionWait,
    ) -> Result<Outcome, Error> {
        let plan = self.plan_attachment_edit(expected, edit)?;
        let desired: Vec<_> = plan.after.iter().map(ToString::to_string).collect();
        self.ensure_attachments(expected, &desired, wait)
    }

    fn read<V: DeserializeOwned>(
        &self,
        resource: Resource,
        path: &str,
    ) -> Result<Snapshot<V>, Error> {
        validate_path(path)?;
        let identity = self
            .identity
            .clone()
            .ok_or_else(|| Error::WrongDevice(path.into()))?;
        let mut target = object_path(resource.collection, path);
        if resource.list {
            target.push_str("?$select=fullPath,generation,rules");
        }
        let response = self.api.object(ObjectRequest {
            method: Method::GET,
            path: &target,
            payload: None,
            kind: resource.kind,
            full_path: Some(path),
            projected: resource.list,
        })?;
        let warning = response.headers().get("x-f5-api-status").cloned();
        let etag = response
            .headers()
            .get(ETAG)
            .filter(|value| strong_etag(value))
            .cloned();
        let mut object = response.into_body();
        let link_version = object
            .get("selfLink")
            .and_then(Value::as_str)
            .and_then(|link| link.parse::<ureq::http::Uri>().ok())
            .and_then(|uri| {
                uri.query()?.split('&').find_map(|value| {
                    value
                        .strip_prefix("ver=")
                        .filter(|version| !version.is_empty())
                        .map(str::to_owned)
                })
            });
        let generation = object.get("generation").and_then(Value::as_u64);
        let value = object
            .as_object_mut()
            .and_then(|object| object.remove(resource.field))
            .or_else(|| resource.list.then(|| json!([])))
            .ok_or_else(|| {
                api::Error::response(format!("{path} did not return {}", resource.field))
            })?;
        let value = serde_json::from_value(value).map_err(api::Error::response)?;
        Ok(Snapshot {
            full_path: path.to_owned(),
            generation,
            value,
            etag,
            warning,
            identity: Some(identity),
            link_version,
        })
    }

    fn ensure<V, D>(
        &self,
        resource: Resource,
        expected: &Snapshot<V>,
        desired: &D,
        wait: &TransactionWait,
    ) -> Result<Outcome, Error>
    where
        V: DeserializeOwned + PartialEq<D> + PartialEq,
        D: Serialize + ?Sized,
    {
        let name = &expected.full_path;
        if expected.identity != self.identity {
            return Err(Error::WrongDevice(name.clone()));
        }
        let current: Snapshot<V> = self.read(resource, name)?;
        if current.value == *desired {
            return Ok(Outcome::Unchanged);
        }
        if !current.same_version(expected) {
            return Err(Error::Conflict(name.clone()));
        }
        let Some(etag) = current
            .etag
            .as_ref()
            .filter(|_| self.has_write_capability(resource.kind, "transactional-patch"))
        else {
            return Err(Error::Unprotected(name.clone()));
        };
        let path = object_path(resource.collection, name);
        let desired_payload = serde_json::to_value(desired)
            .map_err(|error| api::Error::from(crate::transport::Error::request(error)))?;
        let payload = json!({(resource.field): desired_payload});
        if !wait.cancellation.wait(Duration::ZERO) {
            return Err(Error::Cancelled);
        }
        let id = self.api.begin()?;
        let mut headers = HeaderMap::new();
        headers.insert(IF_MATCH, etag.clone());
        let queued = self
            .api
            .enqueue(id, Method::PATCH, &path, &payload, headers)
            .map_err(Error::from)
            .and_then(|_| {
                if !self.read::<V>(resource, name)?.same_version(&current) {
                    return Err(Error::Conflict(name.clone()));
                }
                if !wait.cancellation.wait(Duration::ZERO) {
                    return Err(Error::Cancelled);
                }
                Ok(())
            });
        if let Err(cause) = queued {
            return Err(Error::Unsubmitted {
                id,
                cause: Box::new(cause),
                discard: self.close(id),
            });
        }

        self.finish_commit::<V, D>(resource, name, desired, id, wait)
    }

    /// Removes a transaction that will not commit, and returns the reason if the
    /// appliance still has it.
    fn close(&self, id: TransactionId) -> Option<Box<api::Error>> {
        self.api.discard(id).err().map(Box::new)
    }

    fn finish_commit<V, D>(
        &self,
        resource: Resource,
        name: &str,
        desired: &D,
        id: TransactionId,
        wait: &TransactionWait,
    ) -> Result<Outcome, Error>
    where
        V: DeserializeOwned + PartialEq<D>,
        D: ?Sized,
    {
        let status = self.wait_for_commit(id, wait);
        let status = match status {
            Ok(transaction)
                if matches!(
                    transaction.state,
                    TransactionState::Failed | TransactionState::RolledBack
                ) =>
            {
                return Err(Error::Rejected {
                    id,
                    refusal: Refusal::Transaction(transaction.failure_reason),
                    discard: None,
                });
            }
            Err(WaitError::Api(error)) if error.delivery() == Delivery::NotSent => {
                return Err(Error::Unsubmitted {
                    id,
                    cause: Box::new(error.into()),
                    discard: self.close(id),
                });
            }
            Err(WaitError::Api(error))
                if error.class() == Some(Class::Rejected) || is_authorization_refusal(&error) =>
            {
                return Err(Error::Rejected {
                    id,
                    discard: is_authorization_refusal(&error)
                        .then(|| self.close(id))
                        .flatten(),
                    refusal: error.into(),
                });
            }
            other => other,
        };
        let readback = self.read::<V>(resource, name);
        if readback
            .as_ref()
            .is_ok_and(|object| object.value == *desired)
        {
            return Ok(
                if status
                    .as_ref()
                    .is_ok_and(|transaction| transaction.state == TransactionState::Completed)
                {
                    Outcome::Applied(id)
                } else {
                    Outcome::Reconciled(id)
                },
            );
        }
        if readback.is_ok()
            && status
                .as_ref()
                .is_ok_and(|transaction| transaction.state == TransactionState::Completed)
        {
            return Ok(Outcome::Superseded(id));
        }
        let detail = match readback {
            Ok(_) => "desired value was not observed after submission".to_owned(),
            Err(error) => Report::new(&error).to_string(),
        };
        let reason = match status {
            Ok(_) => detail,
            Err(error) => format!("{}; {detail}", Report::new(&error)),
        };
        Err(Error::Uncertain { id, reason })
    }

    pub(crate) fn has_write_capability(&self, kind: &str, operation: &str) -> bool {
        let Some(identity) = &self.identity else {
            return false;
        };
        if self.tests_writes {
            return true;
        }
        // The approved writes are the capability records of the catalogue.
        // A record without a member qualifies each device of its build.
        bigip_adaptor::catalogue()
            .capabilities()
            .iter()
            .any(|entry| {
                entry
                    .member
                    .as_deref()
                    .is_none_or(|member| member == identity.member)
                    && *entry.version == *identity.version
                    && entry.build.as_deref() == Some(identity.build.as_str())
                    && *entry.kind == *kind
                    && *entry.operation == *operation
            })
    }

    fn wait_for_commit(
        &self,
        id: TransactionId,
        wait: &TransactionWait,
    ) -> Result<Transaction, WaitError> {
        let started = Instant::now();
        let mut transaction = match self.api.commit(id) {
            Err(error) if error.delivery() == Delivery::MaybeDelivered => {
                self.api.transaction_state(id)?
            }
            result => result?,
        };
        loop {
            if matches!(
                transaction.state,
                TransactionState::Completed
                    | TransactionState::Failed
                    | TransactionState::RolledBack
            ) {
                return Ok(transaction);
            }
            let remaining = wait.timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Err(WaitError::Deadline(wait.timeout));
            }
            if !wait.cancellation.wait(remaining.min(wait.poll_interval)) {
                return Err(WaitError::Cancelled);
            }
            if started.elapsed() >= wait.timeout {
                return Err(WaitError::Deadline(wait.timeout));
            }
            transaction = self.api.transaction_state(id)?;
        }
    }
}

fn typed_attachment_path(path: &str) -> Result<ObjectPath, Error> {
    validate_path(path)?;
    ObjectPath::parse_qualified(path).map_err(|_| Error::InvalidPath(path.into()))
}

/// Makes sure that an object path contains its partition, for example
/// `/Common/checkout`.
///
/// # Errors
/// Returns an error for a relative path, an empty segment or an encoded path.
pub fn validate_path(path: &str) -> Result<(), Error> {
    let qualified = path.strip_prefix('/').is_some_and(|path| {
        path.contains('/')
            && path
                .split('/')
                .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
    });
    if !qualified || path.contains('~') {
        return Err(Error::InvalidPath(path.into()));
    }
    Ok(())
}

fn strong_etag(value: &HeaderValue) -> bool {
    let value = value.as_bytes();
    value.len() >= 2
        && value.first() == Some(&b'"')
        && value.last() == Some(&b'"')
        && value[1..value.len() - 1]
            .iter()
            .all(|byte| *byte == 0x21 || (0x23..=0x7e).contains(byte) || *byte >= 0x80)
}
