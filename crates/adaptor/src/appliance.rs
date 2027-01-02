// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One device: its sources, its routes for writes and its capability records.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use bigip_call::clock::Instant;
use bigip_call::{Call, Class, Problem};
use bigip_object::{Kind, ObjectRef, Observation, Presence, Value};
use bigip_planner::{Edit, parents, plan_with};

use crate::access::Access;
use crate::cache::Changes;
use crate::files::{
    FileSession, Permit, Transfer,
    artefact::{Artefact, ArtefactRef},
};
use crate::port::{ChangeSet, Need, Transactions, Unit};
use crate::{Bound, DeviceIdentity, Preview, Read, Source, View, load};

/// Evidence that a route can carry an operation on a build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capability {
    /// The kind, such as `ltm/pool`.
    pub kind: String,
    /// The operation, such as `set-member-field`.
    pub operation: String,
    /// The route.
    pub route: String,
    /// The version of the device.
    pub version: String,
    /// The build, where the evidence holds only for one build.
    pub build: Option<String>,
}

impl Capability {
    /// True when the record is for the need, on some version of the device.
    pub(crate) fn covers(&self, need: &Need) -> bool {
        self.route == need.route && self.operation == need.operation && self.kind == need.kind
    }

    /// True when the record is for this software. A record without a build is for
    /// each build of its version.
    fn is_for(&self, identity: &DeviceIdentity) -> bool {
        self.version == identity.version
            && self
                .build
                .as_ref()
                .is_none_or(|build| *build == identity.build)
    }
}

/// The capability records of the routes of the adaptor, from the capability
/// part of the catalogue. A lab run adds evidence, and a review accepts it.
#[must_use]
pub fn capabilities() -> Vec<Capability> {
    crate::catalogue()
        .capabilities()
        .into_iter()
        .filter_map(|record| {
            Some(Capability {
                kind: record.kind.into(),
                operation: record.operation.into(),
                route: record.route?.into(),
                version: record.version.into(),
                build: record.build.map(Into::into),
            })
        })
        .collect()
}

/// A route for writes: the codec, and the source that proves the identity.
#[derive(Clone)]
pub struct Writes {
    /// The transactions of the codec.
    pub transactions: Arc<dyn Transactions>,
    /// The source of the same codec, for fresh reads and the identity.
    pub source: Arc<dyn Source>,
}

impl std::fmt::Debug for Writes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Writes")
    }
}

/// Reads the access of the account of a session, one time.
pub type AccessReader = Arc<dyn Fn(&Call) -> Result<Access, Problem> + Send + Sync>;

/// One device.
#[derive(Clone)]
pub struct Appliance {
    authority: String,
    reads: Bound,
    writes: Option<Writes>,
    capabilities: Vec<Capability>,
    access: Arc<OnceLock<Access>>,
    reader: Option<AccessReader>,
    files: Option<FileSession>,
    changes: Changes,
    first_contact: Option<crate::baseline::first_contact::Probe>,
    without_as3: Arc<Mutex<Option<Instant>>>,
}

impl std::fmt::Debug for Appliance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Appliance")
            .field("authority", &self.authority)
            .finish_non_exhaustive()
    }
}

/// How long a device without AS3 counts as one without a new read.
const WITHOUT_AS3: Duration = Duration::from_mins(10);

/// What AS3 on the device means for the native changes of a plan.
#[derive(Clone, Debug, Default)]
pub struct As3Partitions {
    pub blockers: Vec<Problem>,
    pub warnings: Vec<Problem>,
}

/// Fresh evidence for an ownership check through the writer's account.
fn ownership_observation(
    call: &Call,
    authority: &str,
    writes: &Writes,
    key: &ObjectRef,
) -> Result<Option<Observation>, Problem> {
    let read = Read::key(key.clone());
    let view = crate::read_with(&call.fresh(), authority, writes.source.as_ref(), &read)?;
    match view.observation(key) {
        Some(found) if found.presence == Presence::Present => Ok(Some(found.clone())),
        Some(found) if found.presence == Presence::Absent => Ok(None),
        // The device does not have the service that answers.
        Some(_) => Err(Problem::new(
            Class::Unsupported,
            "bigip.rest.no-kind",
            "no service answers",
        )),
        None => Err(Problem::new(
            Class::Integrity,
            "bigip.rest.reply",
            "the read has no proof",
        )),
    }
}

fn as3_owns_partition(observation: Option<Observation>) -> Result<bool, Problem> {
    use bigip_planner::as3::{STATE, Stored};

    let Some(observation) = observation else {
        return Ok(false);
    };
    let stored: Stored = engine_evidence(&observation, STATE)?;
    match stored.lock_key.as_deref() {
        Some(key) if !key.is_empty() => Ok(true),
        None if stored.partition
            && stored.declaration.is_none()
            && stored.applications.is_empty() =>
        {
            Ok(false)
        }
        _ => Err(missing_engine_evidence(&observation.key)),
    }
}

/// Whether a repeat gives the same: the route or the account cannot ask AS3. A
/// refused login counts only after another read of the same session.
fn cannot_ask(problem: &Problem, has_session: bool) -> bool {
    match problem.class {
        Class::Unsupported | Class::Denied => true,
        Class::Unauthenticated => has_session,
        _ => false,
    }
}

/// The fields that an object has from its parent, by object.
pub type Following = BTreeMap<ObjectRef, BTreeSet<Box<str>>>;

/// What a load reads for a preview besides the baseline.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The software of the device, if a record that the change needs is for one
    /// build.
    pub software: Option<DeviceIdentity>,
    /// The parents of the profiles and monitors that the change deletes, and of
    /// those with a changed field.
    pub parents: Vec<Observation>,
    /// The fields of each deleted profile that have the value of its parent and
    /// no own one, if the device shows them.
    pub following: Following,
    /// Why the device must not have a copy of a WAF policy, if the change makes
    /// one.
    pub waf_sync: Option<Problem>,
}

impl Appliance {
    /// A device with a source for reads, and optionally a route for writes.
    #[must_use]
    pub fn new(authority: &str, reads: Bound, writes: Option<Writes>) -> Self {
        Self {
            authority: authority.into(),
            reads,
            writes,
            capabilities: capabilities(),
            access: Arc::new(OnceLock::new()),
            reader: None,
            files: None,
            changes: Changes::default(),
            first_contact: None,
            without_as3: Arc::default(),
        }
    }

    /// The same appliance, for a session with this access. `qualify` then
    /// refuses an operation that the roles of the account do not permit.
    #[must_use]
    pub fn with_access(&self, access: Access) -> Self {
        Self {
            access: Arc::new(OnceLock::from(access)),
            ..self.clone()
        }
    }

    /// The same appliance, with a reader of the access of the account. The
    /// first `qualify` reads it, and the appliance keeps it.
    #[must_use]
    pub fn with_access_reader(&self, reader: AccessReader) -> Self {
        Self {
            access: Arc::new(OnceLock::new()),
            reader: Some(reader),
            ..self.clone()
        }
    }

    /// The access of the session, when it was read.
    #[must_use]
    pub fn access(&self) -> Option<&Access> {
        self.access.get()
    }

    /// The access of the session: read one time through the reader, if the
    /// appliance has one.
    ///
    /// # Errors
    /// The problem of the reader.
    pub fn session_access(&self, call: &Call) -> Result<Option<&Access>, Problem> {
        if let Some(access) = self.access.get() {
            return Ok(Some(access));
        }
        let Some(reader) = &self.reader else {
            return Ok(None);
        };
        let access = reader(call)?;
        Ok(Some(self.access.get_or_init(|| access)))
    }

