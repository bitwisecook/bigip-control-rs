// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Deployment of AS3 tenants and of applications that FAST renders.

use std::ffi::{CString, c_char};
use std::ptr;

use bigip_control::application::as3::Declaration;
use bigip_control::application::fast::deployment::{RenderRequest, Rendered};
use bigip_control::{Class, Problem, blocking};
use bigip_control_protocol::as3;
use serde_json::Value as Json;

use crate::ffi::Out;

use super::call::{CallHandle, wait};
use super::device::DeviceHandle;
use super::error::{ErrorOut, Outcome, borrowed, done, invalid, status, text};
use super::run::RunHandle;
use super::transaction::{TransactionHandle, draft, io, request_id_of};
use super::value::text_in;

/// An application that FAST rendered, with a token in place of each secret.
pub struct FastApplicationHandle {
    rendered: Rendered,
    template: CString,
    tenant: CString,
    application: CString,
    declaration: CString,
}

impl FastApplicationHandle {
    fn new(rendered: Rendered) -> Self {
        Self {
            template: text(rendered.template()),
            tenant: text(rendered.tenant()),
            application: text(rendered.application()),
            declaration: text(&rendered.declaration().to_string()),
            rendered,
        }
    }
}

fn device_in(device: Option<&DeviceHandle>) -> Outcome<&blocking::Device> {
    Ok(&device.ok_or_else(|| invalid("missing device"))?.device)
}

/// The error of the parser can show a part of a secret, so it is not given.
fn json_in(document: &str, what: &str) -> Outcome<Json> {
    serde_json::from_str(document).map_err(|_| invalid(format!("expected {what} as JSON")))
}

fn refused(error: impl std::fmt::Display, code: &'static str) -> bigip_control::Error {
    Problem::new(Class::Invalid, code, error.to_string()).into()
}

/// Plans the deployment of one tenant of an AS3 declaration. No I/O.
///
/// # Safety
/// The declaration, tenant, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_as3_workload(
    device: Option<&DeviceHandle>,
    declaration: *const c_char,
    tenant: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device_in(device)?;
        // SAFETY: the caller promises readable text.
        let (declaration, tenant, owner, id) = unsafe {
            (
                text_in(declaration, "AS3 declaration")?,
                text_in(tenant, "tenant")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        let declaration = Declaration::from_json(json_in(declaration, "an AS3 declaration")?)
            .map_err(|error| refused(error, "bigip.preview.path"))?;
        let tx = device.as3_workload(&declaration, tenant, owner, id)?;
        Ok(TransactionHandle::new(tx))
    })
}

/// Plans the removal of an AS3 tenant with its partition. No I/O.
///
/// # Safety
/// The tenant, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_as3_retirement(
    device: Option<&DeviceHandle>,
    tenant: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device_in(device)?;
        // SAFETY: the caller promises readable text.
        let (tenant, owner, id) = unsafe {
            (
                text_in(tenant, "tenant")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        let tx = device.as3_retirement(tenant, owner, id)?;
        Ok(TransactionHandle::new(tx))
    })
}

/// Renders a template of FAST on the device. FAST makes no application, and gets
/// a marker in place of each secret.
///
/// # Safety
/// The request is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_fast_render(
    device: Option<&DeviceHandle>,
    request: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<FastApplicationHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable text.
        let request = unsafe { text_in(request, "FAST request")? };
        let request = RenderRequest::from_json(json_in(request, "a FAST request")?)
            .map_err(|error| refused(error, "bigip.fast.invalid"))?;
        let device = device_in(device)?.clone();
        let rendered = wait(
            call,
            || None,
            move |call| device.fast_render(call, &request),
        )?;
        Ok(FastApplicationHandle::new(rendered))
    })
}

/// Frees an application of FAST. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fast_application_free(_: Option<Box<FastApplicationHandle>>) {}

/// The name of the template, `SET/TEMPLATE`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fast_application_template(
    application: Option<&FastApplicationHandle>,
) -> *const c_char {
    borrowed(application.map(|one| &one.template))
}

/// The tenant, which is also the partition.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fast_application_tenant(
    application: Option<&FastApplicationHandle>,
) -> *const c_char {
    borrowed(application.map(|one| &one.tenant))
}

/// The name of the application in the tenant.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fast_application_name(
    application: Option<&FastApplicationHandle>,
) -> *const c_char {
    borrowed(application.map(|one| &one.application))
}

/// The AS3 declaration with only this application, as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fast_application_declaration(
    application: Option<&FastApplicationHandle>,
) -> *const c_char {
    borrowed(application.map(|one| &one.declaration))
}

