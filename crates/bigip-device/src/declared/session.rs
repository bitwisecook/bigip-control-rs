// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::BTreeSet, fmt};

use bigip_driver_declared::is_named;
use bigip_model::{Report, secret};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ureq::http::{Method, header::HeaderMap};

use super::{
    Action, ApplicationPath, Comparison, Declaration, Member, ObservedApplication,
    ObservedResource, Plan, Resource,
};
use crate::{
    api::{self, Api, ApplianceError, Class, DeviceIdentity, object_path},
    appliance::{self, Appliance, is_authorization_refusal},
    transport::{Delivery, Transport},
};

pub(super) const APPLICATIONS: &str = "/mgmt/shared/declarative/app-service";
pub(super) const PARTITIONS: &str = "/mgmt/tm/auth/partition";
pub(crate) const KIND: &str = bigip_adaptor::declared::KIND;

/// The operation of the capability record of an action.
fn operation(action: Action) -> &'static str {
    match action {
        Action::Create => "create",
        Action::Delete => "delete",
        Action::Replace | Action::Unchanged => "set-field",
    }
}

/// The applications of one device.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Applications {
    pub device: DeviceIdentity,
    /// The full paths, for example `/Common/shop`.
    pub applications: Vec<String>,
}

/// One application, or its absence, and the device that reported it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ApplicationRead {
    pub device: DeviceIdentity,
    pub application: Option<ObservedApplication>,
}

/// Why a plan cannot run now.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Blocker {
    /// No test has proved a write of this driver on this device and build.
    Unqualified,
    /// The plan creates an application that exists.
    Exists,
    /// The plan changes or deletes an application that does not exist.
    Absent,
    /// The device would make the partition, and keep it after a deletion.
    MissingPartition { partition: String },
    /// The application does not have a resource of the previous declaration.
    MissingResource { resource: Member },
    /// The resource uses a secret, and this driver cannot get its value.
    Secret { resource: Member },
    /// The caller did not confirm that it is the only writer of the application.
    OtherWriters,
}

impl fmt::Display for Blocker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unqualified => {
                formatter.write_str("no declarative write is qualified for this device and build")
            }
            Self::Exists => formatter.write_str("the application exists"),
            Self::Absent => formatter.write_str("the application does not exist"),
            Self::MissingPartition { partition } => {
                write!(formatter, "the partition {partition} does not exist")
            }
            Self::MissingResource { resource } => {
                write!(formatter, "the application does not have {resource}")
            }
            Self::Secret { resource } => {
                write!(formatter, "the driver cannot get the secret of {resource}")
            }
            Self::OtherWriters => formatter.write_str(
                "the caller did not confirm that it is the only writer of the application",
            ),
        }
    }
}

/// A plan and the state of the device before it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Check {
    pub device: DeviceIdentity,
    pub blockers: Vec<Blocker>,
    /// The previous declaration and the current application. It is empty if the
    /// plan has no previous declaration or the application does not exist.
    pub comparison: Option<Comparison>,
    #[serde(skip)]
    observed: Option<ObservedApplication>,
}

impl Check {
    /// Returns true if nothing prevents the plan.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.blockers.is_empty()
    }
}

/// A plan that the device accepted, or that needed no request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Applied {
    pub device: DeviceIdentity,
    pub application: ApplicationPath,
    pub action: Action,
    /// The desired declaration and the application after the request. It is
    /// empty after a deletion.
    ///
    /// The device accepts a property that it does not know, so look at
    /// [`Comparison::unconfirmed`] before you depend on a value.
    pub comparison: Option<Comparison>,
}