    /// The version and the build of the device, from the source of the reads.
    ///
    /// # Errors
    /// `unavailable` for a device that does not answer, and `unsupported` for
    /// an archive or a source of the customer.
    pub fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        match &self.reads {
            Bound::Codec(source) => source.identity(call),
            Bound::Observations(source) => Err(Problem::new(
                Class::Unsupported,
                "bigip.archive.identity",
                format!("the source {} has no live identity", source.name()),
            )),
        }
    }

    /// Attaches a probe for the account of the management connection.
    #[must_use]
    pub fn with_first_contact(mut self, probe: crate::baseline::first_contact::Probe) -> Self {
        self.first_contact = Some(probe);
        self
    }

    /// Reads the bootstrap credential state through the configured REST connection.
    /// # Errors
    /// No REST connection with an account, or a problem of the protected probe.
    pub fn first_contact(
        &self,
        call: &Call,
        current: &bigip_call::secret::SecretToken,
    ) -> Result<crate::baseline::first_contact::CredentialState, Problem> {
        let probe = self.first_contact.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.connection.carrier",
                "no REST driver has an account for first contact",
            )
            .operation("baseline.first-contact")
            .device(&self.authority)
        })?;
        probe.inspect(call, current)
    }

    /// Drafts an expired-password replacement bound to this management origin.
    /// # Errors
    /// No configured bootstrap connection or invalid versioned references.
    pub fn first_contact_password(
        &self,
        current: bigip_call::secret::SecretToken,
        replacement: bigip_call::secret::SecretToken,
    ) -> Result<[Edit; 3], Problem> {
        self.first_contact
            .as_ref()
            .ok_or_else(crate::baseline::first_contact::unsupported)?
            .password_edits(current, replacement)
    }

    fn qualify_first_contact(&self, preview: &Preview, edits: &[Edit]) -> Result<Preview, Problem> {
        let baseline = crate::observed(&self.authority, vec![])?;
        let fresh = self.preview(&baseline, edits);
        if fresh.units_for_execution() != preview.units_for_execution() || !fresh.is_ready() {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the first-contact plan changed",
            ));
        }
        let [unit] = fresh.units_for_execution() else {
            return Err(crate::baseline::first_contact::unsupported());
        };
        self.first_contact
            .as_ref()
            .ok_or_else(crate::baseline::first_contact::unsupported)?
            .check_unit(unit)?;
        Ok(fresh)
    }

    /// Attaches file carriers from the same login used to read this appliance's roles.
    #[must_use]
    pub fn with_file_session(mut self, files: FileSession) -> Self {
        self.files = Some(files);
        self
    }

    /// Sets the record of the writes of the device, which the caches in front of
    /// its reads use. The file operations of this appliance are in it too.
    #[must_use]
    pub fn with_changes(mut self, changes: Changes) -> Self {
        self.changes = changes;
        self
    }

    /// The record of the writes of the device.
    #[must_use]
    pub fn changes(&self) -> &Changes {
        &self.changes
    }

    fn file_session(&self, call: &Call) -> Result<(&FileSession, &Access), Problem> {
        let session = self.files.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.connection.carrier",
                "this device has no authenticated file carrier",
            )
        })?;
        let access = self.session_access(call)?.ok_or_else(|| {
            Problem::new(
                Class::Denied,
                "bigip.access.utility",
                "file operations need the roles of the authenticated connection",
            )
        })?;
        Ok((session, access))
    }

    /// Gets the file transport qualified by the roles of its connection.
    ///
    /// # Errors
    /// No file carrier is attached or its roles could not be read.
    pub fn files(&self, call: &Call) -> Result<Transfer, Problem> {
        let (session, access) = self.file_session(call)?;
        Ok(session.transfer(access).watched_by(&self.changes))
    }

    /// Reads statistics for the objects of `kind` in this device's loaded view.
    ///
    /// # Errors
    /// A view for another authority, a kind with no available statistics driver,
    /// or a problem of the selected driver.
    pub fn statistics(
        &self,
        call: &Call,
        view: &View,
        kind: &Kind,
    ) -> Result<crate::stats::Facet, Problem> {
        if view.authority() != self.authority() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "statistics require a view of the same authority",
            ));
        }
        let unsupported = || {
            crate::stats::unsupported(format!(
                "no statistics route for {kind} on {}",
                self.authority()
            ))
        };
        let source = match &self.reads {
            Bound::Codec(source) => source,
            Bound::Observations(_) => &self.writes.as_ref().ok_or_else(unsupported)?.source,
        };
        let joined = source
            .read_statistics(call, view, kind)?
            .ok_or_else(unsupported)?;
        Ok(crate::stats::Facet::new(view, joined))
    }

    /// Runs an approved artefact command once and records the resulting file identity.
    ///
    /// # Errors
    /// No qualified file session, a refused command, or a file whose content could not be verified.
    pub fn make_artefact(
        &self,
        call: &Call,
        request: &Artefact,
        permit: impl Into<Permit>,
    ) -> Result<ArtefactRef, Problem> {
        let (session, access) = self.file_session(call)?;
        let _writes = self.changes.during("artefact");
        session.make(call, request, access, permit.into())
    }

    /// Saves the running configuration of the named partitions.
    ///
    /// # Errors
    /// No partition or `Common`, a partition that the roles of the account do
    /// not cover, or a problem of the driver.
    pub fn save_partitions(
        &self,
        call: &Call,
        partitions: &BTreeSet<Box<str>>,
    ) -> Result<(), Problem> {
        let (session, access) = self.file_session(call)?;
        let _writes = self.changes.during("save");
        session.save(call, access, partitions)
    }

    /// The authority.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The same appliance, with reads from another source. Writes keep their
    /// route.
    #[must_use]
    pub fn with_reads(&self, reads: Bound) -> Self {
        Self {
            reads,
            ..self.clone()
        }
    }

    /// The route of writes, if the device has one.
    #[must_use]
    pub fn writes(&self) -> Option<&Writes> {
        self.writes.as_ref()
    }

    fn live_source(&self) -> Option<&dyn Source> {
        self.writes
            .as_ref()
            .map(|writes| writes.source.as_ref())
            .or(match &self.reads {
                Bound::Codec(source) => Some(source.as_ref()),
                Bound::Observations(_) => None,
            })
    }

    /// Reads the running device's licence report through a live driver.
    ///
    /// # Errors
    /// The problem of the source, or `unsupported` when none reads licences.
    pub fn license_status(&self, call: &Call) -> Result<crate::baseline::LicenseStatus, Problem> {
        call.check()?;
        if let Some(source) = self.live_source()
            && let Some(report) = source.license_status(call)?
        {
            return Ok(report);
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            "no driver reads the device licence report",
        )
        .device(&self.authority))
    }

    /// Reads this endpoint's view of one running `ConfigSync` group.
    ///
    /// # Errors
    /// Invalid group name, missing evidence or a problem from the live driver.
    pub fn config_sync_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<crate::baseline::ha::GroupStatus, Problem> {
        crate::baseline::ha::validate_group(group)?;
        call.check()?;
        if let Some(source) = self.live_source()
            && let Some(report) = source.config_sync_group(call, group)?
        {
            return Ok(report);
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            "no driver reads ConfigSync revisions",
        )
        .device(&self.authority))
    }

    /// Reads the named traffic group's failover state.
    ///
    /// # Errors
    /// The problem of the driver, or no protected failover source.
    pub fn traffic_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<crate::baseline::ha::TrafficStatus, Problem> {
        crate::baseline::ha::validate_group(group)?;
        call.check()?;
        if let Some(source) = self.live_source()
            && let Some(status) = source.traffic_group(call, group)?
        {
            return Ok(status);
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            "no driver reads traffic-group failover state",
        )
        .device(&self.authority))
    }

    /// Reads a fresh native count for a scoped persistence query.
    ///
    /// # Errors
    /// The problem of the driver, incomplete evidence or the absence of a
    /// suitable protected tmsh source.
    pub fn persistence_count(
        &self,
        call: &Call,
        query: &crate::stats::persistence::PersistenceQuery,
    ) -> Result<crate::stats::persistence::PersistenceCount, Problem> {
        query.command()?;
        call.check()?;
        if let Some(source) = self.live_source()
            && let Some(count) = source
                .persistence_count(call, query)
                .map_err(|problem| problem.device(&self.authority))?
        {
            return Ok(count);
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            "no driver reads scoped persistence counts",
        )
        .device(&self.authority))
    }

    /// Reads the serving peer's readiness through its protected sync codec.
    ///
    /// # Errors
    /// The problem of the driver, or no protected readiness source.
    pub fn config_sync_readiness(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::Readiness, Problem> {
        call.check()?;
        if let Some(writer) = self.live_source().and_then(Source::config_sync_writer)
            && let Some(readiness) = writer.baseline_readiness(call)?
        {
            return Ok(readiness);
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.baseline.readiness",
            "no protected ConfigSync source reports readiness",
        )
        .device(&self.authority))
    }

    /// Selects the manual `ConfigSync` writer through a protected live codec.
    ///
    /// # Errors
    /// No protected writer, or no capability record for its software build.
    pub fn qualify_config_sync_writer(
        &self,
        call: &Call,
    ) -> Result<(&dyn crate::baseline::ha::GroupWriter, crate::DeviceIdentity), Problem> {
        use crate::baseline::ha::{PUSH_KIND, PUSH_OPERATION, PUSH_ROUTE};

        let writer = self
            .live_source()
            .and_then(Source::config_sync_writer)
            .ok_or_else(|| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.connection.carrier",
                    "no protected ConfigSync writer",
                )
            })?;
        let identity = writer.identity(call)?;
        if !self.capabilities.iter().any(|record| {
            record.route == PUSH_ROUTE
                && record.kind == PUSH_KIND
                && record.operation == PUSH_OPERATION
                && record.version == identity.version
                && record.build.as_deref() == Some(&identity.build)
        }) {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.qualify.capability",
                "no exact-build capability record for a manual ConfigSync push",
            )
            .device(&self.authority));
        }
        Ok((writer, identity))
    }

    /// Reads the group and folder configuration through the qualified writer's
    /// codec. The normal inventory route may omit synchronization settings.
    ///
    /// # Errors
    /// No qualified writer or incomplete configuration evidence.
    pub fn config_sync_objects(
        &self,
        call: &Call,
        group: ObjectRef,
        folder: ObjectRef,
    ) -> Result<View, Problem> {
        self.config_sync_read(call, &Read::keys([group, folder]))
    }

    /// Reads an exact view through the protected codec qualified for this
    /// member's `ConfigSync` configuration.
    /// # Errors
    /// No qualified codec, or incomplete or refused object evidence.
    pub fn config_sync_read(&self, call: &Call, read: &Read) -> Result<View, Problem> {
        let (writer, _) = self.qualify_config_sync_writer(call)?;
        crate::read_codec(call, &self.authority, writer, read)
    }

    /// Reads the local device baseline readiness through a live driver.
    ///
    /// # Errors
    /// The problem of the source, or `unsupported` when none observes readiness.
    pub fn baseline_readiness(&self, call: &Call) -> Result<crate::baseline::Readiness, Problem> {
        call.check()?;
        if let Some(source) = self.live_source()
            && let Some(report) = source.baseline_readiness(call)?
        {
            return Ok(report);
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.baseline.readiness",
            "no driver observes device baseline readiness",
        )
        .device(&self.authority))
    }

    /// Reads whether the device and the services of one purpose are ready.
    ///
    /// # Errors
    /// The problem of the source, or `unsupported` when none reads services.
    pub fn service_readiness(
        &self,
        call: &Call,
        purpose: crate::baseline::services::Purpose,
    ) -> Result<crate::baseline::services::ServiceReadiness, Problem> {
        let baseline = self.baseline_readiness(call)?;
        let report = match self.live_source() {
            Some(source) => source.service_states(call, purpose.services())?,
            None => None,
        }
        .ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.baseline.readiness",
                "no driver observes device service state",
            )
            .device(&self.authority)
        })?;
        Ok(crate::baseline::services::ServiceReadiness {
            purpose,
            baseline,
            refusal: self.service_refusal(call, &report.refused),
            services: report.states,
        })
    }

    /// The diagnosis for services that the device did not show. The role is
    /// part of the text only, so a failure to read it is not an error.
    fn service_refusal(
        &self,
        call: &Call,
        refused: &std::collections::BTreeSet<crate::baseline::services::Service>,
    ) -> Option<Problem> {
        if refused.is_empty() {
            return None;
        }
        let roles: std::collections::BTreeSet<_> = self
            .session_access(call)
            .ok()
            .flatten()
            .map_or_default(|access| access.roles.values().map(|role| &**role).collect());
        let role = if roles.is_empty() {
            "the role of the account".into()
        } else {
            format!(
                "the role {}",
                roles.into_iter().collect::<Vec<_>>().join(", ")
            )
        };
        let names: Vec<_> = refused.iter().map(|service| service.as_str()).collect();
        let mut problem = Problem::new(
            Class::Denied,
            "bigip.access.not-in-role",
            format!(
                "{role} cannot read the state of {}: the device needs a role with root rights",
                names.join(", ")
            ),
        )
        .device(&self.authority);
        problem.retry = bigip_call::Advice::Never;
        Some(problem)
    }

    /// Returns the Declarative Onboarding read interface on this authority.
    ///
    /// # Errors
    /// `unsupported` if there is no live REST codec.
    pub fn onboarding(
        &self,
    ) -> Result<&dyn crate::baseline::onboarding::OnboardingSource, Problem> {
        self.live_source()
            .and_then(Source::onboarding)
            .ok_or_else(|| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.preview.opaque",
                    "Declarative Onboarding requires an iControl REST source",
                )
                .device(&self.authority)
            })
    }

    /// Reads the iApp service, its template reference and its known folder.
    ///
    /// # Errors
    /// A problem of the codec or an incomplete observation.
    pub fn iapp_service(
        &self,
        call: &Call,
        name: &bigip_application::iapps::Name,
    ) -> Result<Option<bigip_application::iapps::Service>, Problem> {
        let key = ObjectRef::new(bigip_planner::iapps::SERVICE, &name.service());
        self.engine_evidence(call, &key, bigip_planner::iapps::STATE)
    }

    /// Reads the generation and prerequisite evidence of an installed template.
    ///
    /// # Errors
    /// A problem of the codec or an incomplete observation.
    pub fn iapp_template(
        &self,
        call: &Call,
        name: &bigip_application::iapps::Name,
    ) -> Result<Option<bigip_application::iapps::Template>, Problem> {
        let key = ObjectRef::new(bigip_planner::iapps::TEMPLATE, &name.to_string());
        self.engine_evidence(call, &key, bigip_planner::iapps::STATE)
    }

    /// Queries the installed LX package inventory on the live device.
    ///
    /// # Errors
    /// The package manager cannot establish the inventory.
    pub fn extension_packages(
        &self,
        call: &Call,
    ) -> Result<Vec<bigip_planner::baseline::extensions::Package>, Problem> {
        use bigip_planner::baseline::extensions as model;
        let key = model::key();
        self.engine_load(call, &Read::key(key.clone()))?
            .observation(&key)
            .and_then(model::inventory)
            .ok_or_else(|| missing_engine_evidence(&key))
    }

    /// Finds a template or a workload block by its iApps LX UUID.
    ///
    /// # Errors
    /// The problem of the codec, or incomplete evidence about the block.
    pub fn iapps_lx_block(
        &self,
        call: &Call,
        id: &bigip_application::iapps_lx::BlockId,
    ) -> Result<Option<bigip_application::iapps_lx::Block>, Problem> {
        let key = ObjectRef::new(bigip_application::iapps_lx::KIND, &format!("/{id}"));
        self.engine_evidence(call, &key, bigip_application::iapps_lx::STATE)
    }

    /// Lists the visible iApps LX templates and workload blocks.
    ///
    /// # Errors
    /// The problem of the codec, or an incomplete block catalogue.
    pub fn iapps_lx_blocks(
        &self,
        call: &Call,
    ) -> Result<Vec<bigip_application::iapps_lx::Block>, Problem> {
        let view = self.engine_load(call, &Read::kind(bigip_application::iapps_lx::KIND))?;
        view.observations()
            .values()
            .map(|observation| engine_evidence(observation, bigip_application::iapps_lx::STATE))
            .collect()
    }

    /// The objects that a request of a workload engine without a known result
    /// can have made or changed, as the device shows them now. For a new iApps
    /// LX block these are the blocks with its name and its template, because
    /// only the lost answer had its ID.
    ///
    /// # Errors
    /// The problem of the codec, or an incomplete observation.
    pub fn engine_objects(&self, call: &Call, unit: &Unit) -> Result<Vec<Observation>, Problem> {
        use bigip_application::iapps_lx as model;
        if let Some((name, template)) = crate::codec::iapps_lx::new_block(unit) {
            let view = self.engine_load(call, &Read::kind(model::KIND))?;
            let mut found = Vec::new();
            for observation in view.observations().values() {
                let block: model::Block = engine_evidence(observation, model::STATE)?;
                if block.name == name && block.base.as_ref() == Some(&template) {
                    found.push(observation.clone());
                }
            }
            return Ok(found);
        }
        let view = self.engine_load(call, &Read::key(unit.key.clone()))?;
        match view.observation(&unit.key) {
            Some(seen) if seen.presence == Presence::Present => Ok(vec![seen.clone()]),
            Some(seen) if seen.presence == Presence::Absent => Ok(vec![]),
            _ => Err(missing_engine_evidence(&unit.key)),
        }
    }

    /// Compares a request for an AS3 tenant with the device, through the route for
    /// writes.
    ///
    /// # Errors
    /// `unsupported` for a device without a route for writes or without AS3, or
    /// the refusal of AS3.
    pub fn compare_tenant(
        &self,
        call: &Call,
        key: &ObjectRef,
        action: &bigip_planner::as3::Action,
    ) -> Result<bigip_planner::as3::Review, Problem> {
        let writes = self.writes.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "this device has no route for writes, and AS3 compares a declaration only for an account that can deploy it",
            )
            .device(&self.authority)
        })?;
        writes.transactions.compare_tenant(call, key, action)
    }

    /// Renders a template of FAST on the device, through the route for writes.
    ///
    /// # Errors
    /// `unsupported` for a device without a route for writes or without FAST, or
    /// the refusal of FAST.
    #[cfg(feature = "document-types")]
    pub fn render_fast(
        &self,
        call: &Call,
        request: &bigip_application::fast::deployment::RenderRequest,
    ) -> Result<bigip_application::fast::deployment::Rendered, Problem> {
        let writes = self.writes.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "this device has no route for writes, and FAST renders a template only for an account that can deploy it",
            )
            .device(&self.authority)
        })?;
        writes.transactions.render_fast(call, request)
    }

    /// What AS3 on the device means for a native change: a blocker for a partition
    /// with a stored AS3 declaration, and a warning if nothing can ask AS3. The
    /// keys are the tenants, each with an object of the change.
    ///
    /// A device without AS3 gets one read in ten minutes at most, and only for a
    /// change outside of `/Common`.
    #[must_use]
    pub fn as3_partitions(
        &self,
        call: &Call,
        partitions: &BTreeMap<ObjectRef, ObjectRef>,
    ) -> As3Partitions {
        self.read_as3_partitions(call, partitions, false)
    }

    /// Reads the current AS3 ownership of partitions for an exact reviewed
    /// effect, including when a previous read found no AS3 installation.
    #[must_use]
    pub fn fresh_as3_partitions(
        &self,
        call: &Call,
        partitions: &BTreeMap<ObjectRef, ObjectRef>,
    ) -> As3Partitions {
        self.read_as3_partitions(call, partitions, true)
    }

    fn read_as3_partitions(
        &self,
        call: &Call,
        partitions: &BTreeMap<ObjectRef, ObjectRef>,
        fresh: bool,
    ) -> As3Partitions {
        let mut found = As3Partitions::default();
        let Some(writes) = &self.writes else {
            return found;
        };
        let seen = || {
            let seen = self.without_as3.lock();
            seen.unwrap_or_else(PoisonError::into_inner)
        };
        if partitions.is_empty() || !fresh && seen().is_some_and(|at| at.elapsed() < WITHOUT_AS3) {
            return found;
        }
        // AS3 makes this folder when it starts for the first time.
        let folder = ObjectRef::new("sys/folder", "/Common/appsvcs");
        let folder = ownership_observation(call, &self.authority, writes, &folder);
        match folder {
            Ok(None) => {
                *seen() = Some(Instant::now());
                return found;
            }
            Ok(Some(_)) if fresh => *seen() = None,
            _ => {}
        }
        for (tenant, object) in partitions {
            let name = tenant.name.as_deref().unwrap_or_default();
            let has = match &folder {
                Ok(_) => {
                    let status = if fresh {
                        writes
                            .source
                            .as3_partition_owner(&call.fresh(), name.trim_start_matches('/'))
                    } else {
                        Ok(None)
                    };
                    match status {
                        Ok(None) => ownership_observation(call, &self.authority, writes, tenant)
                            .and_then(as3_owns_partition),
                        Ok(Some(owned)) => Ok(owned),
                        Err(problem) => Err(problem),
                    }
                }
                Err(problem) => Err(problem.clone()),
            };
            let problem = match has {
                Ok(false) => continue,
                Ok(true) => Problem::new(
                    Class::Conflict,
                    "bigip.ownership.other",
                    format!(
                        "AS3 has the partition {name}, and deletes each object there that its declaration does not have: change the declaration, not {object}"
                    ),
                ),
                Err(problem) if cannot_ask(&problem, folder.is_ok()) => Problem::new(
                    Class::Invalid,
                    "bigip.preview.as3-unchecked",
                    format!(
                        "the library could not check whether AS3 has the partition {name}. If it does, its next deployment deletes or changes back {object}"
                    ),
                ),
                Err(problem) => Problem::new(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    format!(
                        "the read did not show if AS3 has the partition {name} ({}): load again",
                        problem.code
                    ),
                ),
            };
            let list = if problem.code == "bigip.preview.as3-unchecked" {
                &mut found.warnings
            } else {
                &mut found.blockers
            };
            list.push(problem.target(object.to_string()).device(&self.authority));
        }
        found
    }

    fn engine_evidence<T: serde::de::DeserializeOwned>(
        &self,
        call: &Call,
        key: &ObjectRef,
        field: &str,
    ) -> Result<Option<T>, Problem> {
        let view = self.engine_load(call, &Read::key(key.clone()))?;
        let observation = view
            .observation(key)
            .ok_or_else(|| missing_engine_evidence(key))?;
        if observation.presence == Presence::Absent {
            return Ok(None);
        }
        engine_evidence(observation, field).map(Some)
    }

    /// How long after its send a request of a workload engine can still take
    /// effect. For an iApp service, the device gives the limit of a template
    /// that runs, and the time in the queue comes before it.
    ///
    /// # Errors
    /// The problem of the codec, or a device that does not give its limit.
    pub fn late_engine_request(&self, call: &Call, unit: &Unit) -> Result<Duration, Problem> {
        if unit.route != crate::codec::iapps::ROUTE {
            return Ok(LATE_BLOCK_REQUEST);
        }
        let kind = "sys/scriptd";
        let view = self.engine_load(call, &Read::kind(kind))?;
        let limit = view.observations().values().find_map(|scriptd| {
            match scriptd.field("max-script-run-time").value()? {
                bigip_object::Value::Integer(seconds) => u64::try_from(*seconds).ok(),
                _ => None,
            }
        });
        let limit = limit.ok_or_else(|| missing_engine_evidence(&ObjectRef::new(kind, "")))?;
        Ok(Duration::from_secs(limit).saturating_add(TEMPLATE_QUEUE))
    }

    fn engine_load(&self, call: &Call, read: &Read) -> Result<View, Problem> {
        let writes = self.writes.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                "engine evidence requires a live management connection",
            )
            .device(&self.authority)
        })?;
        load(
            call,
            &self.authority,
            &Bound::Codec(Arc::clone(&writes.source)),
            read,
        )
    }

    /// The key of each object of a kind, sorted. The device answers.
    ///
    /// # Errors
    /// The problem of the driver. `unsupported` for a source of the customer,
    /// which observes keys only.
    pub fn names(&self, call: &Call, kind: &Kind) -> Result<Vec<ObjectRef>, Problem> {
        self.names_with(&call.fresh(), kind)
    }

    /// As [`Self::names`], and a cache can give an answer that is less than
    /// `max_age` old.
    ///
    /// # Errors
    /// As [`Self::names`].
    pub fn names_kept(
        &self,
        call: &Call,
        kind: &Kind,
        max_age: std::time::Duration,
    ) -> Result<Vec<ObjectRef>, Problem> {
        self.names_with(&call.accept_kept(max_age), kind)
    }

    fn names_with(&self, call: &Call, kind: &Kind) -> Result<Vec<ObjectRef>, Problem> {
        match &self.reads {
            Bound::Codec(source) => crate::names(call, source.as_ref(), kind),
            Bound::Observations(_) => Err(Problem::new(
                Class::Unsupported,
                "bigip.load.observations",
                "a source of the customer observes keys, not whole kinds",
            )),
        }
    }

    /// As [`Self::load`], and a cache can give an answer that is less than
    /// `max_age` old. With zero, the device answers and the caches keep the
    /// answer. Never use it for a read that protects a write.
    ///
    /// # Errors
    /// As [`crate::load`].
    pub fn load_kept(
        &self,
        call: &Call,
        read: impl Into<Read>,
        max_age: std::time::Duration,
    ) -> Result<View, Problem> {
        crate::load_kept(call, &self.authority, &self.reads, &read.into(), max_age)
    }

    /// Loads a read into an immutable view. The device answers, also if the call
    /// has [`Call::accept_kept`].
    ///
    /// # Errors
    /// As [`crate::load`].
    pub fn load(&self, call: &Call, read: impl Into<Read>) -> Result<View, Problem> {
        load(call, &self.authority, &self.reads, &read.into())
    }

    /// The pure preview of edits against the baselines in a view. No I/O.
    ///
    /// An operation without a capability record for any software version is a
    /// blocker. A view does not have the version of the device, so only
    /// [`Self::qualify`] and [`Self::preview_on`] find a record that is for
    /// another version.
    #[must_use]
    pub fn preview(&self, baseline: &View, edits: &[Edit]) -> Preview {
        self.preview_on(baseline, edits, &Facts::default())
    }

    /// Reads what [`Self::preview_on`] needs and the baseline does not have. No
    /// failure is an error here: the preview then says less.
    #[must_use]
    pub fn facts(&self, call: &Call, baseline: &View, preview: &Preview) -> Facts {
        let parents = self.parents_of(call, baseline, preview);
        Facts {
            software: self.software_of(call, preview),
            following: self.following(call, baseline, &parents, preview),
            parents,
            waf_sync: self.writes.as_ref().and_then(|writes| {
                crate::copy::waf_sync_problem(call, writes.source.as_ref(), preview)
                    .ok()
                    .flatten()
            }),
        }
    }

    /// The fields that the revert of each delete leaves out, so that the object
    /// follows its parent again. A value that differs from that of the parent is
    /// always an own one.
    fn following(
        &self,
        call: &Call,
        baseline: &View,
        parents: &[Observation],
        preview: &Preview,
    ) -> Following {
        let Some(writes) = &self.writes else {
            return Following::new();
        };
        let written = written_back(baseline, preview).into_iter();
        let deleted =
            written.filter(|(_, (object, deleted, _))| *deleted && parents::follows(object));
        let following = deleted.filter_map(|(key, (object, _, fields))| {
            let parent = known_parent(baseline, parents, parents::parent(object).as_ref())?;
            let own = writes.source.own_fields(call, key).ok()??;
            // A reply without the name of the parent is not such a list.
            own.contains("defaults-from").then(|| {
                let fields = fields.iter().map(AsRef::as_ref);
                let same = parents::followed(object, Some(parent), fields).into_iter();
                let same = same.filter(|field| !own.contains(*field));
                (key.clone(), same.map(Into::into).collect())
            })
        });
        following.collect()
    }

    /// The parent of each object that has other values from it, or no longer
    /// follows it, after a revert.
    fn parents_of(&self, call: &Call, baseline: &View, preview: &Preview) -> Vec<Observation> {
        let deleted = given_back(baseline, preview).into_iter();
        let written = written_back(baseline, preview);
        let followers = written.values().filter(|(object, _, fields)| {
            !parents::followed(object, None, fields.iter().map(AsRef::as_ref)).is_empty()
        });
        let keys: BTreeSet<_> = deleted
            .map(|(object, _)| object)
            .chain(followers.map(|(object, ..)| *object))
            .filter_map(parents::parent)
            .filter(|key| baseline.observation(key).is_none())
            .collect();
        if keys.is_empty() {
            return Vec::new();
        }
        let keys: Vec<_> = keys.into_iter().collect();
        let view = self.load(call, &keys);
        view.map_or_else(
            |_| Vec::new(),
            |view| view.observations().values().cloned().collect(),
        )
    }

    /// The software of the device, if the preview needs a record that is for one
    /// build. `None` if it does not, or if the device does not tell: then the
    /// commit checks it.
    fn software_of(&self, call: &Call, preview: &Preview) -> Option<DeviceIdentity> {
        let mut needs = preview
            .units_for_execution()
            .iter()
            .flat_map(|unit| &unit.needs);
        let bound = |need: &Need| {
            let mut records = self.capabilities.iter().filter(|one| one.covers(need));
            records.any(|one| one.build.is_some())
        };
        let writes = self.writes.as_ref().filter(|_| needs.any(bound))?;
        let identity = writes.source.identity(call).ok()?;
        (!identity.version.is_empty() && !identity.build.is_empty()).then_some(identity)
    }

    /// As [`Self::preview`], with facts that a load read: a record for another
    /// version or build is then no record.
    #[must_use]
    pub fn preview_on(&self, baseline: &View, edits: &[Edit], facts: &Facts) -> Preview {
        let mut preview = preview(
            baseline.observations(),
            edits,
            self.writes.as_ref().map(|w| w.transactions.as_ref()),
        );
        leave_followed(&mut preview.raw, &facts.following);
        if self.writes.is_some() {
            let unproven = self.unproven(&preview, facts.software.as_ref());
            preview.blockers.extend(unproven);
            let waf_sync = facts.waf_sync.iter();
            let stops = waf_sync.filter(|one| crate::copy::waf_sync_stops(one, edits));
            preview.blockers.extend(stops.cloned());
            let one_way = self.unproven_reverts(&preview);
            preview.warnings.extend(one_way);
            preview.warnings.extend(sealed_creates(&preview));
            let lost = self.lost_objects(baseline, &preview);
            preview.irreversible.extend(lost);
            let inherited = inherited(baseline, &facts.parents, &preview);
            preview.warnings.extend(inherited);
            let unfollowed = unfollowed(baseline, facts, &preview);
            preview.warnings.extend(unfollowed);
        }
        preview
    }

    /// One problem for each operation, kind and route without a record.
    fn unproven(&self, preview: &Preview, software: Option<&DeviceIdentity>) -> Vec<Problem> {
        let on = software.map_or_else(String::new, |one| {
            format!(" on {} {}", one.version, one.build)
        });
        let needs: BTreeSet<_> = preview
            .units_for_execution()
            .iter()
            // The build of a factory device proves this route.
            .filter(|unit| unit.route != bigip_planner::baseline::first_contact::ROUTE)
            .flat_map(|unit| &unit.needs)
            .filter(|need| {
                let mut records = self.capabilities.iter().filter(|one| one.covers(need));
                !records.any(|one| software.is_none_or(|software| one.is_for(software)))
            })
            .collect();
        needs
            .into_iter()
            .map(|need| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.qualify.capability",
                    format!(
                        "no capability record for {} of {} through {}{on}, so a commit would be refused",
                        need.operation, need.kind, need.route
                    ),
                )
                .operation("adaptor.preview")
            })
            .collect()
    }

    /// One problem for each deleted object that a revert would give back through
    /// an operation without a record, such as a virtual server with a policy, or
    /// with a value that a commit refuses.
    fn lost_objects(&self, baseline: &View, preview: &Preview) -> Vec<Problem> {
        use bigip_planner::{Change, Operation};
        let Some(writes) = &self.writes else {
            return Vec::new();
        };
        let proven = |need: &Need| self.capabilities.iter().any(|one| one.covers(need));
        let units = preview.units_for_execution().iter();
        let lost = units.flat_map(Unit::each).filter_map(|unit| {
            let deleted = |op: &Operation| op.target == unit.key && op.change == Change::Delete;
            let back = unit.inverse();
            // A delete without a record is a blocker already.
            if !unit.operations.iter().any(deleted)
                || !unit.needs.iter().all(proven)
                || back.iter().any(|op| op.change == Change::Irreversible)
            {
                return None;
            }
            let mut absent = baseline.observation(&unit.key)?.clone();
            absent.presence = Presence::Absent;
            absent.fields.clear();
            absent.parts.clear();
            let content = crate::content::content();
            let refused = back.iter().find_map(|op| content.check_operation(op).err());
            let change = ChangeSet {
                operations: back,
                baselines: vec![absent],
            };
            let units = refused.map_or_else(|| writes.transactions.units(&change), Err);
            let why = match units {
                Err(problem) => problem.message,
                Ok(units) => {
                    let mut needs = units.iter().flat_map(|unit| &unit.needs);
                    let need =
                        needs.find(|need| !self.capabilities.iter().any(|one| one.covers(need)))?;
                    format!(
                        "there is no capability record for {} of {} through {}",
                        need.operation, need.kind, need.route
                    )
                }
            };
            let what = format!("the delete of {} cannot be undone: {why}", unit.key);
            let problem = Problem::new(Class::Unsupported, "bigip.preview.irreversible", what);
            Some(problem.target(unit.key.to_string()))
        });
        lost.collect()
    }

    /// One warning for each operation that a revert needs and that has no
    /// record: the commit goes on, and its revert would be refused.
    fn unproven_reverts(&self, preview: &Preview) -> Vec<Problem> {
        use bigip_planner::Change;
        let needs: BTreeSet<_> = preview
            .units_for_execution()
            .iter()
            .flat_map(crate::port::Unit::each)
            .flat_map(|unit| {
                let clears = unit
                    .operations
                    .iter()
                    .any(|op| op.target.parent.is_none() && op.inverse == Change::Clear);
                let mut needs = unit.needs.clone();
                needs.retain(|need| {
                    let proven = self.capabilities.iter().any(|record| record.covers(need));
                    clears && proven && need.operation == "set-field"
                });
                needs
            })
            .map(|need| crate::port::Need {
                operation: "clear-field".into(),
                ..need
            })
            .filter(|need| !self.capabilities.iter().any(|record| record.covers(need)))
            .collect();
        needs
            .into_iter()
            .map(|need| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.qualify.capability",
                    format!(
                        "a revert gives a field of {} its default again, and there is no capability record for {} through {}, so the revert would be refused",
                        need.kind, need.operation, need.route
                    ),
                )
                .operation("adaptor.preview")
            })
            .collect()
    }

    /// Reads the footprint again through the route of the write, and checks
    /// the capability, the baseline and the route. No effect.
    ///
    /// # Errors
    /// `denied` when the roles of the account do not permit an operation,
    /// `unsupported` without a capability record, `stale` when a baseline
    /// changed, with the new preview in the result of [`Self::refresh`].
    pub fn qualify(
        &self,
        call: &Call,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<Preview, Problem> {
        if preview
            .units_for_execution()
            .iter()
            .any(|unit| unit.route == bigip_planner::baseline::first_contact::ROUTE)
        {
            call.check()?;
            return self.qualify_first_contact(preview, edits);
        }
        self.qualify_session(call, preview, edits)
    }

    fn qualify_session(
        &self,
        call: &Call,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<Preview, Problem> {
        let writes = self.writes.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "this device has no route for writes",
            )
            .operation("adaptor.qualify")
        })?;
        if !preview.is_ready() {
            return Err(preview.blockers.first().cloned().unwrap_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.preview.requirements",
                    "the preview needs inputs that tx.load() reads",
                )
            }));
        }
        if let Some(pending) = preview
            .differences
            .iter()
            .find(|d| d.classification == bigip_planner::Classification::Pending)
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.pending",
                format!(
                    "{} {} is known only after apply: give the value, then qualify again",
                    pending.key, pending.path
                ),
            )
            .operation("adaptor.qualify"));
        }
        // A secret goes only through a route that protects it: refused here,
        // before any send.
        let secret = |unit: &Unit| {
            unit.operations
                .iter()
                .any(|op| matches!(op.change, bigip_planner::Change::Secret(_)))
                || crate::codec::is_protected(unit)
        };
        for unit in preview.units_for_execution().iter().filter(|u| secret(u)) {
            writes
                .transactions
                .carries_secrets_for(unit)
                .map_err(|problem| problem.operation("adaptor.qualify"))?;
        }
        // A line break only in a field whose form keeps it.
        for unit in preview.units_for_execution() {
            for op in &unit.operations {
                crate::content::content()
                    .check_operation(op)
                    .map_err(|problem| problem.operation("adaptor.qualify"))?;
            }
        }
        // A merge stages only new names.
        for unit in preview.units_for_execution() {
            crate::codec::tmsh::check_merge(unit)
                .map_err(|problem| problem.operation("adaptor.qualify"))?;
        }
        // The roles of the account, before any read of the device.
        if let Some(access) = self.session_access(call)? {
            for unit in preview.units_for_execution() {
                access.grants.check_unit(unit)?;
            }
        }
        let identity = writes.source.identity(call)?;
        for unit in preview.units_for_execution() {
            for need in &unit.needs {
                let known = self
                    .capabilities
                    .iter()
                    .any(|c| c.covers(need) && c.is_for(&identity));
                if !known {
                    return Err(Problem::new(
                        Class::Unsupported,
                        "bigip.qualify.capability",
                        format!(
                            "no capability record for {} of {} through {} on {} {}",
                            need.operation, need.kind, need.route, identity.version, identity.build
                        ),
                    )
                    .operation("adaptor.qualify"));
                }
            }
        }
        let fresh = self.read_again(call, preview, edits)?;
        if let Some(problem) = waf_sync(&fresh) {
            return Err(problem.clone().operation("adaptor.qualify"));
        }
        if !same_units(fresh.units_for_execution(), preview.units_for_execution())
            || !fresh.is_ready()
        {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the baseline changed after the preview",
            )
            .operation("adaptor.qualify"));
        }
        let mut fresh = fresh;
        if let Some(access) = self.session_access(call)? {
            self.role_fences(call, access, &mut fresh.raw)?;
        }
        Ok(fresh)
    }

    /// The form of each fence by the role of the session. A role that makes
    /// data groups keeps a data group for each fence. A role that only adds
    /// records adds one to the data group that the provider made in the
    /// partition, and a record that exists makes the transaction fail as a
    /// data group does. A role that does neither has no fence, so the unit
    /// promises only `PerStep`.
    ///
    /// # Errors
    /// `not-found`, code `bigip.fence.no-group`, when a fence needs the data
    /// group of the provider and the partition does not have it.
    fn role_fences(&self, call: &Call, access: &Access, units: &mut [Unit]) -> Result<(), Problem> {
        const GROUP: &str = "ltm/data-group/internal";
        const RECORDS: &str = "ltm/data-group/internal/records";
        for unit in units {
            let partition = unit.partition().to_owned();
            if unit.guarantee != crate::port::Guarantee::AtomicFenced || unit.fence.is_empty() {
                continue;
            }
            if access
                .grants
                .check(GROUP, "create", None, &partition)
                .is_ok()
            {
                continue;
            }
            if access
                .grants
                .check(RECORDS, "add-part", None, &partition)
                .is_err()
            {
                unit.fence.clear();
                unit.guarantee = crate::port::Guarantee::PerStep;
                continue;
            }
            let group =
                ObjectRef::new(GROUP, &format!("/{partition}/{}", crate::port::FENCE_GROUP));
            let present = self
                .load(call, std::slice::from_ref(&group))?
                .observation(&group)
                .is_some_and(|o| o.presence == Presence::Present);
            if !present {
                return Err(Problem::new(
                    Class::NotFound,
                    "bigip.fence.no-group",
                    format!(
                        "the role cannot make a fence: the provider makes the data group {group} first"
                    ),
                )
                .operation("adaptor.qualify"));
            }
            unit.fence = format!("{}/{}", crate::port::FENCE_GROUP, unit.fence);
        }
        Ok(())
    }

    /// A new preview from a fresh read through the route of the write, with
    /// the fence of each unit by the role of the session.
    ///
    /// # Errors
    /// The problem of the source, and as `qualify` for a fence that needs
    /// the data group of the provider.
    pub fn refresh(
        &self,
        call: &Call,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<Preview, Problem> {
        if preview
            .units_for_execution()
            .iter()
            .any(|unit| unit.route == bigip_planner::baseline::first_contact::ROUTE)
        {
            call.check()?;
            return self.qualify_first_contact(preview, edits);
        }
        let mut fresh = self.read_again(call, preview, edits)?;
        if let Some(access) = self.session_access(call)? {
            self.role_fences(call, access, &mut fresh.raw)?;
        }
        Ok(fresh)
    }

    /// A new preview from a fresh read through the route of the write, with
    /// the fence that a role that makes data groups has.
    fn read_again(
        &self,
        call: &Call,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<Preview, Problem> {
        let writes = self.writes.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "no route for writes",
            )
        })?;
        // The keys of the units, and of the edits: a staged copy has a key
        // of its own, and the edits still name the source.
        let mut keys: Vec<ObjectRef> = preview
            .units_for_execution()
            .iter()
            .flat_map(super::port::Unit::each)
            // The apply of the firewall acts on a state, which is no object.
            .filter(|one| one.route != crate::codec::firewall::ROUTE)
            .map(|one| one.key.clone())
            .chain(
                preview
                    .differences
                    .iter()
                    .map(|d| bigip_planner::root(&d.key).clone()),
            )
            .chain(edits.iter().map(|edit| edit.read_key().clone()))
            .chain(crate::cycle::draft_reads(edits))
            .chain(bigip_planner::baseline::extensions::workload_read(edits))
            .chain(crate::copy::successor::records(edits))
            .collect();
        keys.sort();
        keys.dedup();
        let fresh = load(
            call,
            &self.authority,
            &Bound::Codec(Arc::clone(&writes.source)),
            &Read::keys(keys),
        )?;
        let observations = fresh.observations();
        let mut preview = preview_with(observations, edits, writes.transactions.as_ref());
        if written_back(&fresh, &preview)
            .values()
            .any(|(object, deleted, _)| *deleted && parents::follows(object))
        {
            let parents = self.parents_of(call, &fresh, &preview);
            let following = self.following(call, &fresh, &parents, &preview);
            leave_followed(&mut preview.raw, &following);
        }
        let refused = crate::copy::waf_sync_problem(call, writes.source.as_ref(), &preview)?;
        let refused = refused.filter(|one| crate::copy::waf_sync_stops(one, edits));
        preview.blockers.extend(refused);
        // Each fence from the facts of its scope and the epoch of its key, so
        // that every driver with the same baseline makes the same fence.
        let mut seen: Vec<ObjectRef> = Vec::new();
        for unit in &mut preview.raw {
            let position = seen.iter().filter(|k| **k == unit.key).count();
            seen.push(unit.key.clone());
            if unit.guarantee != crate::port::Guarantee::AtomicFenced || unit.fence.is_empty() {
                continue;
            }
            if let Some(epoch) = writes
                .transactions
                .fence_epoch(call, &unit.key)
                .map_err(|problem| problem.operation("adaptor.qualify"))?
            {
                let baseline = observations
                    .get(&unit.key)
                    .filter(|o| o.presence == Presence::Present);
                let separate_publication = edits.iter().any(|edit| {
                    matches!(edit, Edit::Activation { key, mode: bigip_planner::Activation::PublishDraft } if key == &unit.key)
                });
                unit.fence = crate::port::scope_fence_at(
                    &unit.key,
                    baseline,
                    epoch,
                    position + usize::from(separate_publication),
                );
            }
        }
        Ok(preview)
    }
}

