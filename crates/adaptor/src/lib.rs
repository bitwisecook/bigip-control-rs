// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor binds drivers to the model.
//!
//! A **codec** joins one driver to the adaptor. It implements [`Source`] for
//! reads and [`port::Transactions`] for writes. A source of the customer can
//! implement [`ObservationSource`] instead, and enters after the codec. Every
//! source ends in the same [`Observation`] records, through one normaliser, so
//! a view does not know its source.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use bigip_call::Class;
use bigip_object::catalogue::Catalogue;
use bigip_object::{
    Coverage, Field, FieldState, Form, Input, Kind, KindSchema, ObjectRef, Observation, Origin,
    Presence, Provenance, ReadRefusal, Schema, UnreadReason, Value,
};
use bigip_planner::baseline::{PROVISION, module};

/// The call and the problem of each function here.
pub use bigip_call::{Call, Class as ProblemClass, Delivery as ProblemDelivery, Problem};
/// The objects of one load, with their links and the facts of each
/// observation. It never changes, and access to it does no I/O.
pub use bigip_object::View;

pub mod inventory;

/// The native steps of this layer, with their retry classes from the
/// error part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A read of the login shell and the roles of the account.
    pub const ACCESS_READ: Step = Step::new("adaptor:access-read", RetryClass::Read);
    /// A read of statistics through tmsh.
    pub const STATS_READ: Step = Step::new("adaptor:stats-read", RetryClass::Read);
    /// A read of tmsh output for the codec.
    pub const TMSH_READ: Step = Step::new("adaptor:tmsh-read", RetryClass::Read);
    /// The delete of a fence or a lock through tmsh: a second delete finds nothing.
    pub const TMSH_RELEASE: Step = Step::new("adaptor:tmsh-release", RetryClass::Idempotent);
    /// The delete of a fence or a lock through REST.
    pub const FENCE_RELEASE: Step = Step::new("adaptor:fence-release", RetryClass::Idempotent);
    /// The delete of a staged draft through REST.
    pub const DRAFT_DELETE: Step = Step::new("adaptor:draft-delete", RetryClass::Idempotent);
    /// The start of a task of the WAF service.
    pub const WAF_TASK: Step = Step::new("adaptor:waf-task", RetryClass::Once);
    /// The delete of a finished task of the WAF service.
    pub const WAF_TASK_DELETE: Step = Step::new("adaptor:waf-task-delete", RetryClass::Idempotent);
    /// The delete of a staged copy of a WAF policy.
    pub const WAF_COPY_DELETE: Step = Step::new("adaptor:waf-copy-delete", RetryClass::Idempotent);

    /// The start of the compile or the deploy of the firewall.
    pub const FIREWALL_RUN: Step = Step::new("adaptor:firewall-run", RetryClass::Once);

    /// Every step.
    pub const ALL: &[Step] = &[
        ACCESS_READ,
        STATS_READ,
        TMSH_READ,
        TMSH_RELEASE,
        FENCE_RELEASE,
        DRAFT_DELETE,
        WAF_TASK,
        WAF_TASK_DELETE,
        WAF_COPY_DELETE,
        FIREWALL_RUN,
    ];
}

pub mod access;
pub mod appliance;
pub mod audit;
pub mod baseline;
pub mod cache;
pub mod codec;
pub mod content;
pub mod copy;
pub mod cycle;
pub mod document_view;
pub mod field;
pub mod files;
mod full_names;
mod hidden;
pub mod leaf;
pub mod lock;
pub mod logs;
mod new_secrets;
pub mod ordered;
pub mod port;
pub mod preview;
#[doc(hidden)]
pub mod projection;
mod repeats;
pub mod reviewed;
pub mod stats;
pub mod status;
mod task;
pub mod tls;
pub mod variable;

/// The native message ID of a refusal because an object exists.
pub(crate) const EXISTS_ID: &str = "01020066";
/// The native message ID of a refusal because an object is missing.
pub(crate) const MISSING_ID: &str = "01020036";

pub use appliance::{Appliance, As3Partitions, Capability, Facts, Writes};
pub use cache::{CacheOptions, CacheStatus, Cached, Changes};
pub use codec::dns::corrected_default;
pub use codec::listener::has_no_fixed_default;
pub use preview::{CreationClaims, NewEntry, Preview, UnitPreview, stored_digest};

/// The kind of a pool, in catalogue form.
pub const POOL: &str = "ltm/pool";
/// The kind of a pool member, a part of its pool.
pub const MEMBER: &str = "ltm/pool/members";
/// The version of the pack that gives defaults.
pub const PACK: &str = "ltm-1";

/// The identity of a device, as a source proved it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceIdentity {
    /// The version, such as `21.1.0.4`.
    pub version: String,
    /// The build, such as `0.0.3`.
    pub build: String,
}

/// What a read asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadPlan {
    /// The keys to read.
    pub names: Vec<ObjectRef>,
    /// The kinds to read in full. A family, such as `ltm monitor *`, is every
    /// kind in it.
    pub kinds: BTreeSet<Kind>,
    /// True for the last read before a commit. A source leaves out what
    /// needs a request of its own and is not the object, such as the fences
    /// that give the epoch.
    pub last: bool,
}

/// One native object that a codec read, before normalisation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Native {
    /// The record, with model field names.
    pub input: Input,
    /// The revision of the object and of each part, where the source has one.
    pub revision: Option<u64>,
}

/// What one read of a source gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    /// The native records.
    pub inputs: Vec<Native>,
    /// The keys that the read proved absent.
    pub absent: Vec<ObjectRef>,
    /// The revision of a key that the read proved absent, where the source
    /// has one. An object that does not exist yet has its own epoch.
    pub epochs: std::collections::BTreeMap<ObjectRef, u64>,
    /// The name of the source, for provenance.
    pub source: String,
    /// True when each object was read with every part.
    pub complete: bool,
    /// True when the read gives the objects that BIG-IP supplies itself, such
    /// as the monitor `/Common/http`. Configuration text leaves them out, so
    /// only such a read proves that an object of a supplied kind is absent.
    pub supplied: bool,
    /// How much of the configuration the read gives.
    pub reach: Reach,
    /// The activation of each owner of an apply cycle that the read gave.
    pub activations: std::collections::BTreeMap<ObjectRef, bigip_object::Activation>,
    /// What other drivers of the device gave for the objects of this batch.
    pub joined: Joined,
}

impl Batch {
    /// Adds what the same source gave for more of the plan.
    fn add(&mut self, other: Self) {
        self.inputs.extend(other.inputs);
        self.absent.extend(other.absent);
        self.epochs.extend(other.epochs);
        self.activations.extend(other.activations);
        self.complete &= other.complete;
        self.supplied &= other.supplied;
        let joined = &mut self.joined;
        joined.fields.extend(other.joined.fields);
        joined.others.extend(other.joined.others);
        joined.failed.extend(other.joined.failed);
        joined.objects.extend(other.joined.objects);
        joined.unread.names.extend(other.joined.unread.names);
        joined.unread.kinds.extend(other.joined.unread.kinds);
    }
}

/// What other drivers of a device gave for the objects of a batch: the
/// fields that this driver does not give, and the batch of each driver, to
/// report the fields that two drivers give with different values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Joined {
    /// The fields that another driver gave, because this one does not give
    /// them: the name of that driver for each field.
    pub fields: std::collections::BTreeMap<ObjectRef, std::collections::BTreeMap<Box<str>, String>>,
    /// The batch of each other driver that the read asked, in order.
    pub others: Vec<Batch>,
    /// Why the last driver did not give the fields that are still unread.
    pub failed: std::collections::BTreeMap<ObjectRef, String>,
    /// The objects that another driver gave whole, present or absent, because
    /// this one cannot reach their kind: the name of that driver.
    pub objects: std::collections::BTreeMap<ObjectRef, String>,
    /// What no driver gave.
    pub unread: Unread,
}

/// The part of a plan that a read could not answer, with the reason. It says
/// nothing about whether an object exists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unread {
    /// The keys, which are unknown in the view.
    pub names: BTreeMap<ObjectRef, Problem>,
    /// The kinds. A load of a whole kind fails with the problem.
    pub kinds: BTreeMap<Kind, Problem>,
}

/// How much of the configuration one read gives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// The kinds that the plan named.
    #[default]
    Kinds,
    /// Every object of the configuration text, whatever kinds the plan named.
    /// It is whole only if the caller says so, because a `QKView` can leave
    /// files out.
    Text,
    /// Every object of every partition, whatever the account: a UCS archive.
    Archive,
}

/// Reads native data for the adaptor. A codec implements it over a driver.
///
/// Each shim over other sources, such as [`Cached`] and [`ordered::Ordered`],
/// must forward each function. The default body would hide the driver.
pub trait Source: Send + Sync {
    /// The identity of the device.
    ///
    /// # Errors
    /// The problem of the driver.
    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem>;

    /// Reads the device baseline readiness, if the source supports it.
    ///
    /// # Errors
    /// The problem of the driver.
    fn baseline_readiness(&self, _call: &Call) -> Result<Option<baseline::Readiness>, Problem> {
        Ok(None)
    }

