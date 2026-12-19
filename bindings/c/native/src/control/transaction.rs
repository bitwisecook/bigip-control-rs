// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transactions, and the prepared commits of a two-phase commit.

use std::ffi::{CString, c_char};
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use bigip_control::blocking::{self};
use bigip_control::secret::SecretToken;
use bigip_control::{Call, Class, Desired, Error as CoreError, Problem};
use serde_json::Value as Json;

use crate::ffi::{Out, array};

use super::call::{CallHandle, wait};
use super::device::DeviceHandle;
use super::error::{ErrorHandle, ErrorOut, Errors, Outcome, borrowed, done, invalid, status, text};
use super::key::{KeyHandle, key_of};
use super::preview::PreviewHandle;
use super::run::{OutcomeHandle, RunHandle, RunStatusHandle};
use super::value::{CValue, text_in, texts_in, value_in};
/// The draft of a transaction, and its run from admission. The draft is
/// locked only while it changes, so the run answers during a wait.
struct Draft {
    tx: Mutex<blocking::Transaction>,
    run: Mutex<Option<blocking::Run>>,
}

/// A transaction: a draft bound to a device and its journal.
pub struct TransactionHandle {
    draft: Arc<Draft>,
    request_id: CString,
}

impl TransactionHandle {
    pub(super) fn new(tx: blocking::Transaction) -> Self {
        Self {
            request_id: text(tx.request_id()),
            draft: Arc::new(Draft {
                run: Mutex::new(tx.run().cloned()),
                tx: Mutex::new(tx),
            }),
        }
    }
}

/// A transaction has one owner: a second concurrent user gets
/// `bigip.transaction.busy`.
fn draft(draft: &Draft) -> Outcome<MutexGuard<'_, blocking::Transaction>> {
    match draft.tx.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(Problem::new(
            Class::Conflict,
            "bigip.transaction.busy",
            "another call uses this transaction: a transaction has one owner",
        )
        .into()),
    }
}

fn submit(tx: &Draft, call: &Call) -> Outcome<blocking::Run> {
    let run = draft(tx)?.submit(call)?;
    *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(run.clone());
    Ok(run)
}

fn run_of(tx: &Draft) -> Option<blocking::Run> {
    tx.run
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub(super) fn edit(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
    work: impl FnOnce(&mut blocking::Transaction) -> Outcome<()>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        work(&mut *draft(&tx.draft)?)
    })
}

/// A transaction on the device. `request_id` can be NULL. No I/O.
///
/// # Safety
/// A non-null request ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_transaction(
    device: Option<&DeviceHandle>,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let request_id = if request_id.is_null() {
            None
        } else {
            // SAFETY: a non-null ID is readable.
            Some(unsafe { text_in(request_id, "request ID") }?)
        };
        Ok(TransactionHandle::new(
            device.device.transaction(request_id),
        ))
    })
}

/// Sets when the run audits a commit: `on-recovery`, the default, or
/// `always`, which also audits a commit with no failure. No I/O.
///
/// # Safety
/// The policy is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set_audit(
    tx: Option<&TransactionHandle>,
    policy: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable string.
        let name = unsafe { text_in(policy, "audit policy") }?;
        let policy = bigip_control::AuditPolicy::parse(name)
            .ok_or_else(|| invalid(format!("no audit policy {name}: on-recovery or always")))?;
        tx.set_audit(policy);
        Ok(())
    })
}

/// Changes objects for an owner. A claim of another owner is a blocker of
/// the preview; without an owner, a transaction changes only unclaimed
/// objects. No I/O.
///
/// # Safety
/// The owner is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set_owner(
    tx: Option<&TransactionHandle>,
    owner: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable string.
        let owner = unsafe { text_in(owner, "owner") }?;
        tx.set_owner(owner);
        Ok(())
    })
}

/// A transaction from the stored form of a preview. Qualify reads again.
///
/// # Safety
/// The stored form is a readable C string of JSON.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_restore(
    device: Option<&DeviceHandle>,
    stored: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises a readable string.
        let stored = unsafe { text_in(stored, "stored preview") }?;
        let stored: Json =
            serde_json::from_str(stored).map_err(|e| invalid(format!("stored preview: {e}")))?;
        Ok(TransactionHandle::new(device.device.restore(&stored)?))
    })
}

/// Frees a transaction. A draft without a submit is discarded; a run that
/// was submitted continues. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_free(_: Option<Box<TransactionHandle>>) {}

/// The request ID.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_request_id(tx: Option<&TransactionHandle>) -> *const c_char {
    borrowed(tx.map(|t| &t.request_id))
}

/// # Safety
/// The path has `count` readable texts.
unsafe fn path_in(path: *const *const c_char, count: usize) -> Outcome<Vec<String>> {
    // SAFETY: the caller promises it.
    let path = unsafe { texts_in(path, count) }?;
    if path.is_empty() {
        return Err(invalid("a path has at least one field"));
    }
    Ok(path)
}

