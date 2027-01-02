// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Stable identity, alias and native name records in the same history.

use std::collections::BTreeMap;

use bigip_estate::definitions::Digest;
use bigip_object::{ObjectId, ObjectRef};
use serde::{Deserialize, Serialize};

use super::{Committed, ConditionalStore, History, HistoryError, Image, ReceiptKind, fingerprint};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct IdentityScope {
    pub tenant: String,
    pub domain: String,
}

/// IDs are opaque and include both their issuer and namespace.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CanonicalId {
    pub issuer: String,
    pub namespace: String,
    pub value: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Subject {
    Root {
        kind: String,
        stable_key: String,
        incarnation: String,
    },
    Child {
        parent: CanonicalId,
        kind: String,
        stable_key: String,
        incarnation: String,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct IdentityBinding {
    pub scope: IdentityScope,
    pub subject: Subject,
    pub identity: CanonicalId,
    pub generation: u64,
    pub issuing_evidence: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AliasKey {
    pub authority: String,
    pub source_incarnation: String,
    pub native_scope: String,
    pub kind: String,
    pub native_id: String,
    pub object_incarnation: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Alias {
    pub key: AliasKey,
    pub identity: CanonicalId,
    pub evidence: Digest,
    pub valid_until: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PlacementKey {
    pub identity: CanonicalId,
    pub authority: String,
    pub slot: String,
    /// Absent for the common configuration of an authority. An incarnation is
    /// required when the object belongs to one physical member.
    pub member_incarnation: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum CaseRule {
    Exact,
    AsciiFold,
}

/// Proposed native name and its exact rule revision and source evidence.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct NativeName {
    pub placement: PlacementKey,
    pub object: ObjectId,
    pub rule: String,
    pub revision: String,
    pub evidence: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Mirror {
    pub identity: CanonicalId,
    pub target: String,
    pub field: String,
    pub source_revision: String,
    pub expected_target: Digest,
    pub material: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct MirrorState {
    spec: Mirror,
    observation: Option<Digest>,
}

/// The authority's grant to record verified identity material. This grants no
/// authority to issue an ID or overwrite a native object.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct IdentityGrant {
    pub scope: IdentityScope,
    pub run: Digest,
    pub deployment: Digest,
    pub issuer: String,
    pub namespace: String,
    pub permitted_folder: Option<String>,
    pub allowed_authorities: Vec<String>,
    pub case: CaseRule,
    pub expires: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum IdentityChange {
    Bind(IdentityBinding),
    Link(Alias),
    Name(NativeName),
    Mirror(Mirror),
    VerifyMirror {
        key: Digest,
        material: Digest,
        evidence: Digest,
    },
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct IdentityRecords {
    by_subject: BTreeMap<Digest, IdentityBinding>,
    by_value: BTreeMap<Digest, Digest>,
    aliases: BTreeMap<Digest, Alias>,
    names: BTreeMap<Digest, NativeName>,
    names_by_path: BTreeMap<Digest, Digest>,
    case_policies: BTreeMap<Digest, CaseRule>,
    mirrors: BTreeMap<Digest, MirrorState>,
}

impl<S: ConditionalStore> History<S> {
    /// Record one authorised binding, alias, native name or mirror checkpoint.
    ///
    /// # Errors
    ///
    /// Rejects expired grants and changed or already claimed identities and keys.
    pub fn record_identity(
        &mut self,
        version: u64,
        transition: Digest,
        grant: &IdentityGrant,
        change: &IdentityChange,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        self.commit(
            version,
            transition,
            "estate.identity-change",
            &(grant, change),
            |image, _| {
                authorise(image, grant, now)?;
                let records = &mut image.identities;
                let subject = match change {
                    IdentityChange::Bind(binding) => records.bind(grant, binding)?,
                    IdentityChange::Link(alias) => records.link(grant, alias, now)?,
                    IdentityChange::Name(name) => records.name(grant, name)?,
                    IdentityChange::Mirror(mirror) => records.mirror(grant, mirror)?,
                    IdentityChange::VerifyMirror {
                        key,
                        material,
                        evidence,
                    } => {
                        let entry = records.mirrors.get(key).ok_or(HistoryError::Ineligible)?;
                        records.identity(grant, &entry.spec.identity)?;
                        if entry.spec.material != *material
                            || !grant.allowed_authorities.contains(&entry.spec.target)
                        {
                            return Err(HistoryError::Conflict);
                        }
                        let entry = records
                            .mirrors
                            .get_mut(key)
                            .ok_or(HistoryError::Ineligible)?;
                        entry.observation = Some(*evidence);
                        *key
                    }
                };
                Ok(ReceiptKind::Updated(subject))
            },
        )
    }

    /// Resolve a stable subject using its existing durable binding.
    ///
    /// # Errors
    ///
    /// Fails for unauthorised scopes or unknown durable state.
    pub fn identity_for(
        &mut self,
        grant: &IdentityGrant,
        subject: &Subject,
        now: u64,
    ) -> Result<Option<IdentityBinding>, HistoryError> {
        let (_, image) = self.read_image()?;
        authorise(&image, grant, now)?;
        let key = subject_key(&grant.scope, subject)?;
        Ok(image
            .identities
            .by_subject
            .get(&key)
            .filter(|binding| permit_id(grant, &binding.identity))
            .cloned())
    }

    /// Reverse resolution uses the exact issuer namespace and applies the same
    /// scoped authority checks as the forward lookup.
    ///
    /// # Errors
    ///
    /// Fails for unauthorised scopes or unknown durable state.
    pub fn identity_by_value(
        &mut self,
        grant: &IdentityGrant,
        identity: &CanonicalId,
        now: u64,
    ) -> Result<Option<IdentityBinding>, HistoryError> {
        let (_, image) = self.read_image()?;
        authorise(&image, grant, now)?;
        Ok(image
            .identities
            .find(identity)?
            .filter(|binding| binding.scope == grant.scope && permit_id(grant, identity))
            .cloned())
    }

    /// Reuse a previous native key independently of changes in the active writer.
    ///
    /// # Errors
    ///
    /// Fails for unauthorised scopes or unknown durable state.
    pub fn native_name(
        &mut self,
        grant: &IdentityGrant,
        key: &PlacementKey,
        now: u64,
    ) -> Result<Option<NativeName>, HistoryError> {
        let (_, image) = self.read_image()?;
        authorise(&image, grant, now)?;
        image.identities.identity(grant, &key.identity)?;
        if !grant.allowed_authorities.contains(&key.authority) {
            return Err(HistoryError::Ineligible);
        }
        let key = fingerprint("estate.native-placement", key)?;
        Ok(image.identities.names.get(&key).cloned())
    }

    /// Select only unverified mirrors for one canonical identity. A mirror
    /// failure does not alter its identity, placement or other mirrors.
    ///
    /// # Errors
    ///
    /// Fails for unauthorised scopes or unknown durable state.
    pub fn pending_mirrors(
        &mut self,
        grant: &IdentityGrant,
        identity: &CanonicalId,
        now: u64,
    ) -> Result<Vec<(Digest, Mirror)>, HistoryError> {
        let (_, image) = self.read_image()?;
        authorise(&image, grant, now)?;
        image.identities.identity(grant, identity)?;
        Ok(image
            .identities
            .mirrors
            .into_iter()
            .filter_map(|(key, entry)| {
                (entry.observation.is_none()
                    && entry.spec.identity == *identity
                    && grant.allowed_authorities.contains(&entry.spec.target))
                .then_some((key, entry.spec))
            })
            .collect())
    }

    /// Look up a live, exactly scoped alias.
    ///
    /// # Errors
    ///
    /// Fails on unknown durable state or an unauthorised source.
    pub fn resolve_alias(
        &mut self,
        grant: &IdentityGrant,
        alias: &AliasKey,
        now: u64,
    ) -> Result<Option<CanonicalId>, HistoryError> {
        let (_, image) = self.read_image()?;
        authorise(&image, grant, now)?;
        if !grant.allowed_authorities.contains(&alias.authority) {
            return Err(HistoryError::Ineligible);
        }
        let key = fingerprint("estate.alias", alias)?;
        let Some(binding) = image
            .identities
            .aliases
            .get(&key)
            .filter(|alias| now < alias.valid_until)
        else {
            return Ok(None);
        };
        Ok(image
            .identities
            .find(&binding.identity)?
            .filter(|record| record.scope == grant.scope && permit_id(grant, &record.identity))
            .map(|record| record.identity.clone()))
    }
}

impl IdentityRecords {
    fn bind(
        &mut self,
        grant: &IdentityGrant,
        binding: &IdentityBinding,
    ) -> Result<Digest, HistoryError> {
        if binding.scope != grant.scope
            || !permit_id(grant, &binding.identity)
            || binding.generation == 0
        {
            return Err(HistoryError::Ineligible);
        }
        match &binding.subject {
            Subject::Root {
                kind,
                stable_key,
                incarnation,
            } => check_subject(kind, stable_key, incarnation)?,
            Subject::Child {
                parent,
                kind,
                stable_key,
                incarnation,
            } => {
                if parent == &binding.identity {
                    return Err(HistoryError::Conflict);
                }
                check_subject(kind, stable_key, incarnation)?;
                self.identity(grant, parent)?;
            }
        }
        let subject = subject_key(&binding.scope, &binding.subject)?;
        let value = fingerprint("estate.canonical-id", &binding.identity)?;
        if self
            .by_value
            .get(&value)
            .is_some_and(|existing| existing != &subject)
            || self
                .by_subject
                .get(&subject)
                .is_some_and(|previous| previous != binding)
        {
            return Err(HistoryError::Conflict);
        }
        self.by_subject.insert(subject, binding.clone());
        self.by_value.insert(value, subject);
        Ok(subject)
    }

    fn link(
        &mut self,
        grant: &IdentityGrant,
        alias: &Alias,
        now: u64,
    ) -> Result<Digest, HistoryError> {
        self.identity(grant, &alias.identity)?;
        let key = &alias.key;
        if now >= alias.valid_until
            || !grant.allowed_authorities.contains(&key.authority)
            || [
                &key.native_id,
                &key.source_incarnation,
                &key.native_scope,
                &key.kind,
                &key.object_incarnation,
            ]
            .into_iter()
            .any(String::is_empty)
        {
            return Err(HistoryError::Ineligible);
        }
        let key = fingerprint("estate.alias", key)?;
        if self
            .aliases
            .get(&key)
            .is_some_and(|previous| previous.identity != alias.identity)
        {
            return Err(HistoryError::Conflict);
        }
        self.aliases.insert(key, alias.clone());
        Ok(key)
    }

    fn name(&mut self, grant: &IdentityGrant, name: &NativeName) -> Result<Digest, HistoryError> {
        self.identity(grant, &name.placement.identity)?;
        let folder = grant
            .permitted_folder
            .as_deref()
            .ok_or(HistoryError::Ineligible)?;
        if !grant
            .allowed_authorities
            .contains(&name.placement.authority)
            || name.placement.authority != name.object.authority
            || name.placement.slot.is_empty()
            || name
                .placement
                .member_incarnation
                .as_deref()
                .is_some_and(str::is_empty)
            || !name.object.is_qualified()
            || name.object.name().len() > 255
            || !in_folder(name.object.name(), folder)
            || name.rule.is_empty()
            || name.revision.is_empty()
        {
            return Err(HistoryError::Ineligible);
        }
        let placement = fingerprint("estate.native-placement", &name.placement)?;
        let collision_scope = fingerprint(
            "estate.native-case-scope",
            &(&name.object.authority, name.object.kind().as_str()),
        )?;
        if self
            .case_policies
            .get(&collision_scope)
            .is_some_and(|existing| existing != &grant.case)
        {
            return Err(HistoryError::Conflict);
        }
        let mut object = name.object.clone();
        if grant.case == CaseRule::AsciiFold {
            fold_names(&mut object.object);
        }
        let key = fingerprint("estate.native-path", &object)?;
        if self
            .names
            .get(&placement)
            .is_some_and(|previous| previous.object != name.object)
            || self
                .names_by_path
                .get(&key)
                .is_some_and(|previous| *previous != placement)
        {
            return Err(HistoryError::Conflict);
        }
        self.names.entry(placement).or_insert_with(|| name.clone());
        self.names_by_path.insert(key, placement);
        self.case_policies.insert(collision_scope, grant.case);
        Ok(placement)
    }

    fn mirror(&mut self, grant: &IdentityGrant, spec: &Mirror) -> Result<Digest, HistoryError> {
        self.identity(grant, &spec.identity)?;
        if !grant.allowed_authorities.contains(&spec.target)
            || spec.field.is_empty()
            || spec.source_revision.is_empty()
        {
            return Err(HistoryError::Ineligible);
        }
        let key = fingerprint(
            "estate.identity-mirror",
            &(&spec.identity, &spec.target, &spec.field),
        )?;
        if self
            .mirrors
            .get(&key)
            .is_some_and(|previous| &previous.spec != spec)
        {
            return Err(HistoryError::Conflict);
        }
        self.mirrors.entry(key).or_insert_with(|| MirrorState {
            spec: spec.clone(),
            observation: None,
        });
        Ok(key)
    }

    fn find(&self, identity: &CanonicalId) -> Result<Option<&IdentityBinding>, HistoryError> {
        let value = fingerprint("estate.canonical-id", identity)?;
        Ok(self
            .by_value
            .get(&value)
            .and_then(|subject| self.by_subject.get(subject)))
    }

    fn identity(
        &self,
        grant: &IdentityGrant,
        identity: &CanonicalId,
    ) -> Result<&IdentityBinding, HistoryError> {
        self.find(identity)?
            .filter(|binding| binding.scope == grant.scope && permit_id(grant, identity))
            .ok_or(HistoryError::Ineligible)
    }
}

fn authorise(image: &Image, grant: &IdentityGrant, now: u64) -> Result<(), HistoryError> {
    let run = image.current(&grant.run)?;
    if now >= grant.expires
        || run.deployment != grant.deployment
        || grant.scope.tenant.is_empty()
        || grant.scope.domain.is_empty()
        || grant.issuer.is_empty()
        || grant.namespace.is_empty()
    {
        return Err(HistoryError::Ineligible);
    }
    Ok(())
}

fn permit_id(grant: &IdentityGrant, id: &CanonicalId) -> bool {
    id.issuer == grant.issuer && id.namespace == grant.namespace && !id.value.is_empty()
}

fn subject_key(scope: &IdentityScope, subject: &Subject) -> Result<Digest, HistoryError> {
    fingerprint("estate.identity-subject", &(scope, subject))
}

fn check_subject(kind: &str, stable_key: &str, incarnation: &str) -> Result<(), HistoryError> {
    if kind.is_empty() || stable_key.is_empty() || incarnation.is_empty() {
        return Err(HistoryError::Ineligible);
    }
    Ok(())
}

fn in_folder(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|suffix| suffix.starts_with('/') && suffix.len() > 1)
}

fn fold_names(object: &mut ObjectRef) {
    if let Some(name) = &mut object.name {
        name.make_ascii_lowercase();
    }
    if let Some(parent) = &mut object.parent {
        fold_names(parent);
    }
}
