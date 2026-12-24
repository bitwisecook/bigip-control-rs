// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmui codec: the items that only the Configuration utility writes,
//! through the forms of the tmui driver (layers.md "The tmui driver").
//!
//! - **Items.** The GUI part of the catalogue gives each item: its kind, the
//!   folder of its names, its pages, its buttons, and the form field of each
//!   field of the model.
//! - **Read.** The list page gives the names. The properties page of each
//!   name gives the fields, from its form.
//! - **Write.** One form for each object: the create page, or the properties
//!   page with the update or the delete button. The codec reads the page
//!   again just before the post, compares the fields with the baseline of
//!   the preview, and posts every field of the form as a browser does, with
//!   only the fields of the change set to new values.
//! - **Resolution.** A post whose reply is lost resolves by a readback. The
//!   codec never sends the form again before that read.
//!
//! A GUI save is a unit of its own, never in a REST or tmsh transaction.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_tmui::{Field, Form, Page, Tag, TmuiDriver};
use bigip_object::catalogue::Part;
use bigip_object::{Input, Kind, ObjectRef, Observation, Presence};
use bigip_planner::{Change, Operation};
use bigip_transport::HttpExchange;

use crate::port::{ChangeSet, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit};
use crate::{Batch, Native, ReadPlan};

/// The route of one form of the GUI.
pub const ROUTE: &str = "route:gui-form:1";

/// The name of the form of each page.
const FORM: &str = "myform";

/// One item of the GUI part of the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The kind.
    pub kind: Kind,
    /// The folder of each name, such as `/Common`.
    pub folder: String,
    /// The list page.
    pub list: String,
    /// The start of the link of each object on the list page, before its
    /// name.
    pub link: String,
    /// The create page.
    pub create: String,
    /// The start of the properties page of an object, before its name.
    pub properties: String,
    /// The button of the create page.
    pub create_button: String,
    /// The update button of the properties page.
    pub update_button: String,
    /// The delete button of the properties page.
    pub delete_button: String,
    /// The form field of the name on the create page.
    pub name_field: String,
    /// The form field of each field of the model.
    pub fields: BTreeMap<String, String>,
}

impl Item {
    fn of(record: &bigip_object::catalogue::Record) -> Option<Self> {
        let fact = |name: &str| record.get(name).map(str::to_owned);
        Some(Self {
            kind: Kind::new(&record.id),
            folder: fact("folder")?,
            list: fact("list")?,
            link: fact("link")?,
            create: fact("create")?,
            properties: fact("properties")?,
            create_button: fact("create-button")?,
            update_button: fact("update-button")?,
            delete_button: fact("delete-button")?,
            name_field: fact("name-field")?,
            fields: record
                .facts
                .iter()
                .filter_map(|(name, value)| {
                    Some((name.strip_prefix("field.")?.to_owned(), value.to_string()))
                })
                .collect(),
        })
    }

    /// The properties page of an object.
    fn page_of(&self, name: &str) -> String {
        format!("{}{name}", self.properties)
    }
}

/// The items of the GUI part of the catalogue of this build.
#[must_use]
pub fn items() -> &'static [Item] {
    static ITEMS: OnceLock<Vec<Item>> = OnceLock::new();
    ITEMS.get_or_init(|| {
        crate::catalogue()
            .records_of(Part::Tmui, "item")
            .filter_map(Item::of)
            .collect()
    })
}

/// The item of a kind, if the GUI part has it.
#[must_use]
pub fn item(kind: &Kind) -> Option<&'static Item> {
    items().iter().find(|i| &i.kind == kind)
}

/// True for a kind that only the GUI writes.
#[must_use]
pub fn is_tmui(kind: &Kind) -> bool {
    item(kind).is_some()
}

