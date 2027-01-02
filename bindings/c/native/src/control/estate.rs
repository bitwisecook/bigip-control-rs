// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One estate stage and its durable decision through the C ABI.

use std::collections::BTreeSet;
use std::ffi::{CString, c_char};
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use bigip_control::application::native::{Document, Placement, compile_estate};
use bigip_control::blocking::{self, EstateStatus, ReleasePolicy, Stage};
use bigip_control::{Call, Class, Problem};
use serde_json::{Value as Json, json};

use crate::ffi::{Out, array};

use super::adaptor::AdaptorHandle;
use super::call::{CallHandle, wait, with_call_budget};
use super::device::LoadOptions;
use super::error::{
    ErrorHandle, ErrorOut, Outcome, borrowed, done, invalid, json_out, status, text,
};
use super::report::{self, CStagePreview, Report};
use super::transaction::TransactionHandle;
use super::value::{text_in, texts_in};
use super::view::ViewHandle;

mod rule;
use rule::RuleHandle;

/// Associates a virtual server with its authority.
#[repr(C)]
pub struct ListenerInput {
    authority: *const c_char,
    virtual_server: *const c_char,
}

/// A DNS pool and the virtual servers in its cohort.
#[repr(C)]
pub struct CohortInput {
    pool: *const c_char,
    listeners: *const ListenerInput,
    listener_count: usize,
}

impl CohortInput {
    unsafe fn read(&self) -> Outcome<blocking::Cohort> {
        // SAFETY: the caller provides legible strings and arrays.
        let pool = unsafe { text_in(self.pool, "pool") }?.to_owned();
        // SAFETY: the caller supplies listener_count readable records.
        let listeners = unsafe { array(self.listeners, self.listener_count, "invalid listeners") }
            .map_err(|error| invalid(error.to_string()))?;
        let listeners = listeners
            .iter()
            .map(|listener| {
                // SAFETY: each listener names readable strings.
                Ok(unsafe {
                    (
                        text_in(listener.authority, "listener authority")?.to_owned(),
                        text_in(listener.virtual_server, "virtual server")?.to_owned(),
                    )
                })
            })
            .collect::<Outcome<_>>()?;
        Ok(blocking::Cohort { pool, listeners })
    }
}

/// A DNS wide IP with two cohorts.
#[repr(C)]
pub struct ServingPathInput {
    name: *const c_char,
    dns: *const c_char,
    wide_ip: *const c_char,
    cohorts: [CohortInput; 2],
}

impl ServingPathInput {
    unsafe fn read(&self) -> Outcome<blocking::ServingPath> {
        let [blue, green] = &self.cohorts;
        // SAFETY: the caller provides legible strings and arrays.
        unsafe {
            Ok(blocking::ServingPath {
                name: text_in(self.name, "serving path name")?.to_owned(),
                dns: text_in(self.dns, "DNS authority")?.to_owned(),
                wide_ip: text_in(self.wide_ip, "wide IP")?.to_owned(),
                cohorts: [blue.read()?, green.read()?],
            })
        }
    }
}

/// An estate that shares the adaptor's connections and journal.
pub struct EstateHandle {
    estate: blocking::Estate,
    caller_rules: bool,
}

impl EstateHandle {
    pub(super) const fn estate(&self) -> &blocking::Estate {
        &self.estate
    }
}

/// The result of a load for each device of an estate.
pub struct EstateViews(Vec<DeviceResult>);

struct DeviceResult {
    authority: CString,
    view: Option<Box<ViewHandle>>,
    error: Option<ErrorHandle>,
}

/// Loads fresh views of the same objects from every device.
///
/// # Safety
/// The options and each text, key and array that they point at are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_load(
    estate: Option<&EstateHandle>,
    options: Option<&LoadOptions>,
    out: Out<'_, Option<Box<EstateViews>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises readable options and pointed-to data.
    unsafe { bigip_estate_load_kept(estate, options, 0, out, error) }
}

