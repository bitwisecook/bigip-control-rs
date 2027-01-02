// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the iControl REST driver.
//!
//! It encodes the operations on one object as native steps in one REST
//! transaction: a create, a delete, or a PATCH of the fields. A change of a
//! pool member is a PATCH of that member, because the device resets the fields
//! that a write of the whole member list leaves out. Each unit has a fence: a data group whose name comes from the object
//! and the digest of its baseline, created in the same transaction as the
//! change.

use std::sync::Arc;

use bigip_call::secret::SecretToken;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_rest::{RestDriver, rest_name};
use bigip_object::{Form, Kind, ObjectRef, Observation, Value, escape, is_verbatim};
use bigip_planner::{Change, Operation};
use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};

mod access_copy;
mod cycle;
mod managed;
mod managed_inventory;
mod parts;
mod reply;

pub use cycle::{ACCESS_APPLY_ROUTE, WAF_BULK_ROUTE, access_apply_unit, waf_bulk_unit};
pub use managed::ManagedReads;
pub(crate) use managed_inventory::inventory_over;
pub use managed_inventory::{InventoryPages, InventoryRequest, ProjectedInventory};
pub use parts::{PART_ROUTE, is_subcollection};
pub use reply::{ReplyError, read_object};
pub(crate) use reply::{link_name, unfit, unfit_as_text};

/// The REST path of an object.
pub(crate) fn object_path(key: &ObjectRef) -> String {
    let kind = key.kind.path();
    match key.name.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => format!("/mgmt/tm/{kind}/{}", rest_name(name)),
        None => format!("/mgmt/tm/{kind}"),
    }
}

use super::{extensions, iapps, iapps_lx, onboarding, script};
use crate::baseline::first_contact::{self, Probe};
use crate::codec::blocks::{field_of, is_member};
use crate::codec::tmsh::software;
use crate::codec::zonerunner::{is_zonerunner, unreached};
use crate::port::{
    ChangeSet, Fence, Guarantee, Need, Outcome, Proof, QueueReceipt, Receipt, Recorder, Step,
    Transactions, Unit, commit_error, expect, fence_name, next_check, operation_name,
};
use crate::{Batch, DeviceIdentity, Native, POOL, ReadPlan, Source};
use bigip_driver_rest::{is_absent, is_no_kind, proves_absence};
use bigip_planner::baseline::first_contact as bootstrap;
use bigip_planner::baseline::onboarding as onboarding_plan;

/// The old route of a member change, which wrote the whole member list. The
/// device resets each field that such a write leaves out, in every member. No
/// unit gets this route now, and a stored unit can resolve but not submit.
pub const ROUTE: &str = "route:ltm-pool-replace:1";
/// The route of a create, a delete or a PATCH of the fields of one object
/// through a fenced REST transaction.
pub const OBJECT_ROUTE: &str = "route:rest-object:1";
/// The route of a PATCH of the changed fields of each pool member through a
/// fenced REST transaction.
pub const MEMBER_ROUTE: &str = "route:ltm-pool-member:1";
/// The message ID of "already exists".
const EXISTS: &str = crate::EXISTS_ID;

/// The REST codec over one exchange.
#[derive(Debug)]
pub struct RestCodec<E> {
    pub(super) driver: Arc<RestDriver<E>>,
    tmui: Option<crate::codec::tmui::TmuiCodec>,
    first_contact: Option<Probe>,
}

impl<E> Clone for RestCodec<E> {
    fn clone(&self) -> Self {
        Self {
            driver: Arc::clone(&self.driver),
            tmui: self.tmui.clone(),
            first_contact: self.first_contact.clone(),
        }
    }
}

impl<E: HttpExchange> RestCodec<E> {
    /// The `asm` codec over the same session.
    #[must_use]
    pub fn asm(&self) -> crate::codec::asm::AsmCodec<E> {
        crate::codec::asm::AsmCodec::over(Arc::clone(&self.driver))
    }
}

impl<E: HttpExchange> RestCodec<E> {
    /// A codec over the exchange.
    pub fn new(exchange: E) -> Self {
        Self {
            driver: Arc::new(RestDriver::new(exchange).with_classifier(crate::classify)),
            tmui: None,
            first_contact: None,
        }
    }

    /// Attaches the plain connection for the expired-password route.
    #[must_use]
    pub fn with_first_contact(mut self, probe: Probe) -> Self {
        self.first_contact = Some(probe);
        self
    }

    /// The codec with the tmui driver of the same device, for the items that
    /// only the Configuration utility writes. Without one, a change to such
    /// an item is refused.
    #[must_use]
    pub fn with_tmui(mut self, tmui: crate::codec::tmui::TmuiCodec) -> Self {
        self.tmui = Some(tmui);
        self
    }

    /// The request limit of the web server in front of the GUI, in seconds.
    fn request_limit(&self, call: &Call) -> Result<u64, Problem> {
        let reply = self.driver.get(call, "/mgmt/tm/sys/httpd")?;
        reply["requestTimeout"].as_u64().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.tmui.limit",
                "sys httpd has no request timeout",
            )
        })
    }

    /// A codec over the exchange whose driver resolves the secret tokens of
    /// its bodies just before the send.
    pub fn with_secrets(exchange: E, resolver: Arc<dyn bigip_secrets::SecretResolver>) -> Self {
        Self {
            driver: Arc::new(
                RestDriver::new(exchange)
                    .with_classifier(crate::classify)
                    .with_secrets(resolver),
            ),
            tmui: None,
            first_contact: None,
        }
    }

    /// The codec of the Declarative API over the same session.
    fn declared(&self) -> crate::codec::declared::DeclaredCodec<&E> {
        let codec = crate::codec::declared::DeclaredCodec::new(self.driver.exchange());
        match self.driver.secrets() {
            Some(resolver) => codec.with_secrets(resolver),
            None => codec,
        }
    }

    /// The driver.
    #[must_use]
    pub fn driver(&self) -> &RestDriver<E> {
        &self.driver
    }

    /// The path of an object, with its subcollections.
    pub(crate) fn object_path(key: &ObjectRef) -> String {
        object_path(key)
    }

    /// The path of the data group of the fence: its own, or the group of
    /// the provider that holds its record.
    fn fence_path(unit: &Unit) -> String {
        let group = match unit.fence_form() {
            Fence::Record { group, .. } => group,
            Fence::Group(name) => name,
            Fence::None => "",
        };
        format!(
            "/mgmt/tm/ltm/data-group/internal/{}",
            rest_name(&format!("/{}/{group}", unit.partition()))
        )
    }

    /// The step that makes the fence, if the unit has one.
    fn fence_step(unit: &Unit, run: &str, attempt: &str) -> Option<Step> {
        match unit.fence_form() {
            Fence::None => None,
            Fence::Group(name) => Some(Step::Rest {
                method: "POST".into(),
                path: "/mgmt/tm/ltm/data-group/internal".into(),
                body: json!({"name": name, "partition": unit.partition(), "type": "string",
                             "records": [{"name": attempt, "data": run}]}),
            }),
            // A record that exists makes the transaction fail, as a data
            // group that exists does.
            Fence::Record { record, .. } => Some(Step::Rest {
                method: "PATCH".into(),
                path: format!(
                    "{}?options=records%20add%20%7B%20{record}%20%7B%20data%20{}%20%7D%20%7D",
                    Self::fence_path(unit),
                    crate::port::fence_record_data(attempt, run)
                ),
                body: json!({}),
            }),
        }
    }

    /// Reads the fence: the attempt and the run in its record.
    fn read_fence(&self, call: &Call, unit: &Unit) -> Result<Option<(String, String)>, Problem> {
        Ok(self
            .read_fence_generation(call, unit)?
            .map(|(a, r, _)| (a, r)))
    }

    /// Reads the fence: the attempt and the run in its record, and the
    /// generation of the commit that made it. A record in the group of the
    /// provider has no generation of its own.
    fn read_fence_generation(
        &self,
        call: &Call,
        unit: &Unit,
    ) -> Result<Option<(String, String, Option<u64>)>, Problem> {
        let form = unit.fence_form();
        if form == Fence::None {
            return Ok(None);
        }
        let reply = match self.driver.get(call, &Self::fence_path(unit)) {
            Ok(reply) => reply,
            Err(problem) if is_absent(&problem) => {
                return Ok(None);
            }
            Err(problem) => return Err(problem),
        };
        let records = reply["records"].as_array().into_iter().flatten();
        Ok(match form {
            Fence::Record { record, .. } => records
                .filter(|r| r["name"].as_str() == Some(record))
                .find_map(|r| crate::port::read_fence_record_data(r["data"].as_str()?))
                .map(|(attempt, run)| (attempt, run, None)),
            _ => records.into_iter().next().map(|r| {
                (
                    r["name"].as_str().unwrap_or_default().to_owned(),
                    r["data"].as_str().unwrap_or_default().to_owned(),
                    reply["generation"].as_u64(),
                )
            }),
        })
    }

    /// The audit of an attempt that the fence names.
    fn audit_fenced(&self, call: &Call, unit: &Unit, attempt: &str) -> Outcome {
        match self.read_fence_generation(call, unit) {
            Ok(Some((winner, _, generation))) => crate::audit::audit(
                self,
                call,
                unit,
                attempt,
                crate::audit::Settled::Fenced { winner, generation },
            ),
            Ok(None) => crate::port::verify(self, call, unit, attempt),
            Err(cause) => Outcome::InDoubt {
                receipt: None,
                next_check: next_check(),
                cause,
            },
        }
    }

    /// The outcome from the fence, after a commit whose result is not known.
    /// Without a fence it is `absent`.
    fn by_fence(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<Receipt>,
        absent: Outcome,
    ) -> Outcome {
        match self.read_fence_generation(call, unit) {
            Ok(Some((winner, winner_run, generation)))
                if winner == attempt || winner_run == run =>
            {
                crate::audit::audit(
                    self,
                    call,
                    unit,
                    attempt,
                    crate::audit::Settled::Fenced { winner, generation },
                )
            }
            Ok(Some((winner, ..))) => Outcome::LostRace { winner },
            Ok(None) => absent,
            Err(problem) => Outcome::InDoubt {
                next_check: next_check(),
                receipt,
                cause: problem,
            },
        }
    }
}

