// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Projected REST inventory and its borrowed observations.

use std::ffi::{CString, c_char};
use std::num::NonZeroUsize;
use std::time::SystemTime;

use bigip_control::{
    Kind, Value,
    inventory::{
        Continuation, FieldMatch, Inventory, LinkReason, ProjectedSnapshot, Query,
        RouteDomainMatch, SearchCriterion, SearchQuery,
    },
    managed::{InventoryRequest, ProjectedInventory},
};
use bigip_control_protocol::adaptor::{raw, session::Session};

use crate::ffi::{Out, array};

use super::call::with_call_budget;
use super::error::{Outcome, borrowed, done, invalid, status, text};
use super::key::KeyHandle;
use super::raw::{On, RawResult};
use super::value::{
    CValue, VALUE_ADDRESS, VALUE_ENDPOINT, VALUE_LIST, optional, text_in, texts_in, value_in,
};
use super::view::{ObservationHandle, ViewHandle, bigip_view_get};
use super::{CallHandle, DriverHandle, ErrorOut, ProvidersHandle};

#[repr(C)]
pub struct CInventoryRequest {
    authority: *const c_char,
    kind: *const c_char,
    partition: *const c_char,
    fields: *const *const c_char,
    field_count: usize,
    page_size: usize,
    max_rows: usize,
}

pub struct InventoryHandle {
    authority: CString,
    member: CString,
    version: CString,
    build: CString,
    read_at_ms: u64,
    rows: Vec<ObservationHandle>,
    capture: ProjectedInventory,
}

impl From<ProjectedInventory> for InventoryHandle {
    fn from(result: ProjectedInventory) -> Self {
        let read_at_ms = result
            .read_at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |time| {
                u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
            });
        Self {
            authority: text(&result.authority),
            member: text(&result.identity.member),
            version: text(&result.identity.version),
            build: text(&result.identity.build),
            read_at_ms,
            rows: result
                .observations
                .iter()
                .map(ObservationHandle::new)
                .collect(),
            capture: result,
        }
    }
}

// SAFETY: the caller must supply readable strings and a valid counted field array.
unsafe fn request_of(request: &CInventoryRequest) -> RawResult<InventoryRequest> {
    // SAFETY: the C request has live strings and fields for the duration of this conversion.
    let (authority, kind, partition, fields) = unsafe {
        (
            text_in(request.authority, "inventory authority")?,
            text_in(request.kind, "inventory kind")?,
            text_in(request.partition, "inventory partition")?,
            texts_in(request.fields, request.field_count)?,
        )
    };
    Ok(InventoryRequest {
        authority: authority.into(),
        kind: Kind::new(kind),
        partition: partition.into(),
        fields: fields.into_iter().collect(),
        page_size: NonZeroUsize::new(request.page_size)
            .ok_or_else(|| invalid("inventory page size must be positive"))?,
        max_rows: NonZeroUsize::new(request.max_rows)
            .ok_or_else(|| invalid("inventory row budget must be positive"))?,
    })
}