/// The blocker of a change of a WAF policy on a device that synchronises them.
fn waf_sync(preview: &Preview) -> Option<&Problem> {
    let codes = [
        "bigip.copy.synchronised",
        "bigip.copy.sync-unread",
        "bigip.activation.synchronised",
        "bigip.activation.sync-unread",
    ];
    let mut blockers = preview.blockers.iter();
    blockers.find(|one| codes.contains(&&*one.code))
}

/// How long a template can wait before it runs, with a margin of 30 s. On
/// 21.1.0.4 a template still ran after a wait of 55 s, and never after 62 s or more.
pub(crate) const TEMPLATE_QUEUE: Duration = Duration::from_secs(90);

/// How long a request of an iApps LX block can still take effect. This value is
/// provisional: no test has a processor that is slow.
const LATE_BLOCK_REQUEST: Duration = Duration::from_secs(300);

fn missing_engine_evidence(key: &ObjectRef) -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.incomplete-baseline",
        "the workload engine observation is incomplete",
    )
    .target(key.to_string())
}

fn engine_evidence<T: serde::de::DeserializeOwned>(
    observation: &bigip_object::Observation,
    field: &str,
) -> Result<T, Problem> {
    if let Some(bigip_object::Value::Text(text)) = observation.field(field).value()
        && let Ok(evidence) = serde_json::from_str(text)
    {
        return Ok(evidence);
    }
    Err(missing_engine_evidence(&observation.key))
}