/// Plans the deployment of an application that FAST rendered. No I/O.
///
/// # Safety
/// The owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_fast_workload(
    device: Option<&DeviceHandle>,
    application: Option<&FastApplicationHandle>,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device_in(device)?;
        let application = application.ok_or_else(|| invalid("missing application"))?;
        // SAFETY: the caller promises readable text.
        let (owner, id) = unsafe { (text_in(owner, "owner")?, request_id_of(request_id)?) };
        let tx = device.fast_workload(&application.rendered, owner, id)?;
        Ok(TransactionHandle::new(tx))
    })
}

/// Plans the removal of one application of FAST. No I/O.
///
/// # Safety
/// The tenant, application, owner and any non-null request ID are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_fast_retirement(
    device: Option<&DeviceHandle>,
    tenant: *const c_char,
    application: *const c_char,
    owner: *const c_char,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device_in(device)?;
        // SAFETY: the caller promises readable text.
        let (tenant, application, owner, id) = unsafe {
            (
                text_in(tenant, "tenant")?,
                text_in(application, "application")?,
                text_in(owner, "owner")?,
                request_id_of(request_id)?,
            )
        };
        let tx = device.fast_retirement(tenant, application, owner, id)?;
        Ok(TransactionHandle::new(tx))
    })
}

/// Compares each AS3 tenant of the transaction with the device, and reads the
/// baselines. AS3 makes and removes objects of its own for a comparison.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_compare(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || io(tx, call, |tx, call| draft(tx)?.compare(call)))
}

/// One object of a comparison, as C reads it.
#[repr(C)]
pub struct CTenantChange {
    effect: *const c_char,
    kind: *const c_char,
    path: *const c_char,
    properties: *const *const c_char,
    property_count: usize,
    only_secrets: bool,
}

/// What a comparison found for one tenant, as C reads it.
#[repr(C)]
pub struct CTenantReview {
    tenant: *const c_char,
    version: *const c_char,
    lock_key: *const c_char,
    changes: *const CTenantChange,
    change_count: usize,
    drift: *const CTenantChange,
    drift_count: usize,
}

/// A temporary file, as C reads it.
#[repr(C)]
pub struct CTemporaryFile {
    path: *const c_char,
    state: *const c_char,
    reason: *const c_char,
}

/// Keeps what the structs point to. A move of a list keeps its items in place.
#[derive(Default)]
struct Lent {
    texts: Vec<CString>,
    lists: Vec<Vec<*const c_char>>,
    changes: Vec<Vec<CTenantChange>>,
}

impl Lent {
    fn text(&mut self, value: &Json) -> *const c_char {
        let Some(value) = value.as_str() else {
            return ptr::null();
        };
        let owned = text(value);
        let lent = owned.as_ptr();
        self.texts.push(owned);
        lent
    }

    fn changes(&mut self, values: &Json) -> (*const CTenantChange, usize) {
        let made: Vec<_> = items(values).map(|one| self.change(one)).collect();
        let lent = (made.as_ptr(), made.len());
        self.changes.push(made);
        lent
    }

    fn change(&mut self, value: &Json) -> CTenantChange {
        let names = items(&value["properties"]);
        let names: Vec<_> = names.map(|name| self.text(name)).collect();
        let (properties, property_count) = (names.as_ptr(), names.len());
        self.lists.push(names);
        CTenantChange {
            effect: self.text(&value["effect"]),
            kind: self.text(&value["kind"]),
            path: self.text(&value["path"]),
            properties,
            property_count,
            only_secrets: value["only_secrets"] == true,
        }
    }
}

fn items(value: &Json) -> impl Iterator<Item = &Json> {
    value.as_array().into_iter().flatten()
}

/// The result of a comparison, for each tenant.
pub struct TenantReviewsHandle {
    items: Vec<CTenantReview>,
    json: CString,
    _lent: Lent,
}

impl TenantReviewsHandle {
    fn new(json: &Json) -> Self {
        let mut lent = Lent::default();
        let review = |one: &Json| {
            let (changes, change_count) = lent.changes(&one["changes"]);
            let (drift, drift_count) = lent.changes(&one["drift"]);
            CTenantReview {
                tenant: lent.text(&one["tenant"]),
                version: lent.text(&one["version"]),
                lock_key: lent.text(&one["lock_key"]),
                changes,
                change_count,
                drift,
                drift_count,
            }
        };
        Self {
            items: items(json).map(review).collect(),
            json: text(&json.to_string()),
            _lent: lent,
        }
    }
}