/// Leaves the kinds that only the GUI has unread, for a driver without a tmui
/// driver.
pub(crate) fn leave_unread(plan: &ReadPlan, unread: &mut crate::Unread) {
    let problem = |kind: &Kind| {
        Problem::new(
            Class::Unsupported,
            "bigip.tmui.driver",
            format!("only a tmui driver of the device gives {}", kind.path()),
        )
    };
    for key in plan.names.iter().filter(|key| is_tmui(&key.kind)) {
        unread.names.insert(key.clone(), problem(&key.kind));
    }
    for kind in plan.kinds.iter().filter(|kind| is_tmui(kind)) {
        unread.kinds.insert(kind.clone(), problem(kind));
    }
}

/// True for a unit of the GUI.
#[must_use]
pub fn owns(unit: &Unit) -> bool {
    unit.route == ROUTE
}

fn problem(class: Class, code: &str, message: impl Into<String>) -> Problem {
    Problem::new(class, code, message).source("adaptor:tmui")
}

/// The refusal of a change to an item of the GUI on a driver without a tmui
/// driver.
///
/// # Errors
/// `unsupported` with `bigip.tmui.driver` when the change set has such an
/// item.
pub fn refuse(change: &ChangeSet) -> Result<(), Problem> {
    match change.operations.iter().find(|op| is_tmui(&op.target.kind)) {
        Some(op) => Err(problem(
            Class::Unsupported,
            "bigip.tmui.driver",
            format!(
                "{} goes only through the tmui driver, and the driver of the device has none",
                op.target.kind.path()
            ),
        )),
        None => Ok(()),
    }
}

/// The values of the fields of the form that a browser would post: the
/// fields of the form in order, with the changed values, and the pressed
/// button. The rules are those of HTML and of the submit script of the GUI:
///
/// - only the pressed button goes, with its own value;
/// - an unchecked checkbox or radio button does not go;
/// - a select that the page marks `submit="all"` sends every option; a
///   single select without a selected option sends its first;
/// - a disabled field goes;
/// - a field inside a hidden element does not go, unless it is marked
///   `submit="always"`.
///
/// # Errors
/// `unsupported` with `bigip.tmui.form` for a change of a field that the
/// form does not have, or a button that it does not have.
pub fn fill(
    form: &Form,
    changes: &[(String, String)],
    button: &str,
) -> Result<Vec<(String, String)>, Problem> {
    let missing = |field: &str| {
        problem(
            Class::Unsupported,
            "bigip.tmui.form",
            format!("the form has no field {field} of the GUI part"),
        )
    };
    for (name, _) in changes {
        form.field(name).ok_or_else(|| missing(name))?;
    }
    let pressed = form
        .fields
        .iter()
        .find(|f| f.name == button && is_button(f))
        .ok_or_else(|| missing(button))?;
    let change = |name: &str| changes.iter().find(|(n, _)| n == name).map(|(_, v)| v);
    let mut out = Vec::new();
    for field in &form.fields {
        if field.hidden && field.submit.as_deref() != Some("always") {
            continue;
        }
        if is_button(field) {
            if std::ptr::eq(field, pressed) {
                out.push((field.name.clone(), field.value.clone()));
            }
            continue;
        }
        match (field.tag, field.kind.as_str()) {
            (Tag::Input, "checkbox" | "radio") => {
                let on = change(&field.name).map_or(field.checked, |v| *v == field.value);
                if on {
                    out.push((field.name.clone(), field.value.clone()));
                }
            }
            (Tag::Select, _) => {
                if let Some(value) = change(&field.name) {
                    out.push((field.name.clone(), value.clone()));
                    continue;
                }
                let all = field.submit.as_deref() == Some("all");
                let mut chosen: Vec<&str> = field
                    .options
                    .iter()
                    .filter(|o| all || o.selected)
                    .map(|o| o.value.as_str())
                    .collect();
                if chosen.is_empty() && !field.multiple {
                    chosen.extend(field.options.first().map(|o| o.value.as_str()));
                }
                out.extend(
                    chosen
                        .into_iter()
                        .map(|v| (field.name.clone(), v.to_owned())),
                );
            }
            _ => {
                let value = change(&field.name).unwrap_or(&field.value);
                out.push((field.name.clone(), value.clone()));
            }
        }
    }
    Ok(out)
}

