// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The front door in a browser: an adaptor over archives and fixture
//! devices, its devices, views, transactions, runs and outcomes.
//!
//! The browser has no device transport, no thread and no file system. The
//! journal is in memory. Values cross as JSON text, and the module of the
//! browser client makes promises and typed objects of them. An error is the
//! JSON record of the taxonomy, thrown as a string.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, SystemTime};

use bigip_control::blocking::{self, CacheOptions, Driver, ListDriver, ListRule, Providers};
use bigip_control::driver::{
    archive::{self, ArchiveDriver},
    rest::RestDriver,
    tmstat,
};
use bigip_control::inventory::{
    Continuation, Inventory, LinkReason, OwnedSnapshot, ProjectedSnapshot, Query, Snapshot,
};
use bigip_control::stats::{Facet, Reading, SourceId};
use bigip_control::transport::{Connection, file::Bytes};
use bigip_control::{Call, Class, Desired, Error, Kind, ObjectRef, Problem, Read, Value, View};
use bigip_control_protocol::{
    observation::{observation_out, observation_with_classification},
    projected_inventory::read_document,
};
use serde_json::{Value as Json, json};
use wasm_bindgen::prelude::*;

type Outcome<T> = Result<T, Error>;

fn thrown(error: &Error) -> JsValue {
    JsValue::from_str(&bigip_control::record::record(error).to_string())
}

fn invalid(message: impl Into<String>) -> Error {
    Problem::new(Class::Invalid, "bigip.wasm.argument", message).into()
}

fn js<T>(result: Outcome<T>) -> Result<T, JsValue> {
    result.map_err(|e| thrown(&e))
}

fn parse(text: &str, what: &str) -> Outcome<Json> {
    serde_json::from_str(text).map_err(|e| invalid(format!("{what}: {e}")))
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = Date, js_name = now)]
    fn date_now() -> f64;
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the milliseconds of Date.now are a positive whole number"
)]
fn browser_clock() -> Duration {
    Duration::from_millis(date_now().max(0.0) as u64)
}

/// Gives the core the clock of the browser. The module calls it once when it
/// starts.
#[wasm_bindgen(js_name = useBrowserClock)]
pub fn use_browser_clock() {
    bigip_control::clock::set_source(browser_clock);
}

// Values.

fn value_in(value: &Json) -> Outcome<Option<Value>> {
    Ok(Some(match value {
        Json::Null => return Ok(None),
        Json::Bool(flag) => Value::Flag(*flag),
        Json::Number(n) => Value::Integer(
            n.as_i64()
                .ok_or_else(|| invalid(format!("{n} is not a whole number")))?,
        ),
        Json::String(text) => Value::Text(text.as_str().into()),
        Json::Array(items) => Value::List(
            items
                .iter()
                .map(|item| value_in(item)?.ok_or_else(|| invalid("a list has no null")))
                .collect::<Outcome<_>>()?,
        ),
        Json::Object(object) => match (object.get("type"), object.get("value")) {
            (Some(Json::String(kind)), Some(Json::String(text))) if kind == "integer" => {
                Value::Integer(
                    text.parse()
                        .map_err(|_| invalid(format!("{text} is not a whole number")))?,
                )
            }
            _ => return Err(invalid("a value is a flag, a number, a text or a list")),
        },
    }))
}

fn texts(value: &Json, what: &str) -> Outcome<Vec<String>> {
    match value {
        Json::Null => Ok(vec![]),
        Json::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid(format!("{what} has only texts")))
            })
            .collect(),
        _ => Err(invalid(format!("{what} is a list of texts"))),
    }
}

fn path_in(path: &str) -> Outcome<Vec<String>> {
    let path = texts(&parse(path, "path")?, "a path")?;
    if path.is_empty() {
        return Err(invalid("a path has at least one field"));
    }
    Ok(path)
}

// Fixtures and drivers.

/// A device in memory, for tests and rehearsals.
#[wasm_bindgen]
#[derive(Clone, Debug)]
pub struct NativeFixture(bigip_transport_fixture::Device);