/// Sets a field. A null is not a value: give the field back its default with
/// `bigip_transaction_clear()`.
///
/// # Safety
/// The path has `path_count` readable texts, and the value is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    value: Option<&CValue>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let (path, value) = unsafe {
            (
                path_in(path, path_count)?,
                value_in(value.ok_or_else(|| invalid("missing value"))?)?,
            )
        };
        let value =
            value.ok_or_else(|| invalid("a null is not a value: use bigip_transaction_clear"))?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.set(key_of(key)?, &path, value);
        Ok(())
    })
}

/// Gives a field back its default.
///
/// # Safety
/// The path has `path_count` readable texts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_clear(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable path.
        let path = unsafe { path_in(path, path_count) }?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.clear(key_of(key)?, &path);
        Ok(())
    })
}

/// A value that is known only after another resource applies. Qualify
/// refuses until a later edit gives the value.
///
/// # Safety
/// The path has `path_count` readable texts, and the source is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_pending(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    source: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let (path, source) = unsafe { (path_in(path, path_count)?, text_in(source, "source")?) };
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.pending(key_of(key)?, &path, source);
        Ok(())
    })
}

/// A field with its value, for an add and a converge. A non-null `pending`
/// is a value that another resource gives later; then `value` is not read.
#[repr(C)]
pub struct CFieldValue {
    name: *const c_char,
    value: CValue,
    pending: *const c_char,
}

/// # Safety
/// The array has `count` readable fields.
unsafe fn fields_in<'a>(fields: *const CFieldValue, count: usize) -> Outcome<&'a [CFieldValue]> {
    // SAFETY: the caller promises it.
    unsafe { array(fields, count, "invalid fields") }.map_err(|e| invalid(e.to_string()))
}

/// Creates an object with these fields.
///
/// # Safety
/// The array has `field_count` readable fields.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_add(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    fields: *const CFieldValue,
    field_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        let mut values = Vec::new();
        // SAFETY: the caller promises readable fields.
        for field in unsafe { fields_in(fields, field_count) }? {
            // SAFETY: as for the array.
            let (name, value) = unsafe { (text_in(field.name, "name")?, value_in(&field.value)?) };
            let value = value.ok_or_else(|| invalid(format!("{name} has no value")))?;
            values.push((name.to_owned(), value));
        }
        tx.add(key_of(key)?, values);
        Ok(())
    })
}

/// Deletes an object.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_delete(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        tx.delete(key_of(key)?);
        Ok(())
    })
}

/// Sets how the change of an owner that traffic uses, a WAF policy or an
/// access profile, goes into effect: `copy` or `in-place`. With `in-place`
/// the store and the apply run before the switch, and the preview lists the
/// owner in its in-place list.
///
/// # Safety
/// The mode is a readable text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_activation(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    mode: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable text.
        let text = unsafe { text_in(mode, "mode")? };
        let mode = bigip_control::Activation::parse(text)
            .ok_or_else(|| invalid(format!("no activation {text}: copy or in-place")))?;
        tx.activation(key_of(key)?, mode);
        Ok(())
    })
}

/// Makes each managed field have its desired value: a value, a null (NONE)
/// or a pending value. A managed field with no desired value is cleared, and
/// a field that is not managed does not change. NULL `managed` manages
/// exactly the fields given.
///
/// # Safety
/// The arrays have their counts of readable items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_converge(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    fields: *const CFieldValue,
    field_count: usize,
    managed: *const *const c_char,
    managed_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        let mut desired = Vec::new();
        // SAFETY: the caller promises readable fields.
        for field in unsafe { fields_in(fields, field_count) }? {
            // SAFETY: as for the array.
            let name = unsafe { text_in(field.name, "name") }?.to_owned();
            let value = if field.pending.is_null() {
                // SAFETY: as for the array.
                match unsafe { value_in(&field.value) }? {
                    Some(value) => Desired::Value(value),
                    None => Desired::Null,
                }
            } else {
                // SAFETY: a non-null source is readable.
                Desired::Pending(unsafe { text_in(field.pending, "source") }?.into())
            };
            desired.push((name, value));
        }
        let managed = if managed.is_null() {
            desired.iter().map(|(name, _)| name.clone()).collect()
        } else {
            // SAFETY: the caller promises readable names.
            unsafe { texts_in(managed, managed_count) }?
        };
        tx.converge(key_of(key)?, desired, managed);
        Ok(())
    })
}

/// Sets a field for a secret to a token. The value exists only in the
/// driver, which gets it from the resolver of the providers.
///
/// # Safety
/// The path has `path_count` readable texts, and the token and its texts
/// are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_secret(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    token: Option<&crate::secrets::TokenInput>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let path = unsafe { path_in(path, path_count) }?;
        // SAFETY: as for the path.
        let token: SecretToken = unsafe { token.ok_or_else(|| invalid("missing token"))?.token() }
            .map_err(|e| invalid(e.to_string()))?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.secret(key_of(key)?, &path, token);
        Ok(())
    })
}

/// The stored form of the preview, as JSON with no secret. Free it with
/// `bigip_text_free()`. `bigip_device_restore()` qualifies it again.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_stored(
    tx: Option<&TransactionHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut stored = None;
    let result = done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        stored = Some(text(&draft(&tx.draft)?.stored().to_string()));
        Ok(())
    });
    if let Some(out) = out {
        out.write(stored.map_or(ptr::null_mut(), CString::into_raw));
    }
    result
}

