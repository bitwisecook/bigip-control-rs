// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Ownership claims: the ledger of the store. A claim binds one object of one
//! authority to an owner, with the revision that the owner adopted it at, the
//! actor and the approval. It leaves nothing on the device, and adoption
//! changes no field.

use bigip_call::{Class, Problem};
use bigip_object::{Form, ObjectRef, Value};
use bigip_planner::{Edit, FieldPath, as3};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;

use crate::Store;

/// The run whose native transaction creates this ownership claim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Creation {
    /// The run that reserves or created the object.
    pub run: String,
    /// True until the journal can attribute a successful create to the run.
    pub pending: bool,
}

/// An ownership claim of one object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// The authority of the object.
    pub authority: String,
    /// The key of the object, in its stored form.
    pub key: Json,
    /// The owner: a deployment, a Terraform resource or an Ansible task.
    pub owner: String,
    /// The fields that the owner manages. Empty for the full object, also in
    /// a record from before the list was a limit.
    pub managed: Vec<String>,
    /// The revision of the object when the owner adopted it.
    pub revision: Option<u64>,
    /// The digest of the object when the owner adopted it.
    pub digest: String,
    /// Who adopted it.
    pub actor: String,
    /// The approval of the adoption.
    pub approval: String,
    /// Seconds since 1970 of the adoption.
    pub at: u64,
    /// The run that created the object: of an automatic claim, or of an object
    /// that the owner made again under an adoption with a list of fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation: Option<Creation>,
}

impl Claim {
    /// The run that still reserves this name, when its create is unresolved.
    #[must_use]
    pub fn pending_run(&self) -> Option<&str> {
        self.creation
            .as_ref()
            .filter(|creation| creation.pending)
            .map(|creation| creation.run.as_str())
    }

    /// Checks the owner and any pending reservation of the object.
    /// # Errors
    /// The object is claimed by another owner, or reserved by a different run.
    pub fn check(
        &self,
        key: &ObjectRef,
        owner: Option<&str>,
        run: Option<&str>,
    ) -> Result<(), Problem> {
        if let Some(pending) = self.pending_run()
            && Some(pending) != run
        {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.ownership.active",
                format!("run {pending} reserves {key} for creation"),
            )
            .target(key.to_string()));
        }
        if owner != Some(self.owner.as_str()) {
            return Err(claimed_by_other(key, self, owner));
        }
        Ok(())
    }

    /// The fields of `managed` that this claim does not have. An empty list is
    /// the full object, so `None` is each field that is not in the claim.
    #[must_use]
    pub fn added(&self, managed: &[String]) -> Option<Vec<String>> {
        if self.managed.is_empty() {
            return Some(Vec::new());
        }
        let added = managed.iter().filter(|field| !self.managed.contains(field));
        (!managed.is_empty()).then(|| added.cloned().collect())
    }

    /// Whether `run` is the revert of the run that created the object.
    fn is_reverted_by(&self, run: Option<&str>) -> bool {
        self.creation.as_ref().is_some_and(|creation| {
            !creation.pending
                && run.is_some_and(|run| {
                    crate::revert_requests(&creation.run).any(|one| crate::run_id(&one) == run)
                })
        })
    }

    /// Checks that the edits of the object change only the managed fields. A
    /// run can always delete the object that the run which it reverts created.
    fn check_fields(
        &self,
        object: &ObjectRef,
        edits: &[&Edit],
        run: Option<&str>,
    ) -> Result<(), Problem> {
        if self.managed.is_empty() {
            return Ok(());
        }
        let what = if edits
            .iter()
            .any(|edit| matches!(edit, Edit::Delete { key } if key == object))
        {
            if self.is_reverted_by(run) {
                return Ok(());
            }
            "a delete of the full object".to_owned()
        } else {
            let fields: BTreeSet<_> = edits.iter().flat_map(|edit| fields(object, edit)).collect();
            let other: Vec<_> = fields
                .into_iter()
                .filter(|field| !self.managed.contains(field))
                .collect();
            if other.is_empty() {
                return Ok(());
            }
            other.join(", ")
        };
        Err(Problem::new(
            Class::Conflict,
            "bigip.ownership.unmanaged",
            format!(
                "the adoption of {object} by {} does not include {what}; adopt it again with \
                 the full list and the view of a review, or relinquish it if the object is gone",
                self.owner
            ),
        )
        .target(object.to_string()))
    }

    /// The key of the object.
    #[must_use]
    pub fn object(&self) -> Option<ObjectRef> {
        bigip_adaptor::port::json_key(&self.key)
    }

    /// The ID of the claim of an object in a store: one claim for each
    /// object of an authority.
    #[must_use]
    pub fn id(&self) -> String {
        self.object().map_or_else(
            || self.key.to_string(),
            |key| claim_id(&self.authority, &key),
        )
    }
}