    /// The fields of an object with a parent that have an own value, also one
    /// that is the same as that of the parent. `None` if the source does not show
    /// that. The names are those of the catalogue, and the native one for a field
    /// that it does not have.
    ///
    /// # Errors
    /// The problem of the driver.
    fn own_fields(
        &self,
        _call: &Call,
        _key: &ObjectRef,
    ) -> Result<Option<std::collections::BTreeSet<Box<str>>>, Problem> {
        Ok(None)
    }

    /// Reads the state of each named service, if the source supports it.
    ///
    /// # Errors
    /// The problem of the driver.
    fn service_states(
        &self,
        _call: &Call,
        _services: &[baseline::services::Service],
    ) -> Result<Option<baseline::services::Report>, Problem> {
        Ok(None)
    }

    /// Reads the running licence report, if the source supports it.
    ///
    /// # Errors
    /// The problem of the driver, without any native licence material.
    fn license_status(&self, _call: &Call) -> Result<Option<baseline::LicenseStatus>, Problem> {
        Ok(None)
    }

    /// Reads the selected `ConfigSync` group from the running device.
    ///
    /// # Errors
    /// The problem of the driver, or incomplete member evidence.
    fn config_sync_group(
        &self,
        _call: &Call,
        _group: &str,
    ) -> Result<Option<baseline::ha::GroupStatus>, Problem> {
        Ok(None)
    }

    /// The device groups that synchronise WAF policies, with `asm-sync` enabled.
    /// `None` if the source does not show that.
    ///
    /// # Errors
    /// The problem of the driver, or a list without the setting of each group.
    fn waf_sync_groups(
        &self,
        _call: &Call,
    ) -> Result<Option<std::collections::BTreeSet<String>>, Problem> {
        Ok(None)
    }

    /// Reads the traffic group's failover state through a protected session.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete reply.
    fn traffic_group(
        &self,
        _call: &Call,
        _group: &str,
    ) -> Result<Option<baseline::ha::TrafficStatus>, Problem> {
        Ok(None)
    }

    /// Reads a bounded native persistence count, if this codec supports it.
    ///
    /// # Errors
    /// The problem of the read or an incomplete scope, identity or summary.
    fn persistence_count(
        &self,
        _call: &Call,
        _query: &stats::persistence::PersistenceQuery,
    ) -> Result<Option<stats::persistence::PersistenceCount>, Problem> {
        Ok(None)
    }

    /// The selected codec for a protected manual `ConfigSync` push.
    fn config_sync_writer(&self) -> Option<&dyn baseline::ha::GroupWriter> {
        None
    }

    /// The Declarative Onboarding codec, if the source can reach the service.
    fn onboarding(&self) -> Option<&dyn baseline::onboarding::OnboardingSource> {
        None
    }

    /// Reads a statistics facet for the view, or returns `None` before any
    /// exchange if the driver has no catalogue route for the kind.
    ///
    /// # Errors
    /// The problem of the statistics driver or row decoder.
    fn read_statistics(
        &self,
        _call: &Call,
        _view: &View,
        _kind: &Kind,
    ) -> Result<Option<stats::Joined>, Problem> {
        Ok(None)
    }

    /// Whether the account sees the objects of a partition. BIG-IP answers a
    /// read in another partition as it does for an object that is absent.
    ///
    /// # Errors
    /// The problem of the driver.
    fn sees_partition(&self, _call: &Call, _partition: &str) -> Result<bool, Problem> {
        Ok(true)
    }

    /// The application service that owns a folder, from the marker that BIG-IP
    /// keeps on the folder. `None` for a folder with no marker or no folder.
    ///
    /// # Errors
    /// The problem of the driver.
    fn folder_owner(&self, _call: &Call, _folder: &str) -> Result<Option<Box<str>>, Problem> {
        Ok(None)
    }

    /// Reads whether the AS3 service has a stored declaration in this exact
    /// partition. `None` means this source has no dedicated ownership reader.
    /// # Errors
    /// The service refused the request or did not prove presence or absence.
    fn as3_partition_owner(&self, _call: &Call, _partition: &str) -> Result<Option<bool>, Problem> {
        Ok(None)
    }

    /// Reads the plan.
    ///
    /// # Errors
    /// The problem of the driver.
    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem>;

    /// The mark of the hardware of the device, its base MAC. A list of drivers
    /// compares it, so that two drivers of a list always reach one device. `None`
    /// if the source cannot tell; a list then sends no write through it.
    ///
    /// # Errors
    /// The problem of the driver.
    fn hardware(&self, _call: &Call) -> Result<Option<String>, Problem> {
        Ok(None)
    }

    /// The key of each object of a kind, without its settings. `None` if the
    /// source has no such read: a read of the whole kind then gives them.
    ///
    /// # Errors
    /// The problem of the driver.
    fn names(&self, _call: &Call, _kind: &Kind) -> Result<Option<Vec<ObjectRef>>, Problem> {
        Ok(None)
    }

    /// True if a second [`Self::read`] cannot show a change during the first,
    /// for a call that accepts kept answers.
    fn settled(&self) -> bool {
        false
    }
}

/// A source of the customer that gives canonical observations, such as a
/// cache, a collector or an inventory. It only reads.
pub trait ObservationSource: Send + Sync {
    /// The name, for provenance.
    fn name(&self) -> &str;

    /// Observes each key: present, absent, or unknown with a reason.
    ///
    /// # Errors
    /// A problem with its class. An unknown class is never retryable.
    fn observe(&self, call: &Call, keys: &[ObjectRef]) -> Result<Vec<Observation>, Problem>;
}

/// The digest of [`catalogue`], with its algorithm. It does not parse the catalogue.
pub const CATALOGUE_DIGEST: &str = env!("BIGIP_CATALOGUE_DIGEST");

/// The compiled catalogue: every part, from the packs of bigip-catalogue and
/// the inputs in `catalogue/` of this repository.
///
/// # Panics
/// Never: the build compiles and checks it.
#[must_use]
pub fn catalogue() -> &'static Catalogue {
    static CATALOGUE: OnceLock<Catalogue> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let text = include_str!(concat!(env!("OUT_DIR"), "/bigip.catalogue"));
        Catalogue::parse(text).expect("the build compiles the catalogue")
    })
}

/// Gives a native problem the code and the class that the error part of the
/// catalogue gives its message ID, from a `message` record: `code` and
/// `class`. The native facts stay. The public catalogue has no such record;
/// a private pack gives them, with their evidence.
pub fn classify(problem: &mut Problem) {
    use bigip_object::catalogue::Part;
    static MESSAGES: OnceLock<std::collections::BTreeMap<String, (String, bigip_call::Class)>> =
        OnceLock::new();
    let messages = MESSAGES.get_or_init(|| {
        catalogue()
            .records_of(Part::Errors, "message")
            .filter_map(|r| {
                let class = bigip_call::Class::parse(r.get("class")?);
                Some((r.id.to_string(), (r.get("code")?.to_owned(), class)))
            })
            .collect()
    });
    let Some(id) = problem.native.message_id.as_deref() else {
        return;
    };
    if let Some((code, class)) = messages.get(id) {
        problem.code.clone_from(code);
        problem.class = *class;
    }
}

/// The kinds whose one field is the state of a device step.
const STEPS: [&str; 8] = [
    bigip_planner::baseline::network_objects::KIND,
    bigip_planner::baseline::license::KIND,
    bigip_planner::baseline::trust::KIND,
    bigip_planner::baseline::device_groups::KIND,
    bigip_planner::baseline::failover::KIND,
    bigip_planner::baseline::traffic_groups::KIND,
    bigip_planner::baseline::counters::KIND,
    bigip_planner::baseline::file_objects::KIND,
];