/// Whether a fresh read gives the units of the preview. The names of the fences do
/// not count, because the pure preview cannot read the epoch of a fence. A read of
/// a whole kind over tmsh gives no revision, so that a fresh read by name has one
/// is no change.
fn same_units(fresh: &[Unit], old: &[Unit]) -> bool {
    let plain = |units: &[Unit], other: &[Unit]| -> Vec<Unit> {
        let each = units.iter().cloned().enumerate();
        each.map(|(at, mut unit)| {
            unit.fence.clear();
            if other.get(at).is_some_and(|other| other.baseline.is_none()) {
                unit.baseline = None;
            }
            unit
        })
        .collect()
    };
    plain(fresh, old) == plain(old, &[])
}

/// The pure preview: the planner, then the units of the codec.
#[must_use]
pub fn preview(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    codec: Option<&dyn Transactions>,
) -> Preview {
    if let Some(codec) = codec {
        preview_with(baselines, edits, codec)
    } else {
        let (mut plan, warnings, choices) = planned(baselines, edits, false);
        let change = change(baselines, &plan);
        let units = if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::PROVISION)
        {
            crate::codec::tmsh::units(&change)
        } else {
            crate::codec::rest::units(&change)
        }
        .unwrap_or_default();
        let units = crate::cycle::arrange_with(baselines, units, false, &choices).unwrap_or_else(
            |problem| {
                plan.blockers.push(problem);
                vec![]
            },
        );
        let mut preview = in_place(Preview::new(plan, units), baselines, &choices.activations);
        preview.warnings.extend(warnings);
        preview
    }
}