#[wasm_bindgen]
impl NativeFixture {
    /// A device with one pool. `members` is JSON: `[["/P/web1:80", 2], …]`.
    ///
    /// # Errors
    /// A record for members that are not pairs of a name and a ratio.
    #[wasm_bindgen(js_name = withPool)]
    pub fn with_pool(pool: &str, members: &str) -> Result<NativeFixture, JsValue> {
        let members = js(parse(members, "members"))?;
        let pairs = members
            .as_array()
            .ok_or_else(|| thrown(&invalid("members is a list of pairs")))?
            .iter()
            .map(|pair| match (pair[0].as_str(), pair[1].as_i64()) {
                (Some(name), Some(ratio)) => Ok((name.to_owned(), ratio)),
                _ => Err(thrown(&invalid("a member is a name and a ratio"))),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let borrowed: Vec<(&str, i64)> = pairs.iter().map(|(n, r)| (n.as_str(), *r)).collect();
        Ok(Self(bigip_transport_fixture::Device::with_pool(
            pool, &borrowed,
        )))
    }

    /// The ratio of a member, or `undefined`.
    #[must_use]
    pub fn ratio(&self, pool: &str, member: &str) -> Option<i64> {
        self.0.ratio(pool, member)
    }

    /// Adds an access profile, applied, with a policy of two items:
    /// `<profile>_ent` with the caption `Start`, and `<profile>_end` with
    /// `Allow`. A change of an item is an apply cycle.
    #[wasm_bindgen(js_name = addPortal)]
    pub fn add_portal(&self, profile: &str) {
        let (entry, end) = (format!("{profile}_ent"), format!("{profile}_end"));
        self.0.add_access_profile(profile, 1);
        self.0.add_access_policy(
            profile,
            &format!("{profile}_ap"),
            &[(&entry, "Start"), (&end, "Allow")],
        );
    }

    /// Adds a virtual server that uses the profile, so traffic uses it.
    pub fn serve(&self, virtual_server: &str, profile: &str) {
        self.0
            .add_virtual(virtual_server, &["/Common/http", profile]);
    }

    /// The profiles of a virtual server.
    #[wasm_bindgen(js_name = virtualProfiles)]
    #[must_use]
    pub fn virtual_profiles(&self, virtual_server: &str) -> Vec<String> {
        self.0.virtual_profiles(virtual_server)
    }

    /// Makes one later request fail, such as `PATCH` on a path that starts with
    /// `/mgmt/tm/ltm/pool`. With `lose_reply` the device applies it and the reply
    /// is lost. If not, the connection fails before the request.
    pub fn fault(&self, method: &str, path: &str, lose_reply: bool) {
        self.0.fault(method, path, lose_reply);
    }

    /// The number of commits that the device applied.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn commits(&self) -> u32 {
        self.0.state().commits
    }
}

/// One driver for a browser authority. It uses an archive, a fixture or a
/// composition of drivers for the same source.
#[wasm_bindgen]
#[derive(Clone, Debug)]
pub struct NativeDriver(Driver);

#[wasm_bindgen]
impl NativeDriver {
    /// Makes a read-only driver from saved SCF, UCS or `QKView` bytes.
    ///
    /// # Errors
    /// The record of the error for an unsupported format name.
    pub fn archive(
        name: &str,
        bytes: &[u8],
        format: Option<String>,
    ) -> Result<NativeDriver, JsValue> {
        let format = js(format
            .map(|format| archive::parse_format(&format))
            .transpose()
            .map_err(Error::from))?;
        let driver = ArchiveDriver::new(Connection::bytes(name, bytes.to_vec()));
        Ok(Self(Driver::archive(&driver, format, None)))
    }

    /// Makes a driver that shares the state of the supplied fixture.
    #[must_use]
    pub fn fixture(fixture: &NativeFixture) -> NativeDriver {
        Self(RestDriver::new(Connection::fixture(fixture.0.clone())).into())
    }

    /// Copies a leaf driver with a distinct name for observations and recovery.
    /// Use stable, unique names when composing drivers of the same kind.
    #[must_use]
    pub fn named(&self, name: &str) -> NativeDriver {
        Self(self.0.clone().named(name))
    }

    /// Combines drivers for one authority using the ordered selection rule.
    /// This call consumes the child handles.
    ///
    /// # Errors
    /// The record of the error for an empty composition.
    pub fn ordered(children: Vec<NativeDriver>) -> Result<NativeDriver, JsValue> {
        if children.is_empty() {
            return Err(thrown(&invalid("give one or more driver children")));
        }
        Ok(Self(
            ListDriver::new(
                children.into_iter().map(|driver| driver.0),
                ListRule::Ordered,
            )
            .into(),
        ))
    }

    /// Wraps a copy of the driver in a configuration cache. Call
    /// `useBrowserClock` before using a cache.
    #[must_use]
    pub fn cached(&self, max_age_ms: u32, max_bytes: usize) -> NativeDriver {
        let options =
            CacheOptions::new(Duration::from_millis(u64::from(max_age_ms))).max_bytes(max_bytes);
        Self(self.0.clone().cached(options))
    }
}

/// Drivers by authority. Supply one per authority, with `NativeDriver.ordered`
/// for an explicit composition. Earlier repeated registrations use the same
/// ordered selection rule.
#[wasm_bindgen]
#[derive(Debug, Default)]
pub struct NativeDrivers(BTreeMap<String, Vec<Driver>>);

#[wasm_bindgen]
impl NativeDrivers {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> NativeDrivers {
        Self::default()
    }

    /// Adds an archive, read-only, from its bytes. `format` is `scf`, `ucs`
    /// or `qkview`. Without it, the contents select the format.
    ///
    /// # Errors
    /// The record of the error for a format with another name.
    #[wasm_bindgen(js_name = addArchive)]
    pub fn add_archive(
        &mut self,
        authority: &str,
        name: &str,
        bytes: &[u8],
        format: Option<String>,
    ) -> Result<(), JsValue> {
        let driver = NativeDriver::archive(name, bytes, format)?;
        self.add_driver(authority, &driver);
        Ok(())
    }

    /// Adds a fixture device. It shares the state of the fixture.
    #[wasm_bindgen(js_name = addFixture)]
    pub fn add_fixture(&mut self, authority: &str, fixture: &NativeFixture) {
        self.add_driver(authority, &NativeDriver::fixture(fixture));
    }

