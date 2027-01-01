// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded iControl REST collection reads with wire projection.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::time::SystemTime;

use bigip_call::{
    Advice, Call, Class, Delivery, DeviceIdentity, Problem, RetryClass, clock::Moment,
};
use bigip_driver_rest::routes::{EndpointPath, bind_catalogued};
use bigip_driver_rest::{
    CollectionProgress, PAGE, local_member, native_error, page_items, software_version,
};
use bigip_object::{
    Field, FieldState, Form, Kind, ObjectId, ObjectRef, Observation, Provenance, UnreadReason, name,
};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::Value;

use super::{ManagedReads, check_page, native};

/// A finite projection of one named REST collection in one partition.
#[derive(Clone, Debug)]
pub struct InventoryRequest {
    /// The caller's configuration authority label.
    pub authority: String,
    /// The exact catalogue kind of the collection.
    pub kind: Kind,
    /// A partition using ASCII letters, digits, dot, underscore or hyphen.
    pub partition: String,
    /// The catalogue field names. An empty set requests identity and generation.
    pub fields: BTreeSet<String>,
    /// The requested number of rows per exchange, up to 500.
    pub page_size: NonZeroUsize,
    /// The maximum rows this operation may collect. Over-budget scans fail.
    pub max_rows: NonZeroUsize,
}

/// Projected running configuration and the member/build verified around its read.
#[derive(Clone, Debug)]
pub struct ProjectedInventory {
    /// The verified appliance identity.
    pub identity: DeviceIdentity,
    /// The caller's configuration authority label.
    pub authority: String,
    /// When the first appliance verification started.
    pub read_at: SystemTime,
    /// What the account could see in the requested scope. Each row keeps the
    /// selected fields and object generation in the original read order.
    pub observations: Vec<Observation>,
}

impl<E: HttpExchange> ManagedReads<E> {
    /// Reads a one-partition inventory with native `$select` and `$filter`.
    ///
    /// An offset read does not prove a device-wide revision or that the account
    /// can see every object. The projection does not prove absence and should
    /// be used for discovery. Each row keeps the generation the device supplied.
    ///
    /// # Errors
    /// An unsupported projection, inconsistent scope, identity change, end of
    /// the call, carrier failure, or row limit exceeded.
    pub fn inventory(
        &self,
        call: &Call,
        request: &InventoryRequest,
    ) -> Result<ProjectedInventory, Problem> {
        let mut pages = InventoryPages::new(request.clone())?;
        let call = &call.fresh();
        let started = Moment::now();
        let (driver, identity) = self.bound_driver();
        driver.verify_appliance(call, identity, pages.endpoint.as_str())?;
        while let Some(path) = pages.next_path() {
            pages.accept(call, driver.get(call, path.as_str())?)?;
        }
        driver.verify_appliance(call, identity, pages.endpoint.as_str())?;
        Ok(ProjectedInventory {
            identity: identity.clone(),
            authority: request.authority.clone(),
            read_at: SystemTime::UNIX_EPOCH + started.wall,
            observations: pages.finish()?,
        })
    }
}

/// Reads a projected collection over an asynchronous HTTP carrier.
///
/// The caller binds the exchange to one authenticated HTTPS origin, enforces
/// response-size limits and rejects redirects. The collection follows only the
/// SDK's own offset requests. Member identity is verified around every read.
///
/// # Errors
/// Invalid input, a failed exchange, invalid evidence, or a cancelled call.
pub(crate) async fn inventory_over<F, Reply>(
    call: &Call,
    expected: &DeviceIdentity,
    request: &InventoryRequest,
    send: &mut F,
) -> Result<ProjectedInventory, Problem>
where
    F: FnMut(HttpRequest) -> Reply,
    Reply: Future<Output = Result<HttpReply, Problem>>,
{
    let mut pages = InventoryPages::new(request.clone())?;
    let call = &call.fresh();
    let started = Moment::now();
    verify_identity(call, expected, send).await?;
    while let Some(path) = pages.next_path() {
        pages.accept(call, read_json(call, send, path.as_str()).await?)?;
    }
    verify_identity(call, expected, send).await?;
    Ok(ProjectedInventory {
        identity: expected.clone(),
        authority: request.authority.clone(),
        read_at: SystemTime::UNIX_EPOCH + started.wall,
        observations: pages.finish()?,
    })
}

async fn verify_identity<F, Reply>(
    call: &Call,
    expected: &DeviceIdentity,
    send: &mut F,
) -> Result<(), Problem>
where
    F: FnMut(HttpRequest) -> Reply,
    Reply: Future<Output = Result<HttpReply, Problem>>,
{
    let version = read_json(call, send, "/mgmt/tm/sys/version").await?;
    let (version, build) =
        software_version(&version).ok_or_else(|| integrity("system version is missing"))?;
    let member = read_json(call, send, "/mgmt/tm/cm/device").await?;
    let member = local_member(&member)
        .ok_or_else(|| integrity("local HA member is missing or ambiguous"))?;
    if *expected
        != (DeviceIdentity {
            member,
            version,
            build,
        })
    {
        return Err(answered(Problem::new(
            Class::Integrity,
            "bigip.device.identity-changed",
            "the snapshot belongs to another device or build",
        )));
    }
    Ok(())
}

