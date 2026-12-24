// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Connections for a journalled device-group push.

use std::{collections::BTreeMap, sync::Arc};

use bigip_adaptor::Appliance;
use bigip_adaptor::baseline::ha::{GroupStatus, GroupSync, GroupWriter};
use bigip_call::{Call, Class, Error, Problem};
use bigip_execution::config_sync::{self, Backend, Record};

use super::Estate;

struct Peers<'a> {
    appliances: &'a BTreeMap<String, Arc<Appliance>>,
    writer: Option<(String, &'a dyn GroupWriter)>,
}

impl Backend for Peers<'_> {
    fn observe(&mut self, call: &Call, authority: &str, group: &str) -> Result<GroupStatus, Error> {
        if let Some((name, writer)) = &self.writer
            && name == authority
        {
            return writer.config_sync_group(call, group)?.ok_or_else(|| {
                Problem::new(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    "the selected writer did not report group evidence",
                )
                .into()
            });
        }
        Ok(self.appliances[authority].config_sync_group(call, group)?)
    }

    fn qualify(&mut self, call: &Call, authority: &str) -> Result<(), Error> {
        let (writer, identity) = self.appliances[authority].qualify_config_sync_writer(call)?;
        for (peer, appliance) in self.appliances {
            if peer != authority {
                let (_, receiving_build) = appliance.qualify_config_sync_writer(call)?;
                if identity != receiving_build {
                    return Err(Problem::new(
                        Class::Unsupported, "bigip.qualify.capability",
                        "manual ConfigSync requires a qualified shared software build across all peers",
                    ).device(peer).into());
                }
            }
        }
        self.writer = Some((authority.into(), writer));
        Ok(())
    }

    fn push(&mut self, call: &Call, group: &str) -> Result<(), Problem> {
        self.writer
            .as_ref()
            .ok_or_else(|| {
                Problem::new(
                    Class::Integrity,
                    "bigip.preview.requirements",
                    "the ConfigSync writer was not qualified",
                )
            })?
            .1
            .push(call, group)
    }
}

pub(super) fn qualify_group(
    estate: &Estate,
    call: &Call,
    writer: &str,
    group: &bigip_adaptor::baseline::ha::GroupAudit,
) -> Result<(), Error> {
    let appliances = group
        .peers
        .keys()
        .map(|authority| {
            estate
                .adaptor
                .appliance(authority)
                .map(|appliance| (authority.clone(), appliance))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    Peers {
        appliances: &appliances,
        writer: None,
    }
    .qualify(call, writer)
}

impl Estate {
    /// Applies a reviewed manual `ConfigSync` push under the group's journal
    /// gates. Calling again with the same request ID resolves a possible
    /// submission using peer readback. The returned record distinguishes
    /// command acknowledgement from verified convergence.
    ///
    /// All participating executors must use this journal and the same peer
    /// authorities. Writes outside these gates need independent exclusion.
    ///
    /// # Errors
    /// Invalid or changed intent, missing durable exclusion, blocked preview,
    /// failed qualification, or an uncertain submitted push.
    pub fn apply_config_sync(
        &self,
        call: &Call,
        request_id: &str,
        intent: &GroupSync,
        accept_receiving_save: bool,
    ) -> Result<Record, Error> {
        self.apply_config_sync_reserved(call, request_id, intent, accept_receiving_save, None)
    }

    pub(super) fn apply_config_sync_reserved(
        &self,
        call: &Call,
        request_id: &str,
        intent: &GroupSync,
        accept_receiving_save: bool,
        estate: Option<&str>,
    ) -> Result<Record, Error> {
        let peers = intent
            .target
            .peers
            .keys()
            .map(|authority| {
                self.adaptor
                    .appliance_and_gate(authority)
                    .map(|peer| (authority.clone(), peer))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let _local = peers
            .values()
            .map(|(_, gate)| gate.enter_exclusive(call))
            .collect::<Result<Vec<_>, _>>()?;
        let appliances = peers
            .iter()
            .map(|(authority, (appliance, _))| (authority.clone(), Arc::clone(appliance)))
            .collect();
        let mut backend = Peers {
            appliances: &appliances,
            writer: None,
        };
        let store = self.adaptor.0.store.as_ref();
        // The push writes to the receiving peers. They keep no answer until its
        // record is settled, which can be in a later call.
        let id = config_sync::id_for(request_id);
        let name = format!("config-sync {id}");
        for (appliance, _) in peers.values() {
            appliance.changes().begin(&name);
        }
        let applied = if let Some(estate) = estate {
            config_sync::apply_for_estate(store, &mut backend, call, request_id, intent, estate)
        } else {
            config_sync::apply(
                store,
                &mut backend,
                call,
                request_id,
                intent,
                accept_receiving_save,
            )
        };
        let settled = match store.get_config_sync(&id) {
            Ok(record) => record.is_none_or(|record| !record.state.unsettled()),
            Err(_) => false,
        };
        if settled {
            for (appliance, _) in peers.values() {
                appliance.changes().end(&name);
            }
        }
        applied
    }

    /// Reads the durable execution record for a `ConfigSync` request.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn config_sync_status(&self, request_id: &str) -> Result<Option<Record>, Error> {
        Ok(self
            .adaptor
            .0
            .store
            .get_config_sync(&config_sync::id_for(request_id))?)
    }
}