    /// Registers one driver for an authority. The caller retains its handle.
    #[wasm_bindgen(js_name = addDriver)]
    pub fn add_driver(&mut self, authority: &str, driver: &NativeDriver) {
        self.0
            .entry(authority.into())
            .or_default()
            .push(driver.0.clone());
    }
}

// Adaptor and device.

/// An open adaptor, with its journal in memory.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeAdaptor(blocking::Adaptor);

#[wasm_bindgen]
impl NativeAdaptor {
    /// Opens an adaptor for the drivers.
    ///
    /// # Errors
    /// The record of the error.
    pub fn open(drivers: &NativeDrivers) -> Result<NativeAdaptor, JsValue> {
        js(blocking::Adaptor::open(
            drivers
                .0
                .iter()
                .map(|(authority, list)| (authority.as_str(), list.clone())),
            Providers::in_memory(),
        )
        .map(Self))
    }

    /// The device of an authority. No I/O.
    ///
    /// # Errors
    /// The record of the error.
    pub fn device(&self, authority: &str) -> Result<NativeDevice, JsValue> {
        js(self.0.device(authority).map(NativeDevice))
    }

    /// A run by its ID.
    ///
    /// # Errors
    /// The record of the error.
    pub fn run(&self, id: &str) -> Result<NativeRun, JsValue> {
        js(self.0.run(id).map(NativeRun))
    }

    /// Continues each run without an outcome. JSON: a list of statuses.
    ///
    /// # Errors
    /// The record of the error.
    pub fn recover(&self) -> Result<String, JsValue> {
        let statuses = js(self.0.recover(&Call::new()))?;
        Ok(Json::Array(statuses.iter().map(status_out).collect()).to_string())
    }
}

/// A device of an adaptor.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeDevice(blocking::Device);

/// Saved statistics segments, in the order used by the tmstat merge.
#[wasm_bindgen]
#[derive(Debug, Default)]
pub struct SavedTmstat(Vec<tmstat::Segment>);

#[wasm_bindgen]
impl SavedTmstat {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads one complete saved segment in memory.
    ///
    /// # Errors
    /// The record of an invalid, oversized, unsupported or incomplete segment.
    #[wasm_bindgen(js_name = addSegment)]
    pub fn add_segment(&mut self, name: &str, bytes: &[u8]) -> Result<(), JsValue> {
        let source = Bytes::new(name, bytes.to_vec());
        let segment =
            js(tmstat::read(&Call::new(), &source, tmstat::Freshness::Saved).map_err(Error::from))?;
        self.0.push(segment);
        Ok(())
    }
}

/// A configuration view retained in the browser for offline analysis.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeView(OwnedSnapshot);

#[wasm_bindgen]
impl NativeView {
    /// The configuration, with its authority and observed objects, as JSON.
    #[must_use]
    pub fn document(&self) -> String {
        view_document(self.0.view())
    }

    /// Indexes a local query and keeps its source view alive independently.
    /// Omit fields to keep every observed field. Supply `[]` to keep identity and provenance only.
    ///
    /// # Errors
    /// The record of an invalid field projection, kind or exact partition.
    pub fn scan(
        &self,
        kind: &str,
        partition: Option<String>,
        fields: Option<String>,
    ) -> Result<NativeInventoryScan, JsValue> {
        scan_view(&self.0.snapshot(), kind, partition, fields)
    }

    /// Searches only observations pinned to this view.
    ///
    /// # Errors
    /// Malformed criteria, conflicting evidence or an ended call.
    pub fn search(&self, query: &str) -> Result<NativeInventoryScan, JsValue> {
        search_view(&self.0.snapshot(), query)
    }

    /// Projects configured certificate file expiry from this view, with exact
    /// timestamps as signed decimal Unix nanoseconds. No I/O.
    #[wasm_bindgen(js_name = certificateExpiryInventory)]
    #[must_use]
    pub fn certificate_expiry_inventory(&self) -> String {
        crate::certificate_expiry::inventory(self.0.view())
    }

    /// Projects configured certificate facts and unread files without I/O.
    #[wasm_bindgen(js_name = certificateFindings)]
    #[must_use]
    pub fn certificate_findings(&self) -> String {
        crate::tls_findings::certificates(self.0.view())
    }

    /// Resolves SSL profile ciphers and post-quantum group settings from the retained data.
    ///
    /// # Errors
    /// The view contains an invalid profile or cipher group path.
    #[wasm_bindgen(js_name = sslProfileFindings)]
    pub fn ssl_profile_findings(&self) -> Result<String, JsValue> {
        js(crate::tls_findings::ssl_profiles(self.0.view()).map_err(invalid))
    }