async fn read_json<F, Reply>(call: &Call, send: &mut F, path: &str) -> Result<Value, Problem>
where
    F: FnMut(HttpRequest) -> Reply,
    Reply: Future<Output = Result<HttpReply, Problem>>,
{
    call.check()?;
    let reply = send(HttpRequest::new("GET", path).header("Accept", "application/json")).await?;
    call.check().map_err(answered)?;
    match reply.status {
        200 => serde_json::from_slice(&reply.body).map_err(|_| integrity("invalid inventory JSON")),
        code @ 400..=599 => {
            let mut problem = native_error(code, &reply.body, RetryClass::Read);
            problem.native.text = None;
            Err(problem)
        }
        _ => Err(integrity("invalid inventory response status")),
    }
}

/// Validates and projects pages fetched by a caller-provided REST carrier.
///
/// A host must verify appliance identity around the read. The page state
/// preserves scope and order without establishing an appliance or device-wide
/// inventory revision.
pub struct InventoryPages {
    request: InventoryRequest,
    endpoint: EndpointPath,
    fields: Projection,
    filter: String,
    observations: Vec<Observation>,
    seen: BTreeSet<ObjectRef>,
    progress: CollectionProgress,
    complete: bool,
    failed: bool,
}

impl std::fmt::Debug for InventoryPages {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("InventoryPages")
            .field("request", &self.request)
            .field("count", &self.observations.len())
            .field("complete", &self.complete)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl InventoryPages {
    /// Validates the catalogue projection and read budget before any request.
    ///
    /// # Errors
    /// The request uses an invalid scope or an unsupported selection.
    pub fn new(request: InventoryRequest) -> Result<Self, Problem> {
        Ok(Self {
            endpoint: endpoint(&request)?,
            fields: Projection::new(&request)?,
            filter: format!("partition eq {}", request.partition),
            request,
            observations: Vec::new(),
            seen: BTreeSet::new(),
            progress: CollectionProgress::default(),
            complete: false,
            failed: false,
        })
    }

    fn take(&self) -> usize {
        self.request
            .page_size
            .get()
            .min((self.request.max_rows.get() - self.observations.len()).max(1))
    }

    /// Gives the exact next GET path, including the selected fields and offset.
    #[must_use]
    pub fn next_path(&self) -> Option<EndpointPath> {
        (!self.complete && !self.failed).then(|| {
            self.endpoint.with_query(&[
                ("$select", &self.fields.select),
                ("$filter", &self.filter),
                ("$top", &self.take().to_string()),
                ("$skip", &self.observations.len().to_string()),
            ])
        })
    }

    /// Accepts the response to the next page. A refusal invalidates the scan.
    ///
    /// # Errors
    /// A page is inconsistent, exceeds its budget, or the call has ended.
    pub fn accept(&mut self, call: &Call, reply: Value) -> Result<(), Problem> {
        if self.complete || self.failed {
            return Err(integrity("the projected inventory is closed"));
        }
        let result = self.read_page(call, reply);
        self.failed = result.is_err();
        result
    }

    fn read_page(&mut self, call: &Call, mut reply: Value) -> Result<(), Problem> {
        let remaining = self.request.max_rows.get() - self.observations.len();
        let take = self.take();
        check_page(&self.request.kind, &reply).map_err(answered)?;
        let items = page_items(&mut reply, self.endpoint.as_str())?;
        if items.len() > remaining
            || reply["totalItems"]
                .as_u64()
                .is_some_and(|total| total > self.request.max_rows.get() as u64)
        {
            let mut problem = Problem::new(
                Class::Exhausted,
                "bigip.inventory.budget",
                "the projected REST collection exceeds its row limit",
            );
            problem.retry = Advice::Never;
            return Err(answered(problem));
        }
        if items.len() > take {
            return Err(integrity(
                "the REST collection ignored the requested page size",
            ));
        }
        let more = self
            .progress
            .advance(&reply, items.len(), take, self.endpoint.as_str())?;
        for item in items {
            call.check()?;
            let observation = self.fields.read(&self.request, item)?;
            if !self.seen.insert(observation.key.clone()) {
                return Err(integrity("the REST collection returned a duplicate object"));
            }
            self.observations.push(observation);
        }
        self.complete = !more;
        Ok(())
    }

    /// Returns observations only after the final page.
    ///
    /// # Errors
    /// The scan was incomplete or refused a page.
    pub fn finish(self) -> Result<Vec<Observation>, Problem> {
        if !self.complete || self.failed {
            return Err(integrity("the projected inventory is incomplete"));
        }
        Ok(self.observations)
    }
}

fn endpoint(request: &InventoryRequest) -> Result<EndpointPath, Problem> {
    let partition = &request.partition;
    if request.authority.is_empty()
        || !partition
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !partition
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || request.page_size.get() > PAGE
    {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.transport.request",
            "inventory requires an authority, a literal partition and a page size up to 500",
        ));
    }
    let path = request.kind.path();
    let catalogue = crate::catalogue();
    let entry = catalogue
        .kinds()
        .into_iter()
        .find(|entry| entry.id.as_ref() == path && entry.part_of.is_none());
    let route = entry
        .as_ref()
        .and_then(|entry| entry.rest.as_deref())
        .filter(|route| route.starts_with("/mgmt/tm/") && !crate::codec::is_runtime(&request.kind));
    let Some(route) = route else {
        return Err(unsupported(
            "the kind has no projected REST configuration collection",
        ));
    };
    bind_catalogued(route, &[]).map_err(|error| {
        unsupported(format!(
            "the kind has no projected REST collection route: {error}"
        ))
    })
}