/// The schema of the adaptor, with the catalogue and the internal DO
/// and iApps evidence used to qualify engine transactions.
#[must_use]
pub fn schema() -> &'static Schema {
    static SCHEMA: OnceLock<Schema> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        use bigip_object::{Field, KindSchema};
        use bigip_planner::baseline::network;
        use bigip_planner::baseline::onboarding::{KIND, STATE};

        let catalogue = catalogue().schema();
        // This kind is a journal key for an engine, rather than a native
        // object offered by the generated workload models.
        let onboarding = KindSchema::new(KIND).field(Field::new(STATE, Form::Text));
        let iapps = [
            bigip_planner::iapps::SERVICE,
            bigip_planner::iapps::TEMPLATE,
        ]
        .map(|kind| {
            KindSchema::new(kind).field(Field::new(bigip_planner::iapps::STATE, Form::Text))
        });
        let extensions = KindSchema::new(bigip_planner::baseline::extensions::KIND).field(
            Field::new(bigip_planner::baseline::extensions::STATE, Form::Text),
        );
        let lx_block = KindSchema::new(bigip_application::iapps_lx::KIND)
            .field(Field::new(bigip_application::iapps_lx::STATE, Form::Text));
        let tenant = KindSchema::new(bigip_planner::as3::KIND)
            .field(Field::new(bigip_planner::as3::STATE, Form::Text));
        let software = KindSchema::new(bigip_planner::baseline::software::KIND).field(Field::new(
            bigip_planner::baseline::software::STATE,
            Form::Text,
        ));
        let software_boot = KindSchema::new(bigip_planner::baseline::software_boot::KIND).field(
            Field::new(bigip_planner::baseline::software_boot::STATE, Form::Text),
        );
        let network = [network::Service::Dns, network::Service::Ntp]
            .into_iter()
            .flat_map(network::Service::fields)
            .fold(KindSchema::new(network::KIND), |schema, field| {
                schema.field(Field::new(field, Form::Text))
            });
        let steps = STEPS.map(|kind| {
            KindSchema::new(kind)
                .field(Field::new(bigip_planner::baseline::step::STATE, Form::Text))
        });
        let records = KindSchema::new("ltm/data-group/internal/records")
            // A record without data has an empty text, and `none` is a word there.
            .field(Field::new("data", Form::Text).omitted(""));
        let own: Vec<_> = [
            onboarding,
            extensions,
            lx_block,
            tenant,
            software,
            software_boot,
            network,
            records,
        ]
        .into_iter()
        .chain(steps)
        .chain(iapps)
        .chain(codec::dns::kinds(&catalogue))
        .chain(codec::listener::kinds(&catalogue))
        .chain(codec::node::kinds(&catalogue))
        .chain([codec::ssl::kind(), codec::ltm_policy::kind(&catalogue)])
        .collect();
        // The codecs give an object of these kinds as a part, so it is not a
        // nested block too.
        let parts: BTreeSet<Kind> = own.iter().map(|known| known.kind.clone()).collect();
        let mut schema = Schema::new(catalogue.kinds().cloned().chain(own).map(|mut known| {
            let kind = known.kind.path();
            known
                .fields
                .retain(|f| f.form.block().is_none_or(|block| !parts.contains(block)));
            for field in &mut known.fields {
                if has_no_fixed_default(&kind, &field.name) {
                    field.omitted = None;
                }
                if let Some(default) = corrected_default(&kind, &field.name) {
                    field.omitted = Some(default.into());
                }
            }
            known
        }));
        schema.supplied = catalogue.supplied;
        schema.supplied_names = catalogue.supplied_names;
        schema.digest = catalogue.digest;
        schema
    })
}

/// The field that holds the code of a kind with code, such as an iRule.
pub const CODE: &str = "code";

/// The one normaliser: native records to observations, with defaults from the
/// pack. Every source passes through it, so equal data gives equal facts.
#[must_use]
pub fn normalise(authority: &str, batch: &Batch) -> Vec<Observation> {
    let schema = schema();
    let provenance = |key: &ObjectRef, revision| Provenance {
        source: batch
            .joined
            .objects
            .get(key)
            .unwrap_or(&batch.source)
            .as_str()
            .into(),
        revision,
        complete: batch.complete,
    };
    let mut out = Vec::new();
    for native in &batch.inputs {
        let input = &native.input;
        let key = ObjectRef::new(
            input.kind.clone(),
            input.name.as_deref().unwrap_or_default(),
        );
        let mut observation = observe(
            authority,
            &key,
            input,
            schema,
            &provenance(&key, native.revision),
        );
        observation.activation = batch.activations.get(&key).cloned();
        out.push(observation);
    }
    for places in repeats::differing(&batch.inputs).into_values() {
        let reason = format!(
            "the text defines it {} times, with different settings",
            places.len()
        );
        for place in places {
            out[place].presence = Presence::Unknown(UnreadReason::Failed(reason.as_str().into()));
        }
    }
    for key in &batch.absent {
        let mut absent = Observation::present(
            authority,
            key.clone(),
            provenance(key, batch.epochs.get(key).copied()),
        );
        absent.presence = Presence::Absent;
        absent.activation = batch.activations.get(key).cloned();
        out.push(absent);
    }
    for (key, problem) in &batch.joined.unread.names {
        let reason = UnreadReason::Failed(problem.to_string().into());
        out.push(unknown(authority, key.clone(), &batch.source, reason));
    }
    out
}

/// Keeps each part of a kind that no field of the catalogue holds, such as
/// a rule of an LTM policy from REST, under the last word of its kind.
fn undeclared_parts(
    authority: &str,
    key: &ObjectRef,
    input: &Input,
    known: &bigip_object::KindSchema,
    schema: &Schema,
    provenance: &Provenance,
    observation: &mut Observation,
) {
    // With one field of parts, that field holds every part.
    let declared = |kind: &bigip_object::Kind| {
        parts_fields(known) == 1
            || known
                .fields
                .iter()
                .any(|f| matches!(&f.form, Form::Parts(k) if k == kind))
    };
    for part in input.parts.iter().filter(|p| !declared(&p.kind)) {
        let part_name = part.name.as_deref().unwrap_or_default();
        let part_key = key.clone().part(part.kind.clone(), part_name);
        let path = part.kind.path();
        let word = path.rsplit('/').next().unwrap_or_default();
        let part = observe(authority, &part_key, part, schema, provenance);
        observation
            .parts
            .entry(format!("{word}/{part_name}").into())
            .or_insert(part);
    }
}

/// Records the source of each field that another driver gave, and each
/// field that another driver gives with a different value. The first driver
/// keeps its value.
fn annotate(authority: &str, observations: &mut [Observation], joined: &Joined) {
    for mine in observations.iter_mut() {
        let Some(why) = joined.failed.get(&mine.key) else {
            continue;
        };
        for state in mine.fields.values_mut() {
            if *state == FieldState::Unread(UnreadReason::Unsupported) {
                *state = FieldState::Unread(UnreadReason::Failed(why.as_str().into()));
            }
        }
    }
    for other in &joined.others {
        let theirs: BTreeMap<ObjectRef, Observation> = normalise(authority, other)
            .into_iter()
            .map(|o| (o.key.clone(), o))
            .collect();
        for mine in observations.iter_mut() {
            let Some(found) = theirs.get(&mine.key) else {
                continue;
            };
            let given = joined.fields.get(&mine.key);
            compare(mine, found, given);
        }
    }
}

fn compare(
    mine: &mut Observation,
    theirs: &Observation,
    given: Option<&BTreeMap<Box<str>, String>>,
) {
    for (name, state) in &theirs.fields {
        if given.is_some_and(|g| {
            g.get(name)
                .is_some_and(|s| **s == *theirs.provenance.source)
        }) {
            mine.sources.insert(name.clone(), theirs.provenance.clone());
            continue;
        }
        let Some(kept) = mine.fields.get(name) else {
            continue;
        };
        let opaque = |s: &FieldState| matches!(s, FieldState::Opaque(_));
        if kept.is_read()
            && state.is_read()
            && !opaque(kept)
            && !opaque(state)
            && !kept.same_value(state)
            && !kept.value().zip(state.value()).is_some_and(|(one, other)| {
                bigip_planner::rule_text::same(&theirs.key.kind, name, one, other)
            })
        {
            mine.differences
                .entry(name.clone())
                .or_default()
                .push((theirs.provenance.clone(), state.clone()));
        }
    }
    for (name, part) in &mut mine.parts {
        if let Some(other) = theirs.parts.get(name) {
            compare(part, other, None);
        }
    }
}

/// The native ownership marker, whether the codec gave a word or tmsh
/// preserved it in the input's uncatalogued settings.
fn retain_application_service(input: &Input, observation: &mut Observation) {
    let marker = bigip_planner::iapps::OWNER;
    let owner = input
        .words
        .get(marker)
        .map(AsRef::as_ref)
        .into_iter()
        .chain(
            input
                .lists
                .get(marker)
                .into_iter()
                .flatten()
                .map(|value| bigip_conf_tree::tmsh::unquote(value)),
        )
        .find(|owner| !matches!(*owner, "" | "none"));
    if let Some(owner) = owner {
        observation
            .fields
            .insert(marker.into(), FieldState::explicit(Value::from(owner)));
    }
}

/// The partition in the full name of an object. It counts as a default, so no create
/// writes it again.
fn partition(input: &Input) -> FieldState {
    let path = input
        .name
        .as_deref()
        .and_then(|name| name.strip_prefix('/'));
    match path.and_then(|path| path.split_once('/')) {
        Some((partition, _)) => FieldState::default_value(partition, PACK),
        None => FieldState::Unset,
    }
}

/// The Citrix client bundle that a connectivity profile has when no source gives
/// one: the bundle with this name in the partition of the profile. A saved
/// configuration has no line for it.
fn partition_bundle(kind: &Kind, name: &str, input: &Input) -> Option<FieldState> {
    if name != "citrix-client-bundle" || kind.path() != "apm/profile/connectivity" {
        return None;
    }
    let partition = partition(input);
    let bundle = format!("/{}/default-citrix-client-bundle", partition.value()?);
    Some(FieldState::default_value(bundle.as_str(), PACK))
}