    /// Joins the saved segments' statistics for one catalogue kind to this view.
    /// The JSON preserves exact integers and records unjoined rows and refused values.
    ///
    /// # Errors
    /// The record of a table, kind or merge rule that the adaptor cannot use.
    pub fn statistics(&self, kind: &str, segments: &SavedTmstat) -> Result<String, JsValue> {
        let reading = Reading {
            source: SourceId("tmstat".into()),
            time: None,
            epoch: None,
        };
        let facet = js(
            Facet::from_tmstat(&segments.0, self.0.view(), &Kind::new(kind), &reading)
                .map_err(Error::from),
        )?;
        Ok(bigip_control_protocol::statistics::snapshot_tagged(&facet).to_string())
    }
}

fn view_document(view: &View) -> String {
    json!({
        "authority": view.authority(),
        "objects": view.observations().values().map(observation_out).collect::<Vec<_>>(),
    })
    .to_string()
}

fn scan_view(
    snapshot: &Snapshot<'_>,
    kind: &str,
    partition: Option<String>,
    fields: Option<String>,
) -> Result<NativeInventoryScan, JsValue> {
    let fields = js(fields
        .map(|fields| {
            let fields = parse(&fields, "inventory fields")?;
            if !fields.is_array() {
                return Err(invalid("inventory fields must be a JSON array"));
            }
            Ok(texts(&fields, "inventory fields")?.into_iter().collect())
        })
        .transpose())?;
    let query = Query {
        kind: Kind::new(kind),
        partition,
        fields,
    };
    js(snapshot.scan(&Call::new(), query).map_err(Error::from))
        .map(|scan| NativeInventoryScan(scan.into_owned()))
}

fn search_view(snapshot: &Snapshot<'_>, query: &str) -> Result<NativeInventoryScan, JsValue> {
    let query = js(bigip_control_protocol::inventory_search::query(query).map_err(Error::from))?;
    js(snapshot.search(&Call::new(), query).map_err(Error::from))
        .map(|scan| NativeInventoryScan(scan.into_owned()))
}

/// One offline SDK snapshot assembled from native REST discovery documents.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeProjectedSnapshot(pub(crate) Arc<ProjectedSnapshot>);

#[wasm_bindgen]
impl NativeProjectedSnapshot {
    /// Assemble discovery documents from one authority, physical member and build.
    ///
    /// # Errors
    /// Malformed evidence, mixed identities or duplicate object keys.
    #[wasm_bindgen(js_name = fromDocuments)]
    pub fn from_documents(documents: Vec<String>) -> Result<NativeProjectedSnapshot, JsValue> {
        let captures = js(documents
            .into_iter()
            .map(|text| read_document(&text).map_err(Error::from))
            .collect::<Outcome<Vec<_>>>())?;
        js(ProjectedSnapshot::new(&Call::new(), captures).map_err(Error::from))
            .map(|snapshot| Self(Arc::new(snapshot)))
    }

    /// The physical member recorded by the host.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn member(&self) -> String {
        self.0.identity().member.clone()
    }

    /// The software version recorded by the host.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn version(&self) -> String {
        self.0.identity().version.clone()
    }

    /// The software build recorded by the host.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn build(&self) -> String {
        self.0.identity().build.clone()
    }

    /// The oldest capture time, in Unix milliseconds.
    #[wasm_bindgen(getter, js_name = readAtMilliseconds)]
    #[must_use]
    pub fn read_at_milliseconds(&self) -> u64 {
        self.0
            .snapshot()
            .view()
            .read_at()
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
            .and_then(|time| u64::try_from(time.as_millis()).ok())
            .unwrap_or_default()
    }

    /// The authority and tagged observations as JSON.
    #[must_use]
    pub fn document(&self) -> String {
        view_document(self.0.snapshot().view())
    }

    /// Index one local query over the same immutable snapshot.
    ///
    /// # Errors
    /// The record of an invalid field projection, kind or exact partition.
    pub fn scan(
        &self,
        kind: &str,
        partition: Option<String>,
        fields: Option<String>,
    ) -> Result<NativeInventoryScan, JsValue> {
        scan_view(&self.0.snapshot(), kind, partition, fields)
    }

    /// Searches only observations pinned to this snapshot.
    ///
    /// # Errors
    /// Malformed criteria, conflicting evidence or an ended call.
    pub fn search(&self, query: &str) -> Result<NativeInventoryScan, JsValue> {
        search_view(&self.0.snapshot(), query)
    }

    /// Projects configured certificate file expiry from the retained REST observations.
    #[wasm_bindgen(js_name = certificateExpiryInventory)]
    #[must_use]
    pub fn certificate_expiry_inventory(&self) -> String {
        crate::certificate_expiry::inventory(self.0.snapshot().view())
    }

    /// Projects configured certificate facts and unread files without I/O.
    #[wasm_bindgen(js_name = certificateFindings)]
    #[must_use]
    pub fn certificate_findings(&self) -> String {
        crate::tls_findings::certificates(self.0.snapshot().view())
    }

    /// Resolves SSL profile ciphers and post-quantum group settings from the retained data.
    ///
    /// # Errors
    /// The view contains an invalid profile or cipher group path.
    #[wasm_bindgen(js_name = sslProfileFindings)]
    pub fn ssl_profile_findings(&self) -> Result<String, JsValue> {
        js(crate::tls_findings::ssl_profiles(self.0.snapshot().view()).map_err(invalid))
    }

    /// Resolve a direct catalogue link and return tagged local evidence as JSON.
    /// Missing scope stays unresolved.
    ///
    /// # Errors
    /// A resolved target is missing from the snapshot's observations.
    pub fn link(&self, kind: &str, name: &str, field: &str) -> Result<String, JsValue> {
        let snapshot = self.0.snapshot();
        let key = ObjectRef::new(kind, name);
        let result = match snapshot.link(&key, field) {
            Ok(object) => {
                let row = snapshot
                    .view()
                    .observation(object.reference())
                    .ok_or_else(|| thrown(&invalid("inventory link target has no observation")))?;
                json!({ "reason": "resolved", "observation": observation_out(row) })
            }
            Err(error) => {
                let reason = match error.reason {
                    LinkReason::NotConfigured => "not-configured",
                    LinkReason::NotFound => "not-found",
                    LinkReason::NotLoaded => "not-loaded",
                };
                json!({ "reason": reason, "observation": null })
            }
        };
        Ok(result.to_string())
    }
}