/// Reads a bounded field projection from a native REST driver.
///
/// # Safety
/// Every string in the request and its counted field array must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_inventory_rest(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    request: Option<&CInventoryRequest>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventoryHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    On {
        driver,
        providers,
        call,
    }
    .read_map(
        out,
        error,
        || {
            let request = request.ok_or_else(|| invalid("missing inventory request"))?;
            // SAFETY: the caller supplies readable text and a valid counted array.
            let request = unsafe { request_of(request)? };
            Ok(move |session: &Session| Ok(session.rest_inventory(&request)?))
        },
        InventoryHandle::from,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_free(_: Option<Box<InventoryHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_authority(
    inventory: Option<&InventoryHandle>,
) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.authority))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_member(
    inventory: Option<&InventoryHandle>,
) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.member))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_version(
    inventory: Option<&InventoryHandle>,
) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.version))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_build(inventory: Option<&InventoryHandle>) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.build))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_read_at_ms(inventory: Option<&InventoryHandle>) -> u64 {
    inventory.map_or(0, |inventory| inventory.read_at_ms)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_count(inventory: Option<&InventoryHandle>) -> usize {
    inventory.map_or(0, |inventory| inventory.rows.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_at(
    inventory: Option<&InventoryHandle>,
    index: usize,
) -> Option<&ObservationHandle> {
    inventory.and_then(|inventory| inventory.rows.get(index))
}

/// One immutable view assembled from independent projected captures.
pub struct InventorySnapshotHandle {
    projected: ProjectedSnapshot,
    view: ViewHandle,
    member: CString,
    version: CString,
    build: CString,
    read_at_ms: u64,
}

impl From<ProjectedSnapshot> for InventorySnapshotHandle {
    fn from(projected: ProjectedSnapshot) -> Self {
        let identity = projected.identity();
        let view = projected.snapshot().view();
        Self {
            member: text(&identity.member),
            version: text(&identity.version),
            build: text(&identity.build),
            read_at_ms: view
                .read_at()
                .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |time| {
                    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
                }),
            view: ViewHandle::new(view),
            projected,
        }
    }
}

/// Captures related REST collections on one cancellable native wait.
/// # Safety
/// The requests array and every counted string in it must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_inventory_snapshot_rest(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    requests: *const CInventoryRequest,
    count: usize,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventorySnapshotHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    On {
        driver,
        providers,
        call,
    }
    .run(
        out,
        error,
        || {
            // SAFETY: the caller supplies the counted array and live strings.
            let requests = unsafe { array(requests, count, "invalid inventory projection list") }
                .map_err(|error| invalid(error.to_string()))?;
            if requests.is_empty() {
                return Err(invalid("an inventory snapshot needs a capture").into());
            }
            requests
                .iter()
                .map(|request| {
                    // SAFETY: each request borrows the caller's readable strings and counted fields.
                    unsafe { request_of(request) }
                })
                .collect::<RawResult<Vec<_>>>()
        },
        |driver, providers, gate, requests| {
            let session = raw::session(driver, providers, gate)?;
            let captures = requests
                .iter()
                .map(|request| session.rest_inventory(request))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(
                ProjectedSnapshot::new(gate.call(), captures)
                    .map_err(bigip_control::Error::from)?,
            )
        },
        InventorySnapshotHandle::from,
    )
}

/// Assembles projected captures without making device requests.
///
/// # Safety
/// The caller supplies a readable array of `count` live inventory handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_inventory_snapshot_new(
    captures: *const Option<&InventoryHandle>,
    count: usize,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventorySnapshotHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        with_call_budget(call, "inventory snapshot", |call| {
            // SAFETY: the C caller supplies the counted array and live handles.
            let sources = unsafe { array(captures, count, "invalid inventory capture list") }
                .map_err(|error| invalid(error.to_string()))?;
            let captures = sources
                .iter()
                .map(|source| {
                    call.check()?;
                    let source = source.ok_or_else(|| invalid("missing inventory capture"))?;
                    Ok(source.capture.clone())
                })
                .collect::<super::error::Outcome<Vec<_>>>()?;
            let projected = ProjectedSnapshot::new(call, captures)?;
            let snapshot = InventorySnapshotHandle::from(projected);
            call.check()?;
            Ok(snapshot)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_free(_: Option<Box<InventorySnapshotHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_view(
    snapshot: Option<&InventorySnapshotHandle>,
) -> Option<&ViewHandle> {
    snapshot.map(|snapshot| &snapshot.view)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_member(
    snapshot: Option<&InventorySnapshotHandle>,
) -> *const c_char {
    borrowed(snapshot.map(|value| &value.member))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_version(
    snapshot: Option<&InventorySnapshotHandle>,
) -> *const c_char {
    borrowed(snapshot.map(|value| &value.version))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_build(
    snapshot: Option<&InventorySnapshotHandle>,
) -> *const c_char {
    borrowed(snapshot.map(|value| &value.build))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_read_at_ms(
    snapshot: Option<&InventorySnapshotHandle>,
) -> u64 {
    snapshot.map_or(0, |value| value.read_at_ms)
}

/// The outcome of a link lookup in a pinned view.
#[repr(C)]
pub enum InventoryLink {
    Resolved,
    NotConfigured,
    NotFound,
    NotLoaded,
}

/// Resolves a direct link in the snapshot without making device requests.
///
/// # Safety
/// The field is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_inventory_snapshot_link<'a>(
    snapshot: Option<&'a InventorySnapshotHandle>,
    source: Option<&KeyHandle>,
    field: *const c_char,
    out: Out<'_, Option<&'a ObservationHandle>>,
    reason: Out<'_, InventoryLink>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut observation = None;
    let mut link = InventoryLink::NotLoaded;
    let result = done(error, || {
        let snapshot = snapshot.ok_or_else(|| invalid("missing inventory snapshot"))?;
        let source = source.ok_or_else(|| invalid("missing source key"))?;
        // SAFETY: the C caller supplies a readable string.
        let field = unsafe { text_in(field, "inventory link field") }?;
        link = match snapshot.projected.snapshot().link(&source.key, field) {
            Ok(object) => {
                let key = KeyHandle::new(object.reference().clone());
                observation = bigip_view_get(Some(&snapshot.view), Some(&key));
                if observation.is_none() {
                    return Err(invalid("inventory link target has no observation"));
                }
                InventoryLink::Resolved
            }
            Err(error) => match error.reason {
                LinkReason::NotConfigured => InventoryLink::NotConfigured,
                LinkReason::NotFound => InventoryLink::NotFound,
                LinkReason::NotLoaded => InventoryLink::NotLoaded,
            },
        };
        Ok(())
    });
    if let Some(out) = out {
        out.write(observation);
    }
    if let Some(reason) = reason {
        reason.write(link);
    }
    result
}

#[repr(C)]
pub struct CInventoryQuery {
    kind: *const c_char,
    partition: *const c_char,
    fields: *const *const c_char,
    field_count: usize,
    project_fields: bool,
}

pub struct InventoryScanHandle(Inventory<'static>);

pub struct InventoryPageHandle {
    observations: Vec<ObservationHandle>,
    next: Option<Continuation>,
}

/// Indexes one query over the snapshot without making device requests.
///
/// # Safety
/// Query strings and its counted field array must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_inventory_snapshot_scan(
    snapshot: Option<&InventorySnapshotHandle>,
    request: Option<&CInventoryQuery>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventoryScanHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        with_call_budget(call, "inventory scan", |call| {
            let snapshot = snapshot.ok_or_else(|| invalid("missing inventory snapshot"))?;
            let request = request.ok_or_else(|| invalid("missing inventory query"))?;
            if !request.project_fields && request.field_count != 0 {
                return Err(invalid("inventory fields require project_fields"));
            }
            // SAFETY: the C caller supplies the query strings and field array.
            let (kind, partition, fields) = unsafe {
                (
                    text_in(request.kind, "inventory kind")?,
                    optional(request.partition, "inventory partition")?,
                    request
                        .project_fields
                        .then(|| texts_in(request.fields, request.field_count))
                        .transpose()?,
                )
            };
            let query = Query {
                kind: Kind::new(kind),
                partition: partition.map(str::to_owned),
                fields: fields.map(|fields| fields.into_iter().collect()),
            };
            Ok(InventoryScanHandle(
                snapshot
                    .projected
                    .snapshot()
                    .scan(call, query)?
                    .into_owned(),
            ))
        })
    })
}

#[repr(C)]
struct CInventoryCriterion {
    kind: u32,
    field: *const c_char,
    text: *const c_char,
    value: *const CValue,
    max_edits: u8,
    domain: u32,
    route_domain: u32,
}

#[repr(C)]
pub struct CInventorySearch {
    kind: *const c_char,
    partition: *const c_char,
    criteria: *const CInventoryCriterion,
    criterion_count: usize,
    fields: *const *const c_char,
    field_count: usize,
    project_fields: bool,
}

impl CInventoryCriterion {
    /// # Safety
    /// The caller supplies live C strings and a live tagged value when required.
    unsafe fn parse(&self) -> Outcome<SearchCriterion> {
        // SAFETY: strings are borrowed from the caller.
        let text = || unsafe { text_in(self.text, "inventory search text") };
        // SAFETY: strings are borrowed from the caller.
        let field = || unsafe { text_in(self.field, "inventory search field") };
        Ok(match self.kind {
            0 => SearchCriterion::Name {
                text: text()?.into(),
                max_edits: self.max_edits,
            },
            6 => SearchCriterion::Address {
                // SAFETY: the specified field is a readable C string.
                field: unsafe { optional(self.field, "inventory search field") }?
                    .map(str::to_owned),
                ip: text()?
                    .parse()
                    .map_err(|_| invalid("invalid inventory search IP"))?,
                route_domain: match self.domain {
                    0 => RouteDomainMatch::Any,
                    1 => RouteDomainMatch::Unqualified,
                    2 => RouteDomainMatch::Exact(self.route_domain),
                    _ => return Err(invalid("invalid inventory route-domain selector")),
                },
            },
            1..=5 => SearchCriterion::Field {
                field: field()?.into(),
                test: match self.kind {
                    1 => {
                        // SAFETY: equality needs a readable tagged value.
                        let value = unsafe { self.value.as_ref() }
                            .ok_or_else(|| invalid("missing inventory comparison value"))?;
                        // SAFETY: the referenced value and its recursive items are readable.
                        FieldMatch::Equals(unsafe { search_value(value) }?)
                    }
                    2 => FieldMatch::TextContains(text()?.into()),
                    3 => FieldMatch::OpaqueContains(text()?.into()),
                    4 => FieldMatch::Null,
                    _ => FieldMatch::Unset,
                },
            },
            _ => return Err(invalid("invalid inventory search criterion")),
        })
    }
}

/// # Safety
/// The tagged value and any referenced texts or items are readable.
unsafe fn search_value(value: &CValue) -> Outcome<Value> {
    match value.kind {
        VALUE_ADDRESS => {
            // SAFETY: the tagged address carries a readable string.
            let text = unsafe { text_in(value.text, "inventory comparison address") }?;
            Ok(Value::Address(text.parse().map_err(|_| {
                invalid("invalid inventory comparison address")
            })?))
        }
        VALUE_ENDPOINT => {
            // SAFETY: the tagged endpoint carries a readable string.
            let text = unsafe { text_in(value.text, "inventory comparison endpoint") }?;
            Ok(Value::Endpoint(text.parse().map_err(|_| {
                invalid("invalid inventory comparison endpoint")
            })?))
        }
        VALUE_LIST => {
            // SAFETY: the tagged list points to its readable items.
            let items = unsafe {
                array(
                    value.items,
                    value.count,
                    "invalid inventory comparison list",
                )
            }
            .map_err(|error| invalid(error.to_string()))?;
            items
                .iter()
                .map(|item| {
                    // SAFETY: the tagged list contains live values, as above.
                    unsafe { search_value(item) }
                })
                .collect::<Outcome<Vec<_>>>()
                .map(Value::List)
        }
        // SAFETY: the caller supplies the input value and its referenced strings.
        _ => unsafe { value_in(value) }?.ok_or_else(|| invalid("use the explicit null comparison")),
    }
}

/// Searches retained inventory evidence using typed predicates.
/// # Safety
/// The query and its counted arrays, values and texts must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_inventory_snapshot_search(
    snapshot: Option<&InventorySnapshotHandle>,
    request: Option<&CInventorySearch>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventoryScanHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        with_call_budget(call, "inventory search", |call| {
            let snapshot = snapshot.ok_or_else(|| invalid("missing inventory snapshot"))?;
            let request = request.ok_or_else(|| invalid("missing inventory search query"))?;
            if !request.project_fields && request.field_count != 0 {
                return Err(invalid("inventory fields require project_fields"));
            }
            // SAFETY: the caller supplies the counted array and each criterion's data.
            let criteria = unsafe {
                array(
                    request.criteria,
                    request.criterion_count,
                    "invalid inventory search predicates",
                )
            }
            .map_err(|error| invalid(error.to_string()))?;
            let criteria = criteria
                .iter()
                .map(|criterion| {
                    call.check()?;
                    // SAFETY: the current criterion and its referenced data are readable.
                    unsafe { criterion.parse() }
                })
                .collect::<Outcome<Vec<_>>>()?;
            // SAFETY: the query borrows readable strings and a counted array.
            let query = unsafe {
                SearchQuery {
                    kind: optional(request.kind, "inventory kind")?.map(Kind::new),
                    partition: optional(request.partition, "inventory partition")?
                        .map(str::to_owned),
                    criteria,
                    fields: request
                        .project_fields
                        .then(|| texts_in(request.fields, request.field_count))
                        .transpose()?
                        .map(|fields| fields.into_iter().collect()),
                }
            };
            Ok(InventoryScanHandle(
                snapshot
                    .projected
                    .snapshot()
                    .search(call, query)?
                    .into_owned(),
            ))
        })
    })
}

/// Searches retained inventory evidence without sending device requests.
/// # Safety
/// Query must be a readable, NUL-terminated UTF-8 search document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_inventory_snapshot_search_json(
    snapshot: Option<&InventorySnapshotHandle>,
    query: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventoryScanHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        with_call_budget(call, "inventory search", |call| {
            let snapshot = snapshot.ok_or_else(|| invalid("missing inventory snapshot"))?;
            // SAFETY: the C caller supplies a readable string.
            let query = unsafe { text_in(query, "inventory search query")? };
            let query = bigip_control_protocol::inventory_search::query(query)?;
            Ok(InventoryScanHandle(
                snapshot
                    .projected
                    .snapshot()
                    .search(call, query)?
                    .into_owned(),
            ))
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_scan_free(_: Option<Box<InventoryScanHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_scan_has_coverage(scan: Option<&InventoryScanHandle>) -> bool {
    scan.is_some_and(|scan| scan.0.is_complete())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_scans_share_revision(
    first: Option<&InventoryScanHandle>,
    second: Option<&InventoryScanHandle>,
) -> bool {
    first
        .zip(second)
        .is_some_and(|(first, second)| first.0.revision() == second.0.revision())
}

/// Reads a page of the local scan. A cursor can only resume its original scan.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_scan_page(
    scan: Option<&InventoryScanHandle>,
    limit: usize,
    after: Option<&Continuation>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventoryPageHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        with_call_budget(call, "inventory page", |call| {
            let scan = scan.ok_or_else(|| invalid("missing inventory scan"))?;
            let limit = NonZeroUsize::new(limit)
                .ok_or_else(|| invalid("inventory page size must be positive"))?;
            let page = scan.0.page(call, limit, after)?;
            let mut observations = Vec::with_capacity(page.rows.len());
            for row in page.rows {
                call.check()?;
                observations.push(ObservationHandle::new(&row.to_observation()));
            }
            call.check()?;
            Ok(InventoryPageHandle {
                observations,
                next: page.next,
            })
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_page_free(_: Option<Box<InventoryPageHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_page_count(page: Option<&InventoryPageHandle>) -> usize {
    page.map_or(0, |page| page.observations.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_page_at(
    page: Option<&InventoryPageHandle>,
    index: usize,
) -> Option<&ObservationHandle> {
    page.and_then(|page| page.observations.get(index))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_page_next(
    page: Option<&InventoryPageHandle>,
) -> Option<&Continuation> {
    page.and_then(|page| page.next.as_ref())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_cursor_copy(
    cursor: Option<&Continuation>,
) -> Option<Box<Continuation>> {
    cursor.cloned().map(Box::new)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_cursor_free(_: Option<Box<Continuation>>) {}