/// A field that the catalogue does not describe stays as the source wrote it,
/// under its native name.
fn undescribed_lists(input: &Input, known: &KindSchema, observation: &mut Observation) {
    for (name, texts) in &input.lists {
        if known.get(name).is_none() && !observation.fields.contains_key(name) {
            let text = texts.join("\n");
            let state = FieldState::Opaque(text.into());
            observation.fields.insert(name.clone(), state);
        }
    }
}

/// Whether a source left out a field at a default that is not known, and has no
/// parts for it.
fn is_left_out(input: &Input, name: &str, form: &Form) -> bool {
    let has_parts = |kind: &Kind| input.parts.iter().any(|part| part.kind == *kind);
    input.not_given.contains(name)
        && codec::is_unstated(&input.kind, name)
        && !matches!(form, Form::Parts(kind) if has_parts(kind))
}

/// The observation of one native record and its parts.
fn observe(
    authority: &str,
    key: &ObjectRef,
    input: &Input,
    schema: &Schema,
    provenance: &Provenance,
) -> Observation {
    let mut observation = Observation::present(authority, key.clone(), provenance.clone());
    retain_application_service(input, &mut observation);
    let Some(known) = schema.get(&input.kind) else {
        return observation;
    };
    let add_part = |owner: &mut Observation, kind: &Kind, part_name: &str, name: &str, part| {
        let part_key = key.clone().part(kind.clone(), part_name);
        let part = observe(authority, &part_key, part, schema, provenance);
        let entry = part_entry(known, name, part_name);
        owner.parts.entry(entry.into()).or_insert(part);
    };
    for field in &known.fields {
        let name = field.name.as_ref();
        if field.form.block().is_some() {
            let one =
                |key: &ObjectRef, block: &Input| observe(authority, key, block, schema, provenance);
            observe_blocks(&mut observation, input, name, one);
            continue;
        }
        let given = input.words.contains_key(name)
            || input.lists.contains_key(name)
            || input.collections.contains_key(name);
        let unfit = codec::rest::unfit(input, name);
        let state = match &field.form {
            Form::List(item) if let Some(words) = input.lists.get(name) => {
                let words = words.iter().map(|word| item.read(word));
                FieldState::explicit(Value::List(words.collect()))
            }
            Form::List(_) if let Some(text) = input.words.get(name) => {
                FieldState::Opaque(text.clone())
            }
            _ if let Some(text) = unfit => FieldState::Opaque(text.into()),
            _ if let Some(reason) = input.failed.get(name) => {
                FieldState::Unread(UnreadReason::Failed(reason.clone()))
            }
            // The object has its default there, which a create gives again. So the
            // field is not in the observation, and does not stop a way back.
            form if !given && is_left_out(input, name, form) => continue,
            // A part that a source gives without its whole collection, such
            // as a minimal policy document, is kept; the collection is
            // unread.
            Form::Parts(kind) if !given && input.not_given.contains(name) => {
                let single = parts_fields(known) == 1;
                for part in input.parts.iter().filter(|p| single || p.kind == *kind) {
                    let part_name = part.name.as_deref().unwrap_or_default();
                    add_part(&mut observation, kind, part_name, name, part);
                }
                FieldState::Unread(UnreadReason::Unsupported)
            }
            // A reply without a number does not say that the object has none.
            Form::Integer if !given && codec::is_unstated(&input.kind, name) => continue,
            // The source does not give the field, such as a field that the
            // device sets, in a saved configuration.
            _ if !given && input.not_given.contains(name) => {
                FieldState::Unread(UnreadReason::Unsupported)
            }
            Form::Parts(kind) => {
                let mut names = BTreeSet::new();
                let mut unique = true;
                let single = parts_fields(known) == 1;
                for part in input.parts.iter().filter(|p| single || p.kind == *kind) {
                    let part_name = part.name.as_deref().unwrap_or_default();
                    unique &= names.insert(part_name);
                    add_part(&mut observation, kind, part_name, name, part);
                }
                collection(input.collections.get(name).copied(), &names, unique)
            }
            Form::Links(_) if input.lists.contains_key(name) => links(field, &input.lists[name]),
            _ => match input.words.get(name) {
                Some(text) if codec::blocks::keeps_none(&input.kind, name, text) => {
                    FieldState::explicit(Value::from(&**text))
                }
                Some(text) => state_of(field, text),
                // A part such as a pool member is named after its node.
                None if known.named_after.as_deref() == Some(name) => named(known, field, input),
                // No source gives it: the name of the object has it.
                None if name == codec::listener::PARTITION => partition(input),
                None if let Some(bundle) = partition_bundle(&input.kind, name, input) => bundle,
                None => match &field.omitted {
                    Some(default) if field.form == Form::Time && is_no_time(default) => {
                        FieldState::Unset
                    }
                    Some(default) => FieldState::default_value(field.form.read(default), PACK),
                    None => FieldState::Unset,
                },
            },
        };
        observation.fields.insert(name.into(), state);
    }
    if let Some(code) = &input.code {
        let code = FieldState::explicit(Value::Text(code.clone()));
        observation.fields.insert(CODE.into(), code);
    }
    undescribed_lists(input, known, &mut observation);
    undeclared_parts(
        authority,
        key,
        input,
        known,
        schema,
        provenance,
        &mut observation,
    );
    seal(&mut observation);
    observation
}

/// Adds the nested blocks of one field.
fn observe_blocks(
    observation: &mut Observation,
    input: &Input,
    name: &str,
    observe: impl Fn(&ObjectRef, &Input) -> Observation,
) {
    if let Some(blocks) = input.blocks.get(name) {
        let one = |block: &Input| {
            let key = ObjectRef {
                kind: block.kind.clone(),
                name: block.name.clone().filter(|name| !name.is_empty()),
                parent: Some(Box::new(observation.key.clone())),
            };
            observe(&key, block)
        };
        let blocks = blocks.iter().map(one).collect();
        observation.blocks.insert(name.into(), blocks);
    }
    // The text of the source stays too, for a comparison and a delete.
    if let Some(texts) = input.lists.get(name) {
        let text = FieldState::Opaque(texts.join("\n").into());
        observation.fields.insert(name.into(), text);
    }
}

/// The state of a list of references. One short name makes the list opaque.
fn links(field: &Field, names: &[Box<str>]) -> FieldState {
    if names.iter().any(|name| codec::is_short(field, name)) {
        return FieldState::Opaque(names.join("\n").into());
    }
    let names = names.iter().map(|name| Value::Text(name.clone()));
    FieldState::explicit(Value::List(names.collect()))
}

/// The state of the field that a part is named after.
fn named(known: &KindSchema, field: &Field, input: &Input) -> FieldState {
    let name = input.name.as_deref();
    let target = match name {
        Some(name) if linked(known).is_some() => Some((name, "")),
        name => name.and_then(bigip_object::name::split_port),
    };
    match target {
        None => FieldState::Unset,
        Some((target, _)) if codec::is_short(field, target) => FieldState::Opaque(target.into()),
        Some((target, _)) => FieldState::Known {
            value: Value::Text(target.into()),
            origin: Origin::Calculated,
        },
    }
}

/// Seals each secret field of an object.
fn seal(object: &mut Observation) {
    use bigip_planner::variables::{is_secret, is_variable};
    let variable = is_variable(&object.key.kind);
    let secret = object.fields.keys().filter(|name| is_secret(object, name));
    let secret: Vec<Box<str>> = secret.cloned().collect();
    let kind = object.key.kind.path();
    for (name, state) in &mut object.fields {
        if let FieldState::Opaque(text) = state
            && !secret.contains(name)
        {
            hidden::hide_text(&kind, text);
        }
    }
    for name in secret {
        let Some(state) = object.fields.get_mut(&name) else {
            continue;
        };
        // A variable shows this text for no value. In another object it can be
        // a secret.
        let unset =
            variable && matches!(state.value(), Some(Value::Text(text)) if **text == *"<null>");
        *state = if unset {
            FieldState::Unset
        } else {
            sealed(state)
        };
    }
}

/// What a sealed field shows: `$M$` text is [`ENCRYPTED`] with a short digest
/// of that text, and other text is [`CLEAR`], which a readback after a write
/// refuses. A device shows `****` to a role that cannot see the field, so
/// that text is a field that is not visible. The view never holds the text of a
/// secret field. BIG-IP makes new `$M$` text at each write, so the digest shows
/// a write that leaves the generation as it was, and no one can learn the value
/// from it.
fn sealed(state: &FieldState) -> FieldState {
    let text = match state {
        FieldState::Known { value, .. } => value.to_string(),
        FieldState::Opaque(text) => text.to_string(),
        other => return other.clone(),
    };
    match text.as_str() {
        "" | "none" => FieldState::Unset,
        t if t.bytes().all(|byte| byte == b'*') => FieldState::Unread(UnreadReason::NotVisible),
        // A cache keeps only this form of a secret.
        t if is_sealed(t) => FieldState::Opaque(t.into()),
        t if t.starts_with("$M$") => {
            use sha2::Digest as _;
            let digest = hex::encode(sha2::Sha256::digest(t.as_bytes()));
            FieldState::Opaque(format!("{ENCRYPTED} {}", &digest[..12]).into())
        }
        _ => FieldState::Opaque(CLEAR.into()),
    }
}

