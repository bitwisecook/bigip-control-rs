// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Checked boot-volume transitions for standalone devices.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Origin, Presence, Value};
use serde::{Deserialize, Serialize};

use super::software::{Release, Volume, volume_name};
use crate::{Change, Edit, FieldPath, Operation, Plan, Requirement, blocker};

/// The device-wide boot transition key kind.
pub const KIND: &str = "sys/software-boot";
/// The observed state on the boot transition key.
pub const STATE: &str = "state";
/// The route for a single native reboot.
pub const ROUTE: &str = "route:tmsh-software-boot:1";

/// A reviewed installed release on a specific volume.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// An exact native volume name.
    pub volume: String,
    /// The reviewed product, version and build.
    pub release: Release,
}

/// The user's intent for a volume switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Boot a reviewed installed volume.
    Boot,
    /// Explicitly return to a reviewed earlier volume.
    Rollback,
}

impl Action {
    /// The operation name used by the planner.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Boot => "boot",
            Self::Rollback => "rollback",
        }
    }
}

/// A checked switch between two exact installed locations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    action: Action,
    source: Location,
    target: Location,
}

/// Evidence obtained together from the same verified appliance and boot instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// The base MAC address of the appliance, which a boot does not change.
    pub appliance: String,
    /// The operating system's per-boot UUID.
    pub boot_id: String,
    /// Positive evidence that the appliance is single-slot and outside HA.
    pub standalone: bool,
    /// Positive evidence that no inactive volume is marked for activation.
    pub idle: bool,
    /// Positive evidence from device baseline readiness checks.
    pub ready: bool,
    /// The native default boot location.
    pub default_volume: String,
    /// Volumes the native status explicitly permits under the running licence.
    pub allowed_volumes: BTreeSet<String>,
    /// The complete native software volume inventory.
    pub volumes: Vec<Volume>,
}

/// The synthetic key for the device-wide transition.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(KIND, "/device")
}

fn invalid() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "a software boot or rollback needs distinct volumes and both exact installed releases",
    )
}

fn incomplete(message: &str) -> Problem {
    Problem::new(Class::Stale, "bigip.preview.incomplete-baseline", message)
}

fn valid_release(release: &Release) -> bool {
    [&release.product, &release.version, &release.build]
        .into_iter()
        .all(|word| !word.is_empty() && word != "none" && !word.chars().any(char::is_whitespace))
}