/// Loads the same objects from every device and permits cached answers younger
/// than the given limit.
///
/// # Safety
/// The options and each text, key and array that they point at are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_load_kept(
    estate: Option<&EstateHandle>,
    options: Option<&LoadOptions>,
    max_age_ms: u64,
    out: Out<'_, Option<Box<EstateViews>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let estate = estate.ok_or_else(|| invalid("missing estate"))?;
        let options = options.ok_or_else(|| invalid("missing options"))?;
        // SAFETY: the caller promises readable options.
        let read = unsafe { options.read() }?;
        let estate = estate.estate.clone();
        let max_age = Duration::from_millis(max_age_ms);
        let found = wait(
            options.call,
            || None,
            move |call| Ok::<_, bigip_control::Error>(estate.load_kept(call, read, max_age)),
        )?;
        let results = found.into_iter().map(|(authority, result)| {
            let (view, error) = match result {
                Ok(view) => (Some(Box::new(ViewHandle::new(&view))), None),
                Err(error) => (None, Some(ErrorHandle::from(&error))),
            };
            let authority = text(&authority);
            DeviceResult {
                authority,
                view,
                error,
            }
        });
        Ok(EstateViews(results.collect()))
    })
}

/// The number of devices.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_views_count(views: Option<&EstateViews>) -> usize {
    views.map_or(0, |views| views.0.len())
}

/// The authority of a device, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_views_authority_at(
    views: Option<&EstateViews>,
    index: usize,
) -> *const c_char {
    borrowed(views.and_then(|views| Some(&views.0.get(index)?.authority)))
}

/// Takes the view of a device, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_views_take(
    views: Option<&mut EstateViews>,
    index: usize,
) -> Option<Box<ViewHandle>> {
    views?.0.get_mut(index)?.view.take()
}

/// The error of a device that failed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_views_error_at(
    views: Option<&EstateViews>,
    index: usize,
) -> Option<&ErrorHandle> {
    views?.0.get(index)?.error.as_ref()
}

/// Frees the results and the views that nobody took. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_views_free(_: Option<Box<EstateViews>>) {}

/// The draft of a stage.
pub struct EstateTransactionHandle {
    tx: Arc<Mutex<Option<blocking::EstateTransaction>>>,
    id: CString,
    caller_rules: bool,
}

/// A prepared stage. Commit or stop consumes the prepared state.
pub struct PreparedEstateHandle {
    prepared: Arc<Mutex<Option<blocking::PreparedEstate>>>,
    id: CString,
}

fn lock<T>(value: &Mutex<T>) -> Outcome<MutexGuard<'_, T>> {
    value.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => busy(),
        TryLockError::Poisoned(_) => Problem::new(
            Class::Internal,
            "bigip.estate.panic",
            "an estate call panicked while it held the draft",
        )
        .into(),
    })
}

fn busy() -> bigip_control::Error {
    Problem::new(
        Class::Conflict,
        "bigip.transaction.busy",
        "another call uses this estate transaction",
    )
    .into()
}

struct DraftLoan<'a> {
    slot: &'a Mutex<Option<blocking::EstateTransaction>>,
    tx: Option<blocking::EstateTransaction>,
}

impl Drop for DraftLoan<'_> {
    fn drop(&mut self) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = self.tx.take();
    }
}

fn with_draft<T>(
    slot: &Mutex<Option<blocking::EstateTransaction>>,
    work: impl FnOnce(&mut blocking::EstateTransaction) -> Outcome<T>,
) -> Outcome<T> {
    let tx = lock(slot)?.take().ok_or_else(busy)?;
    let mut loan = DraftLoan { slot, tx: Some(tx) };
    work(loan.tx.as_mut().expect("the loan holds the draft"))
}

