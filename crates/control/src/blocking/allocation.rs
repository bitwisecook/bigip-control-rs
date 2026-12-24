// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The allocations of an adaptor: the reservations of the execution store, with
//! the reads of the devices that prove a drain and a release.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::sync::Arc;

use bigip_adaptor::stats::Connections;
use bigip_adaptor::{Read, View};
use bigip_call::{Call, Class, Error, Problem};
use bigip_execution::allocation::{
    self, AllocationProvider, Binding, Candidates, Object, Proposal, Query, Record,
};
use bigip_object::{ObjectRef, Presence, Value};
use bigip_planner::{Desired, Edit};

use super::{Adaptor, EstateTransaction, Transaction};

/// The kind with a listener whose connections a drain reads.
const VIRTUAL: &str = "ltm/virtual";

/// The reservations of one allocator, in the journal of an adaptor.
#[derive(Clone)]
pub struct Allocations {
    adaptor: Adaptor,
    provider: Arc<dyn AllocationProvider>,
}

impl std::fmt::Debug for Allocations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Allocations")
            .field("provider", &self.provider.identity())
            .finish_non_exhaustive()
    }
}

impl Adaptor {
    /// The reservations of the allocator with this name, which
    /// [`Providers::allocator`](super::Providers::allocator) added. No I/O.
    ///
    /// # Errors
    /// `unsupported` with `bigip.allocation.provider` for a name that the
    /// adaptor does not have.
    pub fn allocations(&self, name: &str) -> Result<Allocations, Error> {
        let provider = self.0.allocators.get(name).cloned().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.allocation.provider",
                format!("the adaptor has no allocator {name}"),
            )
        })?;
        Ok(Allocations {
            adaptor: self.clone(),
            provider,
        })
    }

    /// The allocations of the provider that made this reservation.
    fn allocations_of(&self, id: &str) -> Result<Allocations, Error> {
        let record = self.0.store.get_allocation(id)?.ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.allocation.absent",
                format!("the journal has no reservation {id}"),
            )
        })?;
        self.allocations(&record.provider.name)
    }

    /// Commits the reservations of a stage before its decision.
    pub(super) fn commit_allocations(
        &self,
        call: &Call,
        bindings: &BTreeMap<String, Binding>,
    ) -> Result<(), Error> {
        for (id, binding) in bindings {
            self.allocations_of(id)?.commit(call, id, binding)?;
        }
        Ok(())
    }
}

impl Allocations {
    fn inner(&self) -> allocation::Allocations<'_> {
        allocation::Allocations::new(&*self.adaptor.0.store, &*self.provider)
    }

    /// Reads the candidates. It changes nothing.
    ///
    /// # Errors
    /// The problem of the provider.
    pub fn candidates(&self, call: &Call, query: &Query) -> Result<Candidates, Error> {
        Ok(self.provider.candidates(call, query)?)
    }

    /// Reserves the approved allocation, or gives the reservation that this
    /// request already has.
    ///
    /// # Errors
    /// As [`allocation::Allocations::reserve`].
    pub fn reserve(
        &self,
        call: &Call,
        request_id: &str,
        proposal: &Proposal,
        revision: &str,
    ) -> Result<Record, Error> {
        self.inner().reserve(call, request_id, proposal, revision)
    }

    /// Makes sure that the provider still has the reservation.
    ///
    /// # Errors
    /// As [`allocation::Allocations::check`].
    pub fn check(&self, call: &Call, id: &str) -> Result<Record, Error> {
        self.inner().check(call, id)
    }

    /// Moves the expiry of a tentative reservation.
    ///
    /// # Errors
    /// As [`allocation::Allocations::renew`].
    pub fn renew(&self, call: &Call, id: &str, until: u64) -> Result<Record, Error> {
        self.inner().renew(call, id, until)
    }

    /// Keeps a reservation until its release. A stage does this itself for each
    /// allocation of [`EstateTransaction::use_allocation`].
    ///
    /// # Errors
    /// As [`allocation::Allocations::commit`].
    pub fn commit(&self, call: &Call, id: &str, binding: &Binding) -> Result<Record, Error> {
        self.inner().commit(call, id, binding)
    }

    /// Inspects each reservation without a proved outcome.
    ///
    /// # Errors
    /// As [`allocation::Allocations::recover`].
    pub fn recover(&self, call: &Call) -> Result<Vec<Record>, Error> {
        self.inner().recover(call)
    }

    /// Reads each virtual server that uses the allocation, and records the
    /// drain if all of them are disabled and have no connection. A virtual
    /// server can have more than one row of statistics, and each one must have
    /// a count of zero. Do this before
    /// the change that removes the address.
    ///
    /// # Errors
    /// - `bigip.allocation.in-use` with the first object that takes connections,
    ///   has some, or is not a virtual server with statistics.
    /// - The problem of a read.
    pub fn drain(&self, call: &Call, id: &str) -> Result<Record, Error> {
        let record = self.check(call, id)?;
        let objects = objects(&record)?;
        for object in &objects {
            let (key, view) = self.read(call, object)?;
            let observation = view
                .observation(&key)
                .filter(|observation| observation.presence == Presence::Present)
                .filter(|_| object.kind == VIRTUAL)
                .ok_or_else(|| in_use(id, object, "is not a virtual server to read"))?;
            let flag =
                |name: &str, value| observation.field(name).value() == Some(&Value::Flag(value));
            if !flag("enabled", false) && !flag("disabled", true) {
                return Err(in_use(id, object, "takes new connections"));
            }
            let facet = self
                .adaptor
                .device(&object.authority)?
                .statistics(call, &view, VIRTUAL)?;
            let samples = facet.samples(&key);
            let counts: Vec<_> = Connections::read(samples)
                .into_iter()
                .filter_map(|sample| sample.clientside?.current)
                .collect();
            let count: u64 = counts.iter().sum();
            if count > 0 {
                return Err(in_use(id, object, &format!("has {count} connections")));
            }
            if counts.is_empty() || counts.len() != samples.len() {
                return Err(in_use(id, object, "has no count of its connections"));
            }
        }
        self.inner().drained(call, id, &objects)
    }

    /// Releases a reservation after a read shows that no object has the address.
    ///
    /// # Errors
    /// As [`allocation::Allocations::release`], and the problem of a read.
    pub fn release(&self, call: &Call, id: &str) -> Result<Record, Error> {
        let record = self
            .adaptor
            .0
            .store
            .get_allocation(id)?
            .filter(|record| record.binding.is_some());
        let mut unused = BTreeSet::new();
        if let Some(record) = record {
            for object in objects(&record)? {
                let (key, view) = self.read(call, &object)?;
                let Some(observation) = view.observation(&key) else {
                    continue;
                };
                let other = match observation.presence {
                    Presence::Absent => true,
                    Presence::Present => observation
                        .field(field(&object.kind))
                        .value()
                        .and_then(address_of)
                        .is_some_and(|address| Some(address) != record.address()),
                    Presence::Unknown(_) => false,
                };
                if other {
                    unused.insert(object);
                }
            }
        }
        self.inner().release(call, id, &unused)
    }

    fn read(&self, call: &Call, object: &Object) -> Result<(ObjectRef, View), Error> {
        let key = ObjectRef::new(object.kind.as_str(), &object.name);
        let view = self
            .adaptor
            .device(&object.authority)?
            .load_live(call, Read::key(key.clone()))?;
        Ok((key, view))
    }
}