/// The native record of one REST reply that has its subcollections expanded,
/// with model field names. The revision is the highest generation of the
/// object and of its parts.
///
/// # Errors
/// `invalid` for a reply that does not fit the catalogue.
pub fn native(kind: &bigip_object::Kind, reply: &Json) -> Result<Native, Problem> {
    let unfit =
        |error: ReplyError| Problem::new(Class::Invalid, "bigip.rest.reply", error.to_string());
    let flat = crate::codec::firewall::flat(kind, reply)
        .or_else(|| crate::codec::listener::flat(kind, reply))
        .or_else(|| crate::codec::node::flat(kind, reply));
    let reply = flat.as_ref().unwrap_or(reply);
    let mut input = read_object(kind, reply, crate::schema()).map_err(unfit)?;
    // The rules of an LTM policy, and the actions of each rule, are parts
    // too, so a staged copy finds the actions that name a WAF policy. The
    // text of the rules stays, so a search for names still finds them.
    if crate::codec::ltm_policy::is_policy(kind) {
        let items = |value: &Json, field: &str| {
            value[format!("{field}Reference")]["items"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        };
        for rule in items(reply, "rules") {
            let mut part = read_object(&Kind::new("ltm/policy/rules"), &rule, crate::schema())
                .map_err(unfit)?;
            crate::codec::ltm_policy::from_rest(&mut part, &rule);
            input.parts.push(part);
        }
    }
    for (word, part) in crate::codec::text_entries(kind) {
        if word == "rules" {
            continue;
        }
        // A wide IP and a data group have their entries in the reply, and not
        // in a subcollection.
        let items = match word {
            "pools" | "records" => &reply[word],
            crate::codec::ssl::ENTRIES => &reply[crate::codec::ssl::PROPERTY],
            "policies" => &reply["policiesReference"]["items"],
            "profiles" => &reply["profilesReference"]["items"],
            "virtual-servers" => &reply["virtualServersReference"]["items"],
            "devices" => &reply["devicesReference"]["items"],
            _ => &reply["membersReference"]["items"],
        };
        let items = items.as_array().map_or(&[][..], Vec::as_slice);
        // A pool without a full path names no object, so the text stays alone.
        let full = |item: &Json| link_name(item).is_some_and(|name| name.starts_with('/'));
        let items = match word {
            "pools" if !items.iter().all(full) => &[],
            _ => items,
        };
        for item in items {
            let mut entry = read_object(&part, item, crate::schema()).map_err(unfit)?;
            if word == "pools" {
                entry.name = link_name(item).map(Into::into);
            }
            crate::codec::dns::from_rest(&mut entry, item, reply);
            input.parts.push(entry);
        }
    }
    crate::codec::dns::drop_copies(&mut input);
    crate::codec::ssl::settle(&mut input, "/");
    crate::codec::device_file(&mut input);
    let parts = reply.as_object().into_iter().flatten();
    let parts = parts.filter(|(key, _)| key.ends_with("Reference"));
    let parts = parts
        .filter_map(|(_, value)| value["items"].as_array())
        .flatten();
    let revision = parts
        .filter(|part| part["ephemeral"] != "true")
        .filter_map(|part| part["generation"].as_u64())
        .chain(reply["generation"].as_u64())
        .max();
    Ok(Native { input, revision })
}

/// What the route of a kind answers.
enum Contents {
    /// The objects of a kind with names.
    Items(Vec<Json>),
    /// The one object of a kind without names.
    Single(Json),
}

/// True for the reply of the one object of a kind without names: its type is
/// that of an object, and it has no name.
fn is_single(kind: &Kind, reply: &Json) -> bool {
    let path = kind.path();
    let last = path.rsplit('/').next().unwrap_or_default();
    let state = format!("tm:{}:{last}state", path.replace('/', ":"));
    reply["kind"] == state.as_str()
        && ["fullPath", "name", "items"]
            .iter()
            .all(|field| reply.get(field).is_none())
}

/// The native record of the one object of a kind without names.
fn single(kind: &Kind, reply: &Json) -> Result<Native, Problem> {
    if !is_single(kind, reply) {
        return Err(unreadable(format!(
            "{kind}: the reply is not its one object"
        )));
    }
    let mut reply = reply.clone();
    reply["fullPath"] = json!("");
    native(kind, &reply)
}

// These reads describe one local system. Use its singleton row and ignore
// the link's authority because the link is never followed.
fn local_statistics<'a>(reply: &'a Json, row: &str) -> Option<&'a Json> {
    let entries = reply["entries"].as_object()?;
    let (link, value) = entries.iter().next()?;
    let path = link.split_once('?').map_or(link.as_str(), |(path, _)| path);
    (entries.len() == 1 && path.ends_with(row)).then(|| &value["nestedStats"]["entries"])
}

/// Whether the account reads the folder of the partition.
pub(super) fn sees_partition<E: HttpExchange>(
    driver: &RestDriver<E>,
    call: &Call,
    partition: &str,
) -> Result<bool, Problem> {
    let path = format!(
        "/mgmt/tm/sys/folder/{}",
        rest_name(&format!("/{partition}"))
    );
    match driver.get(call, &path) {
        Ok(_) => Ok(true),
        Err(problem) if is_absent(&problem) || problem.class == Class::Denied => Ok(false),
        Err(problem) => Err(problem),
    }
}

/// The application service that the marker of a folder names.
pub(super) fn folder_owner<E: HttpExchange>(
    driver: &RestDriver<E>,
    call: &Call,
    folder: &str,
) -> Result<Option<Box<str>>, Problem> {
    let path = format!("/mgmt/tm/sys/folder/{}", rest_name(folder));
    match driver.get(call, &path) {
        Ok(reply) => Ok(reply["appService"]
            .as_str()
            .filter(|owner| !matches!(*owner, "" | "none"))
            .map(Into::into)),
        Err(problem) if is_absent(&problem) => Ok(None),
        Err(problem) => Err(problem),
    }
}

fn as3_tenant_absent(reply: &Json, partition: &str) -> bool {
    let expected = format!("specified Tenant(s) '{partition}' not found in declaration");
    reply["code"] == 404
        && reply.get("class").is_none()
        && reply.get(partition).is_none()
        && (reply["message"] == "declaration in specified path not found"
            || (reply["statusCode"] == 404 && reply["errorMessage"] == expected))
}

impl<E: HttpExchange> Source for RestCodec<E> {
    fn sees_partition(&self, call: &Call, partition: &str) -> Result<bool, Problem> {
        sees_partition(&self.driver, call, partition)
    }

    fn folder_owner(&self, call: &Call, folder: &str) -> Result<Option<Box<str>>, Problem> {
        folder_owner(&self.driver, call, folder)
    }