fn status_json(status: EstateStatus) -> Json {
    let mut result = json!({
        "id": status.id,
        "state": status.state.as_str(),
        "epoch": status.epoch,
        "decided": status.decided,
        "participants": status.participants.into_iter().map(|(name, phase)| json!({
            "name": name, "phase": phase.as_str()
        })).collect::<Vec<_>>(),
        "first_failure": status.first_failure.map(|(name, code, message)| json!({
            "name": name, "code": code, "message": message
        })),
    });
    if let Some(approval) = status.workload_approval {
        result["workload_approval"] = json!(approval);
    }
    if !status.sync_groups.is_empty() {
        result["config_sync"] = json!(status.sync_groups);
    }
    if let Some(closed) = status.closed {
        result["closed"] = json!(closed);
    }
    result
}

fn outcomes_json(outcomes: Vec<(String, blocking::CommitOutcome)>) -> Json {
    Json::Array(
        outcomes
            .into_iter()
            .map(|(name, outcome)| {
                json!({
                    "name": name,
                    "run": outcome.run().id(),
                    "committed": outcome.is_committed(),
                    "attempt": outcome.attempt(),
                    "audit": outcome.audit(),
                })
            })
            .collect(),
    )
}

fn cohort_json(cohort: blocking::Cohort) -> Json {
    json!({
        "pool": cohort.pool,
        "listeners": cohort.listeners.into_iter().map(|(authority, virtual_server)| json!({
            "authority": authority, "virtual_server": virtual_server
        })).collect::<Vec<_>>(),
    })
}

/// Opens an estate over an adaptor and its serving paths. No device I/O.
///
/// # Safety
/// The arrays and each non-null text pointer are readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_open(
    adaptor: Option<&AdaptorHandle>,
    paths: *const ServingPathInput,
    count: usize,
    out: Out<'_, Option<Box<EstateHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises readable path records. There are no rules.
    unsafe { bigip_estate_open_with_rules(adaptor, paths, count, ptr::null(), 0, out, error) }
}

