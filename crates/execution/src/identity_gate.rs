// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Detects ambiguous native labels in an active group reservation.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Call, Problem};

use crate::{Executor, estate};

impl Executor<'_> {
    /// Refuses a label whose native report could represent a reserved peer.
    /// Identical group and member names do not prove physical identity. Missing
    /// evidence does not establish that the label is independent.
    pub(crate) fn check_reserved_native_alias(&self, call: &Call) -> Result<(), Problem> {
        let records = self.store.estates()?;
        let mut observed = BTreeMap::new();
        for record in records.iter().filter(|record| !record.state.is_final()) {
            for group in record
                .participants
                .iter()
                .filter_map(|part| part.sync.as_ref())
            {
                let group = &group.before;
                if group.peers.contains_key(self.appliance.authority()) {
                    continue;
                }
                let report = observed
                    .entry(group.group.as_str())
                    .or_insert_with(|| self.appliance.config_sync_group(call, &group.group).ok());
                call.check()?;
                if let Some(report) = report {
                    let names: BTreeSet<_> = group.peers.values().map(String::as_str).collect();
                    if report.group == group.group
                        && names.contains(report.local.as_str())
                        && report
                            .members
                            .keys()
                            .map(String::as_str)
                            .eq(names.iter().copied())
                    {
                        return Err(estate::held(&record.id).device(self.appliance.authority()));
                    }
                }
            }
        }
        Ok(())
    }
}