impl EstateTransaction {
    /// Uses a reservation in this stage, for the objects that get its address.
    /// The prepare checks that the reservation is valid and that each object of
    /// a stage device gets the address. The stage commits the reservation just
    /// before its decision. A failure there stops each participant.
    ///
    /// # Errors
    /// `invalid` for a binding without an object, or without an object on a
    /// device of the stage.
    pub fn use_allocation(&mut self, id: &str, binding: Binding) -> Result<(), Error> {
        if !binding
            .objects
            .iter()
            .any(|object| self.stage.devices.contains(&object.authority))
        {
            return Err(violation(format!(
                "the allocation {id} has no object on a device of the stage"
            )));
        }
        self.allocations.insert(id.into(), binding);
        Ok(())
    }

    /// Checks each reservation, and that the drafts use its address.
    pub(super) fn check_allocations(&self, call: &Call) -> Result<(), Error> {
        for (id, binding) in &self.allocations {
            let record = self.estate.adaptor.allocations_of(id)?.check(call, id)?;
            for object in &binding.objects {
                let draft = self
                    .transactions
                    .iter()
                    .find(|tx| tx.device.authority == object.authority);
                if let Some(draft) = draft
                    && planned_address(draft, object) != record.address()
                {
                    return Err(violation(format!(
                        "the draft does not give {object} the address of the allocation {id}"
                    )));
                }
            }
        }
        Ok(())
    }
}

/// The address that an object has after the draft.
fn planned_address(draft: &Transaction, object: &Object) -> Option<IpAddr> {
    let key = ObjectRef::new(object.kind.as_str(), &object.name);
    let field = field(&object.kind);
    let edited = draft
        .edits
        .iter()
        .rev()
        .filter(|edit| *edit.key() == key)
        .find_map(|edit| match edit {
            Edit::Set { path, value, .. } if path.to_string() == field => Some(address_of(value)),
            Edit::Clear { path, .. } if path.to_string() == field => Some(None),
            Edit::Add { fields, .. }
            | Edit::Restore { fields, .. }
            | Edit::Ensure { fields, .. } => fields.get(field).map(address_of),
            Edit::Converge { desired, .. } => desired.get(field).map(|desired| match desired {
                Desired::Value(value) => address_of(value),
                _ => None,
            }),
            Edit::Delete { .. } => Some(None),
            _ => None,
        });
    edited.unwrap_or_else(|| {
        let observation = draft.baseline.as_ref()?.observation(&key)?;
        observation.field(field).value().and_then(address_of)
    })
}

/// The field with the address of an object.
fn field(kind: &str) -> &'static str {
    if kind == VIRTUAL {
        "destination"
    } else {
        "address"
    }
}

fn address_of(value: &Value) -> Option<IpAddr> {
    match value {
        Value::Address(address) => Some(address.ip),
        Value::Endpoint(endpoint) => Some(endpoint.address.ip),
        Value::Text(text) => {
            let text = text.rsplit('/').next().unwrap_or(text);
            text.parse::<bigip_object::Endpoint>()
                .map(|endpoint| endpoint.address.ip)
                .or_else(|_| text.parse::<bigip_object::Address>().map(|a| a.ip))
                .ok()
        }
        _ => None,
    }
}

fn objects(record: &Record) -> Result<BTreeSet<Object>, Error> {
    record
        .binding
        .as_ref()
        .map(|binding| binding.objects.clone())
        .ok_or_else(|| violation(format!("the reservation {} is not committed", record.id)))
}

fn violation(message: String) -> Error {
    Problem::new(Class::Invalid, "bigip.estate.violations", message).into()
}

fn in_use(id: &str, object: &Object, why: &str) -> Error {
    Problem::new(
        Class::Conflict,
        "bigip.allocation.in-use",
        format!("{object} {why}"),
    )
    .target(id)
    .into()
}