/// One immutable query over a retained configuration view.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeInventoryScan(Inventory<'static>);

/// A continuation that belongs to the scan that produced it.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeInventoryCursor(Continuation);

/// Copied observations and an optional continuation.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeInventoryPage {
    rows: String,
    next: Option<Continuation>,
}

#[wasm_bindgen]
impl NativeInventoryPage {
    /// The tagged observation rows as JSON. Integer values and generations use decimal text.
    #[must_use]
    pub fn document(&self) -> String {
        self.rows.clone()
    }

    /// An independent continuation, or undefined when the observed rows are exhausted.
    #[must_use]
    pub fn next(&self) -> Option<NativeInventoryCursor> {
        self.next.clone().map(NativeInventoryCursor)
    }
}

#[wasm_bindgen]
impl NativeInventoryScan {
    /// Whether the source proved coverage for the queried collection.
    #[wasm_bindgen(getter, js_name = hasCoverage)]
    #[must_use]
    pub fn has_coverage(&self) -> bool {
        self.0.is_complete()
    }

    /// Whether another scan uses the same pinned revision.
    #[wasm_bindgen(js_name = sharesRevision)]
    #[must_use]
    pub fn shares_revision(&self, other: &NativeInventoryScan) -> bool {
        self.0.revision() == other.0.revision()
    }

    /// Read the first page without contacting a source.
    ///
    /// # Errors
    /// The record of an invalid page limit.
    pub fn page(&self, limit: u32) -> Result<NativeInventoryPage, JsValue> {
        self.read_page(limit, None)
    }

    /// Continue with a cursor from this exact scan.
    ///
    /// # Errors
    /// The record of an invalid limit or a cursor belonging to another scan.
    #[wasm_bindgen(js_name = continuePage)]
    pub fn continue_page(
        &self,
        limit: u32,
        after: &NativeInventoryCursor,
    ) -> Result<NativeInventoryPage, JsValue> {
        self.read_page(limit, Some(&after.0))
    }
}

impl NativeInventoryScan {
    fn read_page(
        &self,
        limit: u32,
        after: Option<&Continuation>,
    ) -> Result<NativeInventoryPage, JsValue> {
        let limit = NonZeroUsize::new(limit as usize)
            .ok_or_else(|| thrown(&invalid("inventory page size must be positive")))?;
        let page = js(self.0.page(&Call::new(), limit, after).map_err(Error::from))?;
        let rows: Vec<_> = page
            .rows
            .iter()
            .map(|row| observation_with_classification(&row.to_observation(), row.classification()))
            .collect();
        Ok(NativeInventoryPage {
            rows: Json::Array(rows).to_string(),
            next: page.next,
        })
    }
}

/// The key of an object.
#[wasm_bindgen]
#[derive(Clone, Debug)]
pub struct NativeKey(ObjectRef);

#[wasm_bindgen]
impl NativeKey {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn kind(&self) -> String {
        self.0.kind.path()
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn name(&self) -> Option<String> {
        self.0.name.as_deref().map(str::to_owned)
    }
}

/// The copy that traffic uses in the place of an original.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativePresentCopy(bigip_control::blocking::PresentCopy);

#[wasm_bindgen]
impl NativePresentCopy {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn key(&self) -> NativeKey {
        NativeKey(self.0.key.clone())
    }

    /// The digest of its state, which changes with each change of the copy.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn version(&self) -> String {
        self.0.version.clone()
    }
}

#[wasm_bindgen]
impl NativeDevice {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn authority(&self) -> String {
        self.0.authority().into()
    }

    /// The key of an object of a catalogue kind, such as `ltm/pool`.
    ///
    /// # Errors
    /// The record of the error.
    pub fn key(&self, kind: &str, path: &str) -> Result<NativeKey, JsValue> {
        js(self.0.key(kind, path).map(NativeKey))
    }

    /// The copy that traffic uses in the place of a WAF policy or an access
    /// profile, after a change through a copy. Undefined when traffic uses the
    /// object itself, or neither.
    ///
    /// # Errors
    /// The record of the error.
    #[wasm_bindgen(js_name = presentCopy)]
    pub fn present_copy(&self, original: &NativeKey) -> Result<Option<NativePresentCopy>, JsValue> {
        js(self
            .0
            .present_copy(&Call::new(), &original.0)
            .map(|copy| copy.map(NativePresentCopy)))
    }

    /// Loads objects. `kind` or `keys`, with `follow` and `whole`. JSON: the
    /// view, with its authority and its objects.
    ///
    /// # Errors
    /// The record of the error.
    pub fn load(
        &self,
        kind: Option<String>,
        keys: Vec<NativeKey>,
        follow: &str,
        whole: bool,
    ) -> Result<String, JsValue> {
        Ok(self.load_view(kind, keys, follow, whole, None)?.document())
    }