fn is_button(field: &Field) -> bool {
    field.tag == Tag::Input
        && matches!(field.kind.as_str(), "submit" | "button" | "image" | "reset")
}

/// The query that the submit script of the GUI adds to the action of a form:
/// the handler of the form and the button that the post presses.
#[must_use]
pub fn query(form: &Form, button: &str) -> String {
    let handler = form.field("handler").map_or_default(|f| f.value.as_str());
    let source = form
        .fields
        .iter()
        .find(|f| f.name == button && is_button(f))
        .and_then(|f| f.id.clone())
        .unwrap_or_else(|| button.to_owned());
    format!(
        "__handler={}&__source={}&__linked=false&__fromError=false",
        bigip_driver_tmui::encode(handler),
        bigip_driver_tmui::encode(&source)
    )
}

/// The facts of an object that the fence compares: its presence and the
/// value of each field of the item, in the order of the item.
fn facts(item: &Item, object: Option<&Observation>) -> String {
    match object {
        Some(o) if o.presence == Presence::Present => {
            let mut out = String::from("present");
            for field in item.fields.keys() {
                let value = o.field(field).value().map_or_default(ToString::to_string);
                let _ = write!(out, "|{field}={value}");
            }
            out
        }
        _ => "absent".into(),
    }
}

/// The facts of an object as its properties page gives them.
fn page_facts(item: &Item, form: Option<&Form>) -> String {
    match form {
        Some(form) => {
            let mut out = String::from("present");
            for (field, name) in &item.fields {
                let value = form.field(name).map_or_default(|f| f.value.as_str());
                let _ = write!(out, "|{field}={value}");
            }
            out
        }
        None => "absent".into(),
    }
}

/// The short name of a key in the folder of the item.
fn short<'k>(item: &Item, key: &'k ObjectRef) -> Result<&'k str, Problem> {
    let name = key.name.as_deref().unwrap_or_default();
    name.strip_prefix(&item.folder)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !rest.is_empty() && !rest.contains('/'))
        .ok_or_else(|| {
            problem(
                Class::Invalid,
                "bigip.tmui.name",
                format!("{name} is not {}/<name>", item.folder),
            )
        })
}

/// The units of a change set of GUI items: one form for each object.
///
/// # Errors
/// `invalid` with `bigip.tmui.name` for a name outside the folder of the item,
/// or `invalid` with `bigip.tmui.change` for a change that no form carries.
pub fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let mut by_owner: BTreeMap<ObjectRef, Vec<Operation>> = BTreeMap::new();
    let mut order: Vec<ObjectRef> = Vec::new();
    for op in &change.operations {
        let owner = op.owner().clone();
        if !order.contains(&owner) {
            order.push(owner.clone());
        }
        by_owner.entry(owner).or_default().push(op.clone());
    }
    let mut out = Vec::new();
    for key in order {
        let ops = by_owner.remove(&key).unwrap_or_default();
        let item = item(&key.kind).ok_or_else(|| {
            problem(
                Class::Invalid,
                "bigip.tmui.change",
                format!("the GUI part has no form for {}", key.kind.path()),
            )
        })?;
        let name = short(item, &key)?;
        let base = change.baselines.iter().find(|o| o.key == key);
        let step = form_step(item, &key, name, base, &ops)?;
        let mut needs: Vec<Need> = ops
            .iter()
            .map(|op| Need {
                kind: op.target.kind.path(),
                operation: crate::port::operation_name(op).into(),
                route: ROUTE.into(),
            })
            .collect();
        needs.sort();
        needs.dedup();
        out.push(Unit {
            key: key.clone(),
            route: ROUTE.into(),
            driver: None,
            guarantee: Guarantee::Atomic,
            baseline: None,
            baseline_digest: facts(item, base),
            fence: String::new(),
            guard: vec![],
            joined: vec![],
            steps: vec![step],
            footprint: vec![key.to_string()],
            expect: ops.iter().map(crate::port::expect).collect(),
            needs,
            operations: ops,
        });
    }
    Ok(out)
}