    fn as3_partition_owner(&self, call: &Call, partition: &str) -> Result<Option<bool>, Problem> {
        let tenant = bigip_planner::as3::key(partition).ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "invalid AS3 tenant name",
            )
        })?;
        if !self.driver.exchange().protects_secrets() {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.connection.carrier",
                "AS3 ownership requires protected device replies",
            ));
        }
        let encoded = bigip_driver_rest::routes::encode_object_name(partition);
        let path = format!("/mgmt/shared/appsvcs/declare/{encoded}?showHash=true");
        let response = self.driver.get_accepting(call, &path, |response| {
            response.status == 404
                && serde_json::from_slice::<Json>(&response.body)
                    .is_ok_and(|reply| as3_tenant_absent(&reply, partition))
        });
        match response {
            Ok(Json::Null) => Ok(Some(false)),
            Ok(reply) if as3_tenant_absent(&reply, partition) => Ok(Some(false)),
            Ok(reply)
                if reply["class"] == "ADC"
                    && reply[partition]["class"] == "Tenant"
                    && reply[partition]["optimisticLockKey"]
                        .as_str()
                        .is_some_and(|key| !key.is_empty()) =>
            {
                Ok(Some(true))
            }
            Ok(_) => Err(Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                "AS3 did not prove the declaration and lock key for this tenant",
            )
            .delivered(Delivery::Answered)),
            Err(mut problem) => {
                let missing_service = is_no_kind(&problem);
                problem.native.text = None;
                if missing_service {
                    return Err(no_kind(&tenant.kind, problem));
                }
                Err(problem)
            }
        }
    }

    fn onboarding(&self) -> Option<&dyn crate::baseline::onboarding::OnboardingSource> {
        Some(self)
    }

    fn license_status(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::LicenseStatus>, Problem> {
        use crate::baseline::license;

        if !self.driver.exchange().protects_secrets() {
            return Err(license::needs_protected_reply());
        }
        match self.driver.get(call, license::PATH) {
            Ok(reply) => Ok(Some(license::from_rest(local_statistics(
                &reply,
                "/mgmt/tm/sys/license/0",
            )))),
            Err(error) if error.class == Class::NotFound && error.native.status == Some(404) => {
                Ok(None)
            }
            Err(error) => Err(license::read_error(&error)),
        }
    }

    fn baseline_readiness(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::Readiness>, Problem> {
        let get = |path| match self.driver.get(call, path) {
            Ok(reply) => Ok(Some(reply)),
            Err(problem)
                if problem.class == Class::NotFound && problem.native.status == Some(404) =>
            {
                Ok(None)
            }
            Err(problem) => Err(problem),
        };
        let Some(mcp) = get("/mgmt/tm/sys/mcp-state")? else {
            return Ok(None);
        };
        let Some(ready) = get("/mgmt/tm/sys/ready")? else {
            return Ok(None);
        };
        let phase = local_statistics(&mcp, "/mgmt/tm/sys/mcp-state/0")
            .and_then(|stats| stats["phase"]["description"].as_str())
            .filter(|phase| !phase.is_empty());
        let flags = local_statistics(&ready, "/mgmt/tm/sys/ready/0");
        let flag = |name: &str| match flags.and_then(|stats| stats[name]["description"].as_str()) {
            Some("yes") => Some(true),
            Some("no") => Some(false),
            _ => None,
        };
        Ok(Some(crate::baseline::Readiness {
            mcp_phase: phase.map(str::to_owned),
            config: flag("configReady"),
            license: flag("licenseReady"),
            provision: flag("provisionReady"),
        }))
    }

    fn read_statistics(
        &self,
        call: &Call,
        view: &crate::View,
        kind: &Kind,
    ) -> Result<Option<crate::stats::Joined>, Problem> {
        use crate::stats::{self, Driver, Reading};
        let route = Driver::Rest;
        if !stats::supports(route, kind) {
            return Ok(None);
        }
        stats::read_rest(call, &self.driver, view, kind, &Reading::live(route)).map(Some)
    }

    fn own_fields(
        &self,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Option<std::collections::BTreeSet<Box<str>>>, Problem> {
        let path = format!("{}?options=non-default-properties", object_path(key));
        let reply = self.driver.get(call, &path)?;
        let names = reply.as_object().into_iter().flatten();
        let names = names.map(|(name, _)| name.as_str());
        Ok(Some(crate::codec::catalogue_names(
            &key.kind,
            names,
            |field| &field.rest,
        )))
    }

    fn waf_sync_groups(
        &self,
        call: &Call,
    ) -> Result<Option<std::collections::BTreeSet<String>>, Problem> {
        let reply = self.driver.get(call, "/mgmt/tm/cm/device-group")?;
        let groups = reply["items"].as_array().into_iter().flatten();
        crate::copy::waf_sync_groups(groups.map(|group| {
            let text = |field: &str| group[field].as_str();
            (text("fullPath").unwrap_or_default().into(), text("asmSync"))
        }))
        .map(Some)
    }

    fn hardware(&self, call: &Call) -> Result<Option<String>, Problem> {
        let reply = self.driver.get(call, software::REST_MEMBERS)?;
        if reply["items"].as_array().is_none_or(Vec::is_empty) {
            let reply = self.driver.get(call, software::REST_HARDWARE)?;
            return Ok(software::rest_hardware_member(&reply));
        }
        Ok(software::rest_member(&reply))
    }

    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        let reply = self.driver.get(call, "/mgmt/tm/sys/version")?;
        let entries = reply["entries"]
            .as_object()
            .and_then(|e| e.values().next())
            .map(|e| &e["nestedStats"]["entries"]);
        let field = |name: &str| {
            entries
                .and_then(|e| e[name]["description"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        Ok(DeviceIdentity {
            version: field("Version"),
            build: field("Build"),
        })
    }

    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            epochs: std::collections::BTreeMap::new(),
            source: "rest".into(),
            complete: true,
            supplied: true,
            reach: crate::Reach::Kinds,
            activations: std::collections::BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        // The items that only the GUI writes come from the tmui driver, where
        // the driver has one.
        if let Some(tmui) = &self.tmui {
            tmui.read_into(call, plan, &mut batch)
                .map_err(|problem| problem.operation("adaptor.load"))?;
        } else {
            crate::codec::tmui::leave_unread(plan, &mut batch.joined.unread);
        }
        for key in plan
            .names
            .iter()
            .filter(|key| !crate::codec::tmui::is_tmui(&key.kind))
        {
            if is_zonerunner(&key.kind) {
                let unread = &mut batch.joined.unread.names;
                unread.insert(key.clone(), unreached(&key.kind));
                continue;
            }
            self.read_key(call, key, &mut batch)
                .map_err(|problem| problem.operation("adaptor.load"))?;
        }
        for kind in plan
            .kinds
            .iter()
            .filter(|kind| !crate::codec::tmui::is_tmui(kind))
        {
            if is_zonerunner(kind) {
                let unread = &mut batch.joined.unread.kinds;
                unread.insert(kind.clone(), unreached(kind));
                continue;
            }
            self.read_kind(call, kind, &plan.names, &mut batch)
                .map_err(|problem| problem.operation("adaptor.load"))?;
        }
        crate::codec::firewall::activations(self, call, &mut batch);
        Ok(batch)
    }

    fn names(&self, call: &Call, kind: &Kind) -> Result<Option<Vec<ObjectRef>>, Problem> {
        if kind.as_str().ends_with(" *") || !crate::cache::is_plain(kind) {
            return Ok(None);
        }
        let Contents::Items(items) = self
            .pages(call, kind, "%24select=fullPath")
            .map_err(|problem| problem.operation("adaptor.names"))?
        else {
            return Ok(None);
        };
        // Some services leave the full path out of their items.
        Ok(items
            .iter()
            .map(|item| Some(ObjectRef::new(kind.clone(), item["fullPath"].as_str()?)))
            .collect())
    }
}

/// The size of a page of a collection.
const PAGE: usize = 500;

fn collection_path(kind: &Kind) -> String {
    format!("/mgmt/tm/{}", kind.path())
}

/// The problem of a kind that the device does not have over REST, with the
/// native facts of its reply.
fn no_kind(kind: &Kind, reply: Problem) -> Problem {
    let text = format!(
        "iControl REST on this device does not have {}, because of its version or its modules",
        kind.path()
    );
    Problem {
        class: Class::Unsupported,
        code: "bigip.rest.no-kind".into(),
        message: text,
        retry: bigip_call::Advice::Never,
        ..reply
    }
}

/// Leaves the object unread when the device does not have the service that holds
/// it. That says nothing about the object.
fn without_service(
    key: &ObjectRef,
    batch: &mut Batch,
    read: Result<(), Problem>,
) -> Result<(), Problem> {
    match read {
        Err(problem) if is_no_kind(&problem) => {
            let unread = &mut batch.joined.unread.names;
            unread.insert(key.clone(), no_kind(&key.kind, problem));
            Ok(())
        }
        read => read,
    }
}

fn unreadable(what: String) -> Problem {
    Problem::new(Class::Invalid, "bigip.rest.reply", what).operation("adaptor.load")
}

fn no_list(what: String) -> Problem {
    Problem::new(Class::Unsupported, "bigip.load.no-list", what).operation("adaptor.load")
}

/// Checks that a reply is a page of the list of a kind. The type of most lists
/// follows from the path. The services beside tmsh, such as those of `asm` and
/// `access`, have other types, so the link of the page to itself must fit there.
fn check_page(kind: &Kind, reply: &Json) -> Result<(), Problem> {
    let path = kind.path();
    let last = path.rsplit('/').next().unwrap_or_default();
    let exact = format!("tm:{}:{last}collectionstate", path.replace('/', ":"));
    let own = reply["selfLink"].as_str().is_some_and(|link| {
        let link = link.split('?').next().unwrap_or_default();
        link.split_once("/mgmt/")
            .is_some_and(|(_, rest)| rest.strip_prefix("tm/") == Some(&*path))
    });
    let fits = match reply["kind"].as_str() {
        Some(native) if native == exact => true,
        Some(native) if own && native.ends_with("stats") => {
            return Err(crate::codec::no_configuration(kind).operation("adaptor.load"));
        }
        Some(native) => own && native.ends_with("collectionstate"),
        // `cloud services iapp` gives a list without a type and a link.
        None => reply["selfLink"].is_null() && reply["items"].is_array(),
    };
    if fits && (reply["items"].is_array() || !bigip_driver_rest::has_references(reply)) {
        return Ok(());
    }
    Err(unreadable(format!("{kind}: the reply is not a page")))
}

/// Checks that each item of a list has a name of its own, because a view finds
/// an object by its name.
fn check_names(kind: &Kind, items: &[Json]) -> Result<(), Problem> {
    let is_group = |item: &Json| {
        let mut names = ["fullPath", "name", "id"].iter();
        item["reference"]["link"].is_string() && names.all(|name| item[name].is_null())
    };
    if !items.is_empty() && items.iter().all(is_group) {
        return Err(no_list(format!(
            "{kind} is a group of kinds and has no objects: load one of its kinds"
        )));
    }
    let mut names = std::collections::BTreeSet::new();
    let mut without = items
        .iter()
        .filter(|item| item["fullPath"].is_null() && item["selfLink"].is_string());
    if without.any(|item| !item["name"].as_str().is_some_and(|name| names.insert(name))) {
        return Err(no_list(format!(
            "iControl REST gives the objects of {kind} without a name of their own, so a load cannot tell them apart"
        )));
    }
    Ok(())
}

impl<E: HttpExchange> RestCodec<E> {
    fn read_key(&self, call: &Call, key: &ObjectRef, batch: &mut Batch) -> Result<(), Problem> {
        match key.kind.path().as_str() {
            crate::codec::declared::KIND => {
                let read = self.declared().read_into(call, key, batch);
                return without_service(key, batch, read);
            }
            bigip_planner::iapps::SERVICE | bigip_planner::iapps::TEMPLATE => {
                return self.iapp_read_into(call, key, batch);
            }
            bigip_application::iapps_lx::KIND => {
                let read = self.lx_block_into(call, key, batch);
                return without_service(key, batch, read);
            }
            #[cfg(feature = "document-types")]
            bigip_planner::as3::KIND => {
                let read = self.as3_read_into(call, key, batch);
                return without_service(key, batch, read);
            }
            bigip_planner::baseline::extensions::KIND => {
                return self.extensions_read_into(call, key, batch);
            }
            onboarding_plan::KIND => return self.onboarding_read(call, key, batch),
            bigip_planner::baseline::network::KIND => {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.connection.carrier",
                    "management network lists require the explicit tmsh singleton fields",
                ));
            }
            bigip_planner::baseline::network_objects::KIND
            | bigip_planner::baseline::license::KIND
            | bigip_planner::baseline::trust::KIND
            | bigip_planner::baseline::device_groups::KIND
            | bigip_planner::baseline::failover::KIND
            | bigip_planner::baseline::traffic_groups::KIND
            | bigip_planner::baseline::counters::KIND
            | bigip_planner::baseline::file_objects::KIND => {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.connection.carrier",
                    "this device step requires protected tmsh evidence",
                ));
            }
            bigip_planner::baseline::software_boot::KIND => {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.connection.carrier",
                    "software boot preview requires protected tmsh boot-volume and platform evidence",
                ));
            }
            bigip_planner::baseline::software::KIND => {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.connection.carrier",
                    "software installation requires tmsh boot-volume evidence",
                ));
            }
            _ if crate::codec::asm::is_waf(&key.kind) => {
                return self.asm().read_into(call, key, batch);
            }
            _ => {}
        }
        match self.driver.get(
            call,
            &format!("{}?expandSubcollections=true", Self::object_path(key)),
        ) {
            Ok(reply) => {
                self.activation(call, key, &reply, batch);
                let one = key.name.as_deref().unwrap_or_default().is_empty();
                batch.inputs.push(if one {
                    single(&key.kind, &reply)?
                } else {
                    native(&key.kind, &reply)?
                });
            }
            Err(problem) if proves_absence(&problem, &collection_path(&key.kind)) => {
                batch.absent.push(key.clone());
            }
            Err(problem) if is_no_kind(&problem) || problem.class == Class::NotFound => {
                let unread = &mut batch.joined.unread.names;
                unread.insert(key.clone(), no_kind(&key.kind, problem));
            }
            Err(problem) => return Err(problem),
        }
        Ok(())
    }

    fn read_kind(
        &self,
        call: &Call,
        kind: &Kind,
        named: &[ObjectRef],
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        let path = kind.path();
        match path.as_str() {
            bigip_planner::iapps::SERVICE | bigip_planner::iapps::TEMPLATE => {
                for item in self.collection(call, kind)? {
                    let name = item["fullPath"]
                        .as_str()
                        .ok_or_else(|| unreadable("an iApps resource has no full path".into()))?;
                    batch
                        .inputs
                        .push(iapps::native(&ObjectRef::new(kind.clone(), name), &item)?);
                }
                return Ok(());
            }
            bigip_application::iapps_lx::KIND => return self.lx_blocks_into(call, batch),
            bigip_planner::baseline::extensions::KIND | onboarding_plan::KIND => {
                let key = if path == onboarding_plan::KIND {
                    onboarding_plan::key()
                } else {
                    bigip_planner::baseline::extensions::key()
                };
                if !named.contains(&key) {
                    self.read_key(call, &key, batch)?;
                }
                return Ok(());
            }
            _ if crate::codec::asm::is_waf(kind) => {
                return self.asm().read_all(call, kind, batch);
            }
            _ => {}
        }
        let kinds = match kind.as_str().strip_suffix(" *") {
            Some(family) => self.family(call, family)?,
            None => vec![kind.clone()],
        };
        for one in kinds {
            let contents = match self.contents(call, &one) {
                Err(problem) if one == *kind && is_no_kind(&problem) => {
                    let unread = &mut batch.joined.unread.kinds;
                    unread.insert(one, no_kind(kind, problem));
                    continue;
                }
                // A family has only configuration.
                Err(problem) if one != *kind && problem.code == "bigip.load.runtime" => continue,
                contents => contents?,
            };
            let kind = one;
            let items = match contents {
                Contents::Items(items) => items,
                Contents::Single(reply) => {
                    // A key of the same read gave it.
                    if !named.contains(&ObjectRef::new(kind.clone(), "")) {
                        batch.inputs.push(single(&kind, &reply)?);
                    }
                    continue;
                }
            };
            for item in items {
                if let Some(name) = item["fullPath"].as_str() {
                    let key = ObjectRef::new(kind.clone(), name);
                    self.activation(call, &key, &item, batch);
                }
                batch.inputs.push(native(&kind, &item)?);
            }
        }
        Ok(())
    }

    /// Adds the activation of an owner of an apply cycle to the batch. A
    /// statistic that cannot be read leaves the marker unknown.
    fn activation(&self, call: &Call, key: &ObjectRef, reply: &Json, batch: &mut Batch) {
        let stats = || {
            self.driver
                .get(call, &format!("{}/stats", Self::object_path(key)))
                .ok()
        };
        if let Some(activation) = crate::cycle::rest_activation(key, reply, stats) {
            batch.activations.insert(key.clone(), activation);
        }
    }

    /// The kinds in a family, such as each type of monitor.
    fn family(&self, call: &Call, family: &str) -> Result<Vec<Kind>, Problem> {
        let path = format!("/mgmt/tm/{}", family.replace(' ', "/"));
        let reply = self.driver.get(call, &path)?;
        let mut kinds = vec![];
        for item in reply["items"].as_array().into_iter().flatten() {
            let link = item.pointer("/reference/link").and_then(Json::as_str);
            let last = link
                .and_then(|link| link.split('?').next()?.rsplit_once(&format!("{path}/")))
                .map(|(_, last)| last)
                .filter(|last| {
                    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
                    !last.is_empty() && last.chars().all(plain)
                });
            let last =
                last.ok_or_else(|| unreadable(format!("{path} lists an unexpected address")))?;
            kinds.push(Kind::new(&format!("{family} {last}")));
        }
        kinds.retain(|kind| !crate::codec::is_runtime(kind));
        Ok(kinds)
    }

    /// The items of a kind that has names.
    fn collection(&self, call: &Call, kind: &Kind) -> Result<Vec<Json>, Problem> {
        match self.contents(call, kind)? {
            Contents::Items(items) => Ok(items),
            Contents::Single(_) => Err(unreadable(format!("{kind}: the reply is not a page"))),
        }
    }

    /// Every item of a collection. Each page is asked for by number, so each
    /// request expands the subcollections: a page without them looks the same
    /// as pools that have no members.
    ///
    /// A kind without names, such as `sys dns`, answers with its one object.
    fn contents(&self, call: &Call, kind: &Kind) -> Result<Contents, Problem> {
        let contents = self.pages(call, kind, "expandSubcollections=true")?;
        if let Contents::Items(items) = &contents {
            check_names(kind, items)?;
        }
        Ok(contents)
    }

    fn pages(&self, call: &Call, kind: &Kind, option: &str) -> Result<Contents, Problem> {
        let mut items: Vec<Json> = vec![];
        let mut progress = bigip_driver_rest::CollectionProgress::default();
        loop {
            let path = format!(
                "/mgmt/tm/{}?{option}&%24top={PAGE}&%24skip={}",
                kind.path(),
                items.len()
            );
            let mut reply = self.driver.get(call, &path)?;
            if items.is_empty() && is_single(kind, &reply) {
                return Ok(Contents::Single(reply));
            }
            check_page(kind, &reply)?;
            let page = match reply.get_mut("items").map(Json::take) {
                Some(Json::Array(page)) => page,
                None => vec![],
                Some(_) => return Err(unreadable(format!("{kind}: a page has no list of items"))),
            };
            // Without this test, a device that ignores `$skip` never stops.
            if page.first().is_some_and(|first| items.contains(first)) {
                return Err(unreadable(format!("{kind}: the same page came again")));
            }
            let more = progress
                .advance(&reply, page.len(), PAGE, &kind.to_string())
                .map_err(|problem| problem.operation("adaptor.load"))?;
            items.extend(page);
            if !more {
                return Ok(Contents::Items(items));
            }
        }
    }
}

