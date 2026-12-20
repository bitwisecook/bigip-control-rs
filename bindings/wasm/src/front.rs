// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The front door in a browser: an adaptor over archives and fixture
//! devices, its devices, views, transactions, runs and outcomes.
//!
//! The browser has no device transport, no thread and no file system. The
//! journal is in memory. Values cross as JSON text, and the module of the
//! browser client makes promises and typed objects of them. An error is the
//! JSON record of the taxonomy, thrown as a string.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::{archive::ArchiveDriver, rest::RestDriver};
use bigip_control::transport::Connection;
use bigip_control::{
    Call, Class, Desired, Error, FieldState, Kind, ObjectRef, Observation, Presence, Problem, Read,
    Value,
};
use serde_json::{Map, Value as Json, json};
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

/// A value out: the type and the value. An integer is text, so that a value
/// past 2^53 stays exact.
fn value_out(value: &Value) -> Json {
    match value {
        Value::Text(text) => json!({"type": "text", "value": text.as_ref()}),
        Value::Integer(n) => json!({"type": "integer", "value": n.to_string()}),
        Value::Flag(flag) => json!({"type": "flag", "value": flag}),
        Value::Address(address) => json!({"type": "address", "value": address.to_string()}),
        Value::Endpoint(endpoint) => json!({"type": "endpoint", "value": endpoint.to_string()}),
        Value::List(items) => {
            json!({"type": "list", "value": items.iter().map(value_out).collect::<Vec<_>>()})
        }
    }
}

fn key_out(key: &ObjectRef) -> Json {
    json!({"kind": key.kind.path(), "name": key.name.as_deref()})
}

fn observation_out(observation: &Observation) -> Json {
    let fields: Map<String, Json> = observation
        .fields
        .iter()
        .map(|(name, state)| {
            let field = match state {
                FieldState::Known { value, .. } => {
                    json!({"state": "known", "value": value_out(value)})
                }
                FieldState::ExplicitNull => json!({"state": "null"}),
                FieldState::Unset => json!({"state": "unset"}),
                FieldState::Unread(_) => json!({"state": "unread"}),
                FieldState::Opaque(raw) => json!({"state": "opaque", "raw": raw}),
            };
            (name.to_string(), field)
        })
        .collect();
    json!({
        "key": key_out(&observation.key),
        "source": observation.provenance.source,
        "presence": match observation.presence {
            Presence::Present => "present",
            Presence::Absent => "absent",
            Presence::Unknown(_) => "unknown",
        },
        "revision": observation.provenance.revision,
        "fields": fields,
        "parts": observation
            .parts
            .iter()
            .map(|(name, part)| json!([name, observation_out(part)]))
            .collect::<Vec<_>>(),
    })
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

// Fixture and profiles.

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

    /// The number of commits that the device applied.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn commits(&self) -> u32 {
        self.0.state().commits
    }
}

/// The profiles of an adaptor, keyed by authority.
#[wasm_bindgen]
#[derive(Debug, Default)]
pub struct NativeProfiles(Vec<(String, Driver)>);

#[wasm_bindgen]
impl NativeProfiles {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> NativeProfiles {
        Self::default()
    }

    /// Adds an archive, read-only, from its bytes.
    #[wasm_bindgen(js_name = addArchive)]
    pub fn add_archive(&mut self, authority: &str, name: &str, bytes: &[u8]) {
        self.0.push((
            authority.into(),
            ArchiveDriver::new(Connection::bytes(name, bytes.to_vec())).into(),
        ));
    }

    /// Adds a fixture device. It shares the state of the fixture.
    #[wasm_bindgen(js_name = addFixture)]
    pub fn add_fixture(&mut self, authority: &str, fixture: &NativeFixture) {
        self.0.push((
            authority.into(),
            RestDriver::new(Connection::fixture(fixture.0.clone())).into(),
        ));
    }
}

// Adaptor and device.

/// An open adaptor, with its journal in memory.
#[wasm_bindgen]
#[derive(Debug)]
pub struct NativeAdaptor(blocking::Adaptor);

#[wasm_bindgen]
impl NativeAdaptor {
    /// Opens an adaptor for the profiles.
    ///
    /// # Errors
    /// The record of the error.
    pub fn open(profiles: &NativeProfiles) -> Result<NativeAdaptor, JsValue> {
        js(blocking::Adaptor::open(
            profiles.0.iter().map(|(a, p)| (a.as_str(), p.clone())),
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
        let follow = js(parse(follow, "follow").and_then(|f| texts(&f, "follow")))?;
        let mut read = Read {
            names: keys.into_iter().map(|k| k.0).collect(),
            follow,
            whole,
            ..Read::default()
        };
        if let Some(kind) = kind {
            read.kind = Some(Kind::new(&kind));
        } else if read.names.is_empty() {
            return Err(thrown(&invalid("give a kind or keys")));
        }
        let view = js(self.0.load(&Call::new(), read))?;
        Ok(json!({
            "authority": view.authority(),
            "objects": view.observations().values().map(observation_out).collect::<Vec<_>>(),
        })
        .to_string())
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

    /// The pure preview, as JSON, with its digest, `ready` and the
    /// `irreversible` steps.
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
    json!({"id": status.id, "state": status.state, "attempts": status.attempts})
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