    /// Loads and retains the view for offline analysis. `document()` gives the configuration JSON.
    ///
    /// # Errors
    /// The record of the error.
    #[wasm_bindgen(js_name = loadView)]
    pub fn load_view(
        &self,
        kind: Option<String>,
        keys: Vec<NativeKey>,
        follow: &str,
        whole: bool,
        partial: Option<bool>,
    ) -> Result<NativeView, JsValue> {
        self.load_view_kept(kind, keys, follow, whole, 0, partial)
    }

    /// Reads a view and permits retained answers younger than the caller and
    /// driver age limits. Use `loadView` for a fresh read of the source.
    ///
    /// # Errors
    /// The record of the error.
    #[wasm_bindgen(js_name = loadViewKept)]
    pub fn load_view_kept(
        &self,
        kind: Option<String>,
        keys: Vec<NativeKey>,
        follow: &str,
        whole: bool,
        max_age_ms: u32,
        partial: Option<bool>,
    ) -> Result<NativeView, JsValue> {
        let follow = js(parse(follow, "follow").and_then(|f| texts(&f, "follow")))?;
        let mut read = Read {
            names: keys.into_iter().map(|k| k.0).collect(),
            follow,
            whole,
            partial: partial.unwrap_or_default(),
            ..Read::default()
        };
        if let Some(kind) = kind {
            read.kinds.insert(Kind::new(&kind));
        } else if read.names.is_empty() {
            return Err(thrown(&invalid("give a kind or keys")));
        }
        js(self
            .0
            .load_kept(
                &Call::new(),
                read,
                Duration::from_millis(u64::from(max_age_ms)),
            )
            .map(|view| NativeView(OwnedSnapshot::new(view))))
    }

    /// A transaction. No I/O.
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "wasm-bindgen gives an owned optional text"
    )]
    pub fn transaction(&self, request_id: Option<String>) -> NativeTransaction {
        NativeTransaction::new(self.0.transaction(request_id.as_deref()))
    }

    /// Drafts deployment for one AS3 tenant. No device I/O.
    ///
    /// The resulting transaction still needs an AS3 comparison before it can
    /// be qualified for execution.
    ///
    /// # Errors
    /// A record for an invalid declaration, tenant, or owner.
    #[wasm_bindgen(js_name = as3Workload)]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "wasm-bindgen gives an owned optional text"
    )]
    pub fn as3_workload(
        &self,
        document: &str,
        tenant: &str,
        owner: &str,
        request_id: Option<String>,
    ) -> Result<NativeTransaction, JsValue> {
        use bigip_control::application::as3::Declaration;

        if document.len() > bigip_control_protocol::MAX_REQUEST_BYTES {
            return Err(thrown(&invalid("AS3 declaration exceeds the input limit")));
        }
        let document = js(parse(document, "AS3 declaration").and_then(|json| {
            Declaration::from_json(json).map_err(|_| invalid("invalid AS3 declaration"))
        }))?;
        js(self
            .0
            .as3_workload(&document, tenant, owner, request_id.as_deref())
            .map(NativeTransaction::new))
    }

    /// A transaction from the stored form of a preview.
    ///
    /// # Errors
    /// The record of the error.
    pub fn restore(&self, stored: &str) -> Result<NativeTransaction, JsValue> {
        let stored = js(parse(stored, "stored preview"))?;
        js(self.0.restore(&stored).map(NativeTransaction::new))
    }
}

// Transaction.

#[derive(Debug)]
struct Draft {
    tx: Mutex<blocking::Transaction>,
    run: Mutex<Option<blocking::Run>>,
}

/// A transaction: a draft bound to a device and its journal.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeTransaction(Arc<Draft>);

impl NativeTransaction {
    fn new(tx: blocking::Transaction) -> Self {
        Self(Arc::new(Draft {
            run: Mutex::new(tx.run().cloned()),
            tx: Mutex::new(tx),
        }))
    }

