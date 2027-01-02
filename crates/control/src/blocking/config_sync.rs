// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Connections for a journalled device-group push.

use std::{collections::BTreeMap, sync::Arc};

use bigip_adaptor::baseline::ha::{Delta, GroupStatus, GroupSync, GroupWriter, PredecessorObject};
use bigip_adaptor::{Appliance, Read};
use bigip_call::{Call, Class, Error, Problem};
use bigip_execution::config_sync::{self, Backend, Record};
use bigip_object::{ObjectRef, Presence, Value};

use super::{Estate, Gate};

/// The participants of a push, by management authority.
type Participants = BTreeMap<String, (Arc<Appliance>, Arc<Gate>)>;

#[derive(Clone, Copy)]
enum PushScope<'a> {
    Manual { accept_receiving_save: bool },
    Reserved(&'a str),
    Reviewed(&'a Delta),
}

struct Peers<'a> {
    appliances: &'a BTreeMap<String, Arc<Appliance>>,
    writer: Option<(String, &'a dyn GroupWriter)>,
}

impl Peers<'_> {
    fn object_at_predecessor(
        &self,
        call: &Call,
        intent: &GroupSync,
        object: &ObjectRef,
        required: PredecessorObject,
    ) -> Result<bool, Problem> {
        let mut observed = false;
        for (alias, appliance) in self.appliances {
            if alias == &intent.writer {
                continue;
            }
            let local = &intent.target.peers[alias];
            let group = &intent.target.group;
            let (codec, _) = appliance.qualify_config_sync_writer(&call.fresh())?;
            let at_predecessor = || -> Result<bool, Problem> {
                Ok(codec
                    .config_sync_group(&call.fresh(), group)?
                    .is_some_and(|status| {
                        status.local == *local
                            && status.members.get(local).and_then(Option::as_ref)
                                == Some(&intent.previous)
                    }))
            };
            if !at_predecessor()? {
                return Ok(false);
            }
            let view = appliance.config_sync_read(&call.fresh(), &Read::key(object.clone()))?;
            let matches = view
                .observation(object)
                .is_some_and(|object| match required {
                    PredecessorObject::Absent => object.presence == Presence::Absent,
                    PredecessorObject::DisabledListener => {
                        object.presence == Presence::Present
                            && matches!(
                                (
                                    object.field("enabled").value(),
                                    object.field("disabled").value()
                                ),
                                (Some(Value::Flag(false)), None | Some(Value::Flag(true)))
                                    | (None, Some(Value::Flag(true)))
                            )
                    }
                });
            if !matches || !at_predecessor()? {
                return Ok(false);
            }
            observed = true;
        }
        Ok(observed)
    }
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

    fn observe_delta(&mut self, call: &Call, intent: &GroupSync) -> Result<Delta, Error> {
        let (_, writer) = self
            .writer
            .as_ref()
            .filter(|(authority, _)| authority == &intent.writer)
            .ok_or_else(|| {
                Problem::new(
                    Class::Integrity,
                    "bigip.preview.requirements",
                    "the ConfigSync writer was not qualified",
                )
            })?;
        writer
            .pending_delta_with_predecessor(call, intent, &mut |object, required| {
                self.object_at_predecessor(call, intent, object, required)
            })?
            .ok_or_else(|| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.qualify.capability",
                    "the qualified ConfigSync route cannot read the complete pending group delta",
                )
                .into()
            })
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
    pub(crate) fn qualify_group_writer(
        &self,
        call: &Call,
        writer: &str,
        group: &bigip_adaptor::baseline::ha::GroupAudit,
    ) -> Result<(), Error> {
        qualify_group(self, call, writer, group)
    }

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
        self.apply_group(
            call,
            request_id,
            intent,
            PushScope::Manual {
                accept_receiving_save,
            },
        )
    }

    /// Apply or resume the exact reviewed group delta. The same selected
    /// writer must qualify and read its complete pending delta before the
    /// journal permits a push. Calling this method accepts the receiving peers'
    /// save for that exact delta. Independent writers must be fenced.
    ///
    /// # Errors
    /// Missing full-delta capability, changed or foreign content, or an
    /// unqualified target, journal or result.
    pub fn apply_reviewed_config_sync(
        &self,
        call: &Call,
        request_id: &str,
        intent: &GroupSync,
        approved: &Delta,
    ) -> Result<Record, Error> {
        self.apply_group(call, request_id, intent, PushScope::Reviewed(approved))
    }

    pub(crate) fn qualify_reviewed_config_sync(
        &self,
        call: &Call,
        intent: &GroupSync,
        approved: &Delta,
    ) -> Result<bigip_adaptor::baseline::ha::SyncPreview, Error> {
        let peers = self.participants(intent)?;
        let appliances = appliances(&peers);
        let mut backend = Peers {
            appliances: &appliances,
            writer: None,
        };
        config_sync::qualify_reviewed_delta(&mut backend, call, intent, approved)
    }

    /// Reconcile an existing exact push by reading the participating peers.
    /// A missing execution record remains unknown and sends nothing.
    ///
    /// # Errors
    /// Changed review, missing durable exclusion, journal failure, or an
    /// existing attempt whose convergence is not independently proved.
    pub fn inspect_reviewed_config_sync(
        &self,
        call: &Call,
        request_id: &str,
        intent: &GroupSync,
        approved: &Delta,
    ) -> Result<Option<Record>, Error> {
        let peers = self.participants(intent)?;
        let _local = peers
            .values()
            .map(|(_, gate)| gate.enter_exclusive(call))
            .collect::<Result<Vec<_>, _>>()?;
        let appliances = appliances(&peers);
        let mut backend = Peers {
            appliances: &appliances,
            writer: None,
        };
        let inspected = config_sync::inspect_reviewed_delta(
            self.adaptor.0.store.as_ref(),
            &mut backend,
            call,
            request_id,
            intent,
            approved,
        )?;
        if let Some(record) = inspected
            .as_ref()
            .filter(|record| !record.state.unsettled())
        {
            let name = format!("config-sync {}", record.id);
            for (appliance, _) in peers.values() {
                appliance.changes().end(&name);
            }
        }
        Ok(inspected)
    }

    pub(super) fn apply_config_sync_reserved(
        &self,
        call: &Call,
        request_id: &str,
        intent: &GroupSync,
        accept_receiving_save: bool,
        estate: Option<&str>,
    ) -> Result<Record, Error> {
        let scope = estate.map_or(
            PushScope::Manual {
                accept_receiving_save,
            },
            PushScope::Reserved,
        );
        self.apply_group(call, request_id, intent, scope)
    }

    fn apply_group(
        &self,
        call: &Call,
        request_id: &str,
        intent: &GroupSync,
        scope: PushScope<'_>,
    ) -> Result<Record, Error> {
        let peers = self.participants(intent)?;
        let appliances = appliances(&peers);
        let mut backend = Peers {
            appliances: &appliances,
            writer: None,
        };
        self.apply_through(&peers, &mut backend, call, request_id, intent, scope)
    }

    fn participants(&self, intent: &GroupSync) -> Result<Participants, Error> {
        let authorities = intent.target.peers.keys();
        authorities
            .map(|authority| {
                let peer = self.adaptor.appliance_and_gate(authority)?;
                Ok((authority.clone(), peer))
            })
            .collect()
    }

    fn apply_through(
        &self,
        peers: &Participants,
        backend: &mut impl Backend,
        call: &Call,
        request_id: &str,
        intent: &GroupSync,
        scope: PushScope<'_>,
    ) -> Result<Record, Error> {
        let _local = peers
            .values()
            .map(|(_, gate)| gate.enter_exclusive(call))
            .collect::<Result<Vec<_>, _>>()?;
        let store = self.adaptor.0.store.as_ref();
        // The push writes to the receiving peers. They keep no answer until its
        // record is settled, which can be in a later call.
        let id = config_sync::id_for(request_id);
        let name = format!("config-sync {id}");
        for (appliance, _) in peers.values() {
            appliance.changes().begin(&name);
        }
        let applied = match scope {
            PushScope::Manual {
                accept_receiving_save,
            } => config_sync::apply(
                store,
                backend,
                call,
                request_id,
                intent,
                accept_receiving_save,
            ),
            PushScope::Reserved(estate) => {
                config_sync::apply_for_estate(store, backend, call, request_id, intent, estate)
            }
            PushScope::Reviewed(delta) => {
                config_sync::apply_reviewed_delta(store, backend, call, request_id, intent, delta)
            }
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

fn appliances(peers: &Participants) -> BTreeMap<String, Arc<Appliance>> {
    peers
        .iter()
        .map(|(authority, (appliance, _))| (authority.clone(), Arc::clone(appliance)))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use bigip_adaptor::baseline::ha::{DeltaEntry, GroupAudit, GroupKind, Revision};
    use bigip_call::Delivery;
    use bigip_transport_fixture::Device as Fixture;

    use super::*;
    use crate::blocking::{Adaptor, CacheOptions, Driver, Providers};
    use crate::driver::rest::RestDriver;
    use crate::transport::Connection;

    const GROUP: &str = "/Common/pair";
    const POOL: &str = "/P/checkout";
    const PEERS: [(&str, &str); 2] = [("a", "/Common/a"), ("b", "/Common/b")];

    struct Directory(PathBuf);

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn revision(id: u64) -> Revision {
        Revision {
            originator: PEERS[0].1.into(),
            id,
            device_data_id: 1,
            timestamp: id,
        }
    }

    /// A group whose push needs no capability record. `answer` is the delivery
    /// of a push without a reply.
    struct Group {
        receiver: u64,
        answer: Delivery,
        pushes: usize,
        pending: Option<Delta>,
    }

    impl Backend for Group {
        fn observe(&mut self, _: &Call, name: &str, group: &str) -> Result<GroupStatus, Error> {
            Ok(GroupStatus {
                group: group.into(),
                local: BTreeMap::from(PEERS)[name].into(),
                auto_sync: Some(false),
                full_load_on_sync: Some(false),
                kind: Some(GroupKind::SyncFailover),
                members: BTreeMap::from([
                    (PEERS[0].1.into(), Some(revision(2))),
                    (PEERS[1].1.into(), Some(revision(self.receiver))),
                ]),
            })
        }

        fn qualify(&mut self, _: &Call, _: &str) -> Result<(), Error> {
            Ok(())
        }

        fn observe_delta(&mut self, _: &Call, _: &GroupSync) -> Result<Delta, Error> {
            self.pending.clone().ok_or_else(|| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.qualify.capability",
                    "the fixture has no pending delta",
                )
                .into()
            })
        }

        fn push(&mut self, _: &Call, _: &str) -> Result<(), Problem> {
            self.pushes += 1;
            let text = "the reply is lost";
            Err(Problem::new(Class::Unavailable, "bigip.test.lost", text).delivered(self.answer))
        }
    }

    fn open(directory: &Directory, devices: &[Fixture; 2]) -> Result<Estate, Error> {
        let drivers = PEERS.iter().zip(devices).map(|((name, _), device)| {
            let connection = Connection::exchange(device.clone()).with_account("admin");
            let driver = Driver::from(RestDriver::new(connection));
            let options = CacheOptions::new(Duration::from_mins(5));
            (*name, driver.cached(options))
        });
        let adaptor = Adaptor::open(drivers, Providers::journal(&directory.0)?)?;
        Ok(Estate::new(adaptor, vec![]))
    }

    /// For each peer: true when the second of two loads asks the device again.
    fn asks_again(estate: &Estate, devices: &[Fixture; 2]) -> Result<[bool; 2], Error> {
        let mut again = [false; 2];
        for (place, (name, _)) in PEERS.iter().enumerate() {
            let device = estate.adaptor().device(name)?;
            let read = || device.load(&Call::new(), vec![crate::pool(POOL)]);
            read()?;
            let before = devices[place].state().log.len();
            read()?;
            again[place] = devices[place].state().log.len() > before;
        }
        Ok(again)
    }

    #[test]
    fn a_push_in_doubt_keeps_the_caches_of_each_peer_empty() -> Result<(), Error> {
        let intent = GroupSync {
            writer: "a".into(),
            previous: revision(1),
            target: GroupAudit {
                group: GROUP.into(),
                peers: PEERS.map(|(name, path)| (name.into(), path.into())).into(),
                expected: revision(2),
            },
        };
        let name = format!("bigip-sync-caches-{}", std::process::id());
        let directory = Directory(std::env::temp_dir().join(name));
        let devices = [1, 2].map(|_| Fixture::with_pool(POOL, &[("/P/web1:8443", 2)]).verified());
        let estate = open(&directory, &devices)?;
        let call = Call::new();
        let mut group = Group {
            receiver: 1,
            answer: Delivery::NotSent,
            pushes: 0,
            pending: None,
        };
        let apply = |estate: &Estate, group: &mut Group, request: &str| {
            let peers = estate.participants(&intent)?;
            estate.apply_through(
                &peers,
                group,
                &call,
                request,
                &intent,
                PushScope::Manual {
                    accept_receiving_save: true,
                },
            )
        };
        assert_eq!(asks_again(&estate, &devices)?, [false, false]);

        // A push that was not sent leaves no doubt.
        assert!(apply(&estate, &mut group, "not-sent").is_err());
        assert_eq!(asks_again(&estate, &devices)?, [false, false]);

        group.answer = Delivery::MaybeDelivered;
        assert!(apply(&estate, &mut group, "lost").is_err());
        assert_eq!(asks_again(&estate, &devices)?, [true, true]);

        // The next process learns of the doubt from the journal.
        let next = open(&directory, &devices)?;
        assert_eq!(asks_again(&next, &devices)?, [true, true]);

        // The readback settles the push, without a second one.
        group.receiver = 2;
        apply(&estate, &mut group, "lost")?;
        assert_eq!(group.pushes, 2);
        assert_eq!(asks_again(&estate, &devices)?, [false, false]);
        assert_eq!(asks_again(&next, &devices)?, [false, false]);
        Ok(())
    }

    #[test]
    fn a_reviewed_partition_save_protects_a_receivers_unsettled_native_run() -> Result<(), Error> {
        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-reviewed-save-{}", std::process::id())),
        );
        let devices = [1, 2].map(|_| Fixture::with_pool(POOL, &[]).verified());
        let estate = open(&directory, &devices)?;
        let mut pending: bigip_execution::RunRecord = serde_json::from_value(serde_json::json!({
            "id": "run-receiver", "request_id": "receiver", "authority": "b", "digest": "",
            "edits": [], "units": [], "attempts": [], "state": "in-doubt",
            "cause": null, "winner": null, "committed_at": null, "released": false,
        }))
        .unwrap();
        estate.adaptor.0.store.put(&pending)?;
        let writer = estate.adaptor.device("a")?;
        let members = PEERS.map(|(name, _)| name.into()).into();
        let refused = writer
            .save_reviewed_partition(&Call::new(), "P", &members, || {
                panic!("the receiver has an unresolved effect")
            })
            .unwrap_err();
        assert_eq!(refused.problem().code, "bigip.lock.held");
        pending.state = bigip_execution::RunState::NotCommitted;
        estate.adaptor.0.store.put(&pending)?;
        let mut read = false;
        writer.save_reviewed_partition(&Call::new(), "P", &members, || {
            read = true;
            Ok(false)
        })?;
        assert!(read);
        assert!(devices.iter().all(|member| member.state().log.is_empty()));
        Ok(())
    }

    #[test]
    fn reviewed_group_push_uses_complete_delta_and_inspects_the_same_request() -> Result<(), Error>
    {
        let call = Call::new();
        let directory = Directory(
            std::env::temp_dir().join(format!("bigip-exact-sync-{}", std::process::id())),
        );
        let devices = [1, 2].map(|_| Fixture::with_pool(POOL, &[]).verified());
        let estate = open(&directory, &devices)?;
        let intent = GroupSync {
            writer: "a".into(),
            previous: revision(1),
            target: GroupAudit {
                group: GROUP.into(),
                peers: PEERS.map(|(name, path)| (name.into(), path.into())).into(),
                expected: revision(2),
            },
        };
        let entry = |field: &str| DeltaEntry {
            kind: "ltm/pool".into(),
            object: POOL.into(),
            path: vec![field.into()],
            before: Some([1; 32]),
            after: Some([2; 32]),
        };
        let approved = Delta {
            group: GROUP.into(),
            writer: "a".into(),
            previous: revision(1),
            pending: revision(2),
            complete: true,
            entries: [entry("load-balancing-mode")].into(),
        };
        let mut unexpected = approved.clone();
        unexpected.entries.insert(entry("description"));
        let mut group = Group {
            receiver: 1,
            answer: Delivery::MaybeDelivered,
            pushes: 0,
            pending: Some(unexpected),
        };
        let peers = estate.participants(&intent)?;
        let run = |group: &mut Group| {
            estate.apply_through(
                &peers,
                group,
                &call,
                "exact-config-sync",
                &intent,
                PushScope::Reviewed(&approved),
            )
        };
        assert!(run(&mut group).is_err());
        assert_eq!(group.pushes, 0);
        assert!(estate.config_sync_status("exact-config-sync")?.is_none());
        group.pending = Some(approved.clone());
        assert!(run(&mut group).is_err());
        assert_eq!(group.pushes, 1);
        assert!(
            estate
                .config_sync_status("exact-config-sync")?
                .unwrap()
                .reserves("b")
        );
        group.receiver = 2;
        group.pending = None;
        let finished = run(&mut group)?;
        assert_eq!(finished.delta.as_ref(), Some(&approved));
        assert!(finished.evidence.unwrap().converged);
        assert_eq!(group.pushes, 1);
        Ok(())
    }
}
