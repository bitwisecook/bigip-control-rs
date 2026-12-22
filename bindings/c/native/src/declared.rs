// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{error, ffi::c_char};

use bigip_control::{
    Class, Delivery, DeviceIdentity, Problem,
    application::declared::{
        Action, ApplicationPath, ApplicationRead, Applications, Applied, ApplyError, Blocker,
        Change, Check, Comparison, Declaration, DeclarationError, Doubt, Fault, Member,
        ObservedApplication, Plan, PlanError, Rehearsal, Resource, ResourceAction, Unconfirmed,
    },
};
use bigip_control_protocol::driver::declared::DeclaredInventory;
use serde_json::Value;

use bigip_control_protocol::adaptor::session::Session as Reader;

use crate::{
    control::{
        CallHandle, DriverHandle, ErrorOut, ProvidersHandle,
        raw::{On, argument},
    },
    ffi::{Bytes, Out, OwnedText, Result, array, reply, string, write_view},
    profile::{ReadDevice, ReadStatus, read_reply},
    session::Session,
};

#[repr(C)]
struct ResourceInput {
    kind: *const c_char,
    properties: *const c_char,
    settings: *const c_char,
}

#[repr(C)]
pub struct DeclarationInput {
    application: *const c_char,
    resources: *const ResourceInput,
    resource_count: usize,
    settings: *const c_char,
}

impl DeclarationInput {
    /// # Safety
    /// The array of resources must be readable for its count, and each non-null
    /// string must be a readable C string.
    unsafe fn declaration(&self) -> Result<Declaration> {
        // SAFETY: each string is null or a readable C string.
        let text = |field| unsafe { string(field) };
        // SAFETY: the array has `resource_count` values.
        let resources = unsafe {
            array(
                self.resources,
                self.resource_count,
                "invalid resource array",
            )
        }?
        .iter()
        .map(|input| {
            let properties = serde_json::from_str(text(input.properties)?)?;
            let resource = Resource::new(text(input.kind)?, properties)?;
            if input.settings.is_null() {
                return Ok(resource);
            }
            Ok(resource.with_settings(serde_json::from_str(text(input.settings)?)?)?)
        })
        .collect::<Result<_>>()?;
        let declaration = Declaration::new(text(self.application)?.parse()?, resources)?;
        if self.settings.is_null() {
            return Ok(declaration);
        }
        Ok(declaration.with_settings(serde_json::from_str(text(self.settings)?)?)?)
    }
}

pub struct DeclaredPlan {
    plan: Plan,
    application: String,
}

impl From<Plan> for DeclaredPlan {
    fn from(plan: Plan) -> Self {
        Self {
            application: plan.application().to_string(),
            plan,
        }
    }
}

const fn action(action: Action) -> u32 {
    match action {
        Action::Create => 1,
        Action::Replace => 2,
        Action::Delete => 3,
        Action::Unchanged => 4,
    }
}

#[repr(C)]
pub struct PlanInfo {
    application: Bytes,
    action: u32,
    change_count: usize,
}

#[derive(Default)]
#[repr(C)]
pub struct MemberView {
    kind: Bytes,
    name: Bytes,
}

impl From<&Member> for MemberView {
    fn from(member: &Member) -> Self {
        Self {
            kind: member.kind.as_bytes().into(),
            name: member.name.as_bytes().into(),
        }
    }
}

#[repr(C)]
pub struct ChangeView {
    resource: MemberView,
    action: u32,
    property_count: usize,
}

impl From<&Change> for ChangeView {
    fn from(change: &Change) -> Self {
        Self {
            resource: (&change.resource).into(),
            action: match change.action {
                ResourceAction::Add => 1,
                ResourceAction::Update => 2,
                ResourceAction::Remove => 3,
                ResourceAction::Keep => 4,
            },
            property_count: change.properties.len(),
        }
    }
}