/// Opens an estate with named caller rules and optional serving paths.
///
/// # Safety
/// The arrays, referenced rule handles and each non-null text pointer are readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_open_with_rules(
    adaptor: Option<&AdaptorHandle>,
    paths: *const ServingPathInput,
    count: usize,
    rules: *const Option<&RuleHandle>,
    rule_count: usize,
    out: Out<'_, Option<Box<EstateHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?;
        // SAFETY: the caller promises readable arrays and strings.
        let rules = unsafe { array(rules, rule_count, "invalid estate rules") }
            .map_err(|error| invalid(error.to_string()))?;
        let mut rule_names = BTreeSet::new();
        let mut caller_rules = false;
        let rules = rules
            .iter()
            .map(|rule| {
                let rule = rule.ok_or_else(|| invalid("missing estate rule"))?;
                if !rule_names.insert(rule.name.as_str()) {
                    return Err(invalid("estate rule names must be distinct"));
                }
                caller_rules |= rule.caller_thread;
                Ok((rule.name.clone(), Arc::clone(&rule.rule)))
            })
            .collect::<Outcome<_>>()?;
        // SAFETY: the caller promises readable arrays and strings.
        let paths = unsafe { array(paths, count, "invalid serving paths") }
            .map_err(|error| invalid(error.to_string()))?;
        let paths = paths
            .iter()
            // SAFETY: the path members come from the caller's readable input.
            .map(|path| unsafe { path.read() })
            .collect::<Outcome<Vec<_>>>()?;
        let mut names = BTreeSet::new();
        let mut selectors = BTreeSet::new();
        for path in &paths {
            if path.name.is_empty()
                || !names.insert(path.name.as_str())
                || !selectors.insert((path.dns.as_str(), path.wide_ip.as_str()))
                || path.cohorts[0].pool == path.cohorts[1].pool
            {
                return Err(invalid(
                    "serving paths require distinct names, wide IPs and cohorts",
                ));
            }
            adaptor.0.device(&path.dns)?;
            for cohort in &path.cohorts {
                for (authority, _) in &cohort.listeners {
                    adaptor.0.device(authority)?;
                }
            }
        }
        Ok(EstateHandle {
            estate: blocking::Estate::new(adaptor.0.clone(), rules).serving(paths),
            caller_rules,
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_free(_: Option<Box<EstateHandle>>) {}

/// Creates a draft with participants in stage order. No device I/O.
///
/// # Safety
/// The authorities and each non-null text pointer are readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_transaction(
    estate: Option<&EstateHandle>,
    release: *const c_char,
    stage: *const c_char,
    authorities: *const *const c_char,
    count: usize,
    policy: *const c_char,
    out: Out<'_, Option<Box<EstateTransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let estate = estate.ok_or_else(|| invalid("missing estate"))?;
        // SAFETY: the caller promises readable arrays and strings.
        let (release, name, devices) = unsafe {
            (
                text_in(release, "release")?,
                text_in(stage, "stage")?,
                texts_in(authorities, count)?,
            )
        };
        if [release, name]
            .iter()
            .any(|name| name.is_empty() || name.contains('/'))
        {
            return Err(invalid(
                "release and stage must be non-empty names without a slash",
            ));
        }
        if devices.is_empty() || devices.iter().collect::<BTreeSet<_>>().len() != devices.len() {
            return Err(invalid(
                "a stage requires a non-empty list of distinct authorities",
            ));
        }
        let policy = if policy.is_null() {
            ReleasePolicy::default()
        } else {
            // SAFETY: a non-null policy is a readable string.
            ReleasePolicy::parse(unsafe { text_in(policy, "release policy") }?)
                .ok_or_else(|| invalid("release policy must be revert, hold or retry"))?
        };
        let mut tx = estate.estate.transaction(
            release,
            &Stage {
                name: name.to_owned(),
                devices,
            },
        );
        tx.policy(policy);
        tx.edit_each(|_, _| {})?;
        Ok(EstateTransactionHandle {
            id: text(&tx.id()),
            tx: Arc::new(Mutex::new(Some(tx))),
            caller_rules: estate.caller_rules,
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_free(_: Option<Box<EstateTransactionHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_id(
    tx: Option<&EstateTransactionHandle>,
) -> *const c_char {
    borrowed(tx.map(|tx| &tx.id))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_use_draft(
    tx: Option<&EstateTransactionHandle>,
    participant: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing estate transaction"))?;
        let participant = participant.ok_or_else(|| invalid("missing participant draft"))?;
        let participant = participant.draft()?;
        with_draft(&tx.tx, |tx| tx.use_draft(&participant))
    })
}

/// Compiles a native workload for the selected stage authorities. No I/O.
///
/// # Safety
/// The document and placement pointers are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_transaction_use_workload(
    tx: Option<&EstateTransactionHandle>,
    document: *const c_char,
    placement: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing estate transaction"))?;
        // SAFETY: the caller supplies readable strings for this call.
        let (document, placement) = unsafe {
            (
                text_in(document, "native workload document")?,
                text_in(placement, "placement")?,
            )
        };
        let workloads = workload_plans(document, placement)?;
        with_draft(&tx.tx, |tx| tx.use_workload(&workloads))
    })
}

/// Compiles a native workload with a host's management scope for scoped recovery.
///
/// # Safety
/// The document, placement and scope pointers are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_transaction_use_scoped_workload(
    tx: Option<&EstateTransactionHandle>,
    document: *const c_char,
    placement: *const c_char,
    scope: *const c_char,
    accept_irreversible: bool,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing estate transaction"))?;
        // SAFETY: the caller supplies readable strings for this call.
        let (document, placement, scope) = unsafe {
            (
                text_in(document, "native workload document")?,
                text_in(placement, "placement")?,
                text_in(scope, "workload scope")?,
            )
        };
        let workloads = workload_plans(document, placement)?;
        with_draft(&tx.tx, |tx| {
            tx.use_scoped_workload(&workloads, scope.into(), accept_irreversible)
        })
    })
}

