// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Device baseline intent for installed iControl LX and iApps LX packages.

use std::{collections::BTreeMap, fmt};

use bigip_call::{Class, Problem};
use bigip_object::{ObjectRef, Observation, Value};
use serde::{Deserialize, Serialize};

use crate::{Change, Edit, FieldPath, Operation, Plan, Requirement, blocker};

/// The internal device-wide inventory key.
pub const KIND: &str = "sys/extension-packages";
/// The installed package inventory on the key.
pub const STATE: &str = "state";

/// The folder on the device where uploads arrive.
pub const DOWNLOADS: &str = "/var/config/rest/downloads";

/// The private folder that holds the reviewed bytes of a staged RPM. Its name
/// has the digest, so a second attempt with the same bytes uses the same copy.
#[must_use]
pub fn custody_folder(digest: &str) -> String {
    format!("{DOWNLOADS}/bigip-control-{}", digest.to_ascii_lowercase())
}

/// The workload collection states relevant to replacing an installed RPM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workloads {
    /// Complete collection with templates only, or an empty collection.
    Empty,
    /// At least one instance or unrecognized block state is present.
    Present,
    /// The scope or completeness of the collection could not be established.
    Unknown,
}

impl Workloads {
    fn observed(observation: &Observation) -> Self {
        let state = observation.field(STATE);
        match state.value() {
            Some(Value::Text(value)) if &**value == Self::Empty.as_str() => Self::Empty,
            Some(Value::Text(value)) if &**value == Self::Present.as_str() => Self::Present,
            _ => Self::Unknown,
        }
    }

    /// The projected evidence without any block names or parameters.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Present => "present",
            Self::Unknown => "unknown",
        }
    }

    /// Rejects package replacement while workload dependencies cannot be excluded.
    ///
    /// # Errors
    /// An instance may use the RPM, or the workload collection is incomplete.
    pub fn check(self) -> Result<(), Problem> {
        match self {
            Self::Empty => Ok(()),
            Self::Present => Err(Problem::new(
                Class::Conflict,
                "bigip.ownership.other",
                "iApps LX workload blocks exist and their dependency on this installed RPM cannot be ruled out",
            )),
            Self::Unknown => Err(Problem::new(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                "the complete iApps LX block catalogue is required before replacing or removing an installed RPM",
            )),
        }
    }
}

/// An exact RPM identity, such as `app-1.2.3-1.noarch`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PackageId(String);

impl PackageId {
    /// Parses the unqualified RPM identity reported by the device.
    ///
    /// # Errors
    /// An invalid or ambiguous RPM identity.
    pub fn parse(value: &str) -> Result<Self, Problem> {
        let component = |word: &str| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._+~".contains(&byte))
        };
        if let Some((name, version, release, architecture)) = rpm_parts(value)
            && component(architecture)
            && component(release)
            && component(version)
            && name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name
                .split('-')
                .all(|part| part.is_empty() || component(part))
            && !name.ends_with('-')
            && !architecture.eq_ignore_ascii_case("rpm")
            && value.len() <= 240
        {
            return Ok(Self(value.into()));
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.key.invalid",
            "expected an exact RPM package name without a path or .rpm suffix",
        ))
    }

    /// The name to pass to the package manager.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl TryFrom<String> for PackageId {
    type Error = Problem;

    fn try_from(value: String) -> Result<Self, Problem> {
        Self::parse(&value)
    }
}

impl From<PackageId> for String {
    fn from(package: PackageId) -> Self {
        package.0
    }
}

fn rpm_parts(value: &str) -> Option<(&str, &str, &str, &str)> {
    let (nvr, architecture) = value.rsplit_once('.')?;
    let (nv, release) = nvr.rsplit_once('-')?;
    let (name, version) = nv.rsplit_once('-')?;
    Some((name, version, release, architecture))
}

/// The two exact identities of a reviewed extension replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upgrade {
    previous: PackageId,
    replacement: PackageId,
}

impl Upgrade {
    /// The installed identity to replace.
    #[must_use]
    pub const fn previous(&self) -> &PackageId {
        &self.previous
    }

    /// The staged replacement identity.
    #[must_use]
    pub const fn replacement(&self) -> &PackageId {
        &self.replacement
    }
}

/// A package and version reported by a successful inventory task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    /// The RPM name.
    pub name: String,
    /// The RPM version.
    pub version: String,
    /// The RPM release.
    pub release: String,
    /// The target architecture.
    pub arch: String,
    /// The exact installation identity.
    pub package_name: PackageId,
    /// The package tags the device reported.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// The requested lifecycle change of a package on one device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Installs the staged RPM named by this exact identity.
    Install(PackageId),
    /// Removes this exact installed RPM.
    Uninstall(PackageId),
    /// Replaces a known installed identity with a staged RPM.
    Upgrade(Upgrade),
}