/// The form of the operations of one object.
fn form_step(
    item: &Item,
    key: &ObjectRef,
    name: &str,
    base: Option<&Observation>,
    ops: &[Operation],
) -> Result<Step, Problem> {
    let unknown = |field: &str| {
        problem(
            Class::Invalid,
            "bigip.tmui.change",
            format!(
                "the GUI part has no form field for {}#{field}",
                key.kind.path()
            ),
        )
    };
    let field_of = |field: &str| item.fields.get(field).ok_or_else(|| unknown(field));
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut set = |name: &String, value: String| {
        fields.retain(|(n, _)| n != name);
        fields.push((name.clone(), value));
    };
    let mut created = false;
    let mut deleted = false;
    for op in ops {
        match (&op.change, op.field.as_deref()) {
            (Change::Create(values), None) => {
                created = true;
                for (field, value) in values {
                    set(field_of(field)?, value.to_string());
                }
            }
            (Change::Delete, None) => deleted = true,
            (Change::Set(value), Some(field)) => set(field_of(field)?, value.to_string()),
            (Change::Clear | Change::Null, Some(field)) => set(field_of(field)?, String::new()),
            _ => {
                return Err(problem(
                    Class::Invalid,
                    "bigip.tmui.change",
                    format!(
                        "the GUI part has no form for {} of {}",
                        crate::port::operation_name(op),
                        key.kind.path()
                    ),
                ));
            }
        }
    }
    let present = base.is_some_and(|o| o.presence == Presence::Present);
    Ok(if deleted {
        Step::Form {
            page: item.page_of(key.name.as_deref().unwrap_or_default()),
            button: item.delete_button.clone(),
            fields: vec![],
        }
    } else if created && !present {
        fields.insert(0, (item.name_field.clone(), name.to_owned()));
        Step::Form {
            page: item.create.clone(),
            button: item.create_button.clone(),
            fields,
        }
    } else {
        Step::Form {
            page: item.page_of(key.name.as_deref().unwrap_or_default()),
            button: item.update_button.clone(),
            fields,
        }
    })
}

/// The tmui codec over one tmui driver.
#[derive(Clone)]
pub struct TmuiCodec {
    driver: Arc<TmuiDriver<Arc<dyn HttpExchange>>>,
}

impl std::fmt::Debug for TmuiCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TmuiCodec")
            .field("driver", &self.driver)
            .finish()
    }
}

fn not_sent(cause: Problem) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    }
}

impl TmuiCodec {
    /// The codec over a tmui driver.
    #[must_use]
    pub fn new(driver: TmuiDriver<Arc<dyn HttpExchange>>) -> Self {
        Self {
            driver: Arc::new(driver),
        }
    }