fn workload_plans(
    document: &str,
    placement: &str,
) -> Outcome<std::collections::BTreeMap<String, bigip_control::application::native::Workload>> {
    let placement = serde_json::from_str::<Placement>(placement)
        .map_err(|_| invalid("expected a JSON mapping of workload roles to authorities"))?;
    Ok(compile_estate(&Document::parse(document)?, &placement)?)
}

/// Prepares and commits using the exact reviewed participant preview digest.
///
/// # Safety
/// The approval pointer is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_transaction_commit_approved_workload(
    tx: Option<&EstateTransactionHandle>,
    approval: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        // SAFETY: the caller supplies a readable string.
        let approval = unsafe { text_in(approval, "workload approval digest") }?.to_owned();
        transaction_io(tx, call, move |tx, call| {
            tx.prepare_approved_workload(call, &approval)?
                .commit(&Call::new())
                .map(outcomes_json)
        })
    })
}

/// Reads a scoped workload stage's status from the journal.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_workload_status(
    tx: Option<&EstateTransactionHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing estate transaction"))?;
        with_draft(&tx.tx, |tx| {
            Ok(tx.workload_status()?.map_or(Json::Null, status_json))
        })
    })
}

/// Recovers a scoped workload stage after checking its intent.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_recover_workload(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        transaction_io(tx, call, |tx, call| {
            Ok(tx.recover_workload(call)?.map_or(Json::Null, status_json))
        })
    })
}

fn transaction_io<T: Send + 'static>(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    work: impl FnOnce(&mut blocking::EstateTransaction, &Call) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let tx = tx.ok_or_else(|| invalid("missing estate transaction"))?;
    let (inner, id) = (Arc::clone(&tx.tx), tx.id.to_string_lossy().into_owned());
    if tx.caller_rules {
        return with_call_budget(call, &id, |call| with_draft(&inner, |tx| work(tx, call)));
    }
    let (budget, target) = (call.cloned(), id.clone());
    wait(
        call,
        move || Some(id),
        move |_| {
            with_call_budget(budget.as_ref(), &target, |call| {
                with_draft(&inner, |tx| work(tx, call))
            })
        },
    )
}

type StagePreview = (
    blocking::EstateGuarantee,
    blocking::EstatePreview,
    Option<String>,
);