/// One warning for each new secret: the revert deletes it with its object, and
/// that delete is one that cannot be undone.
fn sealed_creates(preview: &Preview) -> Vec<Problem> {
    use bigip_planner::Change;
    let units = preview.units_for_execution().iter().flat_map(Unit::each);
    let sealed = units
        .flat_map(|unit| &unit.operations)
        .filter(|op| matches!(op.change, Change::Secret(_)) && op.inverse == Change::Delete);
    sealed
        .map(|op| {
            let field = op.field.as_deref().unwrap_or_default();
            let text = format!(
                "a revert deletes {} with its {field}, which nothing can read back, so the revert needs accept_irreversible()",
                op.target
            );
            Problem::new(Class::Invalid, "bigip.qualify.irreversible", text)
                .target(op.target.to_string())
                .operation("adaptor.preview")
        })
        .collect()
}

/// Each deleted object that a revert would give back without some of its fields,
/// with the fields of that create.
fn given_back<'v>(
    baseline: &'v View,
    preview: &'v Preview,
) -> Vec<(&'v Observation, &'v BTreeMap<Box<str>, Value>)> {
    use bigip_planner::Change;
    let units = preview.units_for_execution().iter().flat_map(Unit::each);
    let deleted = units.flat_map(|unit| &unit.operations).filter_map(|op| {
        let (Change::Delete, Change::Create(fields)) = (&op.change, &op.inverse) else {
            return None;
        };
        let object = baseline.observation(&op.target)?;
        parents::can_inherit(object, fields).then_some((object, fields))
    });
    deleted.collect()
}