/// A plan that did not run, or with a result that is not known.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ApplyError {
    /// The driver sent no change.
    #[error(transparent)]
    Appliance(#[from] appliance::Error),
    /// The driver sent no change.
    #[error("{application} was not changed: {}", join(blockers))]
    Blocked {
        application: ApplicationPath,
        blockers: Vec<Blocker>,
    },
    /// The device refused the change, and the application is as it was before.
    #[error(
        "the device refused the change to {application}{}",
        markup_note(markup)
    )]
    Refused {
        application: ApplicationPath,
        /// The resources that contain `<`, `>` or `&`. BIG-IP 21.1.0.1 refuses
        /// these characters in a declaration, and its message does not say so.
        markup: Vec<Member>,
        #[source]
        cause: Box<api::Error>,
    },
    /// Read the application and its objects before you send another change.
    #[error("the result of the change to {application} is not known: {reason}")]
    Uncertain {
        application: ApplicationPath,
        reason: String,
        /// The application after the request, if the driver could read it and
        /// it exists.
        observed: Option<Box<ObservedApplication>>,
    },
}

impl ApplyError {
    /// Returns how far the change came.
    #[must_use]
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::Appliance(_) | Self::Blocked { .. } => Delivery::NotSent,
            Self::Refused { .. } => Delivery::Answered,
            Self::Uncertain { .. } => Delivery::MaybeDelivered,
        }
    }
}

fn markup_note(markup: &[Member]) -> String {
    if markup.is_empty() {
        return String::new();
    }
    let names: Vec<_> = markup.iter().map(ToString::to_string).collect();
    format!(
        " (a possible cause is <, > or & in {}: some versions refuse these characters in a declaration)",
        names.join(", ")
    )
}

fn has_markup(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains(['<', '>', '&']),
        serde_json::Value::Array(items) => items.iter().any(has_markup),
        serde_json::Value::Object(fields) => fields.values().any(has_markup),
        _ => false,
    }
}

fn join(blockers: &[Blocker]) -> String {
    let texts: Vec<_> = blockers.iter().map(ToString::to_string).collect();
    texts.join("; ")
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    partition: String,
}

impl Entry {
    fn path(self) -> String {
        if self.name.starts_with('/') {
            return self.name;
        }
        format!("/{}/{}", self.partition, self.name)
    }
}

/// Requests of the Declarative API. They do not plan, check or read back.
impl<T: Transport> Api<T> {
    /// Reads the full path of each application.
    ///
    /// # Errors
    /// Returns a transport or appliance error, for example if the device does
    /// not have the Declarative API.
    pub fn declared_applications(&self) -> Result<Vec<String>, api::Error> {
        let response = self.json(Method::GET, APPLICATIONS, None, HeaderMap::new(), |value| {
            Vec::<Entry>::deserialize(value).is_ok()
        })?;
        let entries = Vec::<Entry>::deserialize(response.body()).map_err(api::Error::response)?;
        Ok(entries.into_iter().map(Entry::path).collect())
    }