/// The guarantee, the previews and the digest of a scoped workload.
fn stage_preview(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
) -> Outcome<StagePreview> {
    transaction_io(tx, call, |tx, call| {
        let guarantee = tx.guarantee();
        let preview = tx.preview_with_sync(call)?;
        let approval = tx
            .has_workload_scope()
            .then(|| tx.workload_approval(&preview.participants))
            .transpose()?;
        Ok((guarantee, preview, approval))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_preview(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let (guarantee, preview, approval) = stage_preview(tx, call)?;
        let guarantee = match guarantee {
            blocking::EstateGuarantee::MixedVersions { order } => {
                json!({"kind": "mixed-versions", "order": order})
            }
            blocking::EstateGuarantee::AtomicForTraffic { paths } => {
                json!({"kind": "atomic-for-traffic", "paths": paths})
            }
        };
        let participants = preview
            .participants
            .into_iter()
            .map(|(name, preview)| json!({"name": name, "preview": preview.to_json()}))
            .collect::<Vec<_>>();
        let mut result = json!({"guarantee": guarantee, "participants": participants});
        if let Some(approval) = approval {
            result["approval"] = json!(approval);
        }
        if !preview.config_sync.is_empty() {
            let evidence: std::collections::BTreeMap<_, _> =
                preview.config_sync.into_iter().collect();
            result["config_sync"] = json!(evidence);
        }
        Ok(result)
    })
}

/// As `bigip_estate_transaction_preview`, as a struct with the preview of
/// each device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_stage_preview_read(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<Report<CStagePreview>>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let (guarantee, preview, approval) = stage_preview(tx, call)?;
        report::stage_preview(&guarantee, &preview, approval.as_deref())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_cohorts(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        transaction_io(tx, call, |tx, call| {
            Ok(Json::Array(
                tx.cohorts(call)?
                    .into_iter()
                    .map(|plan| {
                        json!({
                            "path": plan.path, "dns": plan.dns,
                            "live": cohort_json(plan.live), "idle": cohort_json(plan.idle),
                        })
                    })
                    .collect(),
            ))
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_prepare(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<PreparedEstateHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let prepared = transaction_io(tx, call, blocking::EstateTransaction::prepare)?;
        Ok(PreparedEstateHandle {
            id: text(prepared.id()),
            prepared: Arc::new(Mutex::new(Some(prepared))),
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_commit(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        transaction_io(tx, call, |tx, call| {
            tx.prepare(call)?.commit(&Call::new()).map(outcomes_json)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_estate_id(
    prepared: Option<&PreparedEstateHandle>,
) -> *const c_char {
    borrowed(prepared.map(|prepared| &prepared.id))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_estate_free(_: Option<Box<PreparedEstateHandle>>) {}

fn prepared_io(
    prepared: Option<&PreparedEstateHandle>,
    call: Option<&CallHandle>,
    work: impl FnOnce(blocking::PreparedEstate) -> Outcome<Json> + Send + 'static,
) -> Outcome<Json> {
    let prepared = prepared.ok_or_else(|| invalid("missing prepared estate"))?;
    let (inner, id) = (
        Arc::clone(&prepared.prepared),
        prepared.id.to_string_lossy().into_owned(),
    );
    wait(
        call,
        move || Some(id),
        move |_| {
            let prepared = lock(&inner)?.take().ok_or_else(|| {
                Problem::new(
                    Class::Conflict,
                    "bigip.prepare.done",
                    "the prepared estate was committed or stopped already",
                )
            })?;
            work(prepared)
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_estate_commit(
    prepared: Option<&PreparedEstateHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        prepared_io(prepared, call, |prepared| {
            prepared.commit(&Call::new()).map(outcomes_json)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_estate_stop(
    prepared: Option<&PreparedEstateHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        prepared_io(prepared, call, |prepared| prepared.stop().map(status_json))
    })
}

/// Binds a previous group revision and its writer to the stage draft.
///
/// # Safety
/// The writer and audit are readable C strings. A non-null traffic group is a
/// readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_transaction_sync_group(
    tx: Option<&EstateTransactionHandle>,
    writer: *const c_char,
    audit: *const c_char,
    traffic_group: *const c_char,
    accept_receiving_save: bool,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing estate draft"))?;
        // SAFETY: the caller provides readable strings.
        let writer = unsafe { text_in(writer, "ConfigSync writer") }?;
        // SAFETY: the caller provides readable strings.
        let audit = unsafe { text_in(audit, "ConfigSync prior revision") }?;
        let audit = serde_json::from_str(audit).map_err(|error| invalid(error.to_string()))?;
        let traffic = if traffic_group.is_null() {
            None
        } else {
            // SAFETY: the caller provides a readable non-null string.
            Some(unsafe { text_in(traffic_group, "traffic group") }?.into())
        };
        with_draft(&tx.tx, |draft| {
            draft.sync_group(writer, audit, traffic, accept_receiving_save)
        })
    })
}

/// Reads the prior group evidence of a stage draft as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_transaction_sync_preview(
    tx: Option<&EstateTransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        transaction_io(tx, call, |tx, call| {
            let evidence: std::collections::BTreeMap<_, _> =
                tx.preview_sync_groups(call)?.into_iter().collect();
            Ok(json!(evidence))
        })
    })
}

/// Previews a manual `ConfigSync` push specified by JSON.
///
/// # Safety
/// The intent is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_config_sync_preview(
    estate: Option<&EstateHandle>,
    intent: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller supplies a readable intent.
    let intent = unsafe { text_in(intent, "ConfigSync intent") };
    json_out(out, error, || {
        let estate = estate
            .ok_or_else(|| invalid("missing estate"))?
            .estate
            .clone();
        let intent = serde_json::from_str(intent?).map_err(|error| invalid(error.to_string()))?;
        let preview = wait(
            call,
            || None,
            move |call| estate.preview_config_sync(call, &intent),
        )?;
        let mut result = json!(preview);
        result["ready"] = preview.ready().into();
        Ok(result)
    })
}

/// Applies or resumes a manual `ConfigSync` push specified by JSON.
///
/// # Safety
/// The request ID and intent are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_config_sync_apply(
    estate: Option<&EstateHandle>,
    request: *const c_char,
    intent: *const c_char,
    accept_receiving_save: bool,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller supplies readable strings.
    let request = unsafe { text_in(request, "ConfigSync request ID") };
    // SAFETY: the caller supplies readable strings.
    let intent = unsafe { text_in(intent, "ConfigSync intent") };
    json_out(out, error, || {
        let estate = estate
            .ok_or_else(|| invalid("missing estate"))?
            .estate
            .clone();
        let request = request?.to_owned();
        let intent = serde_json::from_str(intent?).map_err(|error| invalid(error.to_string()))?;
        let result = wait(
            call,
            || None,
            move |call| estate.apply_config_sync(call, &request, &intent, accept_receiving_save),
        )?;
        Ok(json!(result))
    })
}

/// Reads the journalled `ConfigSync` request, or returns JSON null.
///
/// # Safety
/// The request ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_config_sync_status(
    estate: Option<&EstateHandle>,
    request: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller supplies a readable request ID.
    let request = unsafe { text_in(request, "ConfigSync request ID") };
    json_out(out, error, || {
        let estate = estate
            .ok_or_else(|| invalid("missing estate"))?
            .estate
            .clone();
        let request = request?.to_owned();
        let result = wait(call, || None, move |_| estate.config_sync_status(&request))?;
        Ok(json!(result))
    })
}

/// Returns the status of an estate transaction as JSON.
///
/// # Safety
/// The ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_status(
    estate: Option<&EstateHandle>,
    id: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let estate = estate
            .ok_or_else(|| invalid("missing estate"))?
            .estate
            .clone();
        // SAFETY: the caller promises a readable string.
        let id = unsafe { text_in(id, "estate transaction ID") }?.to_owned();
        wait(call, || None, move |_| estate.status(&id)).map(status_json)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_recover(
    estate: Option<&EstateHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let estate = estate
            .ok_or_else(|| invalid("missing estate"))?
            .estate
            .clone();
        let statuses = wait(call, || None, move |call| estate.recover(call))?;
        Ok(Json::Array(statuses.into_iter().map(status_json).collect()))
    })
}

/// Ends a stage that no recovery can finish, and returns its status as
/// JSON.
///
/// # Safety
/// The ID, the actor and the reason are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_close(
    estate: Option<&EstateHandle>,
    id: *const c_char,
    actor: *const c_char,
    reason: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let estate = estate
            .ok_or_else(|| invalid("missing estate"))?
            .estate
            .clone();
        // SAFETY: the caller promises readable strings.
        let id = unsafe { text_in(id, "estate transaction ID") }?.to_owned();
        // SAFETY: as above.
        let actor = unsafe { text_in(actor, "actor") }?.to_owned();
        // SAFETY: as above.
        let reason = unsafe { text_in(reason, "reason") }?.to_owned();
        wait(
            call,
            || None,
            move |call| estate.close(call, &id, &actor, &reason),
        )
        .map(status_json)
    })
}
