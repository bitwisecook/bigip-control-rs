// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Device baseline intent for software installation into an inactive volume.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{ObjectRef, Observation, Value};
use serde::{Deserialize, Serialize};

use crate::{Change, Edit, FieldPath, Operation, Plan, Requirement, blocker};

/// The journal key that joins the image and boot-volume inventory.
pub const KIND: &str = "sys/software-install";
/// The observed inventory on the key.
pub const STATE: &str = "state";
/// The one-send installation route.
pub const ROUTE: &str = "route:tmsh-software-install:1";
const INSTALL: &str = "install";

/// The release identity that the staged image and installed volume report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Software product.
    pub product: String,
    /// Software version.
    pub version: String,
    /// Exact build.
    pub build: String,
}

/// One staged image in the device image inventory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    /// The ISO file name.
    pub name: String,
    /// The reported release.
    pub release: Option<Release>,
    /// The result of the device's image verification.
    pub verified: Option<bool>,
}

/// A software location and the state of its most recent installation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    /// The boot-volume name.
    pub name: String,
    /// Whether this is the running volume.
    pub active: Option<bool>,
    /// The release that the volume reports.
    pub release: Option<Release>,
    /// Whether all three release fields explicitly indicate an empty volume.
    pub empty: bool,
    /// The native installation status.
    pub status: Option<String>,
}

/// Software evidence from the tmsh carrier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    /// Images in the device's staging directory.
    pub images: Vec<Image>,
    /// Boot volumes.
    pub volumes: Vec<Volume>,
}

/// The reviewed staged bytes and their target volume.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    image: String,
    sha256: String,
    volume: String,
}

/// The inventory evidence for one software installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewed<'a> {
    /// The image's expected release on readback.
    pub release: &'a Release,
    /// The volume the installation must leave active.
    pub running: &'a Volume,
    /// The inactive target that can be overwritten, or the volume to make.
    pub target: Cow<'a, Volume>,
}

impl Volume {
    /// A volume that the inventory does not have. The install makes it.
    fn absent(name: &str) -> Self {
        Self {
            name: name.into(),
            active: Some(false),
            release: None,
            empty: true,
            status: None,
        }
    }

    /// Whether the device has the volume. Each volume of a reviewed inventory
    /// has a status.
    #[must_use]
    pub const fn exists(&self) -> bool {
        self.status.is_some()
    }

    fn disk(&self) -> Option<&str> {
        self.name.split_once('.').map(|(disk, _)| disk)
    }
}

/// The synthetic device baseline key.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(KIND, "/device")
}

fn invalid() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "software installation needs a staged ISO name, SHA-256 digest and boot volume",
    )
}

fn missing(message: &str) -> Problem {
    Problem::new(Class::Stale, "bigip.preview.incomplete-baseline", message)
}

pub(super) fn volume_name(name: &str) -> bool {
    let Some((disk, volume)) = name.split_once('.') else {
        return false;
    };
    let Some(disk) = disk.strip_prefix("HD").or_else(|| disk.strip_prefix("MD")) else {
        return false;
    };
    [disk, volume]
        .iter()
        .all(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit()))
}