    fn draft(&self) -> Outcome<MutexGuard<'_, blocking::Transaction>> {
        match self.0.tx.try_lock() {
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

    fn edit(
        &self,
        work: impl FnOnce(&mut blocking::Transaction) -> Outcome<()>,
    ) -> Result<(), JsValue> {
        js(self.draft().and_then(|mut tx| work(&mut tx)))
    }

    fn keep(&self, run: &blocking::Run) {
        *self.0.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(run.clone());
    }

    fn submitted(&self) -> Outcome<blocking::Run> {
        let run = self.draft()?.submit(&Call::new())?;
        self.keep(&run);
        Ok(run)
    }
}

fn borrowed(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

fn fields_in(fields: &str) -> Outcome<Vec<(String, Json)>> {
    match parse(fields, "fields")? {
        Json::Object(object) => Ok(object.into_iter().collect()),
        _ => Err(invalid("fields is an object of names and values")),
    }
}

fn preview_out(preview: &bigip_control::Preview) -> String {
    let mut out = preview.to_json();
    out["digest"] = json!(preview.digest());
    out["ready"] = json!(preview.is_ready());
    if preview.warnings.is_empty() {
        out["warnings"] = json!([]);
    }
    out.to_string()
}

#[wasm_bindgen]
impl NativeTransaction {
    /// The request ID.
    ///
    /// # Errors
    /// `bigip.transaction.busy` while another call uses the transaction.
    #[wasm_bindgen(getter, js_name = requestId)]
    pub fn request_id(&self) -> Result<String, JsValue> {
        Ok(js(self.draft())?.request_id().into())
    }

    /// The run from admission, or `undefined`.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn run(&self) -> Option<NativeRun> {
        self.0
            .run
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .map(NativeRun)
    }

    /// Sets a field. `path` and `value` are JSON. A null is not a value.
    ///
    /// # Errors
    /// The record of the error.
    pub fn set(&self, key: &NativeKey, path: &str, value: &str) -> Result<(), JsValue> {
        self.edit(|tx| {
            let path = path_in(path)?;
            let value = value_in(&parse(value, "value")?)?
                .ok_or_else(|| invalid("a null is not a value: use clear"))?;
            tx.set(&key.0, &borrowed(&path), value);
            Ok(())
        })
    }

    /// Gives a field back its default.
    ///
    /// # Errors
    /// The record of the error.
    pub fn clear(&self, key: &NativeKey, path: &str) -> Result<(), JsValue> {
        self.edit(|tx| {
            tx.clear(&key.0, &borrowed(&path_in(path)?));
            Ok(())
        })
    }

    /// A value that another resource gives later.
    ///
    /// # Errors
    /// The record of the error.
    pub fn pending(&self, key: &NativeKey, path: &str, source: &str) -> Result<(), JsValue> {
        self.edit(|tx| {
            tx.pending(&key.0, &borrowed(&path_in(path)?), source);
            Ok(())
        })
    }

    /// Creates an object. `fields` is a JSON object of names and values.
    ///
    /// # Errors
    /// The record of the error.
    pub fn add(&self, key: &NativeKey, fields: &str) -> Result<(), JsValue> {
        self.edit(|tx| {
            let values = fields_in(fields)?
                .into_iter()
                .map(|(name, value)| {
                    let value =
                        value_in(&value)?.ok_or_else(|| invalid(format!("{name} has no value")))?;
                    Ok((name, value))
                })
                .collect::<Outcome<Vec<_>>>()?;
            tx.add(&key.0, values);
            Ok(())
        })
    }

    /// Deletes an object.
    ///
    /// # Errors
    /// The record of the error.
    pub fn delete(&self, key: &NativeKey) -> Result<(), JsValue> {
        self.edit(|tx| {
            tx.delete(&key.0);
            Ok(())
        })
    }

    /// Sets how the change of an owner that traffic uses, a WAF policy or
    /// an access profile, goes into effect: `copy` or `in-place`. With
    /// `in-place` the store and the apply run before the switch, and the
    /// `in_place` of the preview lists the owner.
    ///
    /// # Errors
    /// `bigip.wasm.argument` for another mode.
    pub fn activation(&self, key: &NativeKey, mode: &str) -> Result<(), JsValue> {
        self.edit(|tx| {
            let mode = bigip_control::Activation::parse(mode)
                .ok_or_else(|| invalid(format!("no activation {mode}: copy or in-place")))?;
            tx.activation(&key.0, mode);
            Ok(())
        })
    }

    /// Lets an edit of an original change the copy that a switch put in its
    /// place. Without it, such a change is the blocker
    /// `bigip.copy.superseded`. No I/O.
    ///
    /// # Errors
    /// The record of the error.
    #[wasm_bindgen(js_name = followCopies)]
    pub fn follow_copies(&self) -> Result<(), JsValue> {
        self.edit(|tx| {
            tx.follow_copies();
            Ok(())
        })
    }

    /// Makes each managed field have its desired value. `desired` is a JSON
    /// object: a value, null, or `{"pending": source}`. `managed` is a JSON
    /// list, or null for the fields of `desired`.
    ///
    /// # Errors
    /// The record of the error.
    pub fn converge(&self, key: &NativeKey, desired: &str, managed: &str) -> Result<(), JsValue> {
        self.edit(|tx| {
            let desired = fields_in(desired)?
                .into_iter()
                .map(|(name, value)| {
                    let wanted = match value.get("pending").and_then(Json::as_str) {
                        Some(source) => Desired::Pending(source.into()),
                        None => value_in(&value)?.map_or(Desired::Null, Desired::Value),
                    };
                    Ok((name, wanted))
                })
                .collect::<Outcome<Vec<_>>>()?;
            let managed = match parse(managed, "managed")? {
                Json::Null => desired.iter().map(|(name, _)| name.clone()).collect(),
                list => texts(&list, "managed")?,
            };
            tx.converge(&key.0, desired, managed);
            Ok(())
        })
    }

    /// The stored form of the preview, as JSON with no secret.
    ///
    /// # Errors
    /// The record of the error.
    pub fn stored(&self) -> Result<String, JsValue> {
        Ok(js(self.draft())?.stored().to_string())
    }

    /// Accepts the steps that have no inverse, which the `irreversible` of
    /// the preview lists. Without this, `submit` and `commit` refuse them
    /// with `bigip.qualify.irreversible`.
    ///
    /// # Errors
    /// `bigip.transaction.busy` while another call uses the transaction.
    #[wasm_bindgen(js_name = acceptIrreversible)]
    pub fn accept_irreversible(&self) -> Result<(), JsValue> {
        self.edit(|tx| {
            tx.accept_irreversible();
            Ok(())
        })
    }

    /// Refuses every step that has no inverse, also after an accept, with
    /// `bigip.call.irreversible`.
    ///
    /// # Errors
    /// `bigip.transaction.busy` while another call uses the transaction.
    #[wasm_bindgen(js_name = forbidIrreversible)]
    pub fn forbid_irreversible(&self) -> Result<(), JsValue> {
        self.edit(|tx| {
            tx.forbid_irreversible();
            Ok(())
        })
    }

    /// Reads the baseline of each object that the edits name.
    ///
    /// # Errors
    /// The record of the error.
    pub fn load(&self) -> Result<(), JsValue> {
        js(self.draft().and_then(|mut tx| tx.load(&Call::new())))
    }

    /// The pure preview, as JSON, with its digest, `ready`, the
    /// `irreversible` steps, the `in_place` owners and the `warnings`, which
    /// block nothing.
    ///
    /// # Errors
    /// The record of the error.
    pub fn preview(&self) -> Result<String, JsValue> {
        Ok(preview_out(&js(self.draft())?.preview()))
    }

    /// Every reason why the result of the edits is not valid. JSON: a list
    /// of records.
    ///
    /// # Errors
    /// The record of the error.
    pub fn check(&self) -> Result<String, JsValue> {
        let problems = js(self.draft())?.check();
        Ok(Json::Array(
            problems
                .into_iter()
                .map(|p| bigip_control::record::record(&p.into()))
                .collect(),
        )
        .to_string())
    }

    /// Reads the footprint again and checks it. JSON: the preview.
    ///
    /// # Errors
    /// The record of the error.
    pub fn qualify(&self) -> Result<String, JsValue> {
        let preview = js(self.draft().and_then(|mut tx| tx.qualify(&Call::new())))?;
        Ok(preview_out(&preview))
    }

    /// Qualifies, admits with the request ID, and gives the run.
    ///
    /// # Errors
    /// The record of the error.
    pub fn submit(&self) -> Result<NativeRun, JsValue> {
        js(self.submitted()).map(NativeRun)
    }

    /// Submits, then gives the outcome.
    ///
    /// # Errors
    /// The record of the error.
    pub fn commit(&self) -> Result<NativeOutcome, JsValue> {
        js(self.submitted().and_then(|run| run.outcome(&Call::new()))).map(NativeOutcome)
    }
}

// Run and outcome.

fn status_out(status: &blocking::RunStatus) -> Json {
    let cause = status
        .cause
        .as_ref()
        .map(|p| bigip_control::record::record(&p.clone().into()));
    json!({"id": status.id, "state": status.state, "attempts": status.attempts, "cause": cause})
}

/// A durable run, in the journal of the page.
#[wasm_bindgen]
#[derive(Clone, Debug)]
pub struct NativeRun(blocking::Run);

#[wasm_bindgen]
impl NativeRun {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn id(&self) -> String {
        self.0.id().into()
    }