/// The field names and forms of one kind in REST, from the catalogue.
fn field<'s>(kind: &Kind, name: &str) -> Option<&'s bigip_object::Field> {
    crate::schema().get(kind)?.get(name)
}

pub(super) fn unsupported(key: &ObjectRef, message: String) -> Problem {
    Problem::new(Class::Unsupported, "bigip.units.field", message).target(key.to_string())
}

/// The REST form of one value of a field.
fn rest_value(kind: &Kind, key: &ObjectRef, name: &str, value: &Value) -> Result<Json, Problem> {
    let known = field(kind, name);
    Ok(match &*crate::codec::writable(kind, name, value) {
        Value::Integer(n) if known.is_some_and(|f| f.form == Form::Time) => {
            if *n <= 0 {
                return Err(unsupported(
                    key,
                    format!("{name} needs a time after 1970: clear it to have no time"),
                ));
            }
            let text = bigip_object::utc_text(*n).ok_or_else(|| {
                unsupported(key, format!("{name} needs a year from 0000 to 9999"))
            })?;
            json!(text)
        }
        Value::Integer(n) => json!(n),
        Value::Flag(b) => match known.and_then(|f| f.opposite.as_ref()) {
            None => json!(b),
            Some(_) => {
                return Err(unsupported(
                    key,
                    format!("{name} is a flag with two keywords, which no codec writes yet"),
                ));
            }
        },
        Value::List(items) => json!(items.iter().map(ToString::to_string).collect::<Vec<_>>()),
        Value::Text(text)
            if known.is_some_and(|f| f.form == Form::Text)
                && !is_verbatim(kind, name)
                && crate::content::content().form(&kind.path(), name)
                    != crate::content::ContentForm::Script =>
        {
            json!(escape(text))
        }
        other => json!(other.to_string()),
    })
}

/// The REST form of the default of a field.
fn rest_default(kind: &Kind, key: &ObjectRef, name: &str) -> Result<Json, Problem> {
    let known = field(kind, name)
        .ok_or_else(|| unsupported(key, format!("the catalogue does not know {name}")))?;
    match (&known.form, known.omitted.as_deref()) {
        (Form::Links(_), _) => Ok(json!([])),
        // The device shows this word for a time that is not set.
        (Form::Time, _) if known.keywords.iter().any(|k| &**k == "epoch") => Ok(json!("epoch")),
        (Form::Time, _) => Err(unsupported(
            key,
            format!("no lab result shows how REST clears {name}"),
        )),
        (Form::List(_), Some(text)) => rest_value(kind, key, name, &known.form.read(text)),
        (Form::Integer, Some(text)) => Ok(text
            .parse::<i64>()
            .map_or_else(|_| json!(text), |n| json!(n))),
        (_, Some(text)) => Ok(json!(text)),
        (_, None)
            if known.keywords.iter().any(|k| &**k == "none")
                || crate::codec::clears_with_none(kind, name) =>
        {
            Ok(json!("none"))
        }
        (Form::List(_), None) => Ok(json!([])),
        _ => Err(unsupported(
            key,
            format!("the catalogue has no default for {name}"),
        )),
    }
}

/// The REST form of a change of one field.
pub(crate) fn rest_change(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
) -> Result<Json, Problem> {
    match change {
        Change::Set(value) => rest_value(kind, key, name, value),
        Change::Clear => rest_default(kind, key, name),
        Change::Null => match field(kind, name) {
            Some(known) if known.keywords.iter().any(|k| &**k == "none") => Ok(json!("none")),
            _ => Err(unsupported(key, format!("{name} has no null"))),
        },
        // The token goes in the body; the driver puts the value in its place
        // just before the send.
        Change::Secret(token) => Ok(json!(token)),
        Change::Irreversible => Err(Problem::new(
            Class::Invalid,
            "bigip.units.irreversible",
            format!("{key} {name} has no earlier value to write"),
        )),
        Change::Create(_) | Change::Delete => Err(Problem::new(
            Class::Invalid,
            "bigip.units.field",
            "a create or a delete is not a change of a field",
        )),
    }
}

/// The REST name and value of a change of one field of an object. A flag
/// with two keywords, such as `enabled` and `disabled`, is the keyword of
/// its value set to true, as the device shows it.
pub(crate) fn rest_field(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
) -> Result<(String, Json), Problem> {
    if let Some(known) = field(kind, name)
        && let Some((_, opposite)) = &known.opposite
    {
        let on = match change {
            Change::Set(Value::Flag(on)) => *on,
            Change::Clear => known.omitted.as_deref() != Some("false"),
            _ => return Err(unsupported(key, format!("{name} takes only true or false"))),
        };
        let word = if on {
            known.rest.to_string()
        } else {
            opposite.to_string()
        };
        return Ok((word, json!(true)));
    }
    if let Some(value) = crate::codec::dns::rest_value(kind, key, name, change) {
        return Ok((name.to_owned(), value?));
    }
    if let Some(property) = crate::codec::ltm_policy::rest_property(kind, key, name, change) {
        return property;
    }
    if let Some(property) = crate::codec::listener::rest_property(kind, key, name, change) {
        return property;
    }
    if let Some(property) = crate::codec::node::rest_property(kind, key, name, change) {
        return property;
    }
    if let Some(value) = crate::codec::ssl::rest_options(kind, name, change) {
        return Ok((rest_name_of(kind, name), value));
    }
    if let Some(value) = crate::codec::blocks::rest_value(kind, name, change) {
        return Ok((name.to_owned(), value));
    }
    Ok((
        rest_name_of(kind, name),
        rest_change(kind, key, name, change)?,
    ))
}

/// The name, partition and sub-path of a full path, as REST makes an object.
fn rest_identity(key: &ObjectRef) -> Result<serde_json::Map<String, Json>, Problem> {
    let name = key.name.as_deref().unwrap_or_default();
    let parts: Vec<&str> = name.trim_start_matches('/').split('/').collect();
    let mut identity = serde_json::Map::new();
    match parts.as_slice() {
        [partition, last] => {
            identity.insert("partition".into(), json!(partition));
            identity.insert("name".into(), json!(last));
        }
        [partition, folder, last] => {
            identity.insert("partition".into(), json!(partition));
            identity.insert("subPath".into(), json!(folder));
            identity.insert("name".into(), json!(last));
        }
        _ => {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.units.name",
                format!("{name} is not a full path in a partition"),
            ));
        }
    }
    Ok(identity)
}

/// The native name of a field in REST.
fn rest_name_of(kind: &Kind, name: &str) -> String {
    // The code of a kind, such as the source of an iRule, has its own REST
    // name in the schema.
    if name == crate::CODE
        && let Some(code) = crate::schema().get(kind).and_then(|k| k.code.as_deref())
    {
        return code.to_owned();
    }
    field(kind, name).map_or_else(|| name.to_owned(), |f| f.rest.to_string())
}

/// The code that a PATCH of these fields must repeat: BIG-IP erases the code of
/// an object when the PATCH does not have it, and answers 200 (WB-076).
fn code_to_keep<'o>(
    object: &'o Observation,
    mut fields: impl Iterator<Item = &'o str>,
) -> Option<(&'static str, Option<&'o Value>)> {
    let word = crate::schema().get(&object.key.kind)?.code.as_deref()?;
    let kept = !fields.any(|field| field == crate::CODE);
    kept.then(|| (word, object.fields.get(crate::CODE).and_then(|s| s.value())))
}

/// Adds the code of the baseline to the PATCH of another field.
fn keep_code(
    object: &Observation,
    fields: &[&&Operation],
    body: &mut serde_json::Map<String, Json>,
) -> Result<(), Problem> {
    let names = fields.iter().filter_map(|op| op.field.as_deref());
    let Some((word, code)) = code_to_keep(object, names) else {
        return Ok(());
    };
    let Some(Value::Text(code)) = code else {
        let key = &object.key;
        return Err(Problem::new(
            Class::Invalid,
            "bigip.units.baseline",
            format!("the code of {key} was not read, and BIG-IP erases it when a change does not send it again"),
        )
        .target(key.to_string()));
    };
    body.insert(word.to_owned(), json!(code));
    Ok(())
}

/// Puts the change of one member of a nested block in a body. The device keeps
/// the members that the body leaves out.
fn put_member(
    key: &ObjectRef,
    op: &Operation,
    body: &mut serde_json::Map<String, Json>,
) -> Result<(), Problem> {
    if let Some(block) = field_of(&op.target) {
        let name = op.field.as_deref().unwrap_or_default();
        let (word, value) = rest_field(&op.target.kind, key, name, &op.change)?;
        let block = body.entry(&*block.rest).or_insert_with(|| json!({}));
        block[word] = value;
    }
    Ok(())
}