/// # Safety
/// The array of resources in each declaration must be readable for its count,
/// and each non-null string must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_declared_plan_new(
    previous: Option<&DeclarationInput>,
    desired: Option<&DeclarationInput>,
    error: Out<'_, OwnedText>,
    failure: FailureOut<'_>,
) -> Option<Box<DeclaredPlan>> {
    declared_reply(error, failure, "declared plan failed", || {
        let declaration = |input: Option<&DeclarationInput>| {
            // SAFETY: the caller has the same obligation.
            input
                .map(|input| unsafe { input.declaration() })
                .transpose()
        };
        Ok(Plan::new(declaration(previous)?, declaration(desired)?)?.into())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_plan_inverse(
    plan: Option<&DeclaredPlan>,
) -> Option<Box<DeclaredPlan>> {
    let inverse = plan?.plan.inverse().ok()?;
    Some(Box::new(inverse.into()))
}

/// Releases a plan. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_plan_free(_: Option<Box<DeclaredPlan>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_plan_info(
    plan: Option<&DeclaredPlan>,
    output: Out<'_, PlanInfo>,
) -> bool {
    write_view(
        output,
        plan.map(|plan| PlanInfo {
            application: plan.application.as_bytes().into(),
            action: action(plan.plan.action()),
            change_count: plan.plan.changes().len(),
        }),
    )
}

fn change(plan: Option<&DeclaredPlan>, index: usize) -> Option<&Change> {
    plan.and_then(|plan| plan.plan.changes().get(index))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_plan_change(
    plan: Option<&DeclaredPlan>,
    index: usize,
    output: Out<'_, ChangeView>,
) -> bool {
    write_view(output, change(plan, index).map(ChangeView::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_plan_property(
    plan: Option<&DeclaredPlan>,
    change_index: usize,
    property_index: usize,
    output: Out<'_, Bytes>,
) -> bool {
    let property = change(plan, change_index).and_then(|row| row.properties.get(property_index));
    write_view(output, property.map(|name| name.as_bytes().into()))
}

#[repr(C)]
pub struct ListInfo {
    device: ReadDevice,
    count: usize,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_session_declared_applications(
    session: Option<&Session>,
    status: Out<'_, ReadStatus>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Applications>> {
    let task = "declared application list failed";
    read_reply(session, status, error, task, |reader| {
        Ok(DeclaredInventory::new(reader)?.applications()?)
    })
}

/// Reads the path of each declared application through a REST driver.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_declared_applications(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<Applications>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        Ok(|session: &Reader| Ok(DeclaredInventory::new(session)?.applications()?))
    })
}

/// Releases a list. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_list_free(_: Option<Box<Applications>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_list_info(
    list: Option<&Applications>,
    output: Out<'_, ListInfo>,
) -> bool {
    write_view(
        output,
        list.map(|list| ListInfo {
            device: (&list.device).into(),
            count: list.applications.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_list_path(
    list: Option<&Applications>,
    index: usize,
    output: Out<'_, Bytes>,
) -> bool {
    let path = list.and_then(|list| list.applications.get(index));
    write_view(output, path.map(|path| path.as_bytes().into()))
}

/// A read with the text that C borrows from it.
pub struct DeclaredRead {
    read: ApplicationRead,
    application: String,
    settings: String,
    properties: Vec<String>,
}

impl DeclaredRead {
    fn new(read: ApplicationRead, path: &ApplicationPath) -> serde_json::Result<Self> {
        let (settings, properties) = match &read.application {
            None => (String::new(), Vec::new()),
            Some(found) => (
                serde_json::to_string(&found.settings)?,
                found
                    .resources
                    .iter()
                    .map(|resource| serde_json::to_string(&resource.properties))
                    .collect::<serde_json::Result<_>>()?,
            ),
        };
        Ok(Self {
            read,
            application: path.to_string(),
            settings,
            properties,
        })
    }

    /// A saved response and an error do not name the device.
    fn without_device(application: ObservedApplication) -> serde_json::Result<Self> {
        let path = application.application.clone();
        let device = DeviceIdentity {
            member: String::new(),
            version: String::new(),
            build: String::new(),
        };
        let application = Some(application);
        Self::new(
            ApplicationRead {
                device,
                application,
            },
            &path,
        )
    }
}

#[repr(C)]
pub struct ReadInfo {
    device: ReadDevice,
    application: Bytes,
    settings: Bytes,
    resource_count: usize,
    exists: bool,
    incomplete: bool,
}

#[repr(C)]
pub struct ObservedView {
    kind: Bytes,
    path: Bytes,
    properties: Bytes,
}

/// # Safety
/// A non-null application must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_declared_application(
    session: Option<&Session>,
    application: *const c_char,
    status: Out<'_, ReadStatus>,
    error: Out<'_, OwnedText>,
) -> Option<Box<DeclaredRead>> {
    let task = "declared application read failed";
    read_reply(session, status, error, task, |reader| {
        // SAFETY: the caller passes null or a readable C string.
        let path: ApplicationPath = unsafe { string(application) }?.parse()?;
        Ok(DeclaredRead::new(
            DeclaredInventory::new(reader)?.application(&path)?,
            &path,
        )?)
    })
}

/// Reads one declared application through a REST driver.
///
/// # Safety
/// A non-null application must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_declared_application(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    application: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<DeclaredRead>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        // SAFETY: the caller passes null or a readable C string.
        let path: ApplicationPath = unsafe { string(application) }
            .map_err(argument)?
            .parse()
            .map_err(argument)?;
        Ok(move |session: &Reader| {
            let read = DeclaredInventory::new(session)?.application(&path)?;
            DeclaredRead::new(read, &path).map_err(argument)
        })
    })
}

/// Releases a read. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_read_free(_: Option<Box<DeclaredRead>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_read_info(
    read: Option<&DeclaredRead>,
    output: Out<'_, ReadInfo>,
) -> bool {
    write_view(
        output,
        read.map(|read| ReadInfo {
            device: (&read.read.device).into(),
            application: read.application.as_bytes().into(),
            settings: read.settings.as_bytes().into(),
            resource_count: read.properties.len(),
            exists: read.read.application.is_some(),
            incomplete: read
                .read
                .application
                .as_ref()
                .is_some_and(|found| found.incomplete),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_read_resource(
    read: Option<&DeclaredRead>,
    index: usize,
    output: Out<'_, ObservedView>,
) -> bool {
    let view = read.and_then(|read| {
        let resource = read.read.application.as_ref()?.resources.get(index)?;
        Some(ObservedView {
            kind: resource.kind.as_bytes().into(),
            path: resource.path.as_bytes().into(),
            properties: read.properties.get(index)?.as_bytes().into(),
        })
    });
    write_view(output, view)
}

/// A check with the messages that C borrows from it.
pub struct DeclaredCheck {
    check: Check,
    messages: Vec<String>,
}

#[repr(C)]
pub struct CheckInfo {
    device: ReadDevice,
    blocker_count: usize,
    ready: bool,
}

#[derive(Default)]
#[repr(C)]
pub struct BlockerView {
    message: Bytes,
    partition: Bytes,
    resource: MemberView,
    reason: u32,
}

impl BlockerView {
    fn new(blocker: &Blocker, message: &str) -> Self {
        let mut view = Self {
            message: message.as_bytes().into(),
            ..Self::default()
        };
        // Zero is a reason that this version of the library does not know.
        view.reason = match blocker {
            Blocker::Unqualified => 1,
            Blocker::Exists => 2,
            Blocker::Absent => 3,
            Blocker::MissingPartition { partition } => {
                view.partition = partition.as_bytes().into();
                4
            }
            Blocker::MissingResource { resource } => {
                view.resource = resource.into();
                5
            }
            Blocker::Secret { resource } => {
                view.resource = resource.into();
                6
            }
            Blocker::OtherWriters => 7,
            _ => 0,
        };
        view
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_session_check_declared(
    session: Option<&Session>,
    plan: Option<&DeclaredPlan>,
    status: Out<'_, ReadStatus>,
    error: Out<'_, OwnedText>,
) -> Option<Box<DeclaredCheck>> {
    read_reply(session, status, error, "declared check failed", |reader| {
        let plan = plan.ok_or("missing declared plan")?;
        let check = DeclaredInventory::new(reader)?.check(&plan.plan)?;
        let messages = check.blockers.iter().map(ToString::to_string).collect();
        Ok(DeclaredCheck { check, messages })
    })
}

/// Finds what prevents a plan, through a REST driver. It changes nothing.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_check_declared(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    plan: Option<&DeclaredPlan>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<DeclaredCheck>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        let plan = plan
            .ok_or_else(|| argument("missing declared plan"))?
            .plan
            .clone();
        Ok(move |session: &Reader| {
            let check = DeclaredInventory::new(session)?.check(&plan)?;
            let messages = check.blockers.iter().map(ToString::to_string).collect();
            Ok(DeclaredCheck { check, messages })
        })
    })
}

/// Releases a check. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_check_free(_: Option<Box<DeclaredCheck>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_check_info(
    check: Option<&DeclaredCheck>,
    output: Out<'_, CheckInfo>,
) -> bool {
    write_view(
        output,
        check.map(|check| CheckInfo {
            device: (&check.check.device).into(),
            blocker_count: check.messages.len(),
            ready: check.check.is_ready(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_check_blocker(
    check: Option<&DeclaredCheck>,
    index: usize,
    output: Out<'_, BlockerView>,
) -> bool {
    let view = check.and_then(|check| {
        let blocker = check.check.blockers.get(index)?;
        Some(BlockerView::new(blocker, check.messages.get(index)?))
    });
    write_view(output, view)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_check_comparison(
    check: Option<&DeclaredCheck>,
) -> Option<&Comparison> {
    check.and_then(|check| check.check.comparison.as_ref())
}

#[repr(C)]
pub struct ComparisonCounts {
    missing: usize,
    unexpected: usize,
    unconfirmed: usize,
    incomplete: bool,
}

#[repr(C)]
pub struct UnconfirmedView {
    resource: MemberView,
    property: Bytes,
    doubt: u32,
}

impl From<&Unconfirmed> for UnconfirmedView {
    fn from(row: &Unconfirmed) -> Self {
        Self {
            resource: (&row.resource).into(),
            property: row.property.as_bytes().into(),
            doubt: match row.doubt {
                Doubt::NotReported => 1,
                Doubt::Different => 2,
                Doubt::Additional => 3,
                Doubt::Kept => 4,
            },
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_comparison_counts(
    comparison: Option<&Comparison>,
    output: Out<'_, ComparisonCounts>,
) -> bool {
    write_view(
        output,
        comparison.map(|found| ComparisonCounts {
            missing: found.missing.len(),
            unexpected: found.unexpected.len(),
            unconfirmed: found.unconfirmed.len(),
            incomplete: found.incomplete,
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_comparison_missing(
    comparison: Option<&Comparison>,
    index: usize,
    output: Out<'_, MemberView>,
) -> bool {
    let row = comparison.and_then(|found| found.missing.get(index));
    write_view(output, row.map(MemberView::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_comparison_unexpected(
    comparison: Option<&Comparison>,
    index: usize,
    output: Out<'_, MemberView>,
) -> bool {
    let row = comparison.and_then(|found| found.unexpected.get(index));
    write_view(output, row.map(MemberView::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_comparison_unconfirmed(
    comparison: Option<&Comparison>,
    index: usize,
    output: Out<'_, UnconfirmedView>,
) -> bool {
    let row = comparison.and_then(|found| found.unconfirmed.get(index));
    write_view(output, row.map(UnconfirmedView::from))
}

/// A result with the text that C borrows from it.
pub struct DeclaredResult {
    applied: Applied,
    application: String,
}

impl From<Applied> for DeclaredResult {
    fn from(applied: Applied) -> Self {
        Self {
            application: applied.application.to_string(),
            applied,
        }
    }
}

#[repr(C)]
pub struct ResultInfo {
    device: ReadDevice,
    application: Bytes,
    action: u32,
}

impl From<&ApplyError> for ReadStatus {
    fn from(error: &ApplyError) -> Self {
        let classify = |problem: &Problem| match problem.class {
            Class::Denied => Self::Denied,
            Class::Unauthenticated => Self::Unauthenticated,
            _ => Self::DriverError,
        };
        match error {
            ApplyError::Appliance(error) if error.code == "bigip.device.identity-changed" => {
                Self::WrongDevice
            }
            ApplyError::Appliance(error) => classify(error),
            ApplyError::Refused { cause, .. } => classify(cause),
            ApplyError::Blocked { .. } => Self::Blocked,
            _ => Self::DriverError,
        }
    }
}

/// Releases a result. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_result_free(_: Option<Box<DeclaredResult>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_result_info(
    result: Option<&DeclaredResult>,
    output: Out<'_, ResultInfo>,
) -> bool {
    write_view(
        output,
        result.map(|result| ResultInfo {
            device: (&result.applied.device).into(),
            application: result.application.as_bytes().into(),
            action: action(result.applied.action),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_result_comparison(
    result: Option<&DeclaredResult>,
) -> Option<&Comparison> {
    result.and_then(|result| result.applied.comparison.as_ref())
}

/// Runs a plan on a device in memory. Zero is no fault.
///
/// # Safety
/// The array of resources in a declaration must be readable for its count, and
/// each non-null string must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_declared_rehearse(
    plan: Option<&DeclaredPlan>,
    current: Option<&DeclarationInput>,
    fault: u32,
    status: Out<'_, ReadStatus>,
    error: Out<'_, OwnedText>,
    failure: FailureOut<'_>,
) -> Option<Box<DeclaredResult>> {
    let mut outcome = ReadStatus::DriverError;
    let result = declared_reply(error, failure, "declared rehearsal failed", || {
        let plan = &plan.ok_or("missing declared plan")?.plan;
        let current = match current {
            // SAFETY: the caller has the same obligation.
            Some(input) => Some(unsafe { input.declaration() }?),
            None => plan.previous().cloned(),
        };
        let device = Rehearsal::new(current);
        let device = match fault {
            0 => device,
            1 => device.with_fault(Fault::Refuse),
            2 => device.with_fault(Fault::LoseResponse),
            _ => return Err("unknown rehearsal fault".into()),
        };
        let applied = device
            .apply(plan)
            .inspect_err(|error| outcome = error.into())?;
        outcome = ReadStatus::Ok;
        Ok(applied.into())
    });
    write_view(status, Some(outcome));
    result
}

/// An application from a saved response, and its difference from a declaration.
pub struct DeclaredCompared {
    application: DeclaredRead,
    comparison: Comparison,
}

/// # Safety
/// The array of resources in the declaration must be readable for its count, and
/// each non-null string must be a readable C string. The response must be
/// readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_declared_compare(
    declaration: Option<&DeclarationInput>,
    response: Bytes,
    error: Out<'_, OwnedText>,
    failure: FailureOut<'_>,
) -> Option<Box<DeclaredCompared>> {
    declared_reply(error, failure, "declared comparison failed", || {
        let input = declaration.ok_or("missing declaration")?;
        // SAFETY: the caller has the same obligation.
        let (declaration, response) = unsafe { (input.declaration()?, response.readable()?) };
        let response: Value = serde_json::from_slice(response)?;
        let path = declaration.application();
        let found = ObservedApplication::from_response(path, &response)
            .ok_or_else(|| format!("the response is not for {path}"))?;
        Ok(DeclaredCompared {
            comparison: found.compare(&declaration),
            application: DeclaredRead::without_device(found)?,
        })
    })
}

/// Releases a compared application. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_compared_free(_: Option<Box<DeclaredCompared>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_compared_application(
    compared: Option<&DeclaredCompared>,
) -> Option<&DeclaredRead> {
    compared.map(|compared| &compared.application)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_compared_comparison(
    compared: Option<&DeclaredCompared>,
) -> Option<&Comparison> {
    compared.map(|compared| &compared.comparison)
}

type FailureOut<'a> = Out<'a, Option<Box<DeclaredFailure>>>;

/// The reasons in the order of their numbers in C, which start at one.
const REASONS: [&str; 14] = [
    "path",
    "kind",
    "response_kind",
    "properties",
    "name",
    "read_only",
    "partition",
    "secret",
    "duplicate",
    "setting",
    "no_declaration",
    "applications",
    "settings",
    "no_resources",
];

/// The fields of an error, and the text that C borrows from them.
#[derive(Default)]
pub struct DeclaredFailure {
    reason: u32,
    fields: Vec<(String, String)>,
    outcome: u32,
    delivery: u32,
    application: String,
    blockers: Vec<(Blocker, String)>,
    observed: Option<DeclaredRead>,
}

impl DeclaredFailure {
    /// Returns nothing for an error that has no fields, such as bad JSON.
    fn new(error: &(dyn error::Error + 'static)) -> Option<Self> {
        if let Some(error) = error.downcast_ref::<DeclarationError>() {
            return Self::invalid(&serde_json::to_value(error).ok()?);
        }
        if let Some(error) = error.downcast_ref::<PlanError>() {
            return Self::invalid(&serde_json::to_value(error).ok()?);
        }
        let error = error.downcast_ref::<ApplyError>()?;
        let mut failure = Self {
            delivery: match error.delivery() {
                Delivery::NotSent => 1,
                Delivery::MaybeDelivered => 2,
                Delivery::Answered => 3,
            },
            ..Self::default()
        };
        failure.outcome = match error {
            ApplyError::Blocked {
                application,
                blockers,
            } => {
                failure.application = application.to_string();
                failure.blockers = blockers
                    .iter()
                    .map(|blocker| (blocker.clone(), blocker.to_string()))
                    .collect();
                1
            }
            ApplyError::Refused { application, .. } => {
                failure.application = application.to_string();
                2
            }
            ApplyError::Uncertain {
                application,
                observed,
                ..
            } => {
                failure.application = application.to_string();
                failure.observed = observed
                    .as_ref()
                    .and_then(|found| DeclaredRead::without_device((**found).clone()).ok());
                3
            }
            _ => 4,
        };
        Some(failure)
    }

    fn invalid(detail: &Value) -> Option<Self> {
        let mut failure = Self::default();
        for (name, value) in detail.as_object()? {
            let value = value.as_str()?;
            if name == "reason" {
                let index = REASONS.iter().position(|reason| *reason == value)?;
                failure.reason = u32::try_from(index).ok()? + 1;
            } else {
                failure.fields.push((name.clone(), value.into()));
            }
        }
        Some(failure)
    }
}

/// Does the work of one function, and also gives the fields of its error.
fn declared_reply<T>(
    error: Out<'_, OwnedText>,
    failure: FailureOut<'_>,
    task: &str,
    run: impl FnOnce() -> Result<T>,
) -> Option<Box<T>> {
    let mut detail = None;
    let value = reply(error, task, || {
        run().inspect_err(|error| detail = DeclaredFailure::new(&**error))
    });
    write_view(failure, Some(detail.map(Box::new)));
    value
}

#[repr(C)]
pub struct FailureInfo {
    application: Bytes,
    field_count: usize,
    blocker_count: usize,
    reason: u32,
    outcome: u32,
    delivery: u32,
}

#[repr(C)]
pub struct FieldView {
    name: Bytes,
    value: Bytes,
}

/// Releases a failure. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_failure_free(_: Option<Box<DeclaredFailure>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_failure_info(
    failure: Option<&DeclaredFailure>,
    output: Out<'_, FailureInfo>,
) -> bool {
    write_view(
        output,
        failure.map(|failure| FailureInfo {
            application: failure.application.as_bytes().into(),
            field_count: failure.fields.len(),
            blocker_count: failure.blockers.len(),
            reason: failure.reason,
            outcome: failure.outcome,
            delivery: failure.delivery,
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_failure_field(
    failure: Option<&DeclaredFailure>,
    index: usize,
    output: Out<'_, FieldView>,
) -> bool {
    let field = failure.and_then(|failure| failure.fields.get(index));
    write_view(
        output,
        field.map(|(name, value)| FieldView {
            name: name.as_bytes().into(),
            value: value.as_bytes().into(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_failure_blocker(
    failure: Option<&DeclaredFailure>,
    index: usize,
    output: Out<'_, BlockerView>,
) -> bool {
    let row = failure.and_then(|failure| failure.blockers.get(index));
    write_view(
        output,
        row.map(|(blocker, message)| BlockerView::new(blocker, message)),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_declared_failure_observed(
    failure: Option<&DeclaredFailure>,
) -> Option<&DeclaredRead> {
    failure.and_then(|failure| failure.observed.as_ref())
}