impl Action {
    /// The exact identity affected.
    #[must_use]
    pub fn package(&self) -> &PackageId {
        match self {
            Self::Install(id) | Self::Uninstall(id) => id,
            Self::Upgrade(upgrade) => upgrade.replacement(),
        }
    }

    /// The semantic operation of the capability record.
    #[must_use]
    pub const fn operation(&self) -> &'static str {
        match self {
            Self::Install(_) => "install",
            Self::Uninstall(_) => "uninstall",
            Self::Upgrade(_) => "upgrade",
        }
    }

    /// Whether the package task can displace an installed version.
    #[must_use]
    pub const fn displaces_installed(&self) -> bool {
        matches!(self, Self::Upgrade(_) | Self::Uninstall(_))
    }

    /// Parses a package operation and its exact RPM identity.
    ///
    /// # Errors
    /// An unsupported operation or an invalid RPM identity.
    pub fn for_package(operation: &str, package: &str) -> Result<Self, Problem> {
        let package = PackageId::parse(package)?;
        match operation {
            "install" => Ok(Self::Install(package)),
            "uninstall" => Ok(Self::Uninstall(package)),
            _ => Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "the extension package action must be install or uninstall",
            )),
        }
    }

    /// Reviews a replacement of one exact installed RPM with another.
    ///
    /// # Errors
    /// The names or architectures differ, an identity is invalid, or the
    /// two identities are equal.
    pub fn upgrade(previous: &str, replacement: &str) -> Result<Self, Problem> {
        let previous = PackageId::parse(previous)?;
        let replacement = PackageId::parse(replacement)?;
        let family = |id| rpm_parts(id).map(|(name, _, _, arch)| (name, arch));
        if previous == replacement || family(previous.as_str()) != family(replacement.as_str()) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "an extension upgrade needs different identities with the same RPM name and architecture",
            ));
        }
        Ok(Self::Upgrade(Upgrade {
            previous,
            replacement,
        }))
    }

    fn value(&self) -> Value {
        match self {
            Self::Upgrade(upgrade) => Value::List(vec![
                Value::from(upgrade.previous.as_str()),
                Value::from(upgrade.replacement.as_str()),
            ]),
            _ => Value::from(self.package().as_str()),
        }
    }

    fn parse<'a>(field: &str, package: &'a Value) -> Option<(Self, Option<&'a str>)> {
        match (field, package) {
            ("upgrade", Value::List(values)) => match values.as_slice() {
                [Value::Text(previous), Value::Text(replacement)] => {
                    Some((Self::upgrade(previous, replacement).ok()?, None))
                }
                [
                    Value::Text(previous),
                    Value::Text(replacement),
                    Value::Text(digest),
                ] if valid_digest(digest) => {
                    Some((Self::upgrade(previous, replacement).ok()?, Some(digest)))
                }
                _ => None,
            },
            ("install", Value::List(values)) => {
                let [Value::Text(package), Value::Text(digest)] = values.as_slice() else {
                    return None;
                };
                valid_digest(digest)
                    .then_some((Self::for_package(field, package).ok()?, Some(digest)))
            }
            (_, Value::Text(package)) => Some((Self::for_package(field, package).ok()?, None)),
            _ => None,
        }
    }

    /// Whether the reported inventory already has the requested state.
    #[must_use]
    pub fn satisfied(&self, inventory: &[Package]) -> bool {
        let present = inventory
            .iter()
            .any(|package| &package.package_name == self.package());
        match self {
            Self::Install(_) | Self::Upgrade(_) => {
                present
                    && self
                        .family_inventory(inventory)
                        .all(|package| &package.package_name == self.package())
            }
            Self::Uninstall(_) => !present,
        }
    }

    /// Establishes whether the current inventory admits the requested operation.
    ///
    /// # Errors
    /// A different RPM occupies the name, or the reviewed predecessor of an
    /// upgrade is gone.
    pub fn needs_change(&self, inventory: &[Package]) -> Result<bool, Problem> {
        if self.satisfied(inventory) {
            return Ok(false);
        }
        match self {
            Self::Install(_) if self.family_inventory(inventory).next().is_some() => {
                Err(Problem::new(
                    Class::Conflict,
                    "bigip.preview.changed",
                    "a different extension RPM is installed under this name; review an explicit upgrade",
                ))
            }
            Self::Upgrade(upgrade) => {
                let mut family = self.family_inventory(inventory);
                match (family.next(), family.next()) {
                    (Some(package), None) if &package.package_name == upgrade.previous() => {
                        Ok(true)
                    }
                    _ => Err(Problem::new(
                        Class::Conflict,
                        "bigip.preview.changed",
                        format!(
                            "extension upgrade requires {} as the sole installed RPM under this name",
                            upgrade.previous()
                        ),
                    )),
                }
            }
            _ => Ok(true),
        }
    }

    fn family_inventory<'a>(
        &'a self,
        inventory: &'a [Package],
    ) -> impl Iterator<Item = &'a Package> {
        let name = rpm_parts(self.package().as_str()).map(|(name, _, _, _)| name);
        inventory
            .iter()
            .filter(move |package| Some(package.name.as_str()) == name)
    }
}