/// True for the exact text that [`sealed`] gives for an encrypted value.
fn is_sealed(text: &str) -> bool {
    text.strip_prefix(ENCRYPTED)
        .and_then(|rest| rest.strip_prefix(' '))
        .is_some_and(|digest| digest.len() == 12 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The start of what a secret field shows that the device encrypted.
pub const ENCRYPTED: &str = "<encrypted>";

/// Whether the device keeps this secret in clear text. BIG-IP does so with the
/// name of a community of SNMP, and with the community of a trap.
pub(crate) fn keeps_clear(kind: &Kind, field: &str) -> bool {
    matches!(
        (kind.path().as_str(), field),
        ("sys/snmp/communities", "community-name") | ("sys/snmp/traps", "community")
    )
}

/// True for what a secret field shows when the device encrypted it.
#[must_use]
pub fn is_encrypted(state: &FieldState) -> bool {
    matches!(state, FieldState::Opaque(text) if text.starts_with(ENCRYPTED))
}
/// A secret field that the device shows as clear text.
pub const CLEAR: &str = "<clear>";

/// The state of a collection of parts. An empty collection is a known empty
/// list, and one that the source left out is unset. A collection that the
/// source stated twice, or with one name twice, is opaque: no one can tell
/// which statement BIG-IP keeps.
fn collection(stated: Option<usize>, names: &BTreeSet<&str>, unique: bool) -> FieldState {
    let list = || Value::List(names.iter().map(|&name| Value::Text(name.into())).collect());
    match stated {
        None | Some(0) => FieldState::Unset,
        Some(1) if unique => FieldState::explicit(list()),
        _ => FieldState::Opaque(list().to_string().into()),
    }
}

fn is_port(field: &bigip_object::Field) -> bool {
    &*field.name == "port" || field.name.ends_with("-port")
}

/// Whether a source says that a time is not set. REST gives `epoch` for it, and
/// `0` and `-1` are the defaults of the catalogue.
fn is_no_time(text: &str) -> bool {
    matches!(text, "epoch" | "0" | "-1" | "none" | "")
}

/// The state of a field from the text that a source wrote. Text that does not
/// fit the form of the field stays as it was, as an opaque value.
///
/// tmsh writes `none` for a text field that has no value, such as
/// `description none` in `all-properties`, where REST leaves the field out. A
/// field whose default is `none`, or that takes `none` as a word, keeps the
/// word, because REST writes it too.
fn state_of(field: &Field, text: &str) -> FieldState {
    match &field.form {
        Form::Time if is_no_time(text) => FieldState::Unset,
        // A word that the field takes, such as `none` for a cipher group that
        // a profile clears.
        _ if field.keywords.iter().any(|word| **word == *text) => {
            FieldState::explicit(Value::Text(text.into()))
        }
        // A monitor rule of `none` is no rule: REST leaves the field out.
        Form::Link(_) | Form::Links(_) | Form::Monitors(_) if matches!(text, "" | "none") => {
            FieldState::Unset
        }
        Form::Text if text == "none" && field.omitted.is_none() => FieldState::Unset,
        // No source shows which folder completes the name, so it is not a
        // value that a program can use as a full path.
        Form::Link(_) | Form::Links(_) | Form::Monitors(_) if codec::is_short(field, text) => {
            FieldState::Opaque(text.into())
        }
        // The sources space a monitor rule in different ways.
        Form::Monitors(_) => {
            let words: Vec<_> = text.split_whitespace().collect();
            FieldState::explicit(Value::Text(words.join(" ").into()))
        }
        Form::Text | Form::Network | Form::Link(_) | Form::Links(_) => {
            FieldState::explicit(Value::Text(text.into()))
        }
        // tmsh writes the name of a port, and REST its number.
        Form::Target => {
            let numbered = Value::from(&*bigip_planner::names::with_port_number(text));
            if field.form.accepts(&numbered) {
                FieldState::explicit(numbered)
            } else {
                FieldState::Opaque(text.into())
            }
        }
        // tmsh writes the service in place of a port that has one, such as `sddp`.
        Form::Integer if is_port(field) => {
            let numbered = bigip_planner::names::with_port_number(&format!("*:{text}"));
            match Form::Integer.read(numbered.trim_start_matches("*:")) {
                Value::Text(_) => FieldState::Opaque(text.into()),
                number => FieldState::explicit(number),
            }
        }
        form => match form.read(text) {
            Value::Text(text) => FieldState::Opaque(text),
            value => FieldState::explicit(value),
        },
    }
}

/// True when a value of a customer fits a field of this form.
fn fits(form: &Form, value: &Value) -> bool {
    matches!(
        (form, value),
        (
            Form::Text | Form::Network | Form::Target | Form::Link(_) | Form::Monitors(_),
            Value::Text(_)
        ) | (Form::Integer | Form::Time, Value::Integer(_))
            | (Form::Flag, Value::Flag(_))
            | (Form::Address, Value::Address(_))
            | (Form::Endpoint(_), Value::Endpoint(_))
            | (
                Form::Links(_) | Form::List(_) | Form::Parts(_),
                Value::List(_)
            )
    )
}

/// Checks an observation of a customer against the catalogue: the kind, the
/// key and each field and its value type.
///
/// # Errors
/// `invalid` with the field path.
pub fn check(observation: &Observation) -> Result<(), Problem> {
    let schema = schema();
    let Some(known) = schema.get(&observation.key.kind) else {
        return Err(refuse(
            observation,
            format!("{} is not a catalogued kind", observation.key.kind.path()),
        ));
    };
    check_fields(observation, known, schema, "")
}

fn parts_fields(known: &KindSchema) -> usize {
    known
        .fields
        .iter()
        .filter(|field| matches!(field.form, Form::Parts(_)))
        .count()
}

/// The key of a part among the parts of its owner: the name of the part, or,
/// for a kind with more than one collection of parts, the field and the
/// name, such as `urls/http:/a`. A field path names a part the same way:
/// `urls`, `http:/a`, `is-allowed`.
#[must_use]
pub fn part_entry(known: &KindSchema, field: &str, name: &str) -> String {
    if parts_fields(known) > 1 {
        format!("{field}/{name}")
    } else {
        name.to_owned()
    }
}

fn refuse(observation: &Observation, what: String) -> Problem {
    Problem::new(Class::Invalid, "bigip.observation.invalid", what)
        .target(observation.key.to_string())
}

fn check_fields(
    observation: &Observation,
    known: &KindSchema,
    schema: &Schema,
    path: &str,
) -> Result<(), Problem> {
    for (name, state) in &observation.fields {
        let field = known.fields.iter().find(|field| *field.name == **name);
        let fits = match (field, state.value()) {
            (Some(_), None) => true,
            (Some(field), Some(Value::Text(word))) if field.keywords.contains(word) => true,
            (Some(field), Some(value)) => fits(&field.form, value),
            (None, value) => {
                (&**name == bigip_planner::iapps::OWNER
                    || (&**name == CODE && known.code.is_some()))
                    && value.is_none_or(|value| matches!(value, Value::Text(_)))
            }
        };
        if !fits {
            let what = match (field, state.value()) {
                (Some(_), Some(value)) => format!("{path}{name} has the wrong type: {value}"),
                _ => format!("{path}{name} is not a field of {}", known.kind.path()),
            };
            return Err(refuse(observation, what));
        }
    }
    for (name, part) in &observation.parts {
        let field = known.fields.iter().find(|field| match &field.form {
            Form::Parts(kind) => part.key.kind == *kind,
            _ => false,
        });
        let known_part = field.and_then(|_| schema.get(&part.key.kind));
        let right_key = field.is_some_and(|field| {
            part_entry(
                known,
                &field.name,
                part.key.name.as_deref().unwrap_or_default(),
            ) == name.as_ref()
        });
        let Some(known_part) = known_part.filter(|_| right_key) else {
            return Err(refuse(
                observation,
                format!("the part {name} has the wrong key"),
            ));
        };
        check_fields(part, known_part, schema, &format!("{path}{name}."))?;
    }
    Ok(())
}

/// Makes the view of one load: the objects of the native records, with their
/// links, and the facts of each observation.
///
/// # Errors
/// `invalid` when the records name the same object twice.
pub fn view(
    authority: &str,
    inputs: Vec<Input>,
    observations: Vec<Observation>,
    coverage: Coverage,
) -> Result<View, Problem> {
    // Two keys of one object, such as a pool and one of its members, read it
    // two times, and a text can define it two times. The first one stays, in
    // the links and in the observation. A part that a source states twice
    // keeps its first statement, and the observation of its collection is
    // opaque.
    let mut seen = BTreeSet::new();
    let inputs = inputs
        .into_iter()
        .filter(|input| seen.insert((input.kind.clone(), input.name.clone())))
        .map(without_repeated_parts)
        .collect();
    let view = View::build(authority, schema(), coverage, inputs)
        .map_err(|error| Problem::new(Class::Invalid, "bigip.view.build", error.to_string()))?;
    let mut seen = BTreeSet::new();
    let first = observations
        .into_iter()
        .filter(|observation| seen.insert(observation.key.clone()));
    Ok(view.observed(first.collect::<Vec<_>>()))
}

fn without_repeated_parts(mut input: Input) -> Input {
    let mut seen = BTreeSet::new();
    let parts = std::mem::take(&mut input.parts);
    input.parts = parts
        .into_iter()
        .filter(|part| seen.insert((part.kind.clone(), part.name.clone())))
        .map(without_repeated_parts)
        .collect();
    input
}

/// Makes the view of canonical observations, such as those of a source of the
/// customer. Each present object becomes a record, so a view from either entry
/// has the same objects and links.
///
/// # Errors
/// As [`view`].
pub fn observed(authority: &str, observations: Vec<Observation>) -> Result<View, Problem> {
    let inputs = observations.iter().filter_map(input_of).collect();
    view(
        authority,
        inputs,
        observations,
        Coverage::Kinds(BTreeSet::new()),
    )
}

/// The record of a present observation, with each value as a source writes it.
fn input_of(observation: &Observation) -> Option<Input> {
    if observation.presence != Presence::Present {
        return None;
    }
    let key = &observation.key;
    let name = key.name.as_deref().unwrap_or_default();
    let mut input = Input::new(key.kind.as_str(), name);
    let known = schema().get(&key.kind);
    for (field, state) in &observation.fields {
        let form = known
            .and_then(|known| known.get(field))
            .map(|field| &field.form);
        if let Some(Form::Parts(_)) = form {
            if state.value().is_some() {
                input.collections.insert(field.clone(), 1);
            }
            continue;
        }
        match state.value() {
            Some(Value::Text(code)) if &**field == CODE => input.code = Some(code.clone()),
            Some(Value::List(items)) => {
                let items = items.iter().map(|item| item.to_string().into()).collect();
                input.lists.insert(field.clone(), items);
            }
            Some(value) => {
                input.words.insert(field.clone(), value.to_string().into());
            }
            None => {}
        }
    }
    input.parts = observation.parts.values().filter_map(input_of).collect();
    for (field, blocks) in &observation.blocks {
        let blocks = blocks.iter().filter_map(input_of).collect();
        input.blocks.insert(field.clone(), blocks);
    }
    Some(input)
}

/// The bound sources of one device.
#[derive(Clone)]
pub enum Bound {
    /// A codec over a driver.
    Codec(Arc<dyn Source>),
    /// A source of the customer.
    Observations(Arc<dyn ObservationSource>),
}

impl std::fmt::Debug for Bound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Codec(_) => f.write_str("Bound::Codec"),
            Self::Observations(source) => write!(f, "Bound::Observations({})", source.name()),
        }
    }
}

