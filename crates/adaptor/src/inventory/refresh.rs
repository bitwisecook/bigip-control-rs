// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Refreshes selected projected collections from the pinned running member.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

use bigip_call::{Call, Class, DeviceIdentity, Problem};
use bigip_object::Kind;
use bigip_transport::HttpExchange;

use crate::codec::rest::{InventoryRequest, ManagedReads, ProjectedInventory};

use super::{ProjectedSnapshot, Revision};

/// One captured REST collection in one partition.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct InventoryScope {
    /// The concrete catalogue kind.
    pub kind: Kind,
    /// The exact REST partition name.
    pub partition: String,
}

impl From<&InventoryRequest> for InventoryScope {
    fn from(request: &InventoryRequest) -> Self {
        Self {
            kind: request.kind.clone(),
            partition: request.partition.clone(),
        }
    }
}

#[derive(Debug)]
struct Collection {
    request: InventoryRequest,
    capture: ProjectedInventory,
}

/// Bounded inventory collections from one verified member and authority.
///
/// A host can use audit hints to select collections. Only a fresh bounded
/// inventory read replaces observations. The owner groups related scopes,
/// such as the two partitions of a move, in one refresh. Untouched collections
/// keep their original capture time and field evidence.
#[derive(Clone, Debug)]
pub struct ProjectedInventorySet {
    identity: DeviceIdentity,
    collections: BTreeMap<InventoryScope, Arc<Collection>>,
    revision: Revision,
    view: OnceLock<Arc<ProjectedSnapshot>>,
}

impl ProjectedInventorySet {
    /// Captures a fixed plan of distinct projections from the pinned reader.
    ///
    /// # Errors
    /// An empty plan, repeated scope, mixed authority, or a failed collection read.
    pub fn capture<E: HttpExchange>(
        call: &Call,
        reader: &ManagedReads<E>,
        requests: impl IntoIterator<Item = InventoryRequest>,
    ) -> Result<Self, Problem> {
        call.check()?;
        let mut plan = BTreeMap::new();
        let mut authority = None;
        for request in requests {
            call.check()?;
            if authority.get_or_insert_with(|| request.authority.clone()) != &request.authority {
                return Err(Problem::new(
                    Class::Integrity,
                    "bigip.inventory.authority",
                    "the inventory plan includes more than one authority",
                ));
            }
            if plan
                .insert(InventoryScope::from(&request), request)
                .is_some()
            {
                return Err(scope_problem(
                    "the inventory plan repeats a collection scope",
                ));
            }
        }
        if plan.is_empty() {
            return Err(scope_problem("the inventory plan has no collection scope"));
        }

        let mut collections = BTreeMap::new();
        for (scope, request) in plan {
            call.check()?;
            let capture = reader.inventory(call, &request)?;
            collections.insert(scope, Arc::new(Collection { request, capture }));
        }
        call.check()?;
        Ok(Self {
            identity: reader.identity().clone(),
            collections,
            revision: Revision(Arc::new(())),
            view: OnceLock::new(),
        })
    }

    /// The verified physical member and running build.
    #[must_use]
    pub fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    /// The current in-process discovery revision.
    #[must_use]
    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    /// Returns one retained capture with its own observation time.
    #[must_use]
    pub fn projection(&self, scope: &InventoryScope) -> Option<&ProjectedInventory> {
        self.collections
            .get(scope)
            .map(|collection| &collection.capture)
    }

    /// Rereads exactly the selected collections using their original projections.
    ///
    /// Repeated scopes are read once. An empty selection makes no device request.
    /// A successful nonempty refresh creates one new revision even when the fields
    /// are unchanged. A failed refresh leaves all existing evidence and its
    /// revision intact. Captures report account-visible discovery evidence.
    ///
    /// # Errors
    /// The reader has a different pinned identity, a scope was not captured,
    /// the device changed during a read or a selected collection failed.
    pub fn refresh<E: HttpExchange>(
        &mut self,
        call: &Call,
        reader: &ManagedReads<E>,
        scopes: &[InventoryScope],
    ) -> Result<(), Problem> {
        call.check()?;
        if scopes.is_empty() {
            return Ok(());
        }
        if reader.identity() != &self.identity {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.device.identity-changed",
                "the refresh reader belongs to a different member or build",
            ));
        }
        let scopes = scopes.iter().collect::<BTreeSet<_>>();
        let mut plan = Vec::new();
        for scope in scopes {
            call.check()?;
            let collection = self.collections.get(scope).ok_or_else(|| {
                scope_problem("the inventory refresh has an uncaptured collection scope")
            })?;
            plan.push((scope, &collection.request));
        }
        let mut replacements = Vec::new();
        for (scope, request) in plan {
            call.check()?;
            let capture = reader.inventory(call, request)?;
            replacements.push((
                scope.clone(),
                Arc::new(Collection {
                    request: request.clone(),
                    capture,
                }),
            ));
        }
        call.check()?;
        self.collections.extend(replacements);
        self.revision = Revision(Arc::new(()));
        self.view = OnceLock::new();
        Ok(())
    }

    /// Returns a shared owned view for scans and links on the current revision.
    ///
    /// The view records the oldest capture time. Use individual projections
    /// when a caller needs the capture time or rows of just one collection.
    ///
    /// # Errors
    /// A conflicting key or authority, or a cancelled or expired call.
    pub fn snapshot(&self, call: &Call) -> Result<Arc<ProjectedSnapshot>, Problem> {
        call.check()?;
        if let Some(view) = self.view.get() {
            return Ok(Arc::clone(view));
        }
        let mut view = ProjectedSnapshot::new(
            call,
            self.collections
                .values()
                .map(|collection| collection.capture.clone()),
        )?;
        view.revision = self.revision.clone();
        Ok(Arc::clone(self.view.get_or_init(|| Arc::new(view))))
    }
}

fn scope_problem(message: &'static str) -> Problem {
    Problem::new(Class::Invalid, "bigip.inventory.scope", message)
}