/// Each object that exists now and that a revert writes: whether the change
/// deletes it, and the fields that get their old values.
fn written_back<'v>(
    baseline: &'v View,
    preview: &'v Preview,
) -> BTreeMap<&'v ObjectRef, (&'v Observation, bool, Vec<Cow<'v, str>>)> {
    use bigip_planner::Change;
    let mut out = BTreeMap::new();
    let units = preview.units_for_execution().iter().flat_map(Unit::each);
    for op in units.flat_map(|unit| &unit.operations) {
        let block = crate::codec::blocks::field_of(&op.target);
        let target = if block.is_some() {
            op.owner()
        } else {
            &op.target
        };
        let Some(object) = baseline.observation(target) else {
            continue;
        };
        let fields: Vec<Cow<'_, str>> = match (&op.inverse, op.field.as_deref(), block) {
            (Change::Irreversible, ..) => continue,
            (Change::Create(fields), None, _) => {
                fields.keys().map(|name| Cow::from(&**name)).collect()
            }
            (_, Some(field), Some(block)) => vec![format!("{}.{field}", block.name).into()],
            (_, Some(field), None) => vec![field.into()],
            _ => continue,
        };
        let one = out.entry(target).or_insert((object, false, vec![]));
        one.1 |= op.change == Change::Delete;
        one.2.extend(fields);
    }
    out
}