/// The temporary files of a run.
pub struct TemporaryFilesHandle {
    items: Vec<CTemporaryFile>,
    json: CString,
    _lent: Lent,
}

impl TemporaryFilesHandle {
    fn new(json: &Json) -> Self {
        let mut lent = Lent::default();
        let file = |one: &Json| CTemporaryFile {
            path: lent.text(&one["path"]),
            state: lent.text(&one["state"]),
            reason: lent.text(&one["reason"]),
        };
        Self {
            items: items(json).map(file).collect(),
            json: text(&json.to_string()),
            _lent: lent,
        }
    }
}

/// What the last comparison found for each AS3 tenant. Pure.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_tenant_reviews(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<TenantReviewsHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        let reviews = as3::reviews(&tx.draft()?.tenant_reviews());
        Ok(TenantReviewsHandle::new(&reviews))
    })
}

/// Frees the reviews. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_tenant_reviews_free(_: Option<Box<TenantReviewsHandle>>) {}

/// The number of tenants.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_tenant_reviews_count(reviews: Option<&TenantReviewsHandle>) -> usize {
    reviews.map_or(0, |all| all.items.len())
}

/// The review of one tenant, or NULL after the last one.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_tenant_reviews_at(
    reviews: Option<&TenantReviewsHandle>,
    index: usize,
) -> Option<&CTenantReview> {
    reviews?.items.get(index)
}

/// All the reviews as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_tenant_reviews_json(
    reviews: Option<&TenantReviewsHandle>,
) -> *const c_char {
    borrowed(reviews.map(|all| &all.json))
}

/// The temporary files that an AS3 deployment made. It reads only the journal.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_temporary_files(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<TemporaryFilesHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        let files: Vec<_> = wait(call, || None, move |_| run.temporary_files())?;
        Ok(TemporaryFilesHandle::new(&as3::temporary_files(&files)))
    })
}

/// Frees the list. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_temporary_files_free(_: Option<Box<TemporaryFilesHandle>>) {}

/// The number of files.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_temporary_files_count(files: Option<&TemporaryFilesHandle>) -> usize {
    files.map_or(0, |all| all.items.len())
}

/// One file, or NULL after the last one.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_temporary_files_at(
    files: Option<&TemporaryFilesHandle>,
    index: usize,
) -> Option<&CTemporaryFile> {
    files?.items.get(index)
}

/// All the files as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_temporary_files_json(
    files: Option<&TemporaryFilesHandle>,
) -> *const c_char {
    borrowed(files.map(|all| &all.json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::ffi::CStr;

    fn read<'a>(value: *const c_char) -> Option<&'a str> {
        // SAFETY: the handle of the test lends the text.
        (!value.is_null()).then(|| unsafe { CStr::from_ptr(value) }.to_str().unwrap())
    }

    #[test]
    fn a_review_lends_each_change_with_its_properties() {
        let change = |path: &str| {
            json!({"effect": "change", "kind": "ltm/pool", "path": path,
                "properties": ["members", "monitor"], "only_secrets": path == "/Shop/b"})
        };
        let handle = Box::new(TenantReviewsHandle::new(&json!([{
            "tenant": "Shop", "version": "3.56.0-10", "lock_key": null,
            "changes": [change("/Shop/a"), change("/Shop/b")], "drift": [],
        }])));
        let review = bigip_tenant_reviews_at(Some(&handle), 0).unwrap();
        assert_eq!((review.change_count, review.drift_count), (2, 0));
        assert_eq!(
            (read(review.tenant), read(review.lock_key)),
            (Some("Shop"), None)
        );
        // SAFETY: the handle lends both lists with these lengths.
        let (change, names) = unsafe {
            let change = &std::slice::from_raw_parts(review.changes, 2)[1];
            (
                change,
                std::slice::from_raw_parts(change.properties, change.property_count),
            )
        };
        assert_eq!(
            (read(change.path), change.only_secrets),
            (Some("/Shop/b"), true)
        );
        assert_eq!(read(names[1]), Some("monitor"));
        assert!(bigip_tenant_reviews_at(Some(&handle), 1).is_none());
    }

    #[test]
    fn a_removed_file_has_no_reason() {
        let handle = TemporaryFilesHandle::new(&json!([
            {"path": "/a", "state": "removed", "reason": null},
            {"path": "/b", "state": "left", "reason": "in-doubt"},
        ]));
        assert_eq!(bigip_temporary_files_count(Some(&handle)), 2);
        assert_eq!(read(handle.items[0].reason), None);
        assert_eq!(read(handle.items[1].reason), Some("in-doubt"));
    }
}