    /// The names of the objects of an item, from its list page.
    fn names(&self, call: &Call, item: &Item) -> Result<Vec<String>, Problem> {
        let page = self.driver.page(call, &item.list)?;
        let mut out: Vec<String> = bigip_driver_tmui::html::links(&page.html)
            .iter()
            .filter_map(|link| {
                // The link of the item ends with the query pair of the name
                // of the object, such as `properties.jsp?name=`.
                let at = link.find(&item.link)?;
                let (_, key) = item.link.rsplit_once(['?', '&'])?;
                let key = key.strip_suffix('=')?;
                let (_, query) = link[at..].split_once('?')?;
                form_urlencoded::parse(query.as_bytes())
                    .find(|(name, _)| name == key)
                    .map(|(_, name)| name.into_owned())
            })
            .filter(|name| name.starts_with(&item.folder))
            .collect();
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// The properties page of an object, or `None` when the object does not
    /// exist: the page then has no form of the item.
    fn properties(&self, call: &Call, item: &Item, name: &str) -> Result<Option<Page>, Problem> {
        let page = self.driver.page(call, &item.page_of(name))?;
        let has_form = page
            .form(FORM)
            .is_some_and(|form| item.fields.values().all(|f| form.field(f).is_some()));
        Ok(has_form.then_some(page))
    }

    fn input(item: &Item, name: &str, form: &Form) -> Input {
        let mut input = Input::new(item.kind.clone(), name);
        for (field, form_field) in &item.fields {
            if let Some(f) = form.field(form_field) {
                input = input.word(field, &f.value);
            }
        }
        input
    }

    /// Reads the objects of the GUI items of the plan into the batch.
    ///
    /// # Errors
    /// The problem of the tmui driver.
    pub fn read_into(
        &self,
        call: &Call,
        plan: &ReadPlan,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        for item in items() {
            let family = |k: &Kind| {
                k.as_str()
                    .strip_suffix(" *")
                    .is_some_and(|f| item.kind.as_str().starts_with(&format!("{f} ")))
            };
            let whole = plan.kinds.iter().any(|k| *k == item.kind || family(k));
            let mut names: Vec<String> = plan
                .names
                .iter()
                .filter(|k| k.kind == item.kind)
                .filter_map(|k| k.name.as_deref().map(str::to_owned))
                .collect();
            if whole {
                names.extend(self.names(call, item)?);
            }
            names.sort();
            names.dedup();
            for name in names {
                match self.properties(call, item, &name)? {
                    Some(page) => {
                        let form = page.form(FORM).expect("the page has the form");
                        batch.inputs.push(Native {
                            input: Self::input(item, &name, form),
                            revision: None,
                        });
                    }
                    None => batch.absent.push(ObjectRef::new(item.kind.clone(), &name)),
                }
            }
        }
        Ok(())
    }

    /// Sends the form of the unit one time. It reads the page again first,
    /// and sends nothing if the object changed after the preview. It records
    /// the receipt before the post.
    pub fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
        source: &dyn crate::Source,
    ) -> Outcome {
        let Some(item) = item(&unit.key.kind) else {
            return not_sent(problem(
                Class::Invalid,
                "bigip.tmui.change",
                format!("the GUI part has no form for {}", unit.key.kind.path()),
            ));
        };
        let Some(Step::Form {
            page,
            button,
            fields,
        }) = unit.steps.first()
        else {
            return not_sent(problem(
                Class::Invalid,
                "bigip.tmui.change",
                "the unit has no form",
            ));
        };
        let name = unit.key.name.as_deref().unwrap_or_default();
        // The fence: the object as its own page gives it now.
        let now = match self.properties(call, item, name) {
            Ok(now) => now,
            Err(cause) => return not_sent(cause),
        };
        if page_facts(item, now.as_ref().and_then(|p| p.form(FORM))) != unit.baseline_digest {
            return Outcome::NotCommitted {
                proof: Proof::Stale,
                cause: problem(
                    Class::Stale,
                    "bigip.tmui.stale",
                    format!(
                        "{} changed after the preview, so the form was not sent",
                        unit.key
                    ),
                ),
            };
        }
        // The page of the form, as a browser gets it before the save.
        let page = if *page == item.page_of(name) {
            now
        } else {
            match self.driver.page(call, page) {
                Ok(page) => Some(page),
                Err(cause) => return not_sent(cause),
            }
        };
        let Some(form) = page.as_ref().and_then(|p| p.form(FORM)) else {
            return not_sent(problem(
                Class::Unsupported,
                "bigip.tmui.form",
                format!("the page {page:?} has no form"),
            ));
        };
        let body = match fill(form, fields, button) {
            Ok(body) => body,
            Err(cause) => return not_sent(cause),
        };
        let receipt = Receipt::Form {
            at: unix_now(),
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return not_sent(cause);
        }
        match self.driver.post(call, &query(form, button), &body) {
            Ok(reply) if reply.messages.is_empty() => {
                crate::port::verify(source, call, unit, attempt)
            }
            Ok(reply) => Outcome::Refused {
                step: Some(0),
                problem: problem(
                    Class::Refused,
                    "bigip.tmui.refused",
                    format!(
                        "the Configuration utility refused the form: {}",
                        reply.messages.join("; ")
                    ),
                )
                .delivered(Delivery::Answered),
            },
            Err(cause) if cause.delivery == Delivery::NotSent => not_sent(cause),
            Err(cause) => Outcome::InDoubt {
                receipt: Some(receipt),
                next_check: std::time::SystemTime::now() + std::time::Duration::from_secs(5),
                cause,
            },
        }
    }