/// Takes the fields that an object has from its parent out of the revert of its
/// delete.
fn leave_followed(units: &mut [Unit], following: &Following) {
    use bigip_planner::Change;
    for unit in units {
        for op in &mut unit.operations {
            if let (Change::Delete, Change::Create(fields)) = (&op.change, &mut op.inverse)
                && let Some(following) = following.get(&op.target)
            {
                fields.retain(|name, _| !following.contains(name));
            }
        }
        leave_followed(&mut unit.joined, following);
    }
}

/// One warning for each profile that no longer follows its parent after a revert.
fn unfollowed(baseline: &View, facts: &Facts, preview: &Preview) -> Vec<Problem> {
    let mut out = Vec::new();
    for (key, (object, is_deleted, fields)) in written_back(baseline, preview) {
        let lost = Some(key.to_string().into_boxed_str());
        let is_exact = facts.following.contains_key(key);
        if is_deleted && (is_exact || preview.irreversible.iter().any(|one| one.target == lost)) {
            continue;
        }
        let name = parents::parent(object);
        let parent = known_parent(baseline, &facts.parents, name.as_ref());
        let fields = fields.iter().map(AsRef::as_ref);
        let fields = parents::followed(object, parent, fields);
        if fields.is_empty() {
            continue;
        }
        let what = if is_deleted {
            format!("a revert of the delete of {key} makes each value an own one")
        } else {
            format!(
                "a revert of the change of {key} makes the old value of {} an own one",
                fields.join(", ")
            )
        };
        let text =
            format!("{what}, so the profile does not get a later change of its parent there");
        let problem = Problem::new(Class::Unsupported, "bigip.preview.inherited", text);
        out.push(problem.target(key.to_string()).operation("adaptor.preview"));
    }
    out
}

/// The parent with this name, if a read found it.
fn known_parent<'v>(
    baseline: &'v View,
    read: &'v [Observation],
    name: Option<&ObjectRef>,
) -> Option<&'v Observation> {
    let name = name?;
    let own = baseline.observation(name);
    own.or_else(|| read.iter().find(|one| one.key == *name))
        .filter(|one| one.presence == Presence::Present)
}

/// One warning for each field that has the value of the parent after a revert, and
/// one for each object whose parent is not known.
fn inherited(baseline: &View, read: &[Observation], preview: &Preview) -> Vec<Problem> {
    let mut out = Vec::new();
    for (object, fields) in given_back(baseline, preview) {
        let key = &object.key;
        // This object does not come back, and the preview says so.
        let lost = Some(key.to_string().into_boxed_str());
        if preview.irreversible.iter().any(|one| one.target == lost) {
            continue;
        }
        let mut warn = |text: String| {
            let what = format!("a revert of the delete of {key} {text}");
            let problem = Problem::new(Class::Unsupported, "bigip.preview.inherited", what);
            out.push(problem.target(key.to_string()).operation("adaptor.preview"));
        };
        let name = parents::parent(object);
        match known_parent(baseline, read, name.as_ref()) {
            Some(parent) => {
                for (field, value) in
                    parents::inherited(object, parent, fields, Some(crate::schema()))
                {
                    let value = value.map_or_else(String::new, |value| format!(": {value}"));
                    warn(format!(
                        "leaves {field} out, so it gets the value of the parent {}{value}",
                        parent.key
                    ));
                }
            }
            None => warn(
                "leaves out each field without a value, and its parent is not known, so such a field can get the value of the parent".into(),
            ),
        }
    }
    out
}

/// The plan with the rules of BIG-IP on top of those of the planner, its
/// warnings, and the choices of the program.
fn planned(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    tmsh: bool,
) -> (bigip_planner::Plan, Vec<Problem>, crate::cycle::Choices) {
    let edits = crate::full_names::complete(edits);
    let edits = crate::codec::listener::one_translation(&edits, baselines);
    let edits = crate::codec::node::with_parts(&edits, baselines);
    let edits = crate::codec::node::without_made(&edits, baselines);
    let (edits, kept) = crate::copy::successor::keep_copies(&edits, baselines);
    let mut plan = plan_with(baselines, &edits, Some(crate::schema()));
    let kinds: BTreeSet<&Kind> = edits.iter().map(|edit| &edit.key().kind).collect();
    let runtime = kinds
        .into_iter()
        .filter(|kind| crate::codec::is_runtime(kind));
    plan.blockers
        .extend(runtime.map(crate::codec::no_configuration));
    crate::codec::listener::leave_out(&mut plan);
    refuse_fixed(&mut plan);
    refuse_device_set(&mut plan);
    refuse_account(&mut plan);
    let switch_back = crate::copy::successor::settle(&mut plan, baselines, &edits);
    let choices = crate::cycle::Choices {
        activations: activations(&edits, &mut plan),
        switch_back,
    };
    crate::full_names::refuse_short(&mut plan);
    refuse_script_text(&mut plan);
    declare_one_way(&mut plan);
    declare_lost_rules(&mut plan, tmsh);
    plan.blockers
        .extend(crate::codec::node::refuse_made(&edits, baselines));
    crate::codec::ssl::check(&edits, baselines, &mut plan);
    crate::codec::firewall::check_schedules(&mut plan, baselines);
    if !tmsh {
        crate::codec::ssl::repeat_tokens(&edits, &mut plan);
    }
    crate::new_secrets::refuse_missing(&mut plan, baselines);
    let mut warnings = crate::codec::listener::excluded_vlans(&plan.operations, baselines);
    warnings.extend(kept.warnings);
    warnings.extend(crate::copy::successor::check_used(
        &mut plan, baselines, &edits,
    ));
    warnings.extend(protected_inputs(&plan.operations, baselines));
    warnings.extend(crate::codec::ssl::unchecked_names(
        &plan.operations,
        baselines,
    ));
    warnings.extend(doubtful_variables(&plan.operations, baselines));
    warnings.extend(plan.operations.iter().filter_map(as3_warning));
    plan.blockers.extend(kept.blockers);
    (plan, warnings, choices)
}

/// A warning for each value of a database variable that only the device can
/// check, such as a list of ports, and for each variable that can be a state.
fn doubtful_variables(
    operations: &[bigip_planner::Operation],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Vec<Problem> {
    let unproven = operations.iter().filter_map(|op| {
        let bigip_planner::Change::Set(value) = &op.change else {
            return None;
        };
        let variable = baselines
            .get(&op.target)
            .filter(|_| bigip_planner::variables::is_variable(&op.target.kind))?;
        let range = bigip_planner::variables::range(variable)?;
        bigip_planner::variables::is_unproven(variable, value).then(|| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.variable-unproven",
                format!(
                    "the plan cannot check the value of {}: the device permits {range}",
                    op.target
                ),
            )
            .target(op.target.to_string())
        })
    });
    let state = operations
        .iter()
        .filter(|op| bigip_planner::variables::may_be_state(&op.target))
        .map(|op| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.variable-state",
                format!(
                    "{} is possibly a state that the device writes, so a change can have no \
                     effect or a wrong one",
                    op.target
                ),
            )
            .target(op.target.to_string())
        });
    unproven.chain(state).collect()
}

/// A warning for the protected inputs of an iApp. The plan has only their token,
/// because a driver gets the value immediately before the write. The template
/// decides where a value goes, so the driver cannot refuse it either. An iApps LX
/// template names its inputs, so one without a name of a secret has no warning.
fn protected_inputs(
    operations: &[bigip_planner::Operation],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Option<Problem> {
    use bigip_planner::{Change, iapps, iapps_lx};
    operations.iter().find_map(|op| {
        let Change::Secret(token) = &op.change else {
            return None;
        };
        let engine = match op.target.kind.path().as_str() {
            iapps::SERVICE => "iApp",
            iapps_lx::KIND
                if iapps_lx::may_have_secret_inputs(baselines, operations, &op.target) =>
            {
                "iApps LX"
            }
            _ => return None,
        };
        Some(
            bigip_call::secret::problem(
                "invalid_value",
                format!(
                    "the plan cannot read the inputs in {token}. If a secret input has a double \
                     quote or a backslash, and the {engine} template puts it in a monitor, \
                     BIG-IP can store a different value and report no error"
                ),
            )
            .target(op.target.to_string()),
        )
    })
}

/// What an AS3 request leaves on the device, or leaves to the program.
fn as3_warning(operation: &bigip_planner::Operation) -> Option<Problem> {
    let request = bigip_planner::as3::of_operation(operation)?;
    let mut message = String::from(
        "AS3 does not save the configuration, and does not send it to a device group: do each as a step of its own. AS3 keeps a record of each comparison and of each request, and a request can make temporary files on the device. The library removes only those that no other request can use",
    );
    let names = request.file_names(&operation.target);
    let shared: Vec<_> = names.shared().collect();
    if !shared.is_empty() {
        message.push_str(
            ", and not those of these items, because AS3 names them without the tenant: ",
        );
        message.push_str(&shared.join(", "));
    }
    let secrets: Vec<_> = request
        .review
        .iter()
        .flat_map(|review| &review.changes)
        .filter(|one| one.is_only_secrets())
        .map(|one| one.path.as_str())
        .collect();
    if !secrets.is_empty() {
        message.push_str(
            ". AS3 writes each secret again, and no comparison shows if it is another one: ",
        );
        message.push_str(&secrets.join(", "));
    }
    Some(
        Problem::new(Class::Invalid, "bigip.preview.as3", message)
            .target(operation.target.to_string()),
    )
}

/// Refuses a change of a field that the device takes only at creation. REST
/// can answer 200 to such a change and keep the old value (LAB-94).
fn refuse_fixed(plan: &mut bigip_planner::Plan) {
    let fixed = plan.operations.iter().filter_map(|op| {
        let field = crate::schema().get(&op.target.kind)?.get(op.field.as_deref()?)?;
        field.fixed.then(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.units.field",
                format!(
                    "{} {} can be set only at creation: make a new object with this value, then change what names the old one",
                    op.target, field.name
                ),
            )
            .target(op.target.to_string())
        })
    });
    plan.blockers.extend(fixed);
}