/// The native steps of the operations on one object.
fn steps(object: &Observation, ops: &[&Operation]) -> Result<(Vec<Step>, Vec<Need>), Problem> {
    let key = &object.key;
    let kind = &key.kind;
    let path = RestCodec::<crate::preview::NoExchange>::object_path(key);
    let mut needs = Vec::new();
    let mut need = |op: &Operation, route: &str| {
        needs.push(Need {
            kind: crate::codec::recorded_kind(op),
            operation: operation_name(op).into(),
            route: route.into(),
        });
    };
    crate::codec::blocks::check(key, ops)?;
    let (members, ops): (Vec<&Operation>, Vec<&Operation>) =
        ops.iter().copied().partition(|op| is_member(op));
    let (entries, own): (Vec<&Operation>, Vec<&Operation>) =
        ops.into_iter().partition(|op| op.target.parent.is_some());
    let mut out = Vec::new();
    let create = own.iter().find_map(|op| match &op.change {
        Change::Create(fields) => Some((op, fields)),
        _ => None,
    });
    let delete = own.iter().find(|op| op.change == Change::Delete);
    let fields: Vec<&&Operation> = own.iter().filter(|op| op.field.is_some()).collect();
    if let Some(op) = delete {
        if own.len() > 1 || entries.iter().any(|op| op.change != Change::Delete) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.units.delete",
                format!("{key} is deleted and changed in one draft"),
            ));
        }
        need(op, OBJECT_ROUTE);
        out.push(Step::Rest {
            method: "DELETE".into(),
            path,
            body: Json::Null,
        });
        return Ok((out, needs));
    }
    if let Some((op, created)) = create {
        need(op, OBJECT_ROUTE);
        let mut body = rest_identity(key)?;
        for (name, value) in created {
            let (word, value) = rest_field(kind, key, name, &Change::Set(value.clone()))?;
            crate::codec::node::insert(&mut body, word, value);
        }
        for op in &fields {
            let name = op.field.as_deref().unwrap_or_default();
            let (word, value) = rest_field(kind, key, name, &op.change)?;
            crate::codec::node::insert(&mut body, word, value);
        }
        parts::into_create(key, &entries, &mut body)?;
        for op in &entries {
            need(op, PART_ROUTE);
        }
        out.push(Step::Rest {
            method: "POST".into(),
            path: format!("/mgmt/tm/{}", kind.path()),
            body: Json::Object(body),
        });
    } else if !fields.is_empty() && script::is_script(kind) {
        for op in &fields {
            need(op, script::REPLACE_ROUTE);
        }
        out.extend(script::steps(object, &fields, rest_identity(key)?, &path)?);
    } else if !fields.is_empty() || !members.is_empty() {
        let mut body = serde_json::Map::new();
        for op in &fields {
            need(op, OBJECT_ROUTE);
            let name = op.field.as_deref().unwrap_or_default();
            let (word, value) = rest_field(kind, key, name, &op.change)?;
            crate::codec::node::insert(&mut body, word, value);
        }
        for op in &members {
            need(op, OBJECT_ROUTE);
            put_member(key, op, &mut body)?;
        }
        crate::codec::listener::drop_pool(&mut body);
        keep_code(object, &fields, &mut body)?;
        out.push(Step::Rest {
            method: "PATCH".into(),
            path: path.clone(),
            body: Json::Object(body),
        });
    }
    if entries.is_empty() || create.is_some() {
        return Ok((out, needs));
    }
    let route = if kind.path() == POOL && entries.iter().all(|op| op.field.is_some()) {
        MEMBER_ROUTE
    } else {
        PART_ROUTE
    };
    for op in &entries {
        need(op, route);
    }
    out.extend(parts::steps(object, &entries)?);
    Ok((out, needs))
}

/// The value of a field without its origin: an explicit 1 and a default 1
/// have the same effect.
fn state_text(state: &bigip_object::FieldState) -> String {
    use bigip_object::FieldState;
    match state {
        FieldState::Known { value, .. } => format!("={value}"),
        FieldState::ExplicitNull => "null".into(),
        FieldState::Unset => "unset".into(),
        FieldState::Unread(_) => "unread".into(),
        FieldState::Opaque(text) => format!("?{text}"),
    }
}

/// The digest of the projection that the steps write: the presence and
/// revision of the object, each field that an operation writes, the code that
/// the write repeats, and for a change of an entry each entry with its order, its ratio, its session and
/// the fields that change. Two sources that read the same object give the
/// same digest.
pub(crate) fn projection_digest(object: &Observation, ops: &[&Operation]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(object.key.to_string());
    hash.update(format!("{:?}", object.presence));
    hash.update(object.provenance.revision.unwrap_or_default().to_be_bytes());
    for op in ops.iter().filter(|op| op.target.parent.is_none()) {
        if let Some(field) = &op.field {
            hash.update(format!("{field}{}", state_text(&object.field(field))));
        }
    }
    let mut own = ops
        .iter()
        .filter(|op| op.target.parent.is_none())
        .filter_map(|op| op.field.as_deref())
        .peekable();
    if own.peek().is_some()
        && let Some((word, _)) = code_to_keep(object, own)
    {
        hash.update(format!("{word}{}", state_text(&object.field(crate::CODE))));
    }
    // The plan checked the value against the range, and a reset writes the default.
    if bigip_planner::variables::is_variable(&object.key.kind) {
        for field in bigip_planner::variables::RULES {
            hash.update(format!("{field}{}", state_text(&object.field(field))));
        }
    }
    // A change of a script writes each of its fields again.
    if script::is_script(&object.key.kind) && ops.iter().any(|op| op.field.is_some()) {
        for (name, state) in &object.fields {
            hash.update(format!("{name}{}", state_text(state)));
        }
    }
    for op in ops.iter().filter(|op| is_member(op)) {
        let member = op.field.as_deref().unwrap_or_default();
        let block = crate::port::locate(Some(object), &op.target);
        let state = block.map(|block| state_text(&block.field(member)));
        hash.update(format!("{}.{member}{state:?}", op.target.kind));
    }
    let is_entry = |op: &&Operation| op.target.parent.is_some() && !is_member(op);
    if ops.iter().any(is_entry) {
        let set = |member: &Observation| !bigip_planner::parts::is_made(member);
        for (name, member) in object.parts.iter().filter(|(_, member)| set(member)) {
            hash.update(name.as_bytes());
            let mut fields = vec!["ratio", "session"];
            fields.extend(bigip_planner::parts::order_field(&member.key.kind));
            fields.extend(ops.iter().filter_map(|op| op.field.as_deref()));
            fields.sort_unstable();
            fields.dedup();
            for field in fields {
                hash.update(format!("{field}{}", state_text(&member.field(field))));
            }
        }
    }
    hex::encode(hash.finalize())
}

/// Makes the units of a change: one for each object that the device
/// stores, with a fence, in the order of the operations.
///
/// # Errors
/// `invalid` for an operation on an object without a baseline, and
/// `unsupported` for a change that no route carries.
pub fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    if change
        .operations
        .iter()
        .any(|op| op.target.kind.path() == bigip_planner::baseline::PROVISION)
    {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.units.driver",
            "provisioning changes use the native tmsh route",
        ));
    }
    let mut owners: Vec<&ObjectRef> = Vec::new();
    for op in &change.operations {
        if !owners.contains(&op.owner()) {
            owners.push(op.owner());
        }
    }
    let mut out = Vec::new();
    for owner in owners {
        let object = change
            .baselines
            .iter()
            .find(|o| &o.key == owner)
            .ok_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.units.baseline",
                    format!("{owner} has no baseline"),
                )
            })?;
        let ops: Vec<&Operation> = change
            .operations
            .iter()
            .filter(|op| op.owner() == owner)
            .collect();
        let (steps, mut needs) = steps(object, &ops)?;
        let name = owner.name.as_deref().unwrap_or_default();
        let mut footprint: Vec<String> = Vec::new();
        for op in &ops {
            let write = match (&op.field, op.target.parent.is_some()) {
                (_, true) => crate::codec::blocks::footprint(op),
                (Some(field), false) => Some(format!("{name}.{field}")),
                (None, false) => Some(name.to_owned()),
            };
            footprint.extend(write);
        }
        let entries: Vec<&Operation> = ops
            .iter()
            .copied()
            .filter(|op| op.target.parent.is_some() && !is_member(op))
            .collect();
        footprint.extend(parts::footprint(object, &entries));
        needs.sort();
        needs.dedup();
        let digest = projection_digest(object, &ops);
        out.push(Unit {
            key: owner.clone(),
            route: {
                let mut routes: Vec<&str> = needs.iter().map(|n| n.route.as_str()).collect();
                routes.dedup();
                routes.join("+")
            },
            driver: None,
            guarantee: Guarantee::AtomicFenced,
            baseline: object.provenance.revision,
            fence: fence_name(owner, &digest),
            guard: vec![],
            joined: vec![],
            baseline_digest: digest,
            additional_baseline: None,
            steps,
            footprint,
            expect: ops.iter().map(|op| expect(op)).collect(),
            needs,
            operations: ops.into_iter().cloned().collect(),
        });
    }
    Ok(out)
}

/// The operations on the objects that `chosen` picks, and the others.
pub(crate) fn split_by(
    change: &ChangeSet,
    chosen: impl Fn(&ObjectRef) -> bool,
) -> (ChangeSet, ChangeSet) {
    split(change, chosen)
}

fn split(change: &ChangeSet, chosen: impl Fn(&ObjectRef) -> bool) -> (ChangeSet, ChangeSet) {
    let declared = |key: &ObjectRef| chosen(key);
    let part = |wanted: bool| ChangeSet {
        baselines: change
            .baselines
            .iter()
            .filter(|o| declared(&o.key) == wanted)
            .cloned()
            .collect(),
        operations: change
            .operations
            .iter()
            .filter(|op| declared(op.owner()) == wanted)
            .cloned()
            .collect(),
    };
    (part(true), part(false))
}

impl<E: HttpExchange> RestCodec<E> {
    /// Sends the unit in one fenced REST transaction and commits it one
    /// time.
    /// True when the device has this data group.
    /// The copies that the data group of generations of a copy names.
    fn generations(&self, call: &Call, copy: &ObjectRef) -> Result<Vec<String>, Problem> {
        let (partition, name) = crate::copy::generation_place(copy);
        let path = format!(
            "/mgmt/tm/ltm/data-group/internal/{}",
            rest_name(&format!("/{partition}/{name}"))
        );
        match self.driver.get(call, &path) {
            Ok(group) => Ok(group["records"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r["data"].as_str().map(str::to_owned))
                .collect()),
            Err(problem) if is_absent(&problem) => Ok(vec![]),
            Err(problem) => Err(problem),
        }
    }

    /// True when the data group of generations of a copy names it.
    fn in_generations(&self, call: &Call, copy: &ObjectRef) -> Result<bool, Problem> {
        let name = copy.name.as_deref().unwrap_or_default();
        Ok(self.generations(call, copy)?.iter().any(|g| g == name))
    }

    /// After the release window: removes each copy of the logical object
    /// of a copy unit that the record of generations no longer names.
    fn remove_old_copies(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        let keep = self.generations(call, &unit.key)?;
        if keep.is_empty() {
            return Ok(());
        }
        let logical = crate::copy::logical(&unit.key);
        let logical = logical.name.as_deref().unwrap_or_default();
        if unit.route == crate::copy::WAF_COPY_ROUTE {
            self.asm().remove_old_copies(call, logical, &keep)
        } else {
            self.remove_old_access_copies(call, logical, &keep)
        }
    }

    fn group_exists(&self, call: &Call, partition: &str, name: &str) -> Result<bool, Problem> {
        match self.driver.get(
            call,
            &format!(
                "/mgmt/tm/ltm/data-group/internal/{}",
                rest_name(&format!("/{partition}/{name}"))
            ),
        ) {
            Ok(_) => Ok(true),
            Err(problem) if is_absent(&problem) => Ok(false),
            Err(problem) => Err(problem),
        }
    }