    /// Reads one application. Returns `None` only if the device says that the
    /// application does not exist and the list does not contain it.
    ///
    /// # Errors
    /// Returns a transport or appliance error, or an error if the two responses
    /// do not agree.
    pub fn declared_application(
        &self,
        application: &ApplicationPath,
    ) -> Result<Option<ObservedApplication>, api::Error> {
        let path = object_path(APPLICATIONS, &application.to_string());
        let read = self.json(Method::GET, &path, None, HeaderMap::new(), |value| {
            ObservedApplication::from_response(application, value).is_some()
        });
        match read {
            Ok(response) => ObservedApplication::from_response(application, response.body())
                .map(Some)
                .ok_or_else(|| {
                    api::Error::response(format!("{application} has an unexpected form"))
                }),
            Err(error) if error.class() == Some(Class::NotFound) => {
                if self
                    .declared_applications()?
                    .contains(&application.to_string())
                {
                    return Err(api::Error::response(format!(
                        "the device lists {application} but does not find it"
                    )));
                }
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Creates an application. The response repeats the request, so it does not
    /// prove the state of an object. The driver replaces each secret token with its
    /// value, from the resolver of
    /// [`Api::with_secrets`](crate::api::Api::with_secrets).
    ///
    /// The HTTPS [`Client`](crate::transport::Client) sends this request only
    /// with [`Access::ReadWrite`](crate::transport::Access::ReadWrite).
    ///
    /// # Errors
    /// Returns a transport or appliance error. A `404` can mean that a resource
    /// refers to an object that does not exist.
    pub fn create_declared(&self, declaration: &Declaration) -> Result<(), api::Error> {
        self.declare(Method::POST, APPLICATIONS, declaration)
    }

    /// Replaces an application. The device removes a resource that is not in
    /// the declaration, unless another object uses it. The driver replaces each
    /// secret token with its value, from the resolver of
    /// [`Api::with_secrets`](crate::api::Api::with_secrets).
    ///
    /// The HTTPS [`Client`](crate::transport::Client) sends this request only
    /// with [`Access::ReadWrite`](crate::transport::Access::ReadWrite).
    ///
    /// # Errors
    /// Returns a transport or appliance error. A `404` can mean that a resource
    /// refers to an object that does not exist.
    pub fn replace_declared(&self, declaration: &Declaration) -> Result<(), api::Error> {
        let path = object_path(APPLICATIONS, &declaration.application().to_string());
        self.declare(Method::PUT, &path, declaration)
    }

    fn declare(
        &self,
        method: Method,
        path: &str,
        declaration: &Declaration,
    ) -> Result<(), api::Error> {
        let application = declaration.application();
        self.json(
            method,
            path,
            Some(&json!(declaration)),
            HeaderMap::new(),
            |value| {
                Entry::deserialize(value)
                    .is_ok_and(|entry| is_named(application, &entry.name, &entry.partition))
            },
        )?;
        Ok(())
    }

    /// Deletes an application and its objects.
    ///
    /// The HTTPS [`Client`](crate::transport::Client) sends this request only
    /// with [`Access::ReadWrite`](crate::transport::Access::ReadWrite).
    ///
    /// # Errors
    /// Returns a transport or appliance error, also if the application does not
    /// exist.
    pub fn delete_declared(&self, application: &ApplicationPath) -> Result<(), api::Error> {
        let path = object_path(APPLICATIONS, &application.to_string());
        let response = self.request(
            Method::DELETE,
            &path,
            None,
            "application/json",
            HeaderMap::new(),
        )?;
        if response.status().is_success() && response.body().is_empty() {
            return Ok(());
        }
        let detail = serde_json::from_slice::<Value>(response.body()).ok();
        Err(Box::new(ApplianceError::from_response(
            Method::DELETE,
            &path,
            &response,
            detail.as_ref(),
        ))
        .into())
    }

    /// Reads an application and each of these members.
    ///
    /// The Declarative API omits some kinds, for example DNS objects. For some
    /// other kinds it creates the object, but then cannot read the application.
    /// Thus this reads each member that has no report by its own path.
    fn declared_members<'a>(
        &self,
        application: &ApplicationPath,
        members: impl IntoIterator<Item = &'a Member>,
    ) -> Result<Option<ObservedApplication>, api::Error> {
        let mut members = members.into_iter().peekable();
        let mut observed = match self.declared_application(application) {
            Ok(Some(observed)) => observed,
            Ok(None) => return Ok(None),
            Err(error) => {
                let listed = error.delivery() == Delivery::Answered
                    && !is_authorization_refusal(&error)
                    && members.peek().is_some()
                    && self
                        .declared_applications()?
                        .contains(&application.to_string());
                if !listed {
                    return Err(error);
                }
                ObservedApplication {
                    application: application.clone(),
                    resources: Vec::new(),
                    settings: serde_json::Map::new(),
                    incomplete: true,
                }
            }
        };
        for member in members {
            if observed.position(member).is_none()
                && let Some(resource) = self.owned_object(
                    application,
                    member,
                    format!("{application}/{}", member.name),
                )?
            {
                observed.resources.push(resource);
            }
        }
        Ok(Some(observed))
    }

    /// Compares a declaration with an application that the device reported.
    ///
    /// The Declarative API omits a property that has its default. Thus this
    /// reads each object with a doubt by its own path, which has all properties.
    fn confirm(
        &self,
        observed: &ObservedApplication,
        declared: &Declaration,
    ) -> Result<Comparison, api::Error> {
        let comparison = observed.compare(declared);
        let doubts: BTreeSet<_> = comparison
            .unconfirmed
            .iter()
            .map(|unconfirmed| &unconfirmed.resource)
            .collect();
        if doubts.is_empty() {
            return Ok(comparison);
        }
        let mut complete = observed.clone();
        for member in doubts {
            let Some(index) = observed.position(member) else {
                continue;
            };
            let path = observed.resources[index].path.clone();
            if let Some(resource) = self.owned_object(&observed.application, member, path)? {
                complete.resources[index] = resource;
            }
        }
        Ok(complete.compare(declared))
    }

    fn owned_object(
        &self,
        application: &ApplicationPath,
        member: &Member,
        full_path: String,
    ) -> Result<Option<ObservedResource>, api::Error> {
        let collection = member
            .kind
            .replacen("tm:", "/mgmt/tm/", 1)
            .replace(':', "/");
        let path = format!(
            "{}?expandSubcollections=true",
            object_path(&collection, &full_path)
        );
        let read = self.json(Method::GET, &path, None, HeaderMap::new(), |value| {
            value["fullPath"] == full_path
        });
        let found = match read {
            Ok(response) => Some(response.body().clone()),
            // The device lists some objects that it does not find by their path.
            Err(error) if error.delivery() == Delivery::Answered => {
                let path = format!(
                    "{collection}?$filter=partition%20eq%20{}&expandSubcollections=true",
                    crate::api::encode_object_name(application.partition())
                );
                let list = self.json(Method::GET, &path, None, HeaderMap::new(), |value| {
                    value.is_object()
                });
                match list {
                    Ok(response) => response.body()["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|item| item["fullPath"] == full_path)
                        .cloned(),
                    // A refusal does not prove that the object exists, so it stays missing.
                    Err(error) if error.delivery() == Delivery::Answered => None,
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        };
        Ok(found.map(|value| ObservedResource {
            kind: member.kind.clone(),
            path: full_path,
            properties: value.as_object().cloned().unwrap_or_default(),
        }))
    }

    fn has_partition(&self, name: &str) -> Result<bool, api::Error> {
        let partitions =
            self.collection(PARTITIONS, "tm:auth:partition:partitioncollectionstate")?;
        Ok(partitions.items.iter().any(|item| item["name"] == name))
    }
}

/// The Declarative API of the connected device.
impl<T: Transport> Appliance<T> {
    /// Reads the full path of each application on this device.
    ///
    /// # Errors
    /// Returns an error if the device changed or the read fails.
    pub fn declared_applications(&self) -> Result<Applications, appliance::Error> {
        let (device, applications) = self.on_same_device(APPLICATIONS, || {
            Ok::<_, appliance::Error>(self.api().declared_applications()?)
        })?;
        Ok(Applications {
            device,
            applications,
        })
    }

    /// Reads one application as it is now. The Declarative API does not report
    /// some kinds, for example DNS objects, and cannot read an application that has
    /// certain other kinds. A check has the declaration, so it reads those objects
    /// by their own paths.
    ///
    /// # Errors
    /// Returns an error if the device changed or the read fails.
    pub fn declared_application(
        &self,
        application: &ApplicationPath,
    ) -> Result<ApplicationRead, appliance::Error> {
        let (device, application) = self.on_same_device(&application.to_string(), || {
            Ok::<_, appliance::Error>(self.api().declared_application(application)?)
        })?;
        Ok(ApplicationRead {
            device,
            application,
        })
    }

    /// Compares a plan with the device, and finds what prevents it. It sends no
    /// change.
    ///
    /// The device gives no revision for an application. Thus the check finds a
    /// resource that went away, and its comparison shows a value that another
    /// writer changed. It cannot find a change that comes after it.
    ///
    /// # Errors
    /// Returns an error if the device changed or a read fails.
    pub fn check_declared(&self, plan: &Plan) -> Result<Check, appliance::Error> {
        let application = plan.application();
        let creates = plan.action() == Action::Create;
        let (device, (observed, comparison, has_partition)) =
            self.on_same_device(&application.to_string(), || {
                let api = self.api();
                let previous = plan.previous().map_or(&[][..], Declaration::resources);
                let members: Vec<_> = previous.iter().map(Resource::member).collect();
                let observed = api.declared_members(application, &members)?;
                let comparison = plan
                    .previous()
                    .zip(observed.as_ref())
                    .map(|(previous, observed)| api.confirm(observed, previous))
                    .transpose()?;
                let has_partition = !creates || api.has_partition(application.partition())?;
                Ok::<_, appliance::Error>((observed, comparison, has_partition))
            })?;
        let mut blockers = Vec::new();
        if plan.action() != Action::Unchanged
            && !self.has_write_capability(KIND, operation(plan.action()))
        {
            blockers.push(Blocker::Unqualified);
        }
        if creates && observed.is_some() {
            blockers.push(Blocker::Exists);
        }
        if !creates && observed.is_none() {
            blockers.push(Blocker::Absent);
        }
        if !has_partition {
            blockers.push(Blocker::MissingPartition {
                partition: application.partition().into(),
            });
        }
        for resource in comparison.iter().flat_map(|found| &found.missing) {
            blockers.push(Blocker::MissingResource {
                resource: resource.clone(),
            });
        }
        let desired = plan
            .desired()
            .filter(|_| plan.action() != Action::Unchanged);
        for resource in desired.into_iter().flat_map(Declaration::resources) {
            let tokens = secret::tokens(&json!(resource)).unwrap_or_default();
            if tokens
                .iter()
                .any(|(_, token)| self.api().check_secret(token).is_err())
            {
                blockers.push(Blocker::Secret {
                    resource: resource.member(),
                });
            }
        }
        Ok(Check {
            device,
            blockers,
            comparison,
            observed,
        })
    }

    /// Checks a plan, sends it one time, and reads the application again.
    ///
    /// A plan that is `Unchanged` sends no request. The driver does not try
    /// again and does not save the configuration of the device.
    ///
    /// The device gives no revision for an application, so the driver cannot find
    /// a change that another writer makes after the check. Set `only_writer` to
    /// true only if nothing else changes the application or its objects until
    /// this function returns. If it is false, a plan that needs a request is
    /// blocked.
    ///
    /// A write is possible on version 21.1.0.4, build 0.0.3. No other build is
    /// qualified.
    ///
    /// # Errors
    /// Returns [`ApplyError::Blocked`] before a request if the check fails, if
    /// `only_writer` is false, or if no test has proved a write on this build.
    /// Returns [`ApplyError::Refused`] only if the application is the
    /// same as before, and [`ApplyError::Uncertain`] in all other cases.
    #[deprecated(
        since = "0.2.0",
        note = "add, set or delete the field `declaration` of the `sys/app-service` in `device.transaction()`"
    )]
    pub fn apply_declared(&self, plan: &Plan, only_writer: bool) -> Result<Applied, ApplyError> {
        let application = plan.application();
        let mut before = self.check_declared(plan)?;
        if !only_writer && plan.action() != Action::Unchanged {
            before.blockers.push(Blocker::OtherWriters);
        }
        if !before.is_ready() {
            return Err(ApplyError::Blocked {
                application: application.clone(),
                blockers: before.blockers,
            });
        }
        let applied = |device, comparison| Applied {
            device,
            application: application.clone(),
            action: plan.action(),
            comparison,
        };
        let sent = match (plan.action(), plan.desired()) {
            (Action::Create, Some(desired)) => self.api().create_declared(desired),
            (Action::Replace, Some(desired)) => self.api().replace_declared(desired),
            (Action::Delete, _) => self.api().delete_declared(application),
            _ => return Ok(applied(before.device, before.comparison)),
        };
        let refused = |cause: api::Error| ApplyError::Refused {
            application: application.clone(),
            markup: plan
                .desired()
                .into_iter()
                .flat_map(Declaration::resources)
                .filter(|_| !is_authorization_refusal(&cause))
                .filter(|resource| has_markup(&json!(resource)))
                .map(Resource::member)
                .collect(),
            cause: Box::new(cause),
        };
        let uncertain = |reason, observed: Option<ObservedApplication>| ApplyError::Uncertain {
            application: application.clone(),
            reason,
            observed: observed.map(Box::new),
        };
        let cause = match sent {
            Err(error) if error.delivery() == Delivery::NotSent => {
                return Err(appliance::Error::from(error).into());
            }
            Err(error) if is_authorization_refusal(&error) => return Err(refused(error)),
            sent => sent.err(),
        };
        let (after, comparison) = match (self.after_change(plan, cause.is_none()), &cause) {
            (Ok(after), _) => after,
            (Err(error), None) => {
                return Err(uncertain(Report::new(&error).to_string(), None));
            }
            (Err(error), Some(cause)) => {
                let reason = format!("{}; {}", Report::new(cause), Report::new(&error));
                return Err(uncertain(reason, None));
            }
        };
        match (cause, plan.desired(), after.application) {
            (None, Some(_), Some(observed)) => {
                let mut comparison = comparison.unwrap_or_default();
                comparison.unconfirmed.extend(observed.kept(plan));
                Ok(applied(after.device, Some(comparison)))
            }
            (None, None, None) => Ok(applied(after.device, None)),
            (None, _, observed) => {
                let state = if observed.is_some() {
                    "exists after the deletion"
                } else {
                    "does not exist after the change"
                };
                Err(uncertain(
                    format!("the device accepted the request, but the application {state}"),
                    observed,
                ))
            }
            (Some(cause), _, observed) => {
                let same = match (&before.observed, &observed) {
                    (None, None) => true,
                    (Some(before), Some(after)) => before.same_configuration(after),
                    _ => false,
                };
                if same && cause.delivery() == Delivery::Answered && is_final(&cause) {
                    return Err(refused(cause));
                }
                Err(uncertain(Report::new(&cause).to_string(), observed))
            }
        }
    }
}

impl<T: Transport> Appliance<T> {
    /// Reads the application again, and compares it if the device accepted the
    /// change.
    fn after_change(
        &self,
        plan: &Plan,
        accepted: bool,
    ) -> Result<(ApplicationRead, Option<Comparison>), appliance::Error> {
        let application = plan.application();
        let (device, (application, comparison)) =
            self.on_same_device(&application.to_string(), || {
                let api = self.api();
                let members = plan.changes().iter().map(|change| &change.resource);
                let observed = api.declared_members(application, members)?;
                let comparison = plan
                    .desired()
                    .filter(|_| accepted)
                    .zip(observed.as_ref())
                    .map(|(desired, observed)| api.confirm(observed, desired))
                    .transpose()?;
                Ok::<_, appliance::Error>((observed, comparison))
            })?;
        let read = ApplicationRead {
            device,
            application,
        };
        Ok((read, comparison))
    }
}

/// Returns true if the service itself reported a failure. A success with an
/// unexpected body is different, and after a gateway error the change can
/// still complete.
fn is_final(error: &api::Error) -> bool {
    match error {
        api::Error::Appliance(error) => {
            !error.status.is_success() && !matches!(error.status.as_u16(), 502 | 504)
        }
        _ => false,
    }
}