/// Refuses a write of a field that only the device sets, in a change and in a
/// create.
fn refuse_device_set(plan: &mut bigip_planner::Plan) {
    let mut refused = Vec::new();
    for op in &plan.operations {
        let Some(known) = crate::schema().get(&op.target.kind) else {
            continue;
        };
        let created = match &op.change {
            bigip_planner::Change::Create(fields) => Some(fields.keys().map(AsRef::as_ref)),
            _ => None,
        };
        let names = op.field.as_deref().into_iter();
        for name in names.chain(created.into_iter().flatten()) {
            if known.get(name).is_some_and(|field| field.device) {
                refused.push(
                    Problem::new(
                        Class::Unsupported,
                        "bigip.units.field",
                        format!("{} {name} is read only: the device sets it", op.target),
                    )
                    .target(op.target.to_string()),
                );
            }
        }
    }
    plan.blockers.extend(refused);
}

/// Refuses a change of a user account that can lock the user out, such as a new
/// role or password. Only a change of the description has evidence.
fn refuse_account(plan: &mut bigip_planner::Plan) {
    let accounts = plan.operations.iter().filter_map(|op| {
        let field = op.field.as_deref()?;
        (op.target.kind.path() == "auth/user" && field != "description").then(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.capability",
                format!(
                    "{} {field} has no evidence of a live write, and it can lock the user out",
                    op.target
                ),
            )
            .target(op.target.to_string())
        })
    });
    plan.blockers.extend(accounts);
}

/// Refuses the text of an iRule that no BIG-IP takes.
fn refuse_script_text(plan: &mut bigip_planner::Plan) {
    use bigip_planner::Change;
    let mut refused = Vec::new();
    for op in &plan.operations {
        let kind = op.target.kind.path();
        let mut check = |field: &str, value| {
            let problem = crate::content::not_ascii(&kind, field, value);
            refused.extend(problem.map(|problem| problem.target(op.target.to_string())));
        };
        match (&op.change, op.field.as_deref()) {
            (Change::Set(value), Some(field)) => check(field, value),
            (Change::Create(fields), _) => {
                for (name, value) in fields {
                    check(name, value);
                }
            }
            _ => {}
        }
    }
    plan.blockers.extend(refused);
}

/// Declares each change of a field that has no value now and that has no
/// default: no write takes the value away again, so a revert would be refused.
fn declare_one_way(plan: &mut bigip_planner::Plan) {
    use bigip_planner::Change;
    let native = |kind: &str| ["ltm/", "gtm/", "net/"].iter().any(|m| kind.starts_with(m));
    for op in &mut plan.operations {
        let Some(field) = op.field.as_deref() else {
            continue;
        };
        let kind = &op.target.kind;
        if op.inverse != Change::Clear
            || !native(&kind.path())
            || crate::codec::rest::rest_field(kind, &op.target, field, &op.inverse).is_ok()
        {
            continue;
        }
        plan.irreversible.push(
            Problem::new(
                Class::Unsupported,
                "bigip.preview.irreversible",
                format!(
                    "the change of {} {field} cannot be undone: it has no value now, and the catalogue has no default to give back",
                    op.target
                ),
            )
            .target(op.target.to_string()),
        );
        op.inverse = Change::Irreversible;
    }
}

/// Declares the delete of an LTM policy with rules as one that cannot be undone, as
/// long as no record permits this driver to make a rule: the revert would be refused.
fn declare_lost_rules(plan: &mut bigip_planner::Plan, tmsh: bool) {
    use bigip_planner::{Change, policy_text::RULE};
    let route = if tmsh {
        crate::codec::tmsh::ROUTE
    } else {
        crate::codec::rest::PART_ROUTE
    };
    let is_rule = |op: &bigip_planner::Operation| {
        op.target.kind.path() == RULE && op.change == Change::Delete
    };
    if !plan.operations.iter().any(is_rule) {
        return;
    }
    let need = Need {
        kind: RULE.into(),
        operation: "add-part".into(),
        route: route.into(),
    };
    if capabilities().iter().any(|record| record.covers(&need)) {
        return;
    }
    let with_rules: BTreeSet<ObjectRef> = plan
        .operations
        .iter()
        .filter(|op| is_rule(op))
        .filter_map(|op| op.target.parent.as_deref().cloned())
        .collect();
    for op in &mut plan.operations {
        if op.change != Change::Delete
            || !with_rules.contains(&op.target)
            || op.inverse == Change::Irreversible
        {
            continue;
        }
        op.inverse = Change::Irreversible;
        plan.irreversible.push(
            Problem::new(
                Class::Unsupported,
                "bigip.preview.irreversible",
                format!(
                    "the delete of {} cannot be undone: it has rules, and no capability record permits to make them again through {route}",
                    op.target
                ),
            )
            .target(op.target.to_string()),
        );
    }
}

fn preview_with(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    codec: &dyn Transactions,
) -> Preview {
    let (mut plan, warnings, choices) = planned(baselines, edits, codec.tmsh());
    let units = codec.arrange(baselines, &change(baselines, &plan), &choices);
    let units: Vec<Unit> = match units {
        Ok(units) => units,
        Err(problem) => {
            plan.blockers.push(problem);
            vec![]
        }
    };
    let refused = units.iter().flat_map(Unit::each);
    let refused = refused.filter_map(|unit| crate::codec::tmsh::check_merge(unit).err());
    plan.blockers.extend(refused);
    let groups = groups(&units, codec);
    let mut preview = in_place(Preview::new(plan, units), baselines, &choices.activations);
    preview.groups = groups;
    preview.warnings.extend(warnings);
    preview
}

/// The groups of an ordered plan: the units that the switch would join, by
/// their driver, in order. Empty when one driver carries them. A unit of the
/// shell (`ZoneRunner`) or of the GUI is never in a native transaction, so it
/// is a group of its own.
fn groups(units: &[Unit], codec: &dyn Transactions) -> Vec<crate::preview::Group> {
    let mut out: Vec<crate::preview::Group> = Vec::new();
    let mut last_alone = false;
    for unit in units.iter().filter(|u| crate::port::in_switch(u)) {
        let driver = codec
            .driver_name(unit)
            .unwrap_or_else(|| unit.family().as_str().to_owned());
        let alone = unit.is_alone();
        let keys = unit.each().map(|one| one.key.clone());
        match out.last_mut() {
            Some(group) if group.driver == driver && !alone && !last_alone => {
                group.keys.extend(keys);
            }
            _ => out.push(crate::preview::Group {
                driver,
                keys: keys.collect(),
            }),
        }
        last_alone = alone;
    }
    if out.len() > 1 { out } else { Vec::new() }
}

/// The activation that the program set for each owner. An owner of a kind
/// without a choice is a blocker.
fn activations(
    edits: &[Edit],
    plan: &mut bigip_planner::Plan,
) -> BTreeMap<ObjectRef, bigip_planner::Activation> {
    let mut out = BTreeMap::new();
    for edit in edits {
        let Edit::Activation { key, mode } = edit else {
            continue;
        };
        let choice = crate::cycle::cycle_of(&key.kind).filter(|cycle| {
            use crate::cycle::Apply;
            use bigip_planner::Activation;

            cycle.owner == key.kind
                && matches!(
                    (mode, cycle.apply),
                    (Activation::Draft | Activation::PublishDraft, Apply::Publish)
                        | (
                            Activation::Copy | Activation::InPlace,
                            Apply::Task | Apply::Increment
                        )
                )
        });
        if choice.is_none() {
            plan.blockers.push(
                Problem::new(
                    Class::Invalid,
                    "bigip.activation.kind",
                    format!(
                        "{key} does not support the requested activation mode {}",
                        mode.as_str()
                    ),
                )
                .target(key.to_string()),
            );
            continue;
        }
        out.insert(key.clone(), *mode);
    }
    out
}

/// Adds each owner that traffic uses and whose change goes into effect in
/// place: traffic sees the change when its apply ends, before the switch.
fn in_place(
    mut preview: Preview,
    baselines: &BTreeMap<ObjectRef, Observation>,
    activations: &BTreeMap<ObjectRef, bigip_planner::Activation>,
) -> Preview {
    // The setting of the catalogue counts for an owner without a choice.
    let by_default = baselines.keys().filter(|key| {
        !activations.contains_key(key)
            && crate::cycle::owned_by(&key.kind)
                .is_some_and(|cycle| cycle.activation == bigip_planner::Activation::InPlace)
    });
    let chosen = activations
        .iter()
        .filter(|(_, mode)| **mode == bigip_planner::Activation::InPlace);
    for owner in chosen.map(|(owner, _)| owner).chain(by_default) {
        let name = owner.name.as_deref().unwrap_or_default();
        let used = baselines.get(owner).is_some_and(crate::copy::attached)
            || !crate::copy::access::access_users(baselines, name).is_empty();
        let changed = preview.raw.iter().any(|unit| {
            unit.each().any(|one| {
                one.key == *owner
                    || one.operations.iter().any(|op| op.owner() == owner)
                    || one
                        .needs
                        .iter()
                        .any(|need| need.operation == "apply" && need.kind == owner.kind.path())
            })
        });
        if used && changed {
            preview.add_in_place(owner);
        }
    }
    preview
}

fn change(baselines: &BTreeMap<ObjectRef, Observation>, plan: &bigip_planner::Plan) -> ChangeSet {
    let keys: Vec<&ObjectRef> = plan
        .operations
        .iter()
        .map(bigip_planner::Operation::owner)
        .collect();
    ChangeSet {
        baselines: baselines
            .values()
            .filter(|o| keys.contains(&&o.key))
            .cloned()
            .collect(),
        operations: plan.operations.clone(),
    }
}