fn valid_boot_id(id: &str) -> bool {
    let widths = [8, 4, 4, 4, 12];
    let parts: Vec<_> = id.split('-').collect();
    parts.len() == widths.len()
        && parts.iter().zip(widths).all(|(part, width)| {
            part.len() == width && part.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
        && id.bytes().any(|byte| byte != b'0' && byte != b'-')
}

impl Switch {
    /// Requests one boot or explicit rollback between exact installed locations.
    ///
    /// # Errors
    /// The volumes or releases are invalid, or the two volumes are identical.
    pub fn new(action: Action, source: Location, target: Location) -> Result<Self, Problem> {
        if source.volume == target.volume
            || [&source, &target]
                .iter()
                .any(|location| !volume_name(&location.volume) || !valid_release(&location.release))
        {
            return Err(invalid());
        }
        Ok(Self {
            action,
            source,
            target,
        })
    }

    /// The explicit action.
    #[must_use]
    pub const fn action(&self) -> Action {
        self.action
    }

    /// The location the device must be running before submission.
    #[must_use]
    pub fn source(&self) -> &Location {
        &self.source
    }

    /// The destination of the native reboot.
    #[must_use]
    pub fn target(&self) -> &Location {
        &self.target
    }

    /// The sole edit for this device-wide transition.
    #[must_use]
    pub fn edit(&self) -> Edit {
        Edit::Set {
            key: key(),
            path: FieldPath::new([self.action.as_str()]),
            value: Value::Text(serde_json::json!(self).to_string().into()),
        }
    }

    fn from_value(field: &str, value: &Value) -> Result<Self, Problem> {
        let Value::Text(text) = value else {
            return Err(invalid());
        };
        let request: Self = serde_json::from_str(text).map_err(|_| invalid())?;
        if request.action.as_str() != field {
            return Err(invalid());
        }
        Self::new(request.action, request.source, request.target)
    }

    /// Validates and extracts the unit's sole operation.
    ///
    /// # Errors
    /// The unit carries something other than a single irreversible volume switch.
    pub fn from_operations(operations: &[Operation]) -> Result<Self, Problem> {
        let [operation] = operations else {
            return Err(invalid());
        };
        let (Some(field), Change::Set(value)) = (operation.field.as_deref(), &operation.change)
        else {
            return Err(invalid());
        };
        if operation.target != key() || operation.inverse != Change::Irreversible {
            return Err(invalid());
        }
        Self::from_value(field, value)
    }

    /// Verifies the scope, readiness and exact starting volume state.
    ///
    /// # Errors
    /// Evidence is incomplete, the device is busy, or a reviewed location changed.
    pub fn review(&self, evidence: &Evidence) -> Result<(), Problem> {
        Self::check(evidence, &self.source, &self.target)?;
        if !evidence.allowed_volumes.contains(&self.target.volume) {
            return Err(incomplete(
                "the running licence must explicitly allow the target boot volume",
            ));
        }
        Ok(())
    }

    /// Checks the physical postcondition. The caller must separately prove command attribution.
    #[must_use]
    pub fn settled(&self, before: &Evidence, after: &Evidence) -> bool {
        self.review(before).is_ok()
            && before.appliance == after.appliance
            && !before.boot_id.eq_ignore_ascii_case(&after.boot_id)
            && after.default_volume == self.target.volume
            && after.allowed_volumes.contains(&self.target.volume)
            && Self::check(after, &self.target, &self.source).is_ok()
    }

    fn check(evidence: &Evidence, running: &Location, inactive: &Location) -> Result<(), Problem> {
        if !valid_boot_id(&evidence.boot_id)
            || !evidence.standalone
            || !evidence.idle
            || !evidence.ready
        {
            return Err(incomplete(
                "software boot needs a known boot instance and a ready standalone device with no inactive volume marked for activation",
            ));
        }
        let mut names = BTreeSet::new();
        if evidence.volumes.iter().any(|volume| {
            !names.insert(&volume.name)
                || !volume_name(&volume.name)
                || volume.active != Some(volume.name == running.volume)
                || volume.status.as_deref() != Some("complete")
        }) {
            return Err(incomplete(
                "software boot needs a complete idle inventory with the reviewed running volume",
            ));
        }
        if !names.contains(&evidence.default_volume) {
            return Err(incomplete(
                "the inventory must identify the default boot volume",
            ));
        }
        if [running, inactive].iter().any(|location| {
            !evidence.volumes.iter().any(|volume| {
                volume.name == location.volume
                    && !volume.empty
                    && volume.release.as_ref() == Some(&location.release)
            })
        }) {
            return Err(incomplete(
                "both reviewed boot volumes must report their exact installed releases",
            ));
        }
        Ok(())
    }
}

/// Reads the serialized boot evidence from a checked view.
#[must_use]
pub fn observed(observation: &Observation) -> Option<Evidence> {
    if observation.key != key()
        || observation.presence != Presence::Present
        || !observation.provenance.complete
    {
        return None;
    }
    let FieldState::Known {
        value: Value::Text(text),
        origin: Origin::Explicit,
    } = observation.field(STATE)
    else {
        return None;
    };
    serde_json::from_str(&text).ok()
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
        let [field] = path.0.as_slice() else {
            return Err(invalid());
        };
        if *target != key() {
            return Err(invalid());
        }
        let request = Switch::from_value(field, value)?;
        let Some(baseline) = baselines.get(target) else {
            return Ok(Plan {
                requirements: vec![Requirement::Read(target.clone())],
                ..Plan::default()
            });
        };
        request.review(&observed(baseline).ok_or_else(|| {
            incomplete("software boot needs fresh volume, boot instance and readiness evidence")
        })?)?;
        Ok(Plan {
            operations: vec![Operation {
                target: target.clone(),
                field: Some(field.clone()),
                change: Change::Set(value.clone()),
                inverse: Change::Irreversible,
            }],
            irreversible: vec![blocker(
                Class::Invalid,
                "bigip.preview.irreversible",
                format!(
                    "{} from {} to {} reboots the device, changes its default boot volume and can interrupt service. The target runs its own configuration, which can be older than the present one",
                    request.action().as_str(),
                    request.source().volume,
                    request.target().volume,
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

#[cfg(test)]
mod tests {
    use bigip_object::Provenance;

    use super::*;

    fn location(volume: &str) -> Location {
        Location {
            volume: volume.into(),
            release: Release {
                product: "BIG-IP".into(),
                version: "17.5.0".into(),
                build: "0.0.15".into(),
            },
        }
    }

    fn evidence(request: &Switch, after: bool) -> Evidence {
        let volume = |location: &Location, active| Volume {
            name: location.volume.clone(),
            active: Some(active),
            release: Some(location.release.clone()),
            empty: false,
            status: Some("complete".into()),
        };
        Evidence {
            appliance: "02:00:00:00:00:01".into(),
            boot_id: if after {
                "02417473-b35a-4b13-9740-bee1d23cab07"
            } else {
                "f43117b3-09e7-4964-993b-3eff28ab95b5"
            }
            .into(),
            standalone: true,
            ready: true,
            idle: true,
            default_volume: if after {
                request.target().volume.clone()
            } else {
                request.source().volume.clone()
            },
            allowed_volumes: BTreeSet::from([request.target().volume.clone()]),
            volumes: vec![
                volume(request.source(), !after),
                volume(request.target(), after),
            ],
        }
    }

    fn observation(state: &Evidence) -> BTreeMap<ObjectRef, Observation> {
        let mut observation = Observation::present(
            "device",
            key(),
            Provenance {
                source: "tmsh".into(),
                revision: None,
                complete: true,
            },
        );
        observation.fields.insert(
            STATE.into(),
            FieldState::Known {
                value: Value::Text(serde_json::json!(state).to_string().into()),
                origin: Origin::Explicit,
            },
        );
        BTreeMap::from([(key(), observation)])
    }

    #[test]
    fn both_explicit_actions_plan_one_irreversible_reboot() {
        for action in [Action::Boot, Action::Rollback] {
            let request = Switch::new(action, location("HD1.1"), location("HD1.2")).unwrap();
            let pending = crate::plan(&BTreeMap::new(), &[request.edit()]);
            assert_eq!(pending.requirements, vec![Requirement::Read(key())]);
            let checked = crate::plan(&observation(&evidence(&request, false)), &[request.edit()]);
            assert_eq!(checked.blockers, [] as [Problem; 0]);
            assert_eq!(checked.irreversible.len(), 1);
            assert_eq!(
                Switch::from_operations(&checked.operations).unwrap(),
                request
            );
        }
    }

    #[test]
    fn exact_release_and_ready_idle_standalone_state_are_required() {
        let request = Switch::new(Action::Boot, location("HD1.1"), location("HD1.2")).unwrap();
        let initial = evidence(&request, false);
        assert!(request.review(&initial).is_ok());
        let mut changed = initial.clone();
        changed.volumes[1].release.as_mut().unwrap().build = "1.0".into();
        assert!(request.review(&changed).is_err());
        let mut empty = initial.clone();
        empty.volumes[1].empty = true;
        empty.volumes[1].release = None;
        assert!(request.review(&empty).is_err());
        let mut disallowed = initial.clone();
        disallowed.allowed_volumes.clear();
        assert!(request.review(&disallowed).is_err());
        let mut busy = initial.clone();
        busy.idle = false;
        assert!(request.review(&busy).is_err());
        let mut cluster = initial;
        cluster.standalone = false;
        assert!(request.review(&cluster).is_err());
        assert!(Switch::new(Action::Boot, location("HD1.1"), location("HD1.2;reboot")).is_err());
    }

    #[test]
    fn readback_requires_new_boot_instance_and_both_reviewed_locations() {
        let request = Switch::new(Action::Rollback, location("HD1.2"), location("HD1.1")).unwrap();
        let before = evidence(&request, false);
        let after = evidence(&request, true);
        assert!(request.settled(&before, &after));
        let mut same_boot = after.clone();
        let mut other = after.clone();
        other.appliance = "02:00:00:00:00:02".into();
        assert!(!request.settled(&before, &other));
        same_boot.boot_id = before.boot_id.to_ascii_uppercase();
        assert!(!request.settled(&before, &same_boot));
        let mut still_on_source = before.clone();
        still_on_source.boot_id.clone_from(&after.boot_id);
        assert!(!request.settled(&before, &still_on_source));
        let mut wrong_default = after.clone();
        wrong_default
            .default_volume
            .clone_from(&before.default_volume);
        assert!(!request.settled(&before, &wrong_default));
        let mut starting_up = after;
        starting_up.ready = false;
        assert!(!request.settled(&before, &starting_up));
    }
}