/// Loads a read through a bound source.
///
/// # Errors
/// The problem of the source; `invalid` for an unknown kind or link, or for
/// an observation that the catalogue refuses; `stale` with the code
/// `bigip.load.unstable` when the reads never agree; `unsupported` for whole
/// kinds from a source of the customer, which observes keys only.
pub fn load(call: &Call, authority: &str, bound: &Bound, read: &Read) -> Result<View, Problem> {
    load_with(&call.fresh(), authority, bound, read)
}

/// As [`load`], and each cache in the source can give an answer that is less
/// than `max_age` old. With zero, the device answers and the caches keep the
/// answer. Never use it for a read that protects a write.
///
/// # Errors
/// As [`load`].
pub fn load_kept(
    call: &Call,
    authority: &str,
    bound: &Bound,
    read: &Read,
    max_age: std::time::Duration,
) -> Result<View, Problem> {
    load_with(&call.accept_kept(max_age), authority, bound, read)
}

fn load_with(call: &Call, authority: &str, bound: &Bound, read: &Read) -> Result<View, Problem> {
    match bound {
        Bound::Codec(source) => {
            let mut view = read_with(call, authority, source.as_ref(), read)?;
            // The copies that traffic uses in the place of a named object.
            let copies = copy::successor::to_read(view.observations(), &read.names);
            if !copies.is_empty() {
                let mut read = read.clone();
                read.names.extend(copies);
                view = read_with(call, authority, source.as_ref(), &read)?;
            }
            Ok(view)
        }
        Bound::Observations(source) => {
            if !kinds(read)?.is_empty() {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.load.observations",
                    "a source of the customer observes keys, not whole kinds",
                ));
            }
            let observations = source.observe(call, &read.names)?;
            for observation in &observations {
                check(observation)?;
            }
            observed(authority, observations)
        }
    }
}

/// What a load reads: keys, every object of a kind, and every object of each
/// kind that a `follow` path reaches, such as `default-pool.members.node`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    /// The kinds whose objects to read in full.
    pub kinds: BTreeSet<Kind>,
    /// The keys to read.
    pub names: Vec<ObjectRef>,
    /// The links to follow from each kind and from the kind of each key that
    /// has them. Each path reads every kind that it reaches, not only the
    /// first.
    pub follow: Vec<String>,
    /// True if the source covers every partition, such as an account with
    /// access to all of them, or a UCS archive. Only a whole read proves that
    /// an object of a kind that it read in full is not there.
    pub whole: bool,
    /// True if the load goes on without a kind that the source refuses to
    /// read. The view keeps the reason in [`View::refused`].
    pub partial: bool,
}

impl Read {
    /// Every object of a kind, such as `ltm/virtual`.
    #[must_use]
    pub fn kind(kind: &str) -> Self {
        Self::all_of([kind])
    }

    /// Every object of some kinds.
    #[must_use]
    pub fn all_of<'k>(kinds: impl IntoIterator<Item = &'k str>) -> Self {
        Self {
            kinds: kinds.into_iter().map(Kind::new).collect(),
            ..Self::default()
        }
    }

    /// One object.
    #[must_use]
    pub fn key(key: ObjectRef) -> Self {
        Self::keys([key])
    }

    /// Some objects.
    #[must_use]
    pub fn keys(keys: impl IntoIterator<Item = ObjectRef>) -> Self {
        Self {
            names: keys.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Follows a path of links, and reads every kind that it reaches.
    #[must_use]
    pub fn follow(mut self, path: &str) -> Self {
        self.follow.push(path.to_owned());
        self
    }

    /// Marks the source as one that covers every partition.
    #[must_use]
    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }

    /// Goes on without a kind that the source refuses to read. A device that
    /// does not answer still fails the load.
    #[must_use]
    pub fn partial(mut self) -> Self {
        self.partial = true;
        self
    }
}

impl From<&[ObjectRef]> for Read {
    fn from(keys: &[ObjectRef]) -> Self {
        Self::keys(keys.iter().cloned())
    }
}

impl<const N: usize> From<&[ObjectRef; N]> for Read {
    fn from(keys: &[ObjectRef; N]) -> Self {
        Self::keys(keys.iter().cloned())
    }
}

impl From<Vec<ObjectRef>> for Read {
    fn from(keys: Vec<ObjectRef>) -> Self {
        Self::keys(keys)
    }
}

impl From<&Vec<ObjectRef>> for Read {
    fn from(keys: &Vec<ObjectRef>) -> Self {
        Self::keys(keys.iter().cloned())
    }
}

/// The kinds that a read reads in full.
///
/// # Errors
/// `invalid` for a kind or a link that the catalogue does not know, or for a
/// provisioning key that names no module; `unsupported` for a kind that has
/// only records of the running system.
pub fn kinds(read: &Read) -> Result<BTreeSet<Kind>, Problem> {
    let schema = schema();
    let unknown = |what: String| {
        Problem::new(
            Class::Invalid,
            "bigip.load.unknown",
            format!("{what} is not known"),
        )
    };
    for key in &read.names {
        if key.kind.path() == PROVISION && module(key).is_none() {
            return Err(no_module(key));
        }
        bigip_planner::variables::check_name(key)?;
    }
    let mut from: BTreeSet<Kind> = read.names.iter().map(|key| key.kind.clone()).collect();
    from.extend(read.kinds.iter().cloned());
    let mut kinds = read.kinds.clone();
    for start in &from {
        if schema.get(start).is_none() {
            return Err(unknown(start.to_string()));
        }
        if codec::is_runtime(start) {
            return Err(codec::no_configuration(start));
        }
    }
    for path in &read.follow {
        let mut fits = false;
        let mut missing = None;
        for start in &from {
            match walk(start, path) {
                Ok(found) => {
                    fits = true;
                    kinds.extend(found);
                }
                Err(link) => missing = missing.or(Some(link)),
            }
        }
        if !fits {
            return Err(unknown(
                missing.unwrap_or_else(|| format!("the path {path}")),
            ));
        }
    }
    // A member of an apply cycle needs its owner, and the kinds whose links
    // reach the owner, so that the plan can add the apply. An owner that
    // traffic uses changes through a staged copy, whose switch changes its
    // users: the LTM policies of a WAF policy, the virtual servers of an
    // access profile.
    for key in &read.names {
        kinds.extend(cycle::reach(&key.kind));
        kinds.extend(codec::firewall::reach(&key.kind));
        let mut root = key;
        while let Some(parent) = root.parent.as_deref() {
            root = parent;
        }
        kinds.extend(copy::user_kinds(&root.kind));
    }
    Ok(kinds)
}