impl Install {
    /// Makes an install request for exact staged bytes.
    ///
    /// # Errors
    /// An invalid ISO name, SHA-256 digest or boot-volume name.
    pub fn new(image: &str, sha256: &str, volume: &str) -> Result<Self, Problem> {
        if !std::path::Path::new(image)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("iso"))
            || image.len() > 240
            || !image.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !image
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || sha256.len() != 64
            || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            || !volume_name(volume)
        {
            return Err(invalid());
        }
        Ok(Self {
            image: image.into(),
            sha256: sha256.to_ascii_lowercase(),
            volume: volume.into(),
        })
    }

    /// The staged image's name.
    #[must_use]
    pub fn image(&self) -> &str {
        &self.image
    }

    /// The reviewed digest of the staged image.
    #[must_use]
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The reviewed target.
    #[must_use]
    pub fn volume(&self) -> &str {
        &self.volume
    }

    /// The device-wide edit.
    #[must_use]
    pub fn edit(&self) -> Edit {
        Edit::Set {
            key: key(),
            path: FieldPath::new([INSTALL]),
            value: Value::Text(serde_json::json!(self).to_string().into()),
        }
    }

    fn from_value(value: &Value) -> Result<Self, Problem> {
        let Value::Text(text) = value else {
            return Err(invalid());
        };
        let input: Self = serde_json::from_str(text).map_err(|_| invalid())?;
        Self::new(&input.image, &input.sha256, &input.volume)
    }

    /// Validates and extracts the unit's sole operation.
    ///
    /// # Errors
    /// The unit carries something other than the reviewed installation.
    pub fn from_operations(operations: &[Operation]) -> Result<Self, Problem> {
        let [operation] = operations else {
            return Err(invalid());
        };
        let Change::Set(value) = &operation.change else {
            return Err(invalid());
        };
        if operation.target != key()
            || operation.field.as_deref() != Some(INSTALL)
            || operation.inverse != Change::Irreversible
        {
            return Err(invalid());
        }
        Self::from_value(value)
    }

    /// Verifies the verified image, the active volume and an idle inactive
    /// target, or a new target on a known disk.
    ///
    /// # Errors
    /// Missing evidence, an active or busy target, or an already matching release.
    pub fn review<'a>(&self, inventory: &'a Inventory) -> Result<Reviewed<'a>, Problem> {
        let mut names = BTreeSet::new();
        if inventory.volumes.iter().any(|volume| {
            !names.insert(&volume.name)
                || !volume_name(&volume.name)
                || volume.active.is_none()
                || volume.status.as_deref() != Some("complete")
        }) {
            return Err(missing(
                "the boot volume inventory must be complete and idle",
            ));
        }
        let mut active = inventory
            .volumes
            .iter()
            .filter(|volume| volume.active == Some(true));
        let running = active
            .next()
            .filter(|_| active.next().is_none())
            .ok_or_else(|| {
                missing("the inventory must identify exactly one running boot volume")
            })?;
        if running.empty || running.release.is_none() {
            return Err(missing("the running boot volume must report its release"));
        }
        let target = inventory
            .volumes
            .iter()
            .find(|volume| volume.name == self.volume)
            .map_or_else(|| Cow::Owned(Volume::absent(&self.volume)), Cow::Borrowed);
        if !target.exists()
            && !inventory
                .volumes
                .iter()
                .any(|volume| volume.disk() == target.disk())
        {
            return Err(missing(
                "a new boot volume must be on a disk that has a boot volume",
            ));
        }
        if target.active != Some(false) {
            return Err(missing(
                "the target boot volume must be explicitly inactive",
            ));
        }
        if target.empty == target.release.is_some() {
            return Err(missing(
                "the target must report its release or explicitly be empty",
            ));
        }
        let mut images = inventory
            .images
            .iter()
            .filter(|image| image.name == self.image);
        let release = images
            .next()
            .filter(|image| images.next().is_none() && image.verified == Some(true))
            .and_then(|image| image.release.as_ref())
            .ok_or_else(|| missing("the staged image must report one verified release"))?;
        if target.release.as_ref() == Some(release) {
            return Err(missing(
                "the target already reports this release; the image of origin cannot be proved",
            ));
        }
        Ok(Reviewed {
            release,
            running,
            target,
        })
    }
}

/// Reads the serialized software inventory from a checked view.
#[must_use]
pub fn observed(observation: &Observation) -> Option<Inventory> {
    if observation.key != key() {
        return None;
    }
    let field = observation.field(STATE);
    let Some(Value::Text(text)) = field.value() else {
        return None;
    };
    serde_json::from_str(text).ok()
}

pub(crate) fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    let prepare = || {
        let [
            Edit::Set {
                key: target,
                path,
                value,
            },
        ] = edits
        else {
            return Err(invalid());
        };
        if *target != key() || !matches!(path.0.as_slice(), [name] if name.as_ref() == INSTALL) {
            return Err(invalid());
        }
        let install = Install::from_value(value)?;
        let Some(baseline) = baselines.get(target) else {
            return Ok(Plan {
                requirements: vec![Requirement::Read(target.clone())],
                ..Plan::default()
            });
        };
        let inventory = observed(baseline)
            .ok_or_else(|| missing("software installation needs a fresh tmsh inventory"))?;
        let effect = if install.review(&inventory)?.target.exists() {
            "overwrites software on"
        } else {
            "makes the boot volume"
        };
        Ok(Plan {
            operations: vec![Operation {
                target: target.clone(),
                field: Some(INSTALL.into()),
                change: Change::Set(value.clone()),
                inverse: Change::Irreversible,
            }],
            irreversible: vec![blocker(
                Class::Invalid,
                "bigip.preview.irreversible",
                format!(
                    "installing {} {effect} {} and can change saved configuration. Booting is a separate operation",
                    install.image(),
                    install.volume()
                ),
                target,
            )],
            ..Plan::default()
        })
    };
    prepare().unwrap_or_else(|problem| Plan {
        blockers: vec![problem],
        ..Plan::default()
    })
}
