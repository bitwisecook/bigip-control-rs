// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One stage of a release as an estate stage: a control of the user changes
//! the shares of traffic, and the estate checks what the control does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bigip_call::{Class, Error, Problem};
use bigip_execution::estate::ReleaseStage;
use bigip_object::{ObjectRef, Observation};
use bigip_orchestrator::application::TrafficStage;
use bigip_planner::Edit;

use super::EstateTransaction;

/// The authorities that move the traffic of each scope. All of them change in
/// one stage, such as the two independent peers of a site.
pub type TrafficScopes = BTreeMap<String, BTreeSet<String>>;

/// How traffic moves from blue to green on a device, such as a weight or an
/// entry of a table that an iRule reads.
///
/// All methods are pure. The estate reads and writes the devices.
pub trait TrafficControl: Send + Sync {
    /// The version of the control. The journal keeps it with each stage.
    fn version(&self) -> String;

    /// The objects that the control changes for a scope. An edit of another
    /// object is refused.
    ///
    /// # Errors
    /// The control does not know the scope or the authority.
    fn resources(&self, scope: &str, authority: &str) -> Result<Vec<ObjectRef>, Problem>;

    /// The edits that give green its share, in basis points.
    ///
    /// # Errors
    /// The control cannot make the share.
    fn edits(&self, scope: &str, authority: &str, green: u16) -> Result<Vec<Edit>, Problem>;

    /// The share of green in what the device has, or `None` if the objects do
    /// not show one.
    fn share(&self, scope: &str, authority: &str, resources: &[&Observation]) -> Option<u16>;
}

/// The control of a stage, and what it must find.
#[derive(Clone)]
pub(super) struct Controlled {
    control: Arc<dyn TrafficControl>,
    scopes: TrafficScopes,
    pub(super) record: ReleaseStage,
}

impl std::fmt::Debug for Controlled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Controlled")
            .field("scopes", &self.scopes)
            .field("record", &self.record)
            .finish_non_exhaustive()
    }
}

impl EstateTransaction {
    /// Drafts one stage of a release. Each device must have the share from
    /// before the stage, or the share that the stage gives. A preview checks
    /// this, and the prepare checks it again. No I/O.
    ///
    /// # Errors
    /// The devices of this stage are not those of the scopes, the control
    /// fails or changes an object that it did not declare, or prepare already
    /// admitted a run.
    pub fn use_traffic_stage(
        &mut self,
        stage: &TrafficStage,
        scopes: &TrafficScopes,
        control: Arc<dyn TrafficControl>,
    ) -> Result<(), Error> {
        if self.transactions.iter().any(|tx| tx.run.is_some()) {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.prepare.submitted",
                "the transaction was submitted already",
            )
            .into());
        }
        let mut changed = TrafficScopes::new();
        for scope in stage.shares.keys() {
            let authorities = scopes
                .get(scope)
                .filter(|authorities| !authorities.is_empty())
                .ok_or_else(|| violation(format!("no device moves the traffic of {scope}")))?;
            changed.insert(scope.clone(), authorities.clone());
        }
        let needed: BTreeSet<_> = changed.values().flatten().collect();
        let given: BTreeSet<_> = self.stage.devices.iter().collect();
        if stage.name != self.stage.name || needed != given {
            return Err(violation(format!(
                "the release stage {} needs an estate stage with its name and exactly the devices {}",
                stage.name,
                needed
                    .iter()
                    .map(|name| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        let mut edits: BTreeMap<String, Vec<Edit>> = BTreeMap::new();
        for (scope, authorities) in &changed {
            for authority in authorities {
                let resources = control.resources(scope, authority)?;
                let more = control.edits(scope, authority, stage.shares[scope].after)?;
                if let Some(edit) = more
                    .iter()
                    .find(|edit| !resources.contains(bigip_execution::owned_object(edit.key())))
                {
                    return Err(violation(format!(
                        "the control {} did not declare that it changes {} for {scope}",
                        control.version(),
                        edit.key()
                    )));
                }
                edits.entry(authority.clone()).or_default().extend(more);
            }
        }
        self.edit_each(|authority, tx| {
            for edit in edits.remove(authority).unwrap_or_default() {
                tx.push(edit);
            }
        })?;
        self.controlled = Some(Controlled {
            record: ReleaseStage {
                number: stage.number,
                control: control.version(),
                shares: stage
                    .shares
                    .iter()
                    .map(|(scope, share)| (scope.clone(), (share.before, share.after)))
                    .collect(),
            },
            control,
            scopes: changed,
        });
        Ok(())
    }

    /// Compares the share of each device with the shares of the stage.
    pub(super) fn check_shares(&self) -> Result<(), Error> {
        let Some(controlled) = &self.controlled else {
            return Ok(());
        };
        for (scope, authorities) in &controlled.scopes {
            let (before, after) = controlled.record.shares[scope];
            for authority in authorities {
                let baseline = self
                    .transactions
                    .iter()
                    .find(|tx| tx.device.authority == *authority)
                    .and_then(|tx| tx.baseline.as_ref());
                let resources = controlled.control.resources(scope, authority)?;
                let found: Vec<_> = resources
                    .iter()
                    .filter_map(|key| baseline?.observation(key))
                    .collect();
                let share = controlled.control.share(scope, authority, &found);
                if share != Some(before) && share != Some(after) {
                    let share = share.map_or("no known share".to_owned(), |share| {
                        format!("{share} basis points")
                    });
                    return Err(Problem::new(
                        Class::Stale,
                        "bigip.release.changed",
                        format!(
                            "{scope} has {share} of green on {authority}, and the stage needs {before}"
                        ),
                    )
                    .target(authority.as_str())
                    .into());
                }
            }
        }
        Ok(())
    }
}

fn violation(message: String) -> Error {
    Problem::new(Class::Invalid, "bigip.estate.violations", message).into()
}