/// The kinds that a path of links reaches from a kind, or the first link that
/// is not there.
fn walk(start: &Kind, path: &str) -> Result<BTreeSet<Kind>, String> {
    let mut kinds = BTreeSet::new();
    let mut at = vec![start.clone()];
    let mut steps = path.split('.').peekable();
    while let Some(step) = steps.next() {
        let mut next = vec![];
        for kind in &at {
            match reached(kind, step) {
                Some(Reached::Part(part)) => next.push(part),
                // With a step more, only the kinds that have it are read:
                // `profiles.cert-key-chain` needs no HTTP profile.
                Some(Reached::Links(to)) => {
                    let to = match steps.peek() {
                        Some(more) => members(&to)
                            .into_iter()
                            .filter(|kind| reached(kind, more).is_some())
                            .collect(),
                        None => to,
                    };
                    kinds.extend(to.iter().cloned());
                    next.extend(to);
                }
                None => {}
            }
        }
        if next.is_empty() {
            return Err(format!("the link {step} of {}", at[0]));
        }
        at = next;
    }
    Ok(kinds)
}

/// Where one step of a path goes.
enum Reached {
    Part(Kind),
    Links(Vec<Kind>),
}

fn reached(kind: &Kind, step: &str) -> Option<Reached> {
    let field = schema().get(kind).and_then(|known| known.get(step));
    let part = match field.map(|field| &field.form) {
        Some(Form::Parts(part)) => part.clone(),
        Some(form) if !form.targets().is_empty() => {
            return Some(Reached::Links(form.targets().to_vec()));
        }
        form => {
            let entries = codec::text_entries(kind).chain(codec::read_entries(kind));
            let mut found = entries.filter(|(field, _)| *field == step);
            let part = found.next().map(|(_, part)| part);
            part.or_else(|| form.and_then(Form::block).cloned())?
        }
    };
    // An entry with the name of its target is a link with settings, so the step
    // goes to the target.
    let entry = schema().get(&part).and_then(linked);
    Some(match entry {
        Some(field) => Reached::Links(field.form.targets().to_vec()),
        None => Reached::Part(part),
    })
}

/// The link of an entry that has the whole name of its target, such as a profile
/// of a virtual server. A pool member has the name of its node and a port.
#[must_use]
pub fn linked(entry: &KindSchema) -> Option<&Field> {
    let field = entry.get(entry.named_after.as_deref()?)?;
    let node = |kind: &Kind| kind.path() == "ltm/node";
    (!field.form.targets().iter().any(node)).then_some(field)
}

/// The kinds, with each family as its members.
fn members(kinds: &[Kind]) -> Vec<Kind> {
    let known = |family: &Kind| {
        let found = schema().kinds().map(|known| known.kind.clone());
        found
            .filter(|kind| kind.is(family) && !codec::is_runtime(kind))
            .collect::<Vec<_>>()
    };
    kinds
        .iter()
        .flat_map(|kind| {
            if kind.as_str().ends_with('*') {
                known(kind)
            } else {
                vec![kind.clone()]
            }
        })
        .collect()
}

/// The problem of a provisioning key that names no module.
#[must_use]
pub fn no_module(key: &ObjectRef) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.key.invalid",
        format!("{key} names no module: a module is in no partition, so use a name such as ltm"),
    )
}

/// The key that a source gives for a requested key.
fn source_key(key: &ObjectRef) -> ObjectRef {
    match module(key) {
        Some(name) => ObjectRef::new(key.kind.clone(), name),
        None => key.clone(),
    }
}

/// Answers each request in the old form `/ltm` under that name, because the
/// digests of a stored run include it.
fn answer_old_names(batch: &mut Batch, plan: &ReadPlan, asked: &[ObjectRef]) {
    for old in asked {
        let new = source_key(old);
        if new == *old {
            continue;
        }
        let keep = asked.contains(&new) || in_kinds(&plan.kinds, &new.kind);
        let found = |native: &Native| key_of(native).as_ref() == Some(&new);
        if let Some(native) = batch.inputs.iter().find(|native| found(native)) {
            let mut native = native.clone();
            native.input.name.clone_from(&old.name);
            batch.inputs.retain(|native| keep || !found(native));
            batch.inputs.push(native);
        }
        if batch.absent.contains(&new) {
            batch.absent.retain(|key| keep || *key != new);
            batch.absent.push(old.clone());
        }
    }
}

/// The key of a native record.
fn key_of(native: &Native) -> Option<ObjectRef> {
    let name = native.input.name.as_deref()?;
    Some(ObjectRef::new(native.input.kind.clone(), name))
}

/// The limit of reads for a device that changes during each read.
const ATTEMPTS: usize = 4;

/// The keys of a kind in a batch, sorted.
pub(crate) fn names_in(batch: &Batch, kind: &Kind) -> Result<Vec<ObjectRef>, Problem> {
    if let Some(problem) = batch.joined.unread.kinds.values().next() {
        return Err(problem.clone().operation("adaptor.names"));
    }
    let kinds = BTreeSet::from([kind.clone()]);
    let keys: BTreeSet<ObjectRef> = batch
        .inputs
        .iter()
        .filter(|native| in_kinds(&kinds, &native.input.kind))
        .filter_map(key_of)
        .collect();
    Ok(keys.into_iter().collect())
}

/// The key of each object of a kind, through a codec.
pub(crate) fn names(
    call: &Call,
    source: &dyn Source,
    kind: &Kind,
) -> Result<Vec<ObjectRef>, Problem> {
    let kinds = kinds(&Read::kind(kind.as_str()))?;
    if let Some(mut names) = source.names(call, kind)? {
        names.sort();
        return Ok(names);
    }
    let plan = ReadPlan {
        kinds,
        ..ReadPlan::default()
    };
    names_in(&source.read(call, &plan)?, kind)
}

/// Reads until two reads in a row agree, if the source has revisions.
pub(crate) fn read_settled(
    call: &Call,
    source: &dyn Source,
    plan: &ReadPlan,
) -> Result<Batch, Problem> {
    let first = source.read(call, plan)?;
    settle(call, source, plan, first)
}

/// Reads again after the first answer, until two reads in a row agree.
fn settle(
    call: &Call,
    source: &dyn Source,
    plan: &ReadPlan,
    mut batch: Batch,
) -> Result<Batch, Problem> {
    type Revisions = BTreeSet<(Kind, Option<Box<str>>, Option<u64>)>;
    let revisions = |batch: &Batch| -> Revisions {
        let each = batch.inputs.iter();
        each.map(|n| (n.input.kind.clone(), n.input.name.clone(), n.revision))
            .collect()
    };
    let mut attempts = 1;
    while batch.inputs.iter().any(|native| native.revision.is_some()) {
        let again = source.read(call, plan)?;
        attempts += 1;
        if revisions(&again) == revisions(&batch) {
            break;
        }
        if attempts >= ATTEMPTS {
            return Err(Problem::new(
                Class::Stale,
                "bigip.load.unstable",
                "the configuration changed during each read",
            ));
        }
        batch = again;
    }
    Ok(batch)
}

/// Reads through a codec. A source with revisions is read until two reads in
/// a row agree, because the configuration can change during a read.
pub(crate) fn read_codec(
    call: &Call,
    authority: &str,
    source: &dyn Source,
    read: &Read,
) -> Result<View, Problem> {
    read_with(&call.fresh(), authority, source, read)
}

/// As [`read_codec`], and the call says if a cache can answer.
fn read_with(
    call: &Call,
    authority: &str,
    source: &dyn Source,
    read: &Read,
) -> Result<View, Problem> {
    let mut plan = ReadPlan {
        names: read.names.iter().map(source_key).collect(),
        kinds: kinds(read)?,
        last: false,
    };
    let start = bigip_call::clock::Moment::now();
    let mut batch = if read.partial {
        read_each(call, source, &plan)?
    } else {
        source.read(call, &plan)?
    };
    let refused = std::mem::take(&mut batch.joined.unread.kinds);
    if read.partial {
        plan.kinds.retain(|kind| !refused.contains_key(kind));
    }
    if call.accepts_kept().is_none() || !source.settled() {
        batch = settle(call, source, &plan, batch)?;
    }
    batch.joined.unread.kinds.extend(refused);
    let live = batch.reach == Reach::Kinds;
    let view = view_of(call, authority, source, read, &plan, batch)?;
    if !live {
        return Ok(view);
    }
    let oldest = call.oldest_answer();
    let read_at = oldest.map_or(start, |oldest| oldest.earlier(start)).wall;
    Ok(view.with_read_at(std::time::SystemTime::UNIX_EPOCH + read_at))
}