struct Projection {
    select: String,
    fields: BTreeMap<String, &'static Field>,
    wire: BTreeSet<&'static str>,
}

impl Projection {
    fn new(request: &InventoryRequest) -> Result<Self, Problem> {
        let mut wire = BTreeSet::from(["fullPath", "name", "partition", "generation"]);
        let mut fields = BTreeMap::new();
        let schema = crate::schema().get(&request.kind);
        for field in &request.fields {
            let known = schema.and_then(|schema| schema.get(field)).ok_or_else(|| {
                unsupported(format!(
                    "{field} is not a catalogue field of {}",
                    request.kind
                ))
            })?;
            if bigip_planner::variables::is_secret_of(&request.kind, "", None, field)
                || (bigip_planner::variables::is_variable(&request.kind)
                    && matches!(field.as_str(), "value" | "default"))
            {
                return Err(unsupported(
                    "a projected inventory cannot select a protected field",
                ));
            }
            if matches!(
                known.form,
                Form::Parts(_) | Form::Block(_) | Form::Blocks(_)
            ) {
                return Err(unsupported(format!(
                    "{field} requires an expanded REST read"
                )));
            }
            wire.insert(&known.rest);
            if let Some((_, opposite)) = &known.opposite {
                wire.insert(opposite);
            }
            fields.insert(field.clone(), known);
        }
        let select = wire.iter().copied().collect::<Vec<_>>().join(",");
        Ok(Self {
            select,
            fields,
            wire,
        })
    }

    fn read(&self, request: &InventoryRequest, mut item: Value) -> Result<Observation, Problem> {
        let body = item
            .as_object_mut()
            .ok_or_else(|| integrity("an inventory row is not an object"))?;
        body.retain(|field, _| self.wire.contains(field.as_str()));
        let path = item["fullPath"]
            .as_str()
            .ok_or_else(|| integrity("an inventory row has no fullPath"))?;
        let id = ObjectId::new(&request.authority, request.kind.as_str(), path);
        if !id.is_qualified()
            || name::partition(path) != Some(request.partition.as_str())
            || item["partition"].as_str() != Some(request.partition.as_str())
            || path.rsplit_once('/').map(|(_, name)| name) != item["name"].as_str()
        {
            return Err(integrity(
                "an inventory row has an inconsistent name or partition",
            ));
        }

        let row = native(&request.kind, &item).map_err(answered)?;
        let provenance = Provenance {
            source: "rest".into(),
            revision: row.revision,
            complete: false,
        };
        let mut observation = crate::observe(
            &request.authority,
            &id.object,
            &row.input,
            crate::schema(),
            &provenance,
        );
        observation
            .fields
            .retain(|field, _| self.fields.contains_key(field.as_ref()));
        observation.parts.clear();
        observation.blocks.clear();
        for (field, known) in &self.fields {
            let provided = |name: &str| !item[name].is_null();
            let present = provided(&known.rest)
                || known
                    .opposite
                    .as_ref()
                    .is_some_and(|(_, opposite)| provided(opposite));
            if !present {
                observation.fields.insert(
                    field.as_str().into(),
                    FieldState::Unread(UnreadReason::Unsupported),
                );
            }
        }
        Ok(observation)
    }
}

fn unsupported(message: impl Into<String>) -> Problem {
    Problem::new(Class::Unsupported, "bigip.inventory.projection", message)
}

fn integrity(message: &str) -> Problem {
    answered(Problem::new(
        Class::Integrity,
        "bigip.inventory.reply",
        message,
    ))
}

fn answered(problem: Problem) -> Problem {
    problem
        .delivered(Delivery::Answered)
        .source(bigip_driver_rest::SOURCE)
}