    /// The status, as JSON.
    ///
    /// # Errors
    /// The record of the error.
    pub fn status(&self) -> Result<String, JsValue> {
        Ok(status_out(&js(self.0.status())?).to_string())
    }

    /// Continues the run until it has an outcome.
    ///
    /// # Errors
    /// The record of the error.
    pub fn outcome(&self) -> Result<NativeOutcome, JsValue> {
        js(self.0.outcome(&Call::new())).map(NativeOutcome)
    }

    /// Stops the run at the next safe point. JSON: the status.
    ///
    /// # Errors
    /// The record of the error.
    pub fn stop(&self) -> Result<String, JsValue> {
        Ok(status_out(&js(self.0.stop())?).to_string())
    }
}

/// The outcome of a run.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeOutcome(blocking::CommitOutcome);

#[wasm_bindgen]
impl NativeOutcome {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn committed(&self) -> bool {
        self.0.is_committed()
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn attempt(&self) -> Option<String> {
        self.0.attempt().map(str::to_owned)
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn run(&self) -> NativeRun {
        NativeRun(self.0.run().clone())
    }

    /// Accepts the steps of the revert that have no inverse. Without this,
    /// `revert` refuses them.
    #[wasm_bindgen(js_name = acceptIrreversible)]
    pub fn accept_irreversible(&mut self) {
        self.0.accept_irreversible();
    }

    /// Refuses every step of the revert that has no inverse, also after an
    /// accept.
    #[wasm_bindgen(js_name = forbidIrreversible)]
    pub fn forbid_irreversible(&mut self) {
        self.0.forbid_irreversible();
    }

    /// A new transaction that restores the values before the run.
    ///
    /// # Errors
    /// The record of the error.
    pub fn revert(&self) -> Result<NativeOutcome, JsValue> {
        js(self.0.revert(&Call::new())).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bigip_control_protocol::observation::value_out;

    #[test]
    fn a_value_crosses_as_json_and_back() {
        let value = value_in(&json!(["a", 5, true])).unwrap().unwrap();
        assert_eq!(
            value_out(&value),
            json!({"type": "list", "value": [
                {"type": "text", "value": "a"},
                {"type": "integer", "value": "5"},
                {"type": "flag", "value": true},
            ]})
        );
        let big = value_in(&json!({"type": "integer", "value": "9007199254740993"}))
            .unwrap()
            .unwrap();
        assert_eq!(big, Value::Integer(9_007_199_254_740_993));
        assert!(value_in(&json!(null)).unwrap().is_none());
        assert!(value_in(&json!(1.5)).is_err());
    }
}