/// The ID of the claim of an object. A provisioned module keeps the ID of its
/// old key, such as `/ltm`, so a claim from before the bare name still
/// protects it.
#[must_use]
pub fn claim_id(authority: &str, key: &ObjectRef) -> String {
    let key = &bigip_planner::baseline::module(key).map_or_else(
        || key.clone(),
        |module| ObjectRef::new(key.kind.clone(), &format!("/{module}")),
    );
    let mut hash = Sha256::new();
    hash.update(authority.as_bytes());
    hash.update(b"\n");
    hash.update(key.to_string().as_bytes());
    format!("claim-{}", &hex::encode(hash.finalize())[..32])
}

/// The object that owns an edit: the object itself, or the object that a
/// part is in.
#[must_use]
pub fn owned_object(key: &ObjectRef) -> &ObjectRef {
    let mut key = key;
    while let Some(parent) = key.parent.as_deref() {
        key = parent;
    }
    key
}

/// The claims on the entries of an object. A claim on the object itself is not
/// one of them.
///
/// # Errors
/// The problem of the store.
pub fn claims_inside(
    store: &dyn Store,
    authority: &str,
    object: &ObjectRef,
) -> Result<Vec<(ObjectRef, Claim)>, Problem> {
    let mut found: Vec<_> = store
        .claims()?
        .into_iter()
        .filter(|claim| claim.authority == authority)
        .filter_map(|claim| Some((claim.object()?, claim)))
        .filter(|(key, _)| key.parent.is_some() && owned_object(key) == object)
        .collect();
    found.sort_by(|one, other| one.0.cmp(&other.0));
    Ok(found)
}

/// The path of an edit of a field, if the edit has one.
fn path(edit: &Edit) -> Option<&FieldPath> {
    match edit {
        Edit::Set { path, .. }
        | Edit::Pending { path, .. }
        | Edit::Clear { path, .. }
        | Edit::Secret { path, .. } => Some(path),
        _ => None,
    }
}

/// The fields of an object that an edit can change. An entry is in the field
/// that has its kind. A new object has the default of a field also without it, so
/// a revert can give back what the device showed.
fn fields(object: &ObjectRef, edit: &Edit) -> Vec<String> {
    let key = edit.key();
    let entry = std::iter::successors(Some(key), |key| key.parent.as_deref())
        .find(|key| key.parent.as_deref() == Some(object));
    if let Some(entry) = entry {
        let known = bigip_adaptor::schema().get(&object.kind);
        let field = known.and_then(|known| {
            let mut all = known.fields.iter();
            all.find(|field| matches!(&field.form, Form::Parts(kind) if *kind == entry.kind))
        });
        return vec![
            field.map_or_else(|| entry.kind.path().clone(), |field| field.name.to_string()),
        ];
    }
    match edit {
        Edit::Add { key, fields } | Edit::Restore { key, fields } => {
            let known = bigip_adaptor::schema().get(&key.kind);
            let is_default = |name: &str, value: &Value| {
                let field = known.and_then(|known| known.get(name));
                field.is_some_and(|field| {
                    field
                        .omitted
                        .as_deref()
                        .map(|text| field.form.read(text))
                        .as_ref()
                        == Some(value)
                })
            };
            let given = fields
                .iter()
                .filter(|(name, value)| !is_default(name, value));
            given.map(|(name, _)| name.to_string()).collect()
        }
        Edit::Ensure { fields, .. } => fields.keys().map(ToString::to_string).collect(),
        Edit::Converge { managed, .. } => managed.iter().map(ToString::to_string).collect(),
        _ => path(edit)
            .and_then(|path| path.0.first())
            .map(ToString::to_string)
            .into_iter()
            .collect(),
    }
}

/// Whether an edit can change an entry: an edit of the entry, a delete of an
/// object that has it, or a path through it.
fn touches(edit: &Edit, entry: &ObjectRef) -> bool {
    let key = edit.key();
    let mut parents = std::iter::successors(Some(entry), |key| key.parent.as_deref());
    key == entry
        || matches!(edit, Edit::Delete { .. }) && parents.any(|parent| parent == key)
        || entry.parent.as_deref() == Some(key)
            && path(edit).is_some_and(|path| path.0.get(1) == entry.name.as_ref())
}