/// The package inventory on a device.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(KIND, "/extension-packages")
}

/// Aggregate workload evidence used by package upgrade and removal.
#[must_use]
pub fn workloads_key() -> ObjectRef {
    ObjectRef::new(KIND, "/extension-workloads")
}

/// Additional workload evidence needed by an extension package draft.
#[must_use]
pub fn workload_read(edits: &[Edit]) -> Option<ObjectRef> {
    let [
        Edit::Set {
            key: target,
            path: FieldPath(path),
            value,
        },
    ] = edits
    else {
        return None;
    };
    let [field] = path.as_slice() else {
        return None;
    };
    if *target != key() {
        return None;
    }
    Action::parse(field, value)?
        .0
        .displaces_installed()
        .then(workloads_key)
}

/// A semantic package edit for the device transaction.
#[must_use]
pub fn edit(action: &Action) -> Edit {
    Edit::Set {
        key: key(),
        path: FieldPath::new([action.operation()]),
        value: action.value(),
    }
}

/// A package edit that binds the bytes of a staged RPM to the preview.
///
/// # Errors
/// The action is removal, or the digest is not a SHA-256 hex string.
pub fn edit_with_digest(action: &Action, digest: &str) -> Result<Edit, Problem> {
    if !valid_digest(digest) || matches!(action, Action::Uninstall(_)) {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.file.digest-form",
            "only install and upgrade take a staged RPM SHA-256 digest",
        ));
    }
    let mut values = match action.value() {
        Value::List(values) => values,
        identity => vec![identity],
    };
    values.push(Value::from(digest.to_ascii_lowercase().as_str()));
    Ok(Edit::Set {
        key: key(),
        path: FieldPath::new([action.operation()]),
        value: Value::List(values),
    })
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The package change and expected staged digest represented by a planned operation.
#[must_use]
pub fn of_operation(operation: &Operation) -> Option<(Action, Option<&str>)> {
    let Change::Set(value) = &operation.change else {
        return None;
    };
    if operation.target != key() {
        return None;
    }
    Action::parse(operation.field.as_deref()?, value)
}

/// Parses the inventory that a device source stored in the baseline.
#[must_use]
pub fn inventory(object: &Observation) -> Option<Vec<Package>> {
    let state = object.field(STATE);
    let Some(Value::Text(text)) = state.value() else {
        return None;
    };
    serde_json::from_str(text).ok()
}

fn effect(action: &Action, digest: Option<&str>) -> String {
    let effect = match action {
        Action::Upgrade(upgrade) => format!(
            "replacing {} with {} can interrupt extension services and change running workloads; an inverse is unverified",
            upgrade.previous(),
            upgrade.replacement()
        ),
        _ => format!(
            "{} of {} can interrupt extension services and change running workloads; an inverse is unverified",
            action.operation(),
            action.package()
        ),
    };
    match digest {
        Some(digest) => format!(
            "{effect}; a private copy of the RPM stays in {}",
            custody_folder(digest)
        ),
        None => effect,
    }
}

pub(crate) fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    let target = key();
    let blocked = |class, code, message| Plan {
        blockers: vec![blocker(class, code, message, &target)],
        ..Plan::default()
    };
    let [
        Edit::Set {
            key,
            path: FieldPath(path),
            value,
        },
    ] = edits
    else {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "a device package transaction changes one package by itself".into(),
        );
    };
    let [field] = path.as_slice() else {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "invalid package operation".into(),
        );
    };
    if *key != target {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "invalid package inventory key".into(),
        );
    }
    let Some((action, digest)) = Action::parse(field, value) else {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "invalid package operation or exact RPM identity".into(),
        );
    };
    let Some(baseline) = baselines.get(&target) else {
        return Plan {
            requirements: vec![Requirement::Read(target)],
            ..Plan::default()
        };
    };
    let Some(installed) = inventory(baseline) else {
        return blocked(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            "the device has no confirmed extension inventory".into(),
        );
    };
    match action.needs_change(&installed) {
        Ok(false) => return Plan::default(),
        Ok(true) => {}
        Err(problem) => return blocked(problem.class, "bigip.preview.changed", problem.message),
    }
    if action.displaces_installed() {
        let workloads_key = workloads_key();
        let Some(observation) = baselines.get(&workloads_key) else {
            return Plan {
                requirements: vec![Requirement::Read(workloads_key)],
                ..Plan::default()
            };
        };
        if let Err(problem) = Workloads::observed(observation).check() {
            return blocked(problem.class, &problem.code, problem.message);
        }
    }
    Plan {
        operations: vec![Operation {
            target: target.clone(),
            field: Some(field.clone()),
            change: Change::Set(value.clone()),
            inverse: Change::Irreversible,
        }],
        irreversible: vec![blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            effect(&action, digest),
            &target,
        )],
        ..Plan::default()
    }
}
