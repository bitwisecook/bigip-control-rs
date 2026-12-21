// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Ownership claims: the ledger of the store. A claim binds one object of one
//! authority to an owner, with the revision that the owner adopted it at, the
//! actor and the approval. It leaves nothing on the device, and adoption
//! changes no field.

use bigip_call::{Class, Problem};
use bigip_object::ObjectRef;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest as _, Sha256};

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
    /// The fields that the owner manages. Empty for the full object.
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
    /// The creation receipt for automatically managed objects.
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

/// The ID of the claim of an object.
#[must_use]
pub fn claim_id(authority: &str, key: &ObjectRef) -> String {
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