/// The tenant that each native change is in the partition of, with one object
/// there. AS3 deletes such an object if the device has the tenant.
#[must_use]
pub fn changed_partitions(edits: &[Edit]) -> std::collections::BTreeMap<ObjectRef, ObjectRef> {
    // A reset of counters does not change the configuration.
    let counters = bigip_planner::baseline::counters::KIND;
    let native = edits
        .iter()
        .filter(|edit| !edit.is_requirement() && edit.key().kind.path() != counters);
    native
        .filter_map(|edit| {
            let object = owned_object(edit.key());
            Some((as3::partition_of(object)?, object.clone()))
        })
        .collect()
}

/// A problem for each claim that stops the edits of an owner: a claim of
/// another owner, a reservation of another run, or an adoption without a field
/// that they change, on an object or on an entry in it.
///
/// # Errors
/// The problem of the store.
pub fn claims_against(
    store: &dyn Store,
    authority: &str,
    edits: &[Edit],
    owner: Option<&str>,
    run: Option<&str>,
) -> Result<Vec<Problem>, Problem> {
    let mut objects: std::collections::BTreeMap<&ObjectRef, Vec<&Edit>> =
        std::collections::BTreeMap::new();
    for edit in edits {
        if !edit.is_requirement() {
            let object = owned_object(edit.key());
            objects.entry(object).or_default().push(edit);
        }
    }
    let mut found = tenant_claims(store, authority, objects.keys().copied())?;
    for (object, edits) in objects {
        if let Some(claim) = store.get_claim(&claim_id(authority, object))?
            && let Err(problem) = claim
                .check(object, owner, run)
                .and_then(|()| claim.check_fields(object, &edits, run))
        {
            found.push(problem);
            continue;
        }
        let inside = edits.iter().any(|edit| {
            edit.key().parent.is_some()
                || matches!(edit, Edit::Delete { .. })
                || path(edit).is_some_and(|path| path.0.len() > 1)
        });
        if !inside {
            continue;
        }
        for (entry, claim) in claims_inside(store, authority, object)? {
            if edits.iter().any(|edit| touches(edit, &entry))
                && let Err(problem) = claim.check(&entry, owner, run)
            {
                found.push(problem);
            }
        }
    }
    Ok(found)
}

/// AS3 owns the whole partition of a tenant and deletes what its declaration does
/// not have. So no other change goes into the partition of a claimed tenant, and
/// AS3 does not get a partition with another claim in it, also of the same owner.
fn tenant_claims<'a>(
    store: &dyn Store,
    authority: &str,
    objects: impl Iterator<Item = &'a ObjectRef>,
) -> Result<Vec<Problem>, Problem> {
    let mut found = Vec::new();
    let mut tenants = BTreeSet::new();
    for object in objects {
        if as3::tenant(object).is_some() {
            tenants.insert(object);
            continue;
        }
        let Some(tenant) = as3::partition_of(object) else {
            continue;
        };
        if let Some(claim) = store.get_claim(&claim_id(authority, &tenant))? {
            found.push(in_tenant(object, &tenant, &claim.owner));
        }
    }
    if tenants.is_empty() {
        return Ok(found);
    }
    for claim in store.claims()? {
        if claim.authority == authority
            && let Some(object) = claim.object()
            && let Some(tenant) = as3::partition_of(&object)
            && tenants.contains(&tenant)
        {
            found.push(in_tenant(&tenant, &object, &claim.owner));
        }
    }
    Ok(found)
}

fn in_tenant(key: &ObjectRef, other: &ObjectRef, owner: &str) -> Problem {
    Problem::new(
        Class::Conflict,
        "bigip.ownership.other",
        format!(
            "AS3 owns each object in the partition of a tenant, so {key} cannot change while {owner} owns {other}"
        ),
    )
    .target(key.to_string())
}

/// The problem of an object that another owner claims.
#[must_use]
pub fn claimed_by_other(key: &ObjectRef, claim: &Claim, owner: Option<&str>) -> Problem {
    let by = owner.map_or_else(
        || "a transaction without an owner".to_owned(),
        |owner| format!("the owner {owner}"),
    );
    Problem::new(
        Class::Conflict,
        "bigip.ownership.other",
        format!(
            "{key} is owned by {}, so {by} cannot change it",
            claim.owner
        ),
    )
    .target(key.to_string())
}

/// The problem of a store that keeps no claims.
#[must_use]
pub fn no_claims() -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.journal.claims",
        "this journal keeps no ownership claims",
    )
}

/// The problem of a claim that changed since the caller read it.
#[must_use]
pub fn claim_changed(id: &str) -> Problem {
    Problem::new(
        Class::Conflict,
        "bigip.ownership.changed",
        format!("the claim {id} changed since it was read"),
    )
}