/// Reads a plan and goes on without each kind that the source refuses. Only a
/// refusal costs more than one read.
fn read_each(call: &Call, source: &dyn Source, plan: &ReadPlan) -> Result<Batch, Problem> {
    match source.read(call, plan) {
        Err(problem) if !plan.kinds.is_empty() && is_refusal(&problem) => {}
        answer => return answer,
    }
    let mut batch = source.read(
        call,
        &ReadPlan {
            kinds: BTreeSet::new(),
            ..plan.clone()
        },
    )?;
    for kind in &plan.kinds {
        let one = ReadPlan {
            names: vec![],
            kinds: [kind.clone()].into(),
            last: plan.last,
        };
        match source.read(call, &one) {
            Ok(more) => batch.add(more),
            Err(problem) if is_refusal(&problem) => {
                batch.joined.unread.kinds.insert(kind.clone(), problem);
            }
            Err(problem) => return Err(problem),
        }
    }
    Ok(batch)
}

/// True if a device that answers does not give a kind, because of its version,
/// its modules or the role of the account.
fn is_refusal(problem: &Problem) -> bool {
    matches!(
        problem.class,
        Class::Invalid | Class::Unsupported | Class::Denied | Class::NotFound | Class::Refused
    )
}

/// As [`read_codec`], with one read and no second one to see that the
/// revisions hold: for the last read before a commit, where each request
/// more gives another writer more time.
pub(crate) fn read_once(
    call: &Call,
    authority: &str,
    source: &dyn Source,
    read: &Read,
) -> Result<View, Problem> {
    let call = &call.fresh();
    let plan = ReadPlan {
        names: read.names.iter().map(source_key).collect(),
        kinds: kinds(read)?,
        last: true,
    };
    let batch = source.read(call, &plan)?;
    view_of(call, authority, source, read, &plan, batch)
}

fn view_of(
    call: &Call,
    authority: &str,
    source: &dyn Source,
    read: &Read,
    plan: &ReadPlan,
    mut batch: Batch,
) -> Result<View, Problem> {
    answer_old_names(&mut batch, plan, &read.names);
    let mut partitions = std::collections::BTreeMap::new();
    let mut hidden = BTreeSet::new();
    for key in &batch.absent {
        let Some(partition) = codec::hidden_by(key) else {
            continue;
        };
        let visible = match partitions.get(partition) {
            Some(known) => *known,
            None => source.sees_partition(call, partition)?,
        };
        partitions.insert(partition, visible);
        if !visible {
            hidden.insert(key.clone());
        }
    }
    let owners = folder_owners(call, source, &batch.absent, &mut hidden)?;
    assemble_with(authority, batch, read, &hidden, &owners)
}

/// The application service that owns the folder of each absent key. A key in a
/// folder that the account cannot read becomes hidden.
fn folder_owners(
    call: &Call,
    source: &dyn Source,
    absent: &[ObjectRef],
    hidden: &mut BTreeSet<ObjectRef>,
) -> Result<BTreeMap<ObjectRef, Box<str>>, Problem> {
    let mut owners = BTreeMap::new();
    let mut folders: BTreeMap<&str, Option<Box<str>>> = BTreeMap::new();
    for key in absent {
        if hidden.contains(key) {
            continue;
        }
        for folder in codec::folders_of(key) {
            let owner = match folders.get(folder) {
                Some(known) => known.clone(),
                None => match source.folder_owner(call, folder) {
                    Ok(owner) => folders.entry(folder).or_insert(owner).clone(),
                    Err(problem) if problem.class == Class::Denied => {
                        hidden.insert(key.clone());
                        break;
                    }
                    Err(problem) => return Err(problem),
                },
            };
            if let Some(owner) = owner {
                owners.insert(key.clone(), owner);
                break;
            }
        }
    }
    Ok(owners)
}

/// Makes the view of one batch that a codec read for `read`: the coverage,
/// the observations and the links. A driver that reads its own replies, such
/// as the legacy appliance, gives its batch here.
///
/// # Errors
/// As [`view`]; `invalid` for an unknown kind.
pub fn assemble(authority: &str, batch: Batch, read: &Read) -> Result<View, Problem> {
    assemble_with(authority, batch, read, &BTreeSet::new(), &BTreeMap::new())
}

/// As [`assemble`], where the account does not see the `hidden` keys, so a
/// not-found does not show that they are absent. `owners` has the application
/// service of the folder of an absent object.
fn assemble_with(
    authority: &str,
    mut batch: Batch,
    read: &Read,
    hidden: &BTreeSet<ObjectRef>,
    owners: &BTreeMap<ObjectRef, Box<str>>,
) -> Result<View, Problem> {
    let kinds = kinds(read)?;
    let refused = std::mem::take(&mut batch.joined.unread.kinds);
    if let Some(problem) = refused.values().next()
        && !read.partial
    {
        return Err(problem.clone().operation("adaptor.load"));
    }
    let whole = read.whole || batch.reach == Reach::Archive;
    let seen = if batch.reach == Reach::Kinds {
        let read = kinds.iter().filter(|kind| !refused.contains_key(*kind));
        Coverage::Kinds(read.cloned().collect())
    } else {
        Coverage::Everything
    };
    let coverage = if whole && batch.complete && batch.reach != Reach::Kinds && refused.is_empty() {
        Coverage::Everything
    } else if whole && batch.complete {
        let supplied: BTreeSet<Kind> = schema().supplied.iter().cloned().collect();
        let proved = |kind: &Kind| batch.supplied || !in_kinds(&supplied, kind);
        let read = kinds.into_iter().filter(|k| !refused.contains_key(k));
        Coverage::Kinds(read.filter(proved).collect())
    } else {
        Coverage::Kinds(BTreeSet::new())
    };
    let mut observations = normalise(authority, &batch);
    for observation in &mut observations {
        if hidden.contains(&observation.key) {
            observation.presence = Presence::Unknown(UnreadReason::NotVisible);
        }
        if let Some(owner) = owners.get(&observation.key) {
            observation.fields.insert(
                bigip_planner::iapps::OWNER.into(),
                FieldState::explicit(Value::from(&**owner)),
            );
        }
    }
    annotate(authority, &mut observations, &batch.joined);
    repeats::keep_mentions(&mut batch.inputs);
    let inputs = batch
        .inputs
        .into_iter()
        .map(|native| native.input)
        .map(|mut input| {
            codec::rest::unfit_as_text(&mut input, schema());
            hidden::hide(&mut input);
            input
        })
        .collect();
    let refused = refused.into_iter().map(|(kind, problem)| {
        let refusal = ReadRefusal {
            class: problem.class.as_str().into(),
            code: (*problem.code).into(),
            message: (*problem.message).into(),
        };
        (kind, refusal)
    });
    Ok(view(authority, inputs, observations, coverage)?.with_read(seen, refused.collect()))
}

/// True when a plan reads a kind in full: the kind itself, or a kind in a
/// family of the plan.
#[must_use]
pub fn in_kinds(kinds: &BTreeSet<Kind>, kind: &Kind) -> bool {
    kinds.contains(kind)
        || kinds.iter().any(|family| {
            let stem = family.as_str().strip_suffix(" *");
            let rest = stem.and_then(|stem| kind.as_str().strip_prefix(stem));
            rest.is_some_and(|rest| rest.starts_with(' '))
        })
}

/// An observation that no source could give.
#[must_use]
pub fn unknown(authority: &str, key: ObjectRef, source: &str, reason: UnreadReason) -> Observation {
    let mut observation = Observation::present(
        authority,
        key,
        Provenance {
            source: source.into(),
            revision: None,
            complete: false,
        },
    );
    observation.presence = Presence::Unknown(reason);
    observation
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_field_shows_only_whether_the_device_encrypted_it() {
        let read = |text: &str| sealed(&FieldState::explicit(Value::Text(text.into())));
        assert_eq!(read("<null>"), FieldState::Opaque(CLEAR.into()));
        let first = read("$M$ab$c2VjcmV0");
        let second = read("$M$cd$c2VjcmV0");
        assert!(is_encrypted(&first));
        assert!(is_encrypted(&second));
        // New `$M$` text after a write shows as a change, with no value in it.
        assert_ne!(first, second);
        assert!(!format!("{first:?}").contains("c2VjcmV0"));
        assert_eq!(read("dummy-value"), FieldState::Opaque(CLEAR.into()));
        assert_eq!(read("none"), FieldState::Unset);
    }

    #[test]
    fn a_monitor_rule_of_none_is_unset_as_rest_leaves_it_out() {
        let pool = schema()
            .get(&bigip_object::Kind::new(POOL))
            .expect("the pool kind");
        let monitor = pool
            .fields
            .iter()
            .find(|f| &*f.name == "monitor")
            .expect("the monitor field");
        assert!(matches!(monitor.form, Form::Monitors(_)));
        assert_eq!(state_of(monitor, "none"), FieldState::Unset);
        assert_eq!(
            state_of(monitor, "min 1 of { /Common/http  /Common/tcp }"),
            FieldState::explicit(Value::Text("min 1 of { /Common/http /Common/tcp }".into()))
        );
    }
}