fn io<T: Send + 'static>(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    work: impl FnOnce(&Draft, &Call) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
    let shared = Arc::clone(&tx.draft);
    let waited = Arc::clone(&tx.draft);
    wait(
        call,
        move || run_of(&waited).map(|r| r.id().to_owned()),
        move |call| work(&shared, call),
    )
}

/// Reads the baseline of each object that the edits name.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_load(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || io(tx, call, |tx, call| draft(tx)?.load(call)))
}

/// The pure preview. It does no I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_preview(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        Ok(PreviewHandle::new(&draft(&tx.draft)?.preview()))
    })
}

/// Every reason why the end result of the edits is not valid. Pure.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_check(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<Errors>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        let problems = draft(&tx.draft)?.check();
        Ok(Errors(
            problems
                .into_iter()
                .map(|p| ErrorHandle::from(&CoreError::from(p)))
                .collect(),
        ))
    })
}

/// Accepts the steps of the plan that have no inverse. Without this, submit
/// and commit refuse such a plan with `bigip.qualify.irreversible`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_accept_irreversible(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.accept_irreversible();
        Ok(())
    })
}

/// Accepts an ordered plan: a change that no single driver carries runs as
/// ordered groups, each in its own native transaction. Without this, submit
/// and commit refuse such a plan with `bigip.plan.ordered`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_accept_ordered(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.accept_ordered();
        Ok(())
    })
}

/// Refuses every step of the plan that has no inverse, also after an
/// accept, with `bigip.call.irreversible`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_forbid_irreversible(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.forbid_irreversible();
        Ok(())
    })
}

/// Reads the footprint again and checks it. No effect.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_qualify(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let preview = io(tx, call, |tx, call| draft(tx)?.qualify(call))?;
        Ok(PreviewHandle::new(&preview))
    })
}

/// Qualifies, admits with the request ID, and gives the run without a wait.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_submit(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || io(tx, call, submit).map(RunHandle::new))
}

/// Submits, then waits for the outcome. When the limit passes before the
/// admission, the request ends; after it, the run continues, and
/// `bigip_transaction_run()` gives its handle.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_commit(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        io(tx, call, |tx, call| submit(tx, call)?.outcome(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Locks, runs each step before the switch, and stops before it. The
/// handle renews the locks until commit, stop, free or the hold limit.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_prepare(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<PreparedHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        io(tx, call, |tx, call| {
            let prepared = draft(tx)?.prepare(call)?;
            *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(prepared.run().clone());
            Ok(prepared)
        })
        .map(PreparedHandle::new)
    })
}

/// Sets how long a prepared transaction waits for the program before it
/// aborts, in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_set_hold_limit(
    tx: Option<&TransactionHandle>,
    seconds: u64,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        tx.set_hold_limit(std::time::Duration::from_secs(seconds));
        Ok(())
    })
}

/// A prepared transaction. Commit or stop uses it up.
pub struct PreparedHandle {
    prepared: Mutex<Option<blocking::Prepared>>,
    run: blocking::Run,
    preview: bigip_control::Preview,
}

impl PreparedHandle {
    pub(super) fn new(prepared: blocking::Prepared) -> Self {
        Self {
            run: prepared.run().clone(),
            preview: prepared.preview().clone(),
            prepared: Mutex::new(Some(prepared)),
        }
    }

    pub(super) fn take(&self) -> Outcome<blocking::Prepared> {
        self.prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                Problem::new(
                    Class::Conflict,
                    "bigip.prepare.done",
                    "the prepared transaction was committed or stopped already",
                )
                .into()
            })
    }
}

/// Frees a prepared transaction. Without a commit or a stop, its locks
/// expire, and the hold limit aborts the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_free(_: Option<Box<PreparedHandle>>) {}

/// The run of a prepared transaction.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_run(
    prepared: Option<&PreparedHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = prepared.map(|p| RunHandle::new(p.run.clone()));
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}

/// The qualified preview that the run prepared.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_preview(
    prepared: Option<&PreparedHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
) -> bool {
    let preview = prepared.map(|p| PreviewHandle::new(&p.preview));
    let found = preview.is_some();
    if let Some(out) = out {
        out.write(preview.map(Box::new));
    }
    found
}

/// Sends the switch, then waits for the outcome. The limit ends the wait,
/// never the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_commit(
    prepared: Option<&PreparedHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let prepared = prepared.ok_or_else(|| invalid("missing prepared transaction"))?;
        let id = prepared.run.id().to_owned();
        let taken = prepared.take()?;
        wait(call, move || Some(id), move |_| taken.commit(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Aborts before the switch and gives up the locks.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_stop(
    prepared: Option<&PreparedHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let prepared = prepared.ok_or_else(|| invalid("missing prepared transaction"))?;
        let taken = prepared.take()?;
        let status = wait(call, || None, move |_| taken.stop())?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// The run, from admission. Returns false before it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_run(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = tx.and_then(|t| run_of(&t.draft)).map(RunHandle::new);
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}
