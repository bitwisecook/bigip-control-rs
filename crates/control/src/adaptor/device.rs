// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A device, in the async form.

use crate::blocking::{self, CacheStatus, Place};
use crate::pool;
use bigip_adaptor::access::Access;
use bigip_adaptor::files::{
    EncryptedUcsReceipt, Fetched, Permit, Transfer,
    artefact::{Artefact, ArtefactRef},
};
use bigip_adaptor::{DeviceIdentity, Read, View};
use bigip_call::{Call, Error};
use bigip_object::ObjectRef;
use serde_json::Value as Json;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::Transaction;

/// One device, in the async form.
#[derive(Clone, Debug)]
pub struct Device(pub(super) blocking::Device);

impl Device {
    /// Reads the state that this device reports for each object and entry that
    /// the workload writes.
    ///
    /// # Errors
    /// As [`blocking::Device::workload_status`].
    pub async fn workload_status(
        &self,
        call: &Call,
        workload: &crate::application::native::Workload,
    ) -> Result<Vec<bigip_adaptor::status::ObjectStatus>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.workload_status(call, workload);
        }
        let (device, call, workload) = (self.0.clone(), call.clone(), workload.clone());
        pool::run(move || device.workload_status(&call, &workload)).await
    }

    /// Reads a statistics facet for one kind in this device's loaded view.
    ///
    /// # Errors
    /// As [`blocking::Device::statistics`].
    pub async fn statistics(
        &self,
        call: &Call,
        view: &View,
        kind: &str,
    ) -> Result<bigip_adaptor::stats::Facet, Error> {
        if self.0.place() == Place::Caller {
            return self.0.statistics(call, view, kind);
        }
        let (device, call, view, kind) =
            (self.0.clone(), call.clone(), view.clone(), kind.to_owned());
        pool::run(move || device.statistics(&call, &view, &kind)).await
    }

    /// Opens a reader of iRule timing, connections and the LTM log. Each read
    /// of it blocks its thread, as with [`Self::files`].
    ///
    /// # Errors
    /// As [`blocking::Device::samples`].
    pub async fn samples(&self, call: &Call) -> Result<blocking::Samples, Error> {
        if self.0.place() == Place::Caller {
            return self.0.samples(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.samples(&call)).await
    }

    /// Reads the fresh native persistence summary for a scoped query.
    ///
    /// # Errors
    /// As [`blocking::Device::persistence_count`].
    pub async fn persistence_count(
        &self,
        call: &Call,
        query: &bigip_adaptor::stats::persistence::PersistenceQuery,
    ) -> Result<bigip_adaptor::stats::persistence::PersistenceCount, Error> {
        if self.0.place() == Place::Caller {
            return self.0.persistence_count(call, query);
        }
        let (device, call, query) = (self.0.clone(), call.clone(), query.clone());
        pool::run(move || device.persistence_count(&call, &query)).await
    }

    /// Reads one bounded RRD history window on the device's configured worker.
    ///
    /// # Errors
    /// As [`blocking::Device::rrd_history`].
    pub async fn rrd_history(
        &self,
        call: &Call,
        query: crate::stats::rrd::Query,
    ) -> Result<crate::stats::rrd::Sample, Error> {
        if self.0.place() == Place::Caller {
            return self.0.rrd_history(call, query);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.rrd_history(&call, query)).await
    }

    /// Exports one original RRD image on this device's configured worker.
    ///
    /// # Errors
    /// The authority or snapshot could not be verified.
    pub async fn rrd_archive_with(
        &self,
        call: &Call,
        expected: &crate::stats::rrd::archive::Origin,
        request: crate::stats::rrd::archive::Request,
        provider: Arc<dyn crate::stats::rrd::archive::Provider>,
    ) -> Result<crate::stats::rrd::archive::Archive, Error> {
        if self.0.place() == Place::Caller {
            return self
                .0
                .rrd_archive_with(call, expected, request, provider.as_ref());
        }
        let (device, call, expected) = (self.0.clone(), call.clone(), expected.clone());
        pool::run(move || device.rrd_archive_with(&call, &expected, request, provider.as_ref()))
            .await
    }

    /// Reads the capabilities of the file carrier attached to this device.
    ///
    /// # Errors
    /// As [`blocking::Device::files`].
    pub async fn files(&self, call: &Call) -> Result<Transfer, Error> {
        if self.0.place() == Place::Caller {
            return self.0.files(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.files(&call)).await
    }

    /// Makes an artefact and identifies the resulting file by size and digest.
    ///
    /// # Errors
    /// As [`blocking::Device::make_artefact`].
    pub async fn make_artefact(
        &self,
        call: &Call,
        request: &Artefact,
        permit: impl Into<Permit>,
    ) -> Result<ArtefactRef, Error> {
        let permit = permit.into();
        if self.0.place() == Place::Caller {
            return self.0.make_artefact(call, request, permit);
        }
        let (device, call, request) = (self.0.clone(), call.clone(), request.clone());
        pool::run(move || device.make_artefact(&call, &request, permit)).await
    }

    /// Saves the running configuration of the named partitions.
    ///
    /// # Errors
    /// As [`blocking::Device::save_partitions`].
    pub async fn save_partitions(&self, call: &Call, partitions: &[&str]) -> Result<(), Error> {
        if self.0.place() == Place::Caller {
            return self.0.save_partitions(call, partitions);
        }
        let (device, call) = (self.0.clone(), call.clone());
        let partitions: Vec<String> = partitions.iter().map(|name| (*name).into()).collect();
        pool::run(move || {
            let names: Vec<&str> = partitions.iter().map(String::as_str).collect();
            device.save_partitions(&call, &names)
        })
        .await
    }

    /// Fetches and verifies the bytes of an artefact within the supplied limit.
    ///
    /// # Errors
    /// As [`blocking::Device::fetch_artefact`].
    pub async fn fetch_artefact(
        &self,
        call: &Call,
        reference: &ArtefactRef,
        limit: u64,
    ) -> Result<Fetched, Error> {
        if self.0.place() == Place::Caller {
            return self.0.fetch_artefact(call, reference, limit);
        }
        let (device, call, reference) = (self.0.clone(), call.clone(), reference.clone());
        pool::run(move || device.fetch_artefact(&call, &reference, limit)).await
    }

    /// Streams an encrypted UCS into an owned staged writer.
    ///
    /// The caller can publish the staged output after the verified receipt.
    ///
    /// # Errors
    /// As [`blocking::Device::fetch_encrypted_ucs_to`].
    pub async fn fetch_encrypted_ucs_to(
        &self,
        call: &Call,
        expected: &bigip_call::DeviceIdentity,
        reference: &ArtefactRef,
        limit: u64,
        mut output: impl Write + Send + 'static,
    ) -> Result<EncryptedUcsReceipt, Error> {
        if self.0.place() == Place::Caller {
            return self
                .0
                .fetch_encrypted_ucs_to(call, expected, reference, limit, &mut output);
        }
        let (device, call, expected, reference) = (
            self.0.clone(),
            call.clone(),
            expected.clone(),
            reference.clone(),
        );
        pool::run(move || {
            device.fetch_encrypted_ucs_to(&call, &expected, &reference, limit, &mut output)
        })
        .await
    }

    /// Fetches a snapshot and makes a read-only archive source from its verified bytes.
    ///
    /// # Errors
    /// As [`blocking::Device::artefact_archive`].
    pub async fn artefact_archive(
        &self,
        call: &Call,
        reference: &ArtefactRef,
        limit: u64,
    ) -> Result<bigip_driver_archive::ArchiveDriver<crate::transport::Connection>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.artefact_archive(call, reference, limit);
        }
        let (device, call, reference) = (self.0.clone(), call.clone(), reference.clone());
        pool::run(move || device.artefact_archive(&call, &reference, limit)).await
    }

    /// Probes the supplied credential for the account of the management connection.
    /// # Errors
    /// As [`blocking::Device::first_contact`].
    pub async fn first_contact(
        &self,
        call: &Call,
        current: &crate::secret::SecretToken,
    ) -> Result<crate::baseline::first_contact::CredentialState, Error> {
        if self.0.place() == Place::Caller {
            return self.0.first_contact(call, current);
        }
        let (device, call, current) = (self.0.clone(), call.clone(), current.clone());
        pool::run(move || device.first_contact(&call, &current)).await
    }

    /// Drafts an expired management password replacement. No I/O.
    /// # Errors
    /// As [`blocking::Device::first_contact_password`].
    pub fn first_contact_password(
        &self,
        current: crate::secret::SecretToken,
        replacement: crate::secret::SecretToken,
        request_id: Option<&str>,
    ) -> Result<super::Transaction, Error> {
        self.0
            .first_contact_password(current, replacement, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads local baseline readiness from the device.
    ///
    /// # Errors
    /// As [`blocking::Device::baseline_readiness`].
    pub async fn baseline_readiness(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::Readiness, Error> {
        if self.0.place() == Place::Caller {
            return self.0.baseline_readiness(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.baseline_readiness(&call)).await
    }

    /// Reads whether the device and the services of one purpose are ready.
    ///
    /// # Errors
    /// As [`blocking::Device::service_readiness`].
    pub async fn service_readiness(
        &self,
        call: &Call,
        purpose: crate::baseline::services::Purpose,
    ) -> Result<crate::baseline::services::ServiceReadiness, Error> {
        if self.0.place() == Place::Caller {
            return self.0.service_readiness(call, purpose);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.service_readiness(&call, purpose)).await
    }

    /// Reads this endpoint's view of a `ConfigSync` group.
    ///
    /// # Errors
    /// As [`blocking::Device::config_sync_group`].
    pub async fn config_sync_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<crate::baseline::ha::GroupStatus, Error> {
        if self.0.place() == Place::Caller {
            return self.0.config_sync_group(call, group);
        }
        let (device, call, group) = (self.0.clone(), call.clone(), group.to_owned());
        pool::run(move || device.config_sync_group(&call, &group)).await
    }

    /// Reads the status fields of the running licence report.
    ///
    /// # Errors
    /// As [`blocking::Device::license_status`].
    pub async fn license_status(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::LicenseStatus, Error> {
        if self.0.place() == Place::Caller {
            return self.0.license_status(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.license_status(&call)).await
    }

    /// Reads the device's Declarative Onboarding extension and schema range.
    ///
    /// # Errors
    /// As [`blocking::Device::onboarding_extension`].
    pub async fn onboarding_extension(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::onboarding::Extension, Error> {
        if self.0.place() == Place::Caller {
            return self.0.onboarding_extension(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.onboarding_extension(&call)).await
    }

    /// Previews device-wide Declarative Onboarding scope and possible restores.
    ///
    /// # Errors
    /// As [`blocking::Device::onboarding_preview`].
    pub async fn onboarding_preview(
        &self,
        call: &Call,
        desired: &Json,
    ) -> Result<crate::baseline::onboarding::Preview, Error> {
        if self.0.place() == Place::Caller {
            return self.0.onboarding_preview(call, desired);
        }
        let (device, call, desired) = (self.0.clone(), call.clone(), desired.clone());
        pool::run(move || device.onboarding_preview(&call, &desired)).await
    }

    /// Creates a journalled device transaction for Declarative Onboarding.
    ///
    /// # Errors
    /// As [`blocking::Device::onboarding_deployment`].
    pub fn onboarding_deployment(
        &self,
        reviewed: &Json,
        document: crate::secret::SecretToken,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .onboarding_deployment(reviewed, document, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the result of one DO task on this device.
    ///
    /// # Errors
    /// As [`blocking::Device::onboarding_task`].
    pub async fn onboarding_task(
        &self,
        call: &Call,
        id: &crate::baseline::onboarding::TaskId,
    ) -> Result<crate::baseline::onboarding::Task, Error> {
        if self.0.place() == Place::Caller {
            return self.0.onboarding_task(call, id);
        }
        let (device, call, id) = (self.0.clone(), call.clone(), id.clone());
        pool::run(move || device.onboarding_task(&call, &id)).await
    }

    /// The version and the build of the device, to see whether it answers.
    ///
    /// # Errors
    /// As [`blocking::Device::identity`].
    pub async fn identity(&self, call: &Call) -> Result<DeviceIdentity, Error> {
        if self.0.place() == Place::Caller {
            return self.0.identity(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.identity(&call)).await
    }

    /// What the account of the first connection can see and change.
    ///
    /// # Errors
    /// As [`blocking::Device::access`].
    pub async fn access(&self, call: &Call) -> Result<Option<Access>, Error> {
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.access(&call)).await
    }

    /// Loads objects.
    ///
    /// # Errors
    /// As [`blocking::Device::load`].
    pub async fn load(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        let read = read.into();
        if self.0.place() == Place::Caller {
            return self.0.load(call, read);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.load(&call, read)).await
    }

    /// Loads objects from the device, and the caches keep the answer.
    ///
    /// # Errors
    /// As [`blocking::Device::load_fresh`].
    pub async fn load_fresh(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        self.load_kept(call, read, Duration::ZERO).await
    }

    /// Loads objects, with kept answers that are less than `max_age` old.
    ///
    /// # Errors
    /// As [`blocking::Device::load_kept`].
    pub async fn load_kept(
        &self,
        call: &Call,
        read: impl Into<Read>,
        max_age: Duration,
    ) -> Result<View, Error> {
        let read = read.into();
        if self.0.place() == Place::Caller {
            return self.0.load_kept(call, read, max_age);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.load_kept(&call, read, max_age)).await
    }

    /// The key of each object of a kind, without its settings.
    ///
    /// # Errors
    /// As [`blocking::Device::names`].
    pub async fn names(&self, call: &Call, kind: &str) -> Result<Vec<ObjectRef>, Error> {
        self.names_kept(call, kind, Duration::MAX).await
    }

    /// As [`Self::names`], and the device answers.
    ///
    /// # Errors
    /// As [`blocking::Device::names_fresh`].
    pub async fn names_fresh(&self, call: &Call, kind: &str) -> Result<Vec<ObjectRef>, Error> {
        self.names_kept(call, kind, Duration::ZERO).await
    }

    /// As [`Self::names`], with answers that are less than `max_age` old.
    ///
    /// # Errors
    /// As [`blocking::Device::names_kept`].
    pub async fn names_kept(
        &self,
        call: &Call,
        kind: &str,
        max_age: Duration,
    ) -> Result<Vec<ObjectRef>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.names_kept(call, kind, max_age);
        }
        let (device, call, kind) = (self.0.clone(), call.clone(), kind.to_owned());
        pool::run(move || device.names_kept(&call, &kind, max_age)).await
    }

    /// What each cache in the driver holds.
    ///
    /// # Errors
    /// As [`blocking::Device::caches`].
    pub async fn caches(&self) -> Result<Vec<CacheStatus>, Error> {
        let device = self.0.clone();
        pool::run(move || device.caches()).await
    }

    /// Empties each cache of the device. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::clear_caches`].
    pub fn clear_caches(&self) -> Result<(), Error> {
        self.0.clear_caches()
    }

    /// The key of a kind that the program does not know. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::key`].
    pub fn key(&self, kind: &str, path: &str) -> Result<ObjectRef, Error> {
        self.0.key(kind, path)
    }

    /// Creates a device transaction for a single module's provisioning level.
    /// No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::provisioning`].
    pub fn provisioning(
        &self,
        module: &str,
        level: crate::baseline::ProvisionLevel,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .provisioning(module, level, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads management DNS or NTP through its tmsh singleton.
    ///
    /// # Errors
    /// As [`blocking::Device::network_settings`].
    pub async fn network_settings(
        &self,
        call: &Call,
        service: crate::baseline::network::Service,
    ) -> Result<crate::baseline::network::Settings, Error> {
        if self.0.place() == Place::Caller {
            return self.0.network_settings(call, service);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.network_settings(&call, service)).await
    }

    /// Drafts replacements of the supplied management DNS or NTP lists.
    ///
    /// # Errors
    /// As [`blocking::Device::network_baseline`].
    pub fn network_baseline(
        &self,
        settings: &crate::baseline::network::Settings,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .network_baseline(settings, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads one VLAN, self IP or route by the identity of `object`.
    ///
    /// # Errors
    /// As [`blocking::Device::network_object`].
    pub async fn network_object(
        &self,
        call: &Call,
        object: &crate::baseline::network_objects::NetworkObject,
    ) -> Result<crate::baseline::network_objects::Observed, Error> {
        if self.0.place() == Place::Caller {
            return self.0.network_object(call, object);
        }
        let (device, call, object) = (self.0.clone(), call.clone(), object.clone());
        pool::run(move || device.network_object(&call, &object)).await
    }

    /// Drafts one VLAN, self IP or route.
    ///
    /// # Errors
    /// As [`blocking::Device::ensure_network_object`].
    pub fn ensure_network_object(
        &self,
        object: &crate::baseline::network_objects::NetworkObject,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .ensure_network_object(object, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads one certificate, key or data group file: its checksum, and never
    /// its content.
    ///
    /// # Errors
    /// As [`blocking::Device::file_object`].
    pub async fn file_object(
        &self,
        call: &Call,
        object: &crate::baseline::file_objects::FileObject,
    ) -> Result<crate::baseline::file_objects::Observed, Error> {
        if self.0.place() == Place::Caller {
            return self.0.file_object(call, object);
        }
        let (device, call, object) = (self.0.clone(), call.clone(), object.clone());
        pool::run(move || device.file_object(&call, &object)).await
    }

    /// Drafts the install or the removal of one file.
    ///
    /// # Errors
    /// As [`blocking::Device::ensure_file_object`].
    pub fn ensure_file_object(
        &self,
        step: &crate::baseline::file_objects::FileStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .ensure_file_object(step, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the licence evidence that a licence step compares.
    ///
    /// # Errors
    /// As [`blocking::Device::license_state`].
    pub async fn license_state(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::license::Observed, Error> {
        if self.0.place() == Place::Caller {
            return self.0.license_state(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.license_state(&call)).await
    }

    /// Drafts a licence activation or reload.
    ///
    /// # Errors
    /// As [`blocking::Device::ensure_license`].
    pub fn ensure_license(
        &self,
        step: &crate::baseline::license::LicenseStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .ensure_license(step, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the trust domain of the device.
    ///
    /// # Errors
    /// As [`blocking::Device::trust_domain`].
    pub async fn trust_domain(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::trust::Observed, Error> {
        if self.0.place() == Place::Caller {
            return self.0.trust_domain(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.trust_domain(&call)).await
    }

    /// Drafts the addition of one peer to the trust domain.
    ///
    /// # Errors
    /// As [`blocking::Device::ensure_trusted_peer`].
    pub fn ensure_trusted_peer(
        &self,
        peer: &crate::baseline::trust::AddPeer,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .ensure_trusted_peer(peer, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Drafts the removal of one peer from the trust domain.
    ///
    /// # Errors
    /// As [`blocking::Device::remove_trusted_peer`].
    pub fn remove_trusted_peer(
        &self,
        peer: &crate::baseline::trust::RemovePeer,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .remove_trusted_peer(peer, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the device groups and the members of the trust domain.
    ///
    /// # Errors
    /// As [`blocking::Device::device_groups`].
    pub async fn device_groups(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::device_groups::Observed, Error> {
        if self.0.place() == Place::Caller {
            return self.0.device_groups(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.device_groups(&call)).await
    }

    /// Drafts the creation, change or removal of one device group.
    ///
    /// # Errors
    /// As [`blocking::Device::change_device_group`].
    pub fn change_device_group(
        &self,
        step: &crate::baseline::device_groups::GroupStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .change_device_group(step, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the settings of each floating traffic group, and the devices that
    /// can take one.
    ///
    /// # Errors
    /// As [`blocking::Device::traffic_groups`].
    pub async fn traffic_groups(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::traffic_groups::Observed, Error> {
        if self.0.place() == Place::Caller {
            return self.0.traffic_groups(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.traffic_groups(&call)).await
    }

    /// Drafts the creation, change or removal of one traffic group.
    ///
    /// # Errors
    /// As [`blocking::Device::change_traffic_group`].
    pub fn change_traffic_group(
        &self,
        step: &crate::baseline::traffic_groups::TrafficGroupStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .change_traffic_group(step, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the failover mode and the state of each traffic group.
    ///
    /// # Errors
    /// As [`blocking::Device::failover_state`].
    pub async fn failover_state(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::failover::Observed, Error> {
        if self.0.place() == Place::Caller {
            return self.0.failover_state(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.failover_state(&call)).await
    }

    /// Drafts one failover command.
    ///
    /// # Errors
    /// As [`blocking::Device::change_failover`].
    pub fn change_failover(
        &self,
        step: &crate::baseline::failover::FailoverStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .change_failover(step, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Drafts a reset of the counters of one object.
    ///
    /// # Errors
    /// As [`blocking::Device::reset_counters`].
    pub fn reset_counters(
        &self,
        reset: &crate::baseline::counters::CounterReset,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .reset_counters(reset, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the staged image and boot volume inventory through tmsh.
    ///
    /// # Errors
    /// As [`blocking::Device::software_inventory`].
    pub async fn software_inventory(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::software::Inventory, Error> {
        if self.0.place() == Place::Caller {
            return self.0.software_inventory(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.software_inventory(&call)).await
    }

    /// Checks a boot or rollback without sending a reboot.
    ///
    /// # Errors
    /// The carrier cannot establish the platform or the reviewed transition is stale.
    pub async fn preview_software_boot(
        &self,
        call: &Call,
        request: &crate::baseline::software_boot::Switch,
    ) -> Result<crate::baseline::software_boot::Evidence, Error> {
        if self.0.place() == Place::Caller {
            return self.0.preview_software_boot(call, request);
        }
        let (device, call, request) = (self.0.clone(), call.clone(), request.clone());
        pool::run(move || device.preview_software_boot(&call, &request)).await
    }

    /// Drafts a checked boot or rollback using an explicit request identity.
    #[must_use]
    pub fn software_boot(
        &self,
        request: &crate::baseline::software_boot::Switch,
        request_id: &str,
    ) -> Transaction {
        Transaction(Arc::new(Mutex::new(
            self.0.software_boot(request, request_id),
        )))
    }

    /// Drafts an install of a staged ISO on an inactive volume.
    ///
    /// # Errors
    /// As [`blocking::Device::software_install`].
    pub fn software_install(
        &self,
        image: &str,
        sha256: &str,
        volume: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .software_install(image, sha256, volume, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Queries the installed iControl LX and iApps LX package inventory.
    ///
    /// # Errors
    /// As [`blocking::Device::extension_packages`].
    pub async fn extension_packages(
        &self,
        call: &Call,
    ) -> Result<Vec<crate::baseline::extensions::Package>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.extension_packages(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.extension_packages(&call)).await
    }

    /// Makes a device baseline transaction for a staged or installed LX package.
    #[must_use]
    pub fn extension_package(
        &self,
        action: &crate::baseline::extensions::Action,
        request_id: Option<&str>,
    ) -> Transaction {
        Transaction(Arc::new(Mutex::new(
            self.0.extension_package(action, request_id),
        )))
    }

    /// Makes an install or upgrade transaction for a staged RPM with a known SHA-256 digest.
    ///
    /// # Errors
    /// A removal action cannot take a staged digest.
    pub fn extension_package_with_digest(
        &self,
        action: &crate::baseline::extensions::Action,
        digest: &crate::files::Digest,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let transaction = self
            .0
            .extension_package_with_digest(action, digest, request_id)?;
        Ok(Transaction(Arc::new(Mutex::new(transaction))))
    }

    /// Reads an iApps LX template or workload block.
    ///
    /// # Errors
    /// As [`blocking::Device::iapps_lx_block`].
    pub async fn iapps_lx_block(
        &self,
        call: &Call,
        id: &crate::application::iapps_lx::BlockId,
    ) -> Result<Option<crate::application::iapps_lx::Block>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.iapps_lx_block(call, id);
        }
        let (device, call, id) = (self.0.clone(), call.clone(), id.clone());
        pool::run(move || device.iapps_lx_block(&call, &id)).await
    }

    /// Lists the visible iApps LX templates and workload blocks.
    ///
    /// # Errors
    /// As [`blocking::Device::iapps_lx_blocks`].
    pub async fn iapps_lx_blocks(
        &self,
        call: &Call,
    ) -> Result<Vec<crate::application::iapps_lx::Block>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.iapps_lx_blocks(call);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.iapps_lx_blocks(&call)).await
    }

    /// Drafts creation of an unbound block from a reviewed iApps LX template. No I/O.
    ///
    /// # Errors
    /// As in the blocking device API.
    pub fn iapps_lx_creation(
        &self,
        name: &str,
        template: &crate::application::iapps_lx::ReviewedTemplate,
        inputs: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .iapps_lx_creation(name, template, inputs, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Drafts replacement of inputs of an existing iApps LX block. No I/O.
    ///
    /// # Errors
    /// As in the blocking device API.
    pub fn iapps_lx_input_update(
        &self,
        id: &crate::application::iapps_lx::BlockId,
        inputs: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .iapps_lx_input_update(id, inputs, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Plans deactivation or deletion of one iApps LX workload block.
    ///
    /// # Errors
    /// As [`blocking::Device::iapps_lx_retirement`].
    pub fn iapps_lx_retirement(
        &self,
        id: &crate::application::iapps_lx::BlockId,
        retirement: crate::application::iapps_lx::Retirement,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .iapps_lx_retirement(id, retirement, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Plans one checked transition of an existing iApps LX workload.
    ///
    /// # Errors
    /// As in the blocking device API.
    pub fn iapps_lx_lifecycle(
        &self,
        id: &crate::application::iapps_lx::BlockId,
        action: crate::application::iapps_lx::Lifecycle,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .iapps_lx_lifecycle(id, action, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Reads the iApp service and its known folder.
    ///
    /// # Errors
    /// As [`blocking::Device::iapp_service`].
    pub async fn iapp_service(
        &self,
        call: &Call,
        name: &crate::application::iapps::Name,
    ) -> Result<Option<crate::application::iapps::Service>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.iapp_service(call, name);
        }
        let (device, call, name) = (self.0.clone(), call.clone(), name.clone());
        pool::run(move || device.iapp_service(&call, &name)).await
    }

    /// Who last wrote the iApp service, when the journal proves it.
    ///
    /// # Errors
    /// As [`blocking::Device::iapp_last_writer`].
    pub async fn iapp_last_writer(
        &self,
        call: &Call,
        name: &crate::application::iapps::Name,
    ) -> Result<Option<bigip_execution::LastWriter>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.iapp_last_writer(call, name);
        }
        let (device, call, name) = (self.0.clone(), call.clone(), name.clone());
        pool::run(move || device.iapp_last_writer(&call, &name)).await
    }

    /// Who last wrote the iApps LX block, when the journal proves it.
    ///
    /// # Errors
    /// As [`blocking::Device::iapps_lx_last_writer`].
    pub async fn iapps_lx_last_writer(
        &self,
        call: &Call,
        id: &crate::application::iapps_lx::BlockId,
    ) -> Result<Option<bigip_execution::LastWriter>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.iapps_lx_last_writer(call, id);
        }
        let (device, call, id) = (self.0.clone(), call.clone(), id.clone());
        pool::run(move || device.iapps_lx_last_writer(&call, &id)).await
    }

    /// Reads the generation and prerequisites of an installed iApp template.
    ///
    /// # Errors
    /// As [`blocking::Device::iapp_template`].
    pub async fn iapp_template(
        &self,
        call: &Call,
        name: &crate::application::iapps::Name,
    ) -> Result<Option<crate::application::iapps::Template>, Error> {
        if self.0.place() == Place::Caller {
            return self.0.iapp_template(call, name);
        }
        let (device, call, name) = (self.0.clone(), call.clone(), name.clone());
        pool::run(move || device.iapp_template(&call, &name)).await
    }

    /// Creates a checked deployment transaction for a vacant classic iApp service.
    ///
    /// # Errors
    /// As [`blocking::Device::iapp_creation`].
    pub fn iapp_creation(
        &self,
        name: &crate::application::iapps::Name,
        template: &crate::application::iapps::ReviewedTemplate,
        parameters: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .iapp_creation(name, template, parameters, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Drafts reconfiguration of an existing classic iApp.
    ///
    /// # Errors
    /// As [`blocking::Device::iapp_reconfiguration`].
    pub fn iapp_reconfiguration(
        &self,
        name: &crate::application::iapps::Name,
        template: &crate::application::iapps::ReviewedTemplate,
        parameters: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .iapp_reconfiguration(name, template, parameters, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Creates an irreversible retirement transaction for a classic iApp.
    ///
    /// # Errors
    /// As [`blocking::Device::iapp_retirement`].
    pub fn iapp_retirement(
        &self,
        name: &crate::application::iapps::Name,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .iapp_retirement(name, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Plans a Declarative API workload deployment. No I/O.
    ///
    /// # Errors
    /// Returns the validation error of the blocking device.
    pub fn declared_workload(
        &self,
        declaration: &crate::application::declared::Declaration,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .declared_workload(declaration, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Plans retirement of one Declarative API application. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::declared_retirement`].
    pub fn declared_retirement(
        &self,
        application: &crate::application::declared::ApplicationPath,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .declared_retirement(application, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Plans the deployment of one tenant of an AS3 declaration. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::as3_workload`].
    #[cfg(feature = "document-types")]
    pub fn as3_workload(
        &self,
        declaration: &crate::application::as3::Declaration,
        tenant: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .as3_workload(declaration, tenant, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Plans the removal of an AS3 tenant. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::as3_retirement`].
    #[cfg(feature = "document-types")]
    pub fn as3_retirement(
        &self,
        tenant: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .as3_retirement(tenant, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Renders a template of FAST on the device.
    ///
    /// # Errors
    /// As [`blocking::Device::fast_render`].
    #[cfg(feature = "document-types")]
    pub async fn fast_render(
        &self,
        call: &Call,
        request: &crate::application::fast::deployment::RenderRequest,
    ) -> Result<crate::application::fast::deployment::Rendered, Error> {
        let (device, call, request) = (self.0.clone(), call.clone(), request.clone());
        pool::run(move || device.fast_render(&call, &request)).await
    }

    /// Plans the deployment of an application that FAST rendered. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::fast_workload`].
    #[cfg(feature = "document-types")]
    pub fn fast_workload(
        &self,
        rendered: &crate::application::fast::deployment::Rendered,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .fast_workload(rendered, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Plans the removal of one application of FAST. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::fast_retirement`].
    #[cfg(feature = "document-types")]
    pub fn fast_retirement(
        &self,
        tenant: &str,
        application: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .fast_retirement(tenant, application, owner, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// Makes a checked transaction from a native workload bound to this device.
    ///
    /// # Errors
    /// As [`blocking::Device::workload`].
    pub fn workload(
        &self,
        workload: &crate::application::native::Workload,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.0
            .workload(workload, request_id)
            .map(|tx| Transaction(Arc::new(Mutex::new(tx))))
    }

    /// A transaction. No I/O.
    #[must_use]
    pub fn transaction(&self, request_id: Option<&str>) -> Transaction {
        Transaction(Arc::new(Mutex::new(self.0.transaction(request_id))))
    }

    /// Records ownership claims of existing objects, with no change to their
    /// fields.
    ///
    /// # Errors
    /// As [`blocking::Device::adopt`].
    pub async fn adopt(
        &self,
        call: &Call,
        keys: Vec<ObjectRef>,
        adoption: blocking::Adoption,
        expected: Option<View>,
    ) -> Result<Vec<bigip_execution::Claim>, Error> {
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.adopt(&call, &keys, &adoption, expected.as_ref())).await
    }

    /// The ownership claim of each key. Reads the store only.
    ///
    /// # Errors
    /// As [`blocking::Device::claims`].
    pub fn claims(&self, keys: &[ObjectRef]) -> Result<Vec<Option<bigip_execution::Claim>>, Error> {
        self.0.claims(keys)
    }

    /// Ends the management of objects by their owner.
    ///
    /// # Errors
    /// As [`blocking::Device::relinquish`].
    pub fn relinquish(
        &self,
        keys: &[ObjectRef],
        adoption: &blocking::Adoption,
    ) -> Result<Vec<bigip_execution::Claim>, Error> {
        self.0.relinquish(keys, adoption)
    }
}
