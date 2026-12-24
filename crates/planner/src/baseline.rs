// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Semantic edits of the device baseline.

use std::collections::BTreeMap;

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Origin, Presence, Value};

use crate::{Change, Edit, FieldPath, Operation, Plan, Planner, blocker};

pub mod counters;
pub mod device_groups;
pub mod extensions;
pub mod failover;
pub mod file_objects;
pub mod first_contact;
pub mod license;
pub mod network;
pub mod network_objects;
pub mod onboarding;
pub mod software;
pub mod software_boot;
pub mod step;
pub mod traffic_groups;
pub mod trust;

/// The kind that carries a module's resource provisioning.
pub const PROVISION: &str = "sys/provision";

/// A resource allocation level that does not require custom ratios.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProvisionLevel {
    /// The device allocates no resources to the module.
    None,
    /// The module receives only its minimum allocation.
    Minimum,
    /// The device can allocate additional resources after its minimum.
    Nominal,
    /// The device dedicates resources to the module.
    Dedicated,
}

impl ProvisionLevel {
    /// The word used by the device.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimum => "minimum",
            Self::Nominal => "nominal",
            Self::Dedicated => "dedicated",
        }
    }

    /// Parses the provisioning level used by the device.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "none" => Some(Self::None),
            "minimum" => Some(Self::Minimum),
            "nominal" => Some(Self::Nominal),
            "dedicated" => Some(Self::Dedicated),
            _ => None,
        }
    }
}

fn provisioning_level(value: &Value) -> Option<ProvisionLevel> {
    let Value::Text(word) = value else {
        return None;
    };
    ProvisionLevel::parse(word)
}

fn module_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A change to the provisioning level of an existing module.
///
/// # Errors
/// `invalid` when the module is not a bare device module name.
pub fn provision(module: &str, level: ProvisionLevel) -> Result<Edit, Problem> {
    if !module_name(module) {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.key.invalid",
            "provisioning needs a bare device module name",
        ));
    }
    Ok(Edit::Set {
        key: ObjectRef::new(PROVISION, module),
        path: FieldPath::new(["level"]),
        value: Value::from(level.as_str()),
    })
}

/// The module that a provisioning key names. A module is in no partition, so
/// its name is bare, such as `ltm`. The old form `/ltm` names the same module,
/// because a stored run can hold it.
#[must_use]
pub fn module(key: &ObjectRef) -> Option<&str> {
    if !key.kind.is(&bigip_object::Kind::new(PROVISION)) || key.parent.is_some() {
        return None;
    }
    let name = key.name.as_deref()?;
    Some(name.strip_prefix('/').unwrap_or(name)).filter(|name| module_name(name))
}

/// The partition of the state of a whole device. The device uses this name for
/// a role in every partition.
pub const WHOLE_DEVICE: &str = "all-partitions";

/// The partition that a key of a device step is in. Its name is not a path of
/// the device: a network object or a file has its type first, such as
/// `/self/Common/web`, a reset of counters has the kind of its object first,
/// and a setting of the device has one word, such as
/// `/ntp`. A setting is in no partition, so it needs a role for the whole
/// device. The value is `None` for a key of another kind.
#[must_use]
pub fn partition(key: &ObjectRef) -> Option<&str> {
    let kind = key.kind.path();
    if kind == network_objects::KIND || kind == file_objects::KIND {
        let name = key.name.as_deref()?.strip_prefix('/')?;
        return name.split('/').nth(1);
    }
    if kind == counters::KIND {
        let name = key.name.as_deref()?.strip_prefix('/')?;
        return name.split('/').nth(2);
    }
    let device = step::is_step(&key.kind)
        || [
            PROVISION,
            extensions::KIND,
            first_contact::KIND,
            network::KIND,
            onboarding::KIND,
            software::KIND,
            software_boot::KIND,
            crate::iapps_lx::KIND,
        ]
        .contains(&kind.as_str());
    device.then_some(WHOLE_DEVICE)
}

fn check_provisioning(edit: &Edit) -> bool {
    matches!(edit, Edit::Set { key, path, value }
        if module(key).is_some()
            && matches!(path.0.as_slice(), [field] if field.as_ref() == "level")
            && provisioning_level(value).is_some())
}

/// The module and level of a provisioning operation that a codec may encode.
#[must_use]
pub fn provisioning(operation: &Operation) -> Option<(&str, ProvisionLevel)> {
    let Change::Set(value) = &operation.change else {
        return None;
    };
    if operation.field.as_deref() != Some("level") {
        return None;
    }
    Some((module(&operation.target)?, provisioning_level(value)?))
}

pub(crate) fn plan_provisioning(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    edit: &Edit,
) -> Plan {
    let key = edit.key();
    let blocked = |class, code, message| Plan {
        blockers: vec![blocker(class, code, message, key)],
        ..Plan::default()
    };
    if edits.len() != 1 || !check_provisioning(edit) {
        return blocked(
            Class::Invalid,
            "bigip.preview.path",
            "a provisioning transaction changes the level of one module by itself".into(),
        );
    }
    if baselines.get(key).is_some_and(|observation| {
        observation.presence == Presence::Present
            && !matches!(
                observation.field("level"),
                FieldState::Known {
                    origin: Origin::Explicit,
                    ..
                }
            )
    }) {
        return blocked(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            format!("{key} did not report its provisioning level"),
        );
    }
    let mut planner = Planner {
        baselines,
        schema: None,
        plan: Plan::default(),
    };
    planner.edit(edit);
    for operation in &mut planner.plan.operations {
        operation.inverse = Change::Irreversible;
        planner.plan.irreversible.push(blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            format!("{key} changes device resource allocation and can save configuration, restart services or interrupt contact; restoring the level does not undo those effects"),
            key,
        ));
    }
    planner.plan
}