    /// The steps of a transaction in order, each with its number and the object
    /// of its unit. The guard and the fence are step 0: checks before the
    /// changes. A unit without them starts at step 1. In a switch of several
    /// units, the steps of each joined unit follow those of the first.
    fn numbered<'a>(unit: &'a Unit, run: &str, attempt: &str) -> Vec<(usize, &'a ObjectRef, Step)> {
        let guard = unit.guard.iter().cloned();
        let mut out: Vec<_> = guard.map(|step| (0, &unit.key, step)).collect();
        let mut next = 1;
        for one in unit.each() {
            out.extend(Self::fence_step(one, run, attempt).map(|step| (0, &one.key, step)));
            for step in &one.steps {
                out.push((next, &one.key, step.clone()));
                next += 1;
            }
        }
        out
    }

    fn transaction_submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_committed = |cause: Problem| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        // A record of generations is made or changed, as the device has it.
        let resolved = match crate::copy::with_generations(unit, |partition, name| {
            self.group_exists(call, partition, name)
        }) {
            Ok(resolved) => resolved,
            Err(cause) => return not_committed(cause.operation("adaptor.submit")),
        };
        let unit = &resolved;
        let transaction = match self.driver.begin(call) {
            Ok(id) => id,
            Err(cause) => return not_committed(cause.operation("adaptor.submit")),
        };
        let mut queue = Vec::new();
        let mut receipt = Receipt::Rest {
            transaction,
            queue: Vec::new(),
            commit_sent: false,
            at: None,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            let _ = self.driver.discard(call, transaction);
            return not_committed(cause);
        }
        for (index, key, step) in &Self::numbered(unit, run, attempt) {
            let Step::Rest { method, path, body } = step else {
                let _ = self.driver.discard(call, transaction);
                return not_committed(Problem::new(
                    Class::Invalid,
                    "bigip.units.step",
                    "a REST transaction carries only REST steps",
                ));
            };
            let exact = |pointer: &str, token: &SecretToken, value: &str| {
                super::exact::check(key, pointer.trim_start_matches('/'), token, value)
            };
            let queued = self
                .driver
                .queue_checked(call, transaction, method, path, body, &exact);
            match queued {
                Ok(queued) => queue.push(QueueReceipt {
                    step: *index,
                    order: queued.reply["evalOrder"].as_u64(),
                }),
                Err(cause) => {
                    // Nothing commits without the commit, so the transaction is abandoned.
                    let _ = self.driver.discard(call, transaction);
                    return not_committed(cause.operation("adaptor.submit"));
                }
            }
        }
        receipt = Receipt::Rest {
            transaction,
            queue,
            commit_sent: true,
            at: Some(crate::port::epoch_now()),
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            let _ = self.driver.discard(call, transaction);
            return not_committed(cause);
        }
        match self.driver.commit(call, transaction).map_err(commit_error) {
            Ok(state) if state.state == "COMPLETED" => {
                crate::port::verify(self, call, unit, attempt)
            }
            Ok(state) => Outcome::InDoubt {
                next_check: next_check(),
                receipt: Some(receipt),
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.commit.pending",
                    format!("the transaction is {}", state.state),
                )
                .delivered(Delivery::Answered),
            },
            Err(cause) if cause.delivery == Delivery::NotSent => not_committed(cause),
            Err(cause)
                if cause.native.message_id.as_deref() == Some(EXISTS)
                    && cause.native.text.as_deref().is_some_and(|t| {
                        unit.fence_form() != Fence::None && t.contains(unit.fence_form().id())
                    }) =>
            {
                let absent = Outcome::InDoubt {
                    next_check: next_check(),
                    receipt: Some(receipt.clone()),
                    cause,
                };
                self.by_fence(call, unit, run, attempt, Some(receipt), absent)
            }
            Err(cause) if cause.delivery == Delivery::MaybeDelivered => Outcome::InDoubt {
                next_check: next_check(),
                receipt: Some(receipt),
                cause,
            },
            Err(problem) => Outcome::Refused {
                step: None,
                problem,
            },
        }
    }

    /// Runs steps as one REST transaction, with no fence and no receipt: a
    /// lock change, which `holds` settles when its reply is lost.
    fn run_steps(&self, call: &Call, steps: &[Step]) -> Result<(), Problem> {
        let transaction = self.queue_steps(call, steps)?;
        self.commit_steps(call, transaction)
    }

    /// Queues steps in a new REST transaction. Without a commit, nothing changes.
    fn queue_steps(&self, call: &Call, steps: &[Step]) -> Result<u64, Problem> {
        let transaction = self.driver.begin(call)?;
        for step in steps {
            let Step::Rest { method, path, body } = step else {
                let _ = self.driver.discard(call, transaction);
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.units.step",
                    "a REST transaction carries only REST steps",
                ));
            };
            if let Err(cause) = self.driver.queue(call, transaction, method, path, body) {
                let _ = self.driver.discard(call, transaction);
                return Err(cause);
            }
        }
        Ok(transaction)
    }

    fn commit_steps(&self, call: &Call, transaction: u64) -> Result<(), Problem> {
        match self.driver.commit(call, transaction) {
            Ok(state) if state.state == "COMPLETED" => Ok(()),
            Ok(state) => Err(Problem::new(
                Class::Unavailable,
                "bigip.commit.pending",
                format!("the transaction is {}", state.state),
            )
            .delivered(Delivery::MaybeDelivered)),
            Err(cause) => Err(cause),
        }
    }

    /// Whether the queue of a transaction holds the fence of this attempt.
    fn queued_here(
        &self,
        call: &Call,
        transaction: u64,
        unit: &Unit,
        run: &str,
        attempt: &str,
    ) -> Result<bool, Problem> {
        let form = unit.fence_form();
        let ours = |command: &Json| match form {
            Fence::None => false,
            Fence::Group(name) => {
                let body = &command["body"];
                body["name"] == name && body["records"][0]["name"] == attempt
            }
            Fence::Record { .. } => command["uri"]
                .as_str()
                .is_some_and(|uri| uri.contains(&crate::port::fence_record_data(attempt, run))),
        };
        Ok(self.driver.commands(call, transaction)?.iter().any(ours))
    }

    /// Settles a commit that the device possibly never received. It never
    /// sends the commit again.
    ///
    /// An open transaction of this attempt is deleted, so it cannot commit any
    /// more. One that is not found settles only after `TRANSACTION_LIFE`:
    /// before that, a restart of the service can hide a commit that still
    /// runs. In both cases the fence is read last, because a
    /// commit can end just before the transaction goes.
    fn settle_unreceived(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
        open: Option<u64>,
    ) -> Outcome {
        let doubt = |cause| Outcome::InDoubt {
            next_check: next_check(),
            receipt: receipt.cloned(),
            cause,
        };
        let mut deleted = false;
        if let Some(transaction) = open {
            let ours = self.queued_here(call, transaction, unit, run, attempt);
            match ours.and_then(|ours| {
                if ours {
                    self.driver.discard(call, transaction)?;
                }
                Ok(ours)
            }) {
                Ok(true) => deleted = true,
                Ok(false) => return doubt(crate::port::possibly_delivered()),
                Err(cause) if is_absent(&cause) => {}
                Err(cause) => return doubt(cause),
            }
        }
        let expired =
            matches!(receipt, Some(Receipt::Rest { at, .. }) if crate::port::expired(*at));
        // In a partition that the account does not see, a fence reads as absent.
        let settles = unit.fence_form() != Fence::None
            && (deleted || expired)
            && match sees_partition(&self.driver, call, unit.partition()) {
                Ok(seen) => seen,
                Err(cause) => return doubt(cause),
            };
        let absent = if settles {
            Outcome::NotCommitted {
                proof: Proof::Revoked,
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.commit.lost",
                    "the commit did not take effect, and its transaction is gone",
                ),
            }
        } else {
            doubt(crate::port::possibly_delivered())
        };
        self.by_fence(call, unit, run, attempt, receipt.cloned(), absent)
    }

    /// Resolves a REST transaction by its state, then by the fence.
    fn transaction_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(&Receipt::Rest {
            transaction,
            commit_sent,
            ..
        }) = receipt
        else {
            return crate::audit::audit(
                self,
                call,
                unit,
                attempt,
                crate::audit::Settled::NotCommitted(
                    Proof::NotSent,
                    Problem::new(
                        Class::Unavailable,
                        "bigip.attempt.not-sent",
                        "the attempt has no receipt",
                    ),
                ),
            );
        };
        if !commit_sent {
            let _ = self.driver.discard(call, transaction);
            return crate::audit::audit(
                self,
                call,
                unit,
                attempt,
                crate::audit::Settled::NotCommitted(
                    Proof::NotSent,
                    Problem::new(
                        Class::Unavailable,
                        "bigip.attempt.not-sent",
                        "the commit was not sent",
                    ),
                ),
            );
        }
        match self.driver.transaction(call, transaction) {
            Ok(state) if state.state == "COMPLETED" => self.audit_fenced(call, unit, attempt),
            Ok(state) if state.state == "FAILED" => match self.read_fence(call, unit) {
                Ok(Some((winner, winner_run))) if winner_run != run => Outcome::LostRace { winner },
                _ => Outcome::Refused {
                    step: None,
                    problem: Problem::new(
                        Class::Refused,
                        "bigip.commit.failed",
                        state.failure.unwrap_or_default(),
                    ),
                },
            },
            // `STARTED` without a command, and `UPDATING` with one.
            Ok(state) if matches!(state.state.as_str(), "STARTED" | "UPDATING") => {
                self.settle_unreceived(call, unit, run, attempt, receipt, Some(transaction))
            }
            Ok(_) => Outcome::InDoubt {
                next_check: next_check(),
                receipt: receipt.cloned(),
                cause: crate::port::possibly_delivered(),
            },
            Err(problem) if is_absent(&problem) => {
                self.settle_unreceived(call, unit, run, attempt, receipt, None)
            }
            Err(cause) => Outcome::InDoubt {
                next_check: next_check(),
                receipt: receipt.cloned(),
                cause,
            },
        }
    }
}

impl<E: HttpExchange> crate::codec::firewall::Compiler for RestCodec<E> {
    fn source(&self) -> &'static str {
        "rest"
    }

    fn state(&self, call: &Call) -> Result<crate::codec::firewall::State, Problem> {
        let path = "/mgmt/tm/security/firewall/current-state/stats";
        let reply = self.driver.get(call, path)?;
        let entries = reply["entries"].as_object();
        let word = entries.into_iter().flatten().find_map(|(_, entry)| {
            entry["nestedStats"]["entries"]["pccdStatus"]["description"].as_str()
        });
        crate::codec::firewall::State::read(word)
    }

    fn is_missing(&self, _: &Call, problem: &Problem) -> bool {
        // The reply names the module that the device does not have.
        is_no_kind(problem)
            && (problem.native.text.as_deref()).is_some_and(|text| text.ends_with(": afm"))
    }

    fn on_demand(
        &self,
        call: &Call,
        phase: crate::codec::firewall::Phase,
    ) -> Result<bool, Problem> {
        let path = format!("/mgmt/tm/security/firewall/{}", phase.name());
        let reply = self.driver.get(call, &path)?;
        crate::codec::firewall::mode(reply["mode"].as_str())
    }

    fn start(&self, call: &Call, step: &Step) -> Result<(), Problem> {
        let Step::Rest { method, path, body } = step else {
            return Err(crate::codec::firewall::unreadable("a REST step"));
        };
        let mut request = bigip_transport::HttpRequest::new(method, path);
        request.body = body.to_string().into_bytes();
        request
            .headers
            .push(("Content-Type".into(), "application/json".into()));
        self.driver
            .send(call, &request, crate::steps::FIREWALL_RUN.class)
            .map(|_| ())
    }
}