    /// Finds the outcome of an attempt by a readback. It never sends the
    /// form. Nothing revokes a save that the device got: until the request
    /// limit of the device has passed since the send, the save can still
    /// take effect, so a readback that does not show the change leaves the
    /// attempt in doubt. After the limit, the same readback proves that the
    /// attempt is dead. `limit` reads the request limit of the device, in
    /// seconds, from the time limit of its web server, which an operator can
    /// change; a limit that cannot be read leaves the attempt in doubt.
    pub fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
        source: &dyn crate::Source,
        limit: &dyn Fn(&Call) -> Result<u64, Problem>,
    ) -> Outcome {
        resolve_at(call, unit, attempt, receipt, source, limit, unix_now())
    }
}

/// As [`TmuiCodec::resolve`], at a time in seconds since the Unix epoch.
fn resolve_at(
    call: &Call,
    unit: &Unit,
    attempt: &str,
    receipt: Option<&Receipt>,
    source: &dyn crate::Source,
    limit: &dyn Fn(&Call) -> Result<u64, Problem>,
    now: u64,
) -> Outcome {
    let drift = match crate::port::verify(source, call, unit, attempt) {
        Outcome::Committed { readback, .. } if readback.drift.is_empty() => {
            return crate::audit::settle(source, call, unit, attempt, readback);
        }
        Outcome::Committed { readback, .. } => readback.drift,
        other => return other,
    };
    let limit = match limit(call) {
        Ok(limit) if limit > 0 => limit,
        Ok(_) => {
            return pending(
                receipt,
                30,
                format!(
                    "the device gives no request limit, so the save of the attempt can still take effect: {} differs",
                    drift.join(", ")
                ),
            );
        }
        Err(cause) => {
            return pending(
                receipt,
                30,
                format!(
                    "the request limit of the device could not be read ({}), so the save of the attempt can still take effect: {} differs",
                    cause.message,
                    drift.join(", ")
                ),
            );
        }
    };
    // A receipt without a time comes from an older store: the time of
    // the send is not known, so the limit counts from now.
    let at = match receipt {
        Some(Receipt::Form { at, .. }) => *at,
        _ => now,
    };
    if now < at.saturating_add(limit) {
        let wait = at.saturating_add(limit) - now;
        return pending(
            receipt,
            wait,
            format!(
                "the save of the attempt has not taken effect, but the device can still run it for {wait} s: {} differs",
                drift.join(", ")
            ),
        );
    }
    Outcome::NotCommitted {
        proof: Proof::Revoked,
        cause: problem(
            Class::Unavailable,
            "bigip.tmui.lost",
            format!(
                "the save of the attempt did not take effect within the request limit of the device: {} differs",
                drift.join(", ")
            ),
        ),
    }
}

/// An attempt whose save can still take effect: it is in doubt until a later
/// readback.
fn pending(receipt: Option<&Receipt>, wait: u64, message: String) -> Outcome {
    Outcome::InDoubt {
        receipt: receipt.cloned(),
        next_check: std::time::SystemTime::now() + std::time::Duration::from_secs(wait),
        cause: problem(Class::Unavailable, "bigip.tmui.pending", message),
    }
}

/// The time now, in seconds since the Unix epoch.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests;