impl<E: HttpExchange> Transactions for RestCodec<E> {
    #[cfg(feature = "document-types")]
    fn compare_tenant(
        &self,
        call: &Call,
        key: &ObjectRef,
        action: &bigip_planner::as3::Action,
    ) -> Result<bigip_planner::as3::Review, Problem> {
        self.as3_review(call, key, action)
    }

    #[cfg(feature = "document-types")]
    fn render_fast(
        &self,
        call: &Call,
        request: &bigip_application::fast::deployment::RenderRequest,
    ) -> Result<bigip_application::fast::deployment::Rendered, Problem> {
        self.fast_render(call, request)
    }

    #[cfg(feature = "document-types")]
    fn tidy(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: &Receipt,
        outcome: &Outcome,
    ) -> Option<Receipt> {
        self.as3_tidy(call, unit, attempt, receipt, outcome)
    }

    fn engines(&self) -> bool {
        true
    }

    fn carries_secrets(&self) -> Result<(), Problem> {
        self.driver.carries_secrets()
    }

    fn owns(&self, unit: &Unit) -> bool {
        if unit.route == bootstrap::ROUTE {
            return self.first_contact.is_some();
        }
        let routes = [
            OBJECT_ROUTE,
            script::REPLACE_ROUTE,
            ROUTE,
            MEMBER_ROUTE,
            PART_ROUTE,
            crate::codec::declared::ROUTE,
            onboarding::ROUTE,
            extensions::ROUTE,
            iapps::ROUTE,
            iapps_lx::ROUTE,
            #[cfg(feature = "document-types")]
            crate::codec::AS3_ROUTE,
            WAF_BULK_ROUTE,
            ACCESS_APPLY_ROUTE,
            crate::codec::firewall::ROUTE,
            crate::copy::WAF_COPY_ROUTE,
            crate::copy::access::ACCESS_COPY_ROUTE,
            crate::copy::GENERATION_ROUTE,
        ];
        (unit.route.split('+').all(|route| routes.contains(&route))
            && !unit.steps.iter().any(Step::is_tmsh))
            || (crate::codec::tmui::owns(unit) && self.tmui.is_some())
    }

    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bootstrap::KIND)
        {
            return first_contact::units(change);
        }
        if let Some(op) = change
            .operations
            .iter()
            .find(|op| crate::codec::zonerunner::is_zonerunner(&op.target.kind))
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.zonerunner.driver",
                format!(
                    "{}: ZoneRunner goes through the shell of the tmsh driver, not iControl REST",
                    op.target
                ),
            ));
        }
        let (tmui, rest) = split(change, |key| crate::codec::tmui::is_tmui(&key.kind));
        let (declared, rest) = split(&rest, |key| {
            key.kind == Kind::new(crate::codec::declared::KIND)
        });
        let (baseline, rest) = split(&rest, |key| key.kind.path() == onboarding_plan::KIND);
        let (iapp, rest) = split(&rest, |key| iapps::is_iapp_kind(&key.kind));
        let (lx_blocks, rest) = split(&rest, |key| {
            key.kind.path() == bigip_application::iapps_lx::KIND
        });
        #[cfg(feature = "document-types")]
        let (tenants, rest) = split(&rest, |key| key.kind.path() == bigip_planner::as3::KIND);
        let (packages, rest) = split(&rest, |key| {
            key.kind.path() == bigip_planner::baseline::extensions::KIND
        });
        let (waf, rest) = split(&rest, |key| crate::codec::asm::is_waf(&key.kind));
        let mut out = units(&rest)?;
        out.extend(onboarding::unit(&baseline)?);
        out.extend(iapps::unit(&iapp)?);
        out.extend(iapps_lx::unit(&lx_blocks)?);
        #[cfg(feature = "document-types")]
        out.extend(crate::codec::as3::units(&tenants)?);
        out.extend(extensions::unit(&packages)?);
        out.extend(crate::codec::declared::units(&declared)?);
        out.extend(crate::codec::asm::units(&waf)?);
        if self.tmui.is_none() {
            crate::codec::tmui::refuse(&tmui)?;
        }
        out.extend(crate::codec::tmui::units(&tmui)?);
        Ok(out)
    }

    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        if unit.route == bootstrap::ROUTE {
            return self.first_contact.as_ref().map_or_else(
                || Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause: first_contact::unsupported(),
                },
                |probe| probe.submit(call, unit, attempt, recorder),
            );
        }
        if let (true, Some(tmui)) = (crate::codec::tmui::owns(unit), &self.tmui) {
            return tmui.submit(call, unit, attempt, recorder, self);
        }
        if unit.route.split('+').any(|route| route == ROUTE) {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: unsupported(
                    &unit.key,
                    "a write of the whole member list resets other member fields; make a new plan"
                        .into(),
                ),
            };
        }
        let transaction = !matches!(
            unit.route.as_str(),
            crate::codec::declared::ROUTE
                | onboarding::ROUTE
                | extensions::ROUTE
                | iapps::ROUTE
                | iapps_lx::ROUTE
                | crate::codec::AS3_ROUTE
                | WAF_BULK_ROUTE
                | ACCESS_APPLY_ROUTE
                | crate::codec::firewall::ROUTE
                | crate::copy::WAF_COPY_ROUTE
                | crate::copy::access::ACCESS_COPY_ROUTE
        );
        if let Some(refused) = crate::port::unguarded(unit).filter(|_| !transaction) {
            return refused;
        }
        match unit.route.as_str() {
            crate::codec::declared::ROUTE => self.declared().submit(call, unit, attempt, recorder),
            onboarding::ROUTE => self.onboarding_submit(call, unit, attempt, recorder),
            iapps::ROUTE => self.iapp_submit(call, unit, attempt, recorder),
            iapps_lx::ROUTE => self.lx_submit(call, unit, attempt, recorder),
            #[cfg(feature = "document-types")]
            crate::codec::AS3_ROUTE => self.as3_submit(call, unit, attempt, recorder),
            extensions::ROUTE => self.extension_submit(call, unit, attempt, recorder),
            WAF_BULK_ROUTE => self.asm().submit(call, unit, attempt, recorder, self),
            crate::copy::WAF_COPY_ROUTE => self.asm().stage_copy(call, unit, attempt, recorder),
            crate::copy::access::ACCESS_COPY_ROUTE => {
                self.stage_access_copy(call, unit, attempt, recorder)
            }
            ACCESS_APPLY_ROUTE => self.apply_submit(call, unit, run, attempt, recorder),
            crate::codec::firewall::ROUTE => {
                crate::codec::firewall::submit(self, call, unit, attempt, recorder)
            }
            _ => self.transaction_submit(call, unit, run, attempt, recorder),
        }
    }

    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        if unit.route == bootstrap::ROUTE {
            return self.first_contact.as_ref().map_or_else(
                || Outcome::InDoubt {
                    receipt: receipt.cloned(),
                    next_check: next_check(),
                    cause: first_contact::unsupported(),
                },
                |probe| probe.resolve(call, unit, attempt, receipt),
            );
        }
        if let (true, Some(tmui)) = (crate::codec::tmui::owns(unit), &self.tmui) {
            return tmui.resolve(call, unit, attempt, receipt, self, &|call| {
                self.request_limit(call)
            });
        }
        match unit.route.as_str() {
            crate::codec::declared::ROUTE => self.declared().resolve(call, unit, attempt, receipt),
            onboarding::ROUTE => self.onboarding_resolve(call, unit, attempt, receipt),
            iapps::ROUTE => self.iapp_resolve(call, unit, attempt, receipt),
            iapps_lx::ROUTE => self.lx_resolve(call, unit, attempt, receipt),
            #[cfg(feature = "document-types")]
            crate::codec::AS3_ROUTE => self.as3_resolve(call, unit, attempt, receipt),
            extensions::ROUTE => self.extension_resolve(call, unit, attempt, receipt),
            WAF_BULK_ROUTE => self.asm().resolve(call, unit, attempt, receipt, self),
            crate::copy::WAF_COPY_ROUTE => self.asm().resolve_copy(
                call,
                unit.key.name.as_deref().unwrap_or_default(),
                attempt,
                receipt,
            ),
            crate::copy::access::ACCESS_COPY_ROUTE => self.resolve_access_copy(
                call,
                unit.key.name.as_deref().unwrap_or_default(),
                attempt,
                receipt,
            ),
            ACCESS_APPLY_ROUTE => self.apply_resolve(call, unit, run, attempt, receipt),
            crate::codec::firewall::ROUTE => {
                crate::codec::firewall::resolve(self, call, unit, attempt, receipt)
            }
            _ => self.transaction_resolve(call, unit, run, attempt, receipt),
        }
    }

    fn revoke(&self, call: &Call, _unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem> {
        let transaction = match receipt {
            Some(Receipt::Rest { transaction, .. }) => Some(*transaction),
            // An apply goes in a REST transaction, which its task names.
            Some(Receipt::Apply { task, .. }) => task.as_deref().and_then(|t| t.parse().ok()),
            _ => None,
        };
        match transaction {
            Some(transaction) => match self.driver.discard(call, transaction) {
                Err(problem) if !is_absent(&problem) => Err(problem),
                _ => Ok(()),
            },
            // Every other path is never sent again, so nothing stays to revoke.
            None => Ok(()),
        }
    }

    fn lock(
        &self,
        call: &Call,
        op: crate::lock::LockOp<'_>,
        key: &ObjectRef,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        let steps: Vec<Step> = crate::lock::changes(op, key, token, expiry)?
            .iter()
            .map(crate::lock::GroupChange::rest)
            .collect();
        self.run_steps(call, &steps)
            .map_err(|cause| crate::lock::refusal(op, key, cause).operation("adaptor.lock"))
    }

    fn holds(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<bool, Problem> {
        crate::lock::check_token(token)?;
        let path = format!(
            "/mgmt/tm/ltm/data-group/internal/~{}~{}",
            crate::lock::partition(key),
            crate::lock::held_group(key, token)
        );
        match self.driver.get(call, &path) {
            Ok(_) => Ok(true),
            Err(problem) if is_absent(&problem) => Ok(false),
            Err(problem) => Err(problem),
        }
    }

    fn holder(&self, call: &Call, key: &ObjectRef) -> Result<Option<crate::lock::Holder>, Problem> {
        let path = format!(
            "/mgmt/tm/ltm/data-group/internal/~{}~{}",
            crate::lock::partition(key),
            crate::lock::lock_group(key)
        );
        let group = match self.driver.get(call, &path) {
            Ok(group) => group,
            Err(problem) if is_absent(&problem) => return Ok(None),
            Err(problem) => return Err(problem),
        };
        let records: Vec<(String, String)> = group["records"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|record| {
                Some((
                    record["name"].as_str()?.to_owned(),
                    record["data"].as_str()?.to_owned(),
                ))
            })
            .collect();
        Ok(crate::lock::holder(&records))
    }

    fn release_steps(&self, held: &[(ObjectRef, String)]) -> Result<Vec<Step>, Problem> {
        let mut steps = Vec::new();
        for (key, token) in held {
            steps.extend(
                crate::lock::release(key, token)?
                    .iter()
                    .map(crate::lock::GroupChange::rest),
            );
        }
        Ok(steps)
    }

    fn fence_epoch(&self, call: &Call, key: &ObjectRef) -> Result<Option<u64>, Problem> {
        let partition = crate::lock::first_folder(key);
        let prefix = crate::port::fence_prefix(key);
        let reply = match self.driver.get(
            call,
            &format!(
                "/mgmt/tm/ltm/data-group/internal?$filter=partition+eq+{partition}&$select=name"
            ),
        ) {
            Ok(reply) => reply,
            Err(problem) if is_absent(&problem) => Json::Null,
            Err(problem) => return Err(problem.operation("adaptor.qualify")),
        };
        // The records of the fences of roles that cannot make data groups.
        let shared = match self.driver.get(
            call,
            &format!(
                "/mgmt/tm/ltm/data-group/internal/{}",
                rest_name(&format!("/{partition}/{}", crate::port::FENCE_GROUP))
            ),
        ) {
            Ok(reply) => reply,
            Err(problem) if is_absent(&problem) => Json::Null,
            Err(problem) => return Err(problem.operation("adaptor.qualify")),
        };
        let names = |reply: &Json, list: &str| {
            reply[list]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item["name"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let mut all = names(&reply, "items");
        all.extend(names(&shared, "records"));
        Ok(Some(crate::port::fence_epoch(
            all.iter()
                .map(String::as_str)
                .filter(|name| name.starts_with(&prefix)),
        )))
    }

    fn unstage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        let name = unit.key.name.as_deref().unwrap_or_default();
        match unit.route.as_str() {
            crate::copy::WAF_COPY_ROUTE | crate::copy::access::ACCESS_COPY_ROUTE
                if self.in_generations(call, &unit.key)? =>
            {
                Ok(())
            }
            crate::copy::WAF_COPY_ROUTE => self.asm().remove_copy(call, name),
            crate::copy::access::ACCESS_COPY_ROUTE => self.remove_access_copy(call, name),
            _ => match crate::copy::made_draft(unit) {
                Some(draft) => {
                    let request =
                        bigip_transport::HttpRequest::new("DELETE", Self::object_path(&draft));
                    match self
                        .driver
                        .send(call, &request, crate::steps::DRAFT_DELETE.class)
                    {
                        Err(problem) if !is_absent(&problem) => Err(problem),
                        _ => Ok(()),
                    }
                }
                None => Ok(()),
            },
        }
    }

    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        if unit.route == bootstrap::ROUTE {
            return Ok(());
        }
        // The old copies go after the window. A copy that stays is one that
        // no traffic uses, so the release goes on.
        if matches!(
            unit.route.as_str(),
            crate::copy::WAF_COPY_ROUTE | crate::copy::access::ACCESS_COPY_ROUTE
        ) {
            let _ = self.remove_old_copies(call, unit);
        }
        // A declaration has no fence.
        if unit.fence.is_empty() {
            return Ok(());
        }
        // A bulk task has no fence: its mark names it, and the service keeps
        // it until a client deletes it.
        if unit.route == WAF_BULK_ROUTE {
            return self.asm().release(call, unit);
        }
        let request = match unit.fence_form() {
            Fence::Record { record, .. } => {
                let mut request = bigip_transport::HttpRequest::new(
                    "PATCH",
                    format!(
                        "{}?options=records%20delete%20%7B%20{record}%20%7D",
                        Self::fence_path(unit)
                    ),
                );
                request.body = b"{}".to_vec();
                request
                    .headers
                    .push(("Content-Type".into(), "application/json".into()));
                request
            }
            _ => bigip_transport::HttpRequest::new("DELETE", Self::fence_path(unit)),
        };
        match self
            .driver
            .send(call, &request, crate::steps::FENCE_RELEASE.class)
        {
            Err(problem) if !is_absent(&problem) => Err(problem),
            _ => Ok(()),
        }
    }
}

/// The key of a pool.
#[must_use]
pub fn pool(name: &str) -> ObjectRef {
    ObjectRef::new(POOL, name)
}

#[cfg(test)]
mod as3_owner_tests {
    use super::*;

    struct TenantReply(u16, Json);

    impl HttpExchange for TenantReply {
        fn exchange(
            &self,
            _: &Call,
            request: &bigip_transport::HttpRequest,
        ) -> Result<bigip_transport::HttpReply, Problem> {
            assert_eq!(request.method, "GET");
            assert_eq!(
                request.path,
                "/mgmt/shared/appsvcs/declare/Shop?showHash=true"
            );
            Ok(bigip_transport::HttpReply {
                status: self.0,
                headers: Vec::new(),
                body: serde_json::to_vec(&self.1).unwrap(),
            })
        }

        fn protects_secrets(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_fresh_as3_ownership_read_requires_proof_for_the_exact_tenant() {
        let query = |status, body| {
            let source = Arc::new(RestCodec::new(TenantReply(status, body)));
            crate::leaf::NamedSource::new("rest", source).as3_partition_owner(&Call::new(), "Shop")
        };
        let absent = |tenant| {
            json!({
                "code": 404, "statusCode": 404,
                "errorMessage": format!("specified Tenant(s) '{tenant}' not found in declaration"),
            })
        };
        assert_eq!(query(404, absent("Shop")).unwrap(), Some(false));
        for reply in [absent("Elsewhere"), json!({"message": "Not Found"})] {
            let error = query(404, reply).unwrap_err();
            assert_eq!(error.native.text, None);
        }
        let declaration =
            |key| json!({"class":"ADC", "Shop":{"class":"Tenant", "optimisticLockKey":key}});
        assert_eq!(query(200, declaration("version-1")).unwrap(), Some(true));
        assert!(query(200, declaration("")).is_err());
    }
}

#[cfg(test)]
mod typed_writes {
    use bigip_object::{FieldState, Provenance};

    use super::*;

    fn present(key: &ObjectRef, field: &str, value: Value) -> Observation {
        let provenance = Provenance {
            source: "rest".into(),
            revision: Some(3),
            complete: true,
        };
        let mut object = Observation::present("east-a", key.clone(), provenance);
        object
            .fields
            .insert(field.into(), FieldState::explicit(value));
        object
    }

    fn one(object: Observation, field: &str, change: Change, inverse: Change) -> Unit {
        let change = ChangeSet {
            operations: vec![Operation {
                target: object.key.clone(),
                field: Some(field.into()),
                change,
                inverse,
            }],
            baselines: vec![object],
        };
        let mut made = units(&change).unwrap();
        assert_eq!(made.len(), 1);
        made.remove(0)
    }

    #[test]
    fn the_source_of_an_irule_is_its_rest_code_field() {
        let rule = ObjectRef::new("ltm/rule", "/P/redirect");
        let before = Value::Text("when HTTP_REQUEST { }".into());
        let after = Value::Text("when HTTP_REQUEST {\n  log local0. hit\n}".into());
        let unit = one(
            present(&rule, crate::CODE, before.clone()),
            crate::CODE,
            Change::Set(after),
            Change::Set(before),
        );
        let Step::Rest { method, path, body } = &unit.steps[0] else {
            unreachable!("a REST unit has REST steps")
        };
        assert_eq!(
            (method.as_str(), path.as_str()),
            ("PATCH", "/mgmt/tm/ltm/rule/~P~redirect")
        );
        assert_eq!(
            body,
            &json!({"apiAnonymous": "when HTTP_REQUEST {\n  log local0. hit\n}"})
        );
        assert_eq!(unit.needs[0].operation, "set-field");
    }

    #[test]
    fn a_change_of_another_field_sends_the_code_again() {
        for (kind, name) in [("ltm/rule", "/P/redirect"), ("gtm/rule", "/P/dns")] {
            let key = ObjectRef::new(kind, name);
            let flag = |on: bool| Change::Set(Value::Text(on.to_string().into()));
            let change = |object: &Observation, after: bool| ChangeSet {
                operations: vec![Operation {
                    target: key.clone(),
                    field: Some("ignore-verification".into()),
                    change: flag(after),
                    inverse: flag(!after),
                }],
                baselines: vec![object.clone()],
            };
            let object = present(&key, crate::CODE, "the code".into());
            for after in [true, false] {
                let made = units(&change(&object, after)).unwrap();
                let Step::Rest { method, body, .. } = &made[0].steps[0] else {
                    unreachable!("a REST unit has REST steps")
                };
                assert_eq!(method, "PATCH");
                assert_eq!(body["apiAnonymous"], "the code", "{kind}");
            }

            // Other code on the device is another baseline.
            let digest = |object| {
                units(&change(object, true)).unwrap()[0]
                    .baseline_digest
                    .clone()
            };
            let other = present(&key, crate::CODE, "other code".into());
            assert_ne!(digest(&object), digest(&other));

            let unread = present(&key, "note", "text".into());
            let refused = units(&change(&unread, true)).unwrap_err();
            assert_eq!(refused.code, "bigip.units.baseline");
            assert!(refused.message.contains("was not read"), "{refused:?}");
        }
    }

    #[test]
    fn the_irules_of_a_virtual_server_are_replaced_and_cleared_in_order() {
        let virtual_server = ObjectRef::new("ltm/virtual", "/P/shop");
        let list =
            |items: &[&str]| Value::List(items.iter().map(|i| Value::Text((*i).into())).collect());
        let unit = one(
            present(&virtual_server, "rules", list(&["/P/a"])),
            "rules",
            Change::Set(list(&["/P/b", "/P/a"])),
            Change::Set(list(&["/P/a"])),
        );
        let Step::Rest { body, .. } = &unit.steps[0] else {
            unreachable!("a REST unit has REST steps")
        };
        assert_eq!(body, &json!({"rules": ["/P/b", "/P/a"]}));
        let unit = one(
            present(&virtual_server, "rules", list(&["/P/a"])),
            "rules",
            Change::Clear,
            Change::Set(list(&["/P/a"])),
        );
        let Step::Rest { body, .. } = &unit.steps[0] else {
            unreachable!("a REST unit has REST steps")
        };
        assert_eq!(body, &json!({"rules": []}));
        assert_eq!(unit.needs[0].operation, "clear-field");
    }

    /// The device shows a cleared field as the value that the clear sent, or as
    /// an empty text where that is `none`. Each one has to read as cleared, or the
    /// next preview sends the clear again and a revert takes it for the change of
    /// another writer.
    #[test]
    fn each_field_reads_as_cleared_after_its_clear() {
        let (mut seen, mut wrong) = (0, Vec::new());
        // The operands of an LTM policy are written as the text of a rule.
        let kinds = crate::schema().kinds();
        for known in kinds.filter(|known| !known.kind.path().starts_with("ltm/policy")) {
            let key = ObjectRef::new(known.kind.clone(), "/P/x");
            for field in &known.fields {
                let Ok((name, sent)) = rest_field(&known.kind, &key, &field.name, &Change::Clear)
                else {
                    continue;
                };
                if name != rest_name_of(&known.kind, &field.name) {
                    continue;
                }
                let sent = match &sent {
                    Json::String(text) => text.clone(),
                    Json::Number(number) => number.to_string(),
                    _ => continue,
                };
                let empty = (sent == "none").then(String::new);
                for text in [Some(sent), empty].into_iter().flatten() {
                    seen += 1;
                    let state = crate::state_of(field, &text);
                    if state != FieldState::Unset
                        && !bigip_planner::rule_text::is_cleared(field, &state)
                    {
                        wrong.push(format!(
                            "{} {} {text:?}: {state}",
                            key.kind.path(),
                            field.name
                        ));
                    }
                }
            }
        }
        assert!(seen > 1000, "{seen}");
        assert_eq!(wrong, <[String; 0]>::default());
    }
}
