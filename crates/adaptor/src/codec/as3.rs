// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The deployment of one AS3 tenant, its task, and what settles a lost reply.
//!
//! The stored declaration of AS3 does not prove what the device has: AS3 also
//! writes it for a request that failed, and does not write it when a restart
//! stops the request. So only our own finished task decides, or a comparison of
//! the document with the device.

use std::collections::BTreeSet;
use std::time::Duration;

use bigip_application::as3::Declaration;
use bigip_application::as3::deployment::{
    Answer, Failure, Info, Outcome as Result_, StoredTenant, Task, TaskState, TenantDocument,
    TenantResult, UnknownReply, accepted, fill, removal,
};
use bigip_call::secret::SecretToken;
use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_driver_rest::{is_absent, is_no_kind, proves_absence, routes::encode_object_name};
use bigip_object::{Input, ObjectRef};
use bigip_planner::as3::files::{FOLDER, FileNames, FileState, FilesBefore, Reason, TemporaryFile};
use bigip_planner::as3::{self as model, Action, ObjectChange, Request, Review, Stored};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, ShellCarrier as _, ShellRequest};
use bigip_transport_shell_over_rest::ShellOverRest;
use serde_json::Value as Json;

use super::AS3_ROUTE as ROUTE;
use super::rest::RestCodec;
use crate::appliance::TEMPLATE_QUEUE;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

const DECLARE: &str = "/mgmt/shared/appsvcs/declare";
const INFO: &str = "/mgmt/shared/appsvcs/info";
const TASKS: &str = "/mgmt/shared/appsvcs/task";
const SCRIPTS: &str = "/mgmt/tm/sys/scriptd";
const PARTITIONS: &str = "/mgmt/tm/auth/partition";
/// How long a recovery waits for the requests of other programs.
const OTHER_TASKS: Duration = Duration::from_mins(5);
/// The least time in which a change that AS3 started can go on after AS3 stopped.
/// A device with a longer limit for its scripts needs more.
const LATE_CHANGE: Duration = Duration::from_mins(10);

/// The document of a request, with its tokens.
enum Document {
    New(Box<TenantDocument>),
    Stored(Box<StoredTenant>),
    /// One application. The driver puts it in the stored declaration.
    Application {
        name: String,
        one: Option<Box<TenantDocument>>,
        rest: Box<StoredTenant>,
    },
}

/// The tenant of a declaration that has only this one.
fn one_tenant(tenant: &str, declaration: &Json, as3: &str) -> Result<TenantDocument, Problem> {
    let declaration = with_schema(declaration.clone(), as3);
    let declaration = Declaration::from_json(declaration).map_err(|_| invalid())?;
    let found = TenantDocument::split(&declaration).map_err(|_| invalid())?;
    let [one] = <[_; 1]>::try_from(found).map_err(|_| invalid())?;
    (one.tenant() == tenant).then_some(one).ok_or_else(invalid)
}

/// A state of the device has no version of the schema, so this gives it the one
/// of the installed AS3, such as `3.56.0-10`.
fn with_schema(mut declaration: Json, as3: &str) -> Json {
    if let Some(block) = declaration.as_object_mut() {
        let version = as3.split('-').next().unwrap_or_default();
        let version = || version.to_owned().into();
        block.entry("schemaVersion").or_insert_with(version);
    }
    declaration
}

impl Document {
    fn of(tenant: &str, action: &Action, as3: &str) -> Result<Option<Self>, Problem> {
        Ok(Some(match action {
            Action::Deploy(declaration) => {
                Self::New(Box::new(one_tenant(tenant, declaration, as3)?))
            }
            Action::Restore(declaration) => {
                let stored =
                    StoredTenant::from_declaration(tenant, with_schema(declaration.clone(), as3));
                Self::Stored(Box::new(stored.map_err(|_| invalid())?))
            }
            Action::Application { name, declaration } => {
                let one = declaration.as_ref();
                let one = one.map(|one| one_tenant(tenant, one, as3)).transpose()?;
                let mut rest = one.as_ref().map_or_else(
                    || serde_json::json!({"class": "ADC", tenant: {}}),
                    |one| one.declaration().clone(),
                );
                rest[tenant] = serde_json::json!({"class": "Tenant"});
                Self::Application {
                    name: name.clone(),
                    one: one.map(Box::new),
                    rest: Box::new(
                        StoredTenant::from_declaration(tenant, rest).map_err(|_| invalid())?,
                    ),
                }
            }
            Action::Remove => return Ok(None),
        }))
    }

    /// Puts the other applications in, as the device has them now.
    fn with_stored(self, stored: Option<StoredTenant>) -> Self {
        match (self, stored) {
            (Self::Application { name, one, .. }, Some(stored)) => Self::Application {
                name,
                one,
                rest: Box::new(stored),
            },
            (document, _) => document,
        }
    }

    /// Whether the request takes the last application out of its tenant.
    fn removes_the_last(&self) -> bool {
        let Self::Application {
            name,
            one: None,
            rest,
        } = self
        else {
            return false;
        };
        let all = rest.applications();
        all.len() == 1 && all.contains_key(name)
    }

    /// The stored declaration with the change of the application.
    fn merged(name: &str, one: Option<&TenantDocument>, rest: &StoredTenant) -> StoredTenant {
        let block = one.map(|one| &one.declaration()[one.tenant()][name]);
        rest.with_application(name, block)
    }

    fn deploy(&self, attempt: &str, lock_key: Option<&str>) -> Json {
        match self {
            Self::New(one) => one.deploy(attempt, lock_key),
            Self::Stored(one) => one.restore(attempt, lock_key),
            Self::Application { name, one, rest } => {
                Self::merged(name, one.as_deref(), rest).restore(attempt, lock_key)
            }
        }
    }

    fn declaration(&self) -> Json {
        match self {
            Self::New(one) => one.declaration().clone(),
            Self::Stored(one) => one.declaration().clone(),
            Self::Application { name, one, rest } => {
                let merged = Self::merged(name, one.as_deref(), rest);
                merged.declaration().clone()
            }
        }
    }

    /// The document of the program, with its tokens.
    fn own(&self) -> Option<&TenantDocument> {
        match self {
            Self::New(one) => Some(one),
            Self::Stored(_) => None,
            Self::Application { one, .. } => one.as_deref(),
        }
    }

    fn dry_run(&self) -> Json {
        match self {
            Self::New(one) => one.dry_run(),
            Self::Stored(one) => one.dry_run(),
            Self::Application { name, one, rest } => {
                Self::merged(name, one.as_deref(), rest).dry_run()
            }
        }
    }

    fn tokens(&self) -> Vec<SecretToken> {
        let all = self.own().into_iter().flat_map(TenantDocument::protected);
        all.map(|protected| protected.token.clone()).collect()
    }

    /// Puts the secrets in the copy of a request that goes out.
    fn fill(&self, body: &mut Json, values: &[bigip_secrets::SecretValue]) -> Result<(), Problem> {
        let Some(one) = self.own() else {
            return Ok(());
        };
        for (protected, value) in one.protected().iter().zip(values) {
            super::exact::as3(protected, value.reveal())?;
            if !fill(body, protected, value.reveal()) {
                return Err(bigip_call::secret::problem(
                    "invalid_value",
                    format!("the value for {} is not text", protected.path),
                ));
            }
        }
        Ok(())
    }
}

/// The checked parts of a unit.
struct Checked<'a> {
    tenant: &'a str,
    document: Option<Document>,
    review: Review,
}

impl Checked<'_> {
    /// Whether the other applications are still those of the comparison.
    fn is_as_reviewed(&self) -> bool {
        let Some(Document::Application { rest, .. }) = &self.document else {
            return true;
        };
        let lock_key = Some(rest.lock_key()).filter(|key| !key.is_empty());
        lock_key == self.review.lock_key.as_deref()
    }

    /// The body of one attempt.
    fn body_of(&self, attempt: &str) -> Json {
        let lock_key = self.review.lock_key.as_deref();
        let document = self.document.as_ref();
        let mut body = document.map_or_else(
            || removal(self.tenant, attempt, lock_key),
            |document| document.deploy(attempt, lock_key),
        );
        if let Some(Document::Application {
            name, one: Some(_), ..
        }) = document
        {
            let fast = &mut body["declaration"][self.tenant][name]["constants"]["fast"];
            let now = crate::stats::rest::utc(bigip_call::clock::wall_time());
            // The page of FAST shows this time. A plan does not have it.
            if let (Some(fast), Some(now)) = (fast.as_object_mut(), now) {
                fast.insert("lastModified".into(), now.into());
            }
        }
        body
    }
}

fn checked(unit: &Unit) -> Result<Checked<'_>, Problem> {
    let [operation] = unit.operations.as_slice() else {
        return Err(invalid());
    };
    let tenant = model::tenant(&unit.key).ok_or_else(invalid)?;
    let Request { action, review } = model::of_operation(operation).ok_or_else(invalid)?;
    let review = review.ok_or_else(invalid)?;
    let document = Document::of(tenant, &action, &review.version)?;
    if operation.target != unit.key
        || !unit.joined.is_empty()
        || unit.steps != [step(tenant, document.as_ref(), &review)]
    {
        return Err(invalid());
    }
    Ok(Checked {
        tenant,
        document,
        review,
    })
}

fn file_names(request: &Checked<'_>) -> FileNames {
    let declaration = request.document.as_ref().map(Document::declaration);
    declaration.map_or_else(FileNames::default, |one| {
        FileNames::of(request.tenant, &one)
    })
}

fn declare(tenant: &str) -> String {
    format!("{DECLARE}/{}", encode_object_name(tenant))
}

/// The request as the preview shows it. The ID of the attempt is not known yet.
fn step(tenant: &str, document: Option<&Document>, review: &Review) -> Step {
    let mut body = document.map_or_else(
        || removal(tenant, "", review.lock_key.as_deref()),
        |document| document.deploy("", review.lock_key.as_deref()),
    );
    if let Some(declaration) = body.get_mut("declaration").and_then(Json::as_object_mut) {
        declaration.remove("id");
    }
    Step::Rest {
        method: "POST".into(),
        path: format!("{}?async=true", declare(tenant)),
        body,
    }
}

pub(super) fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    change
        .operations
        .iter()
        .map(|operation| {
            let key = &operation.target;
            let mut baselines = change.baselines.iter();
            let baseline = baselines
                .find(|baseline| baseline.key == *key)
                .ok_or_else(invalid)?;
            let tenant = model::tenant(key).ok_or_else(invalid)?;
            let Some(Request {
                action,
                review: Some(review),
            }) = model::of_operation(operation)
            else {
                return Err(invalid());
            };
            let document = Document::of(tenant, &action, &review.version)?;
            let changed = review.changes.iter().map(|one| one.path.clone());
            let footprint: BTreeSet<_> =
                [format!("/{tenant}")].into_iter().chain(changed).collect();
            Ok(Unit {
                key: key.clone(),
                route: ROUTE.into(),
                driver: None,
                guarantee: Guarantee::PerStep,
                baseline: None,
                baseline_digest: baseline_digest(baseline),
                additional_baseline: None,
                fence: String::new(),
                guard: vec![],
                joined: vec![],
                steps: vec![step(tenant, document.as_ref(), &review)],
                footprint: footprint.into_iter().collect(),
                expect: vec![],
                needs: vec![Need {
                    kind: model::KIND.into(),
                    // A record is for one version of AS3 and one of BIG-IP.
                    operation: format!(
                        "{}@{}",
                        match action {
                            Action::Deploy(_) => "deploy",
                            Action::Restore(_) => "restore",
                            Action::Application { .. } => "deploy-application",
                            Action::Remove => "remove",
                        },
                        review.version
                    ),
                    route: ROUTE.into(),
                }],
                operations: vec![operation.clone()],
            })
        })
        .collect()
}

/// Whether the request of a unit has a token in place of a secret.
pub(crate) fn is_protected(unit: &Unit) -> bool {
    unit.route == ROUTE
        && checked(unit).is_ok_and(|unit| {
            let document = unit.document.as_ref();
            document.is_some_and(|document| !document.tokens().is_empty())
        })
}

/// Whether AS3 itself wrote the reply, also one with an error status.
fn is_answer(reply: &HttpReply) -> bool {
    let body: Json = serde_json::from_slice(&reply.body).unwrap_or_default();
    body["results"].is_array() || (body["code"].is_u64() && body["declarationId"].is_string())
}

impl<E: HttpExchange> RestCodec<E> {
    fn as3_get(&self, call: &Call, path: &str) -> Result<Json, Problem> {
        self.driver.get(call, path).map_err(safe_error)
    }

    /// The declaration that AS3 stored for a tenant.
    fn as3_declaration(&self, call: &Call, tenant: &str) -> Result<Option<StoredTenant>, Problem> {
        let path = format!("{}?showHash=true", declare(tenant));
        match self.driver.get(call, &path) {
            Ok(Json::Null) => Ok(None),
            Ok(reply) => StoredTenant::from_reply(tenant, reply)
                .map(Some)
                .map_err(bad_reply),
            Err(problem) if is_absent(&problem) && !is_no_kind(&problem) => Ok(None),
            Err(problem) => Err(safe_error(problem)),
        }
    }

    fn has_partition(&self, call: &Call, tenant: &str) -> Result<bool, Problem> {
        let path = format!("{PARTITIONS}/{}", encode_object_name(tenant));
        match self.driver.get(call, &path) {
            Ok(_) => Ok(true),
            Err(problem) if proves_absence(&problem, PARTITIONS) => Ok(false),
            Err(problem) => Err(problem),
        }
    }

    pub(super) fn as3_read_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        let tenant = model::tenant(key).ok_or_else(invalid)?;
        let declaration = match self.as3_declaration(call, tenant) {
            Err(problem) if is_no_kind(&problem) => return Err(problem),
            found => found?,
        };
        let stored = Stored {
            partition: self.has_partition(call, tenant)?,
            lock_key: declaration.as_ref().map(|one| one.lock_key().to_owned()),
            applications: declaration
                .as_ref()
                .filter(|one| one.has_secret())
                .map_or_else(Default::default, StoredTenant::applications),
            declaration: declaration
                .filter(|one| !one.has_secret())
                .map(|one| only_tenant(tenant, one.declaration())),
        };
        if stored == Stored::default() {
            batch.absent.push(key.clone());
            return Ok(());
        }
        let mut input = Input::new(key.kind.clone(), key.name.as_deref().unwrap_or_default());
        let state = serde_json::json!(stored).to_string();
        input.words.insert(model::STATE.into(), state.into());
        batch.inputs.push(Native {
            input,
            revision: None,
        });
        Ok(())
    }

    /// Compares a document with the device. AS3 changes nothing of the tenant,
    /// but it makes and removes objects of its own.
    fn as3_dry_run(
        &self,
        call: &Call,
        tenant: &str,
        document: &Document,
    ) -> Result<Vec<ObjectChange>, Problem> {
        let sent = self.driver.send_document(
            call,
            HttpRequest::new("POST", declare(tenant)),
            document.dry_run(),
            &document.tokens(),
            |body, values| document.fill(body, values),
            is_answer,
        );
        let (_, reply) = sent.map_err(safe_error)?;
        let answer = Answer::from_reply(&reply).map_err(bad_reply)?;
        if let Some(failed) = answer.failure() {
            return Err(refusal(tenant, failed));
        }
        let unchanged = answer
            .results
            .iter()
            .all(|one| one.outcome == Result_::NoChange);
        match answer.changes {
            Some(changes) => Ok(changes),
            None if unchanged => Ok(vec![]),
            None => Err(bad_reply(UnknownReply("difference"))),
        }
    }

    /// Compares a request with the device, for its preview. This sends one or
    /// two dry runs, so the account needs the right to deploy.
    ///
    /// # Errors
    /// The refusal of AS3, or a declaration that changed at the same time.
    pub fn as3_review(
        &self,
        call: &Call,
        key: &ObjectRef,
        action: &Action,
    ) -> Result<Review, Problem> {
        let tenant = model::tenant(key).ok_or_else(invalid)?;
        let info = Info::from_reply(&self.as3_get(call, INFO)?).map_err(bad_reply)?;
        let version = format!("{}-{}", info.version, info.release);
        let document = Document::of(tenant, action, &version)?;
        // A dry run can write its ID to the stored declaration, so this is first.
        let stored = self.as3_declaration(call, tenant)?;
        let lock_key = stored.as_ref().map(|one| one.lock_key().to_owned());
        let document = document.map(|document| document.with_stored(stored.clone()));
        let drift = match stored {
            Some(stored) => self.as3_dry_run(call, tenant, &Document::Stored(Box::new(stored)))?,
            None => vec![],
        };
        let changes = match &document {
            // The plan refuses this, and the comparison would show the whole tenant.
            Some(document) if document.removes_the_last() => vec![],
            Some(document) => self.as3_dry_run(call, tenant, document)?,
            None => vec![],
        };
        let after = self.as3_declaration(call, tenant)?;
        if after.as_ref().map(StoredTenant::lock_key) != lock_key.as_deref() {
            return Err(changed(tenant).delivered(Delivery::Answered));
        }
        Ok(Review {
            version,
            lock_key,
            changes,
            drift,
        })
    }

    /// The digest of what AS3 has for a tenant now.
    fn as3_digest(&self, call: &Call, key: &ObjectRef) -> Result<Option<String>, Problem> {
        let view = crate::read_codec(call, "as3", self, &Read::key(key.clone()))?;
        Ok(view.observation(key).map(baseline_digest))
    }

    /// The request with the other applications of the tenant, if it is for one.
    fn as3_whole<'a>(&self, call: &Call, mut request: Checked<'a>) -> Result<Checked<'a>, Problem> {
        if matches!(request.document, Some(Document::Application { .. })) {
            let stored = self.as3_declaration(call, request.tenant)?;
            let document = request.document.take();
            request.document = document.map(|document| document.with_stored(stored));
        }
        Ok(request)
    }

    pub(super) fn as3_submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        let request = match checked(unit) {
            Ok(request) => request,
            Err(problem) => return not_sent(problem),
        };
        match self.as3_digest(call, &unit.key) {
            Err(problem) => return not_sent(problem),
            Ok(digest) if digest.as_ref() != Some(&unit.baseline_digest) => {
                return Outcome::NotCommitted {
                    proof: Proof::Stale,
                    cause: changed(request.tenant),
                };
            }
            Ok(_) => {}
        }
        let request = match self.as3_whole(call, request) {
            Ok(request) if request.is_as_reviewed() => request,
            Ok(request) => {
                return Outcome::NotCommitted {
                    proof: Proof::Stale,
                    cause: changed(request.tenant),
                };
            }
            Err(problem) => return not_sent(problem),
        };
        let device = match self.driver.appliance_identity(call) {
            Ok(device) => device,
            Err(problem) => return not_sent(problem),
        };
        let partitions = match self.as3_partitions(call) {
            Ok(partitions) => partitions,
            Err(problem) => return not_sent(problem),
        };
        let names = file_names(&request);
        let before = (!names.is_empty()).then(|| self.files_before(call, &names));
        let at = bigip_call::clock::since_epoch().as_secs();
        let receipt = |task| Receipt::As3 {
            task,
            device: Some(device.clone()),
            sent: true,
            at: Some(at),
            partitions: Some(partitions.clone()),
            before: before.clone(),
            files: vec![],
        };
        let pending = receipt(None);
        if let Err(problem) = recorder.receipt(attempt, &pending) {
            return not_sent(problem);
        }
        let Some(Step::Rest { method, path, .. }) = unit.steps.first() else {
            return not_sent(invalid());
        };
        let document = request.document.as_ref();
        let sent = self.driver.send_document(
            call,
            HttpRequest::new(method, path.as_str()),
            request.body_of(attempt),
            &document.map_or_else(Vec::new, Document::tokens),
            |body, values| document.map_or(Ok(()), |document| document.fill(body, values)),
            is_answer,
        );
        let (status, reply) = match sent {
            Ok(answered) => answered,
            Err(problem) if problem.delivery == Delivery::NotSent => {
                return not_sent(safe_error(problem));
            }
            Err(problem) => return in_doubt(Some(&pending), safe_error(problem)),
        };
        if status != 202 {
            return match Answer::from_reply(&reply) {
                Ok(answer) => match answer.failure() {
                    Some(failed) => failed_outcome(request.tenant, failed, &pending),
                    None => in_doubt(Some(&pending), bad_reply(UnknownReply("task"))),
                },
                Err(unknown) => in_doubt(Some(&pending), bad_reply(unknown)),
            };
        }
        let task = match accepted(&reply) {
            Ok(task) => task,
            Err(unknown) => return in_doubt(Some(&pending), bad_reply(unknown)),
        };
        let receipt = receipt(Some(task));
        if let Err(problem) = recorder.receipt(attempt, &receipt) {
            return in_doubt(Some(&pending), problem);
        }
        self.as3_settle(call, &request, attempt, &receipt, false)
    }

    /// The plain files of the folder that AS3 writes to. A link is not one.
    fn as3_files(&self, call: &Call) -> Result<BTreeSet<String>, Problem> {
        let command = format!("cd '{FOLDER}' && find . -maxdepth 1 -type f -printf '%f\\n'");
        let reply = self.shell().read(call, &ShellRequest::new(command))?;
        let reply = reply.finished()?;
        if reply.exit != Some(0) {
            return Err(unknown("the device did not list its temporary files"));
        }
        let names = String::from_utf8_lossy(&reply.stdout);
        Ok(names.lines().map(str::to_owned).collect())
    }

    fn shell(&self) -> ShellOverRest<&E> {
        let driver = bigip_driver_rest::RestDriver::new(self.driver.exchange());
        ShellOverRest::new(driver.with_classifier(crate::classify))
    }

    fn as3_tasks(&self, call: &Call) -> Result<Vec<Task>, Problem> {
        Task::list_from_reply(&self.as3_get(call, TASKS)?).map_err(bad_reply)
    }

    fn files_before(&self, call: &Call, names: &FileNames) -> FilesBefore {
        let tasks = self.as3_tasks(call);
        let runs = |tasks: &Vec<Task>| tasks.iter().any(|one| one.state == TaskState::Running);
        let Some(tasks) = tasks.ok().filter(|tasks| !runs(tasks)) else {
            return FilesBefore::default();
        };
        let found = self.as3_files(call).ok();
        let known = |name: &String| names.is_own(name) || names.is_shared(name);
        FilesBefore {
            names: found.map(|found| found.into_iter().filter(known).collect()),
            tasks: tasks.into_iter().map(|task| task.id).collect(),
        }
    }

    /// Removes each file that only this attempt can have written. While the
    /// outcome is in doubt, a late request can still need them.
    pub(super) fn as3_tidy(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: &Receipt,
        outcome: &Outcome,
    ) -> Option<Receipt> {
        let Receipt::As3 {
            task,
            device,
            sent: true,
            at,
            partitions,
            before: Some(before),
            files,
        } = receipt
        else {
            return None;
        };
        let is_settled = !matches!(
            outcome,
            Outcome::InDoubt { .. } | Outcome::NotCommitted { .. }
        );
        if !is_settled || !files.is_empty() {
            return None;
        }
        let request = self.as3_whole(call, checked(unit).ok()?).ok()?;
        let names = file_names(&request);
        // The request changed nothing, and its time is over or AS3 gave its result.
        let is_over = matches!(outcome, Outcome::Refused { .. });
        let others = self.other_request(call, before, attempt, task.as_deref(), is_over);
        let files = self.as3_removed(call, &names, before, others);
        (!files.is_empty()).then(|| Receipt::As3 {
            task: task.clone(),
            device: device.clone(),
            sent: true,
            at: *at,
            partitions: partitions.clone(),
            before: Some(before.clone()),
            files,
        })
    }

    fn as3_removed(
        &self,
        call: &Call,
        names: &FileNames,
        before: &FilesBefore,
        others: Option<Reason>,
    ) -> Vec<TemporaryFile> {
        let left = |reason| FileState::Left(reason);
        let all = names.own().chain(names.shared());
        let Ok(found) = self.as3_files(call) else {
            let no_access = left(Reason::NoAccess);
            return all
                .map(|name| TemporaryFile::new(name, no_access))
                .collect();
        };
        let state = |name: &str| {
            if !names.is_own(name) {
                return left(Reason::NoTenantInName);
            }
            if let Some(reason) = others {
                return left(reason);
            }
            let Some(earlier) = &before.names else {
                return left(Reason::NoAccess);
            };
            if earlier.contains(name) {
                return left(Reason::WasThereBefore);
            }
            // The name has only letters, digits, `_`, `-` and `.`.
            let command = format!("rm -f -- '{FOLDER}/{name}'");
            let reply = self.shell().run(call, &ShellRequest::new(command));
            match reply.map(|reply| reply.exit) {
                Ok(Some(0)) => FileState::Removed,
                _ => left(Reason::Failed),
            }
        };
        let known = found
            .iter()
            .filter(|name| names.is_own(name) || names.is_shared(name));
        known
            .map(|name| TemporaryFile::new(name, state(name)))
            .collect()
    }

    /// Why a file can be of another request than this attempt, or this one can
    /// still use it. `None` if AS3 ran only this one since the look. A restart of
    /// AS3 can lose its task, which matters only if it is not `is_over`.
    fn other_request(
        &self,
        call: &Call,
        before: &FilesBefore,
        attempt: &str,
        task: Option<&str>,
        is_over: bool,
    ) -> Option<Reason> {
        let Ok(tasks) = self.as3_tasks(call) else {
            return Some(Reason::InDoubt);
        };
        let is_own = |one: &Task| {
            // A comparison writes no file, and a recovery makes one.
            one.dry_run
                || task == Some(one.id.as_str())
                || (task.is_none() && one.attempt.as_deref() == Some(attempt))
        };
        if !is_over && !tasks.iter().any(|one| !one.dry_run && is_own(one)) {
            return Some(Reason::InDoubt);
        }
        let mut others = tasks.iter().filter(|one| !is_own(one));
        let other =
            others.any(|one| one.state == TaskState::Running || !before.tasks.contains(&one.id));
        other.then_some(Reason::OtherRequest)
    }

    /// Settles an attempt after a lost reply or a stop of the program.
    pub(super) fn as3_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let request = match checked(unit) {
            Ok(request) => request,
            Err(problem) => return in_doubt(receipt, problem),
        };
        let Some(
            receipt @ Receipt::As3 {
                device: Some(device),
                sent: true,
                ..
            },
        ) = receipt
        else {
            return in_doubt(receipt, unknown("no receipt says what this attempt sent"));
        };
        if let Err(problem) = self.same_device(call, device) {
            return in_doubt(Some(receipt), problem);
        }
        let request = match self.as3_whole(call, request) {
            Ok(request) => request,
            Err(problem) => return in_doubt(Some(receipt), problem),
        };
        self.as3_settle(call, &request, attempt, receipt, true)
    }

    fn same_device(&self, call: &Call, device: &DeviceIdentity) -> Result<(), Problem> {
        self.driver.verify_appliance(call, device, TASKS)
    }

    /// The names of all partitions of the device.
    fn as3_partitions(&self, call: &Call) -> Result<BTreeSet<String>, Problem> {
        let path = format!("{PARTITIONS}?$select=name");
        let reply = self.as3_get(call, &path)?;
        let name = |one: &Json| one["name"].as_str().map(str::to_owned);
        let names = reply["items"].as_array().into_iter().flatten().map(name);
        names
            .collect::<Option<BTreeSet<_>>>()
            .filter(|names| names.contains("Common"))
            .ok_or_else(|| bad_reply(UnknownReply("partition")))
    }

    /// The outcome of an attempt that was sent. It is in doubt if a partition of
    /// another tenant is gone.
    fn as3_settle(
        &self,
        call: &Call,
        request: &Checked<'_>,
        attempt: &str,
        receipt: &Receipt,
        recovery: bool,
    ) -> Outcome {
        let outcome = self.as3_own_outcome(call, request, attempt, receipt, recovery);
        let Receipt::As3 {
            partitions: Some(before),
            ..
        } = receipt
        else {
            return outcome;
        };
        let lost = match self.as3_partitions(call) {
            Ok(now) => before.difference(&now).cloned().collect::<Vec<_>>(),
            Err(_) if matches!(outcome, Outcome::InDoubt { .. }) => return outcome,
            Err(problem) => return in_doubt(Some(receipt), problem),
        };
        let mut lost = lost
            .into_iter()
            .filter(|name| name != request.tenant)
            .peekable();
        if lost.peek().is_none() {
            return outcome;
        }
        let lost = lost.collect::<Vec<_>>().join(", ");
        in_doubt(Some(receipt), other_tenants(request.tenant, &lost))
    }

    /// What became of the tenant of the request. Only a recovery can compare the
    /// document with the device, one time.
    fn as3_own_outcome(
        &self,
        call: &Call,
        request: &Checked<'_>,
        attempt: &str,
        receipt: &Receipt,
        recovery: bool,
    ) -> Outcome {
        let Receipt::As3 { task, .. } = receipt else {
            return in_doubt(Some(receipt), invalid());
        };
        let found = match task {
            Some(id) => self.as3_task(call, id),
            None => self.as3_attempt(call, attempt),
        };
        let found = match found {
            Ok(found) => found,
            Err(problem) => return in_doubt(Some(receipt), problem),
        };
        match found.as_ref().map(|task| (task.state, task)) {
            Some((TaskState::Running, _)) => {
                in_doubt(Some(receipt), unknown("the AS3 task still runs"))
            }
            // AS3 stopped in the middle, so only the device shows what it did.
            Some((TaskState::Finished, task)) if recovery && is_unknown(task) => {
                self.as3_compared(call, request, attempt, receipt)
            }
            Some((TaskState::Finished, task)) => {
                self.as3_finished(call, request, attempt, task, receipt)
            }
            Some((TaskState::Cancelled, _)) | None if recovery => {
                self.as3_compared(call, request, attempt, receipt)
            }
            Some((TaskState::Cancelled, _)) | None => in_doubt(
                Some(receipt),
                unknown(
                    "AS3 does not have the task any more, so recover the run to compare the device",
                ),
            ),
        }
    }

    /// Reads a task until it ends. `None` if AS3 does not have it, as after a
    /// restart.
    fn as3_task(&self, call: &Call, id: &str) -> Result<Option<Task>, Problem> {
        let path = format!("{TASKS}/{}", encode_object_name(id));
        let running = |task: &Option<Task>| {
            let state = task.as_ref().map(|task| task.state);
            state == Some(TaskState::Running)
        };
        crate::task::wait(call, crate::task::LIMIT, running, || {
            match self.driver.get(call, &path) {
                Ok(reply) => Task::from_reply(&reply).map(Some).map_err(bad_reply),
                Err(problem) if is_absent(&problem) && !is_no_kind(&problem) => Ok(None),
                Err(problem) => Err(safe_error(problem)),
            }
        })
    }

    /// The task of an attempt whose reply was lost. A task shows its attempt
    /// only when it is finished, so this waits for each one that runs.
    fn as3_attempt(&self, call: &Call, attempt: &str) -> Result<Option<Task>, Problem> {
        let own = |task: &Task| !task.dry_run && task.attempt.as_deref() == Some(attempt);
        let runs = |tasks: &Vec<Task>| {
            !tasks.iter().any(own) && tasks.iter().any(|one| one.state == TaskState::Running)
        };
        let tasks = crate::task::wait(call, OTHER_TASKS, runs, || self.as3_tasks(call))?;
        if runs(&tasks) {
            return Err(unknown("another AS3 task still runs"));
        }
        Ok(tasks.into_iter().find(own))
    }

    fn as3_finished(
        &self,
        call: &Call,
        request: &Checked<'_>,
        attempt: &str,
        task: &Task,
        receipt: &Receipt,
    ) -> Outcome {
        if is_unknown(task) {
            return in_doubt(
                Some(receipt),
                unknown(
                    "AS3 failed and does not say what it changed, so recover the run to compare the device",
                ),
            );
        }
        let failed = |one: &&TenantResult| matches!(one.outcome, Result_::Failed(_));
        if let Some(failed) = task.results.iter().find(failed) {
            return failed_outcome(request.tenant, failed, receipt);
        }
        // AS3 also names `Common`, for the nodes that tenants share.
        let changed = task
            .results
            .iter()
            .filter(|one| one.outcome == Result_::Success);
        let others: BTreeSet<_> = changed
            .filter_map(|one| one.tenant.as_deref())
            .filter(|name| ![request.tenant, "Common"].contains(name))
            .collect();
        if !others.is_empty() {
            let others = others.into_iter().collect::<Vec<_>>().join(", ");
            return in_doubt(Some(receipt), other_tenants(request.tenant, &others));
        }
        if task.outcome(request.tenant).is_none() {
            return in_doubt(
                Some(receipt),
                unknown("the AS3 task has no result for the tenant"),
            );
        }
        // AS3 says `no change` for a tenant that it does not know, and leaves it.
        if request.document.is_none() {
            match self.has_partition(call, request.tenant) {
                Ok(false) => {}
                Ok(true) => return in_doubt(Some(receipt), partition_stays(request.tenant)),
                Err(problem) => return in_doubt(Some(receipt), problem),
            }
        }
        // The undo needs this to see a later change. Without it, there is no undo.
        let key = model::key(request.tenant);
        let digest = key.and_then(|key| self.as3_digest(call, &key).ok().flatten());
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                digest,
                ..evidence(vec![])
            },
        }
    }

    /// Whether the device differs from the stored declaration only as before.
    fn as3_is_as_before(&self, call: &Call, request: &Checked<'_>) -> bool {
        let Ok(Some(stored)) = self.as3_declaration(call, request.tenant) else {
            return false;
        };
        let stored = Document::Stored(Box::new(stored));
        self.as3_dry_run(call, request.tenant, &stored)
            .is_ok_and(|drift| drift == request.review.drift)
    }

    /// The result of a run whose changes the device does not have. `is_as_before`
    /// if it has none of them.
    fn as3_still_open(
        &self,
        call: &Call,
        tenant: &str,
        receipt: &Receipt,
        is_as_before: bool,
        problem: Problem,
    ) -> Outcome {
        let doubt = |problem| in_doubt(Some(receipt), problem);
        let Some(sent) = taken_at(receipt).filter(|_| is_as_before) else {
            return doubt(problem);
        };
        let limit = match self.as3_late_change(call) {
            Ok(limit) => limit,
            Err(problem) => return doubt(problem.delivered(Delivery::MaybeDelivered)),
        };
        let left = sent
            .saturating_add(limit)
            .saturating_sub(bigip_call::clock::since_epoch());
        if left.is_zero() {
            return Outcome::Refused {
                step: None,
                problem: without_effect(tenant),
            };
        }
        doubt(unknown(&format!(
            "{}. The change can still come, so recover the run again after {} seconds",
            problem.message,
            left.as_secs() + 1
        )))
    }

    /// How long after its request a change of AS3 can still come.
    fn as3_late_change(&self, call: &Call) -> Result<Duration, Problem> {
        let scripts = self.driver.get(call, SCRIPTS)?;
        let limit = scripts["maxScriptRunTime"]
            .as_u64()
            .filter(|seconds| *seconds > 0)
            .ok_or_else(|| unknown("the device does not give the time limit of its scripts"))?;
        let limit = Duration::from_secs(limit).saturating_add(TEMPLATE_QUEUE);
        Ok(limit.max(LATE_CHANGE))
    }

    /// Settles an attempt without a result by what the device has.
    fn as3_compared(
        &self,
        call: &Call,
        request: &Checked<'_>,
        attempt: &str,
        receipt: &Receipt,
    ) -> Outcome {
        let doubt = |problem| in_doubt(Some(receipt), problem);
        let Some(document) = &request.document else {
            return match self.has_partition(call, request.tenant) {
                Ok(false) => Outcome::Satisfied {
                    readback: evidence(vec![]),
                },
                Ok(true) => {
                    let is_as_before = self.as3_is_as_before(call, request);
                    let problem = partition_stays(request.tenant);
                    self.as3_still_open(call, request.tenant, receipt, is_as_before, problem)
                }
                Err(problem) => doubt(problem),
            };
        };
        let changes = match self.as3_dry_run(call, request.tenant, document) {
            Ok(changes) => changes,
            Err(problem) => return doubt(problem.delivered(Delivery::MaybeDelivered)),
        };
        if let Some(problem) = unsettled(&request.review, &changes) {
            // One script makes all changes, so if each one is open, none was made.
            let shows_effect = changes.iter().any(|one| !one.is_only_secrets());
            let is_as_before = shows_effect && changes == request.review.changes;
            return self.as3_still_open(call, request.tenant, receipt, is_as_before, problem);
        }
        let mut open: Vec<_> = changes.iter().flat_map(properties).collect();
        // A restart before AS3 stored the declaration. A removal then leaves the
        // partition until the same declaration is deployed again.
        match self.as3_declaration(call, request.tenant) {
            Ok(Some(_)) => {}
            Ok(None) => open.push(format!("/{} stored declaration", request.tenant)),
            Err(problem) => return doubt(problem),
        }
        let audit = model::key(request.tenant)
            .filter(|_| !open.is_empty())
            .map(|key| incomplete(key, attempt, &open));
        Outcome::Satisfied {
            readback: Evidence {
                audit,
                ..evidence(open)
            },
        }
    }
}

/// When AS3 got the request, since the epoch. `None` if nothing shows that it
/// took it.
fn taken_at(receipt: &Receipt) -> Option<Duration> {
    match receipt {
        Receipt::As3 {
            task: Some(_), at, ..
        } => at.map(Duration::from_secs),
        _ => None,
    }
}

fn without_effect(tenant: &str) -> Problem {
    Problem::new(
        Class::Refused,
        "bigip.commit.failed",
        format!("AS3 stopped, and it changed nothing of {tenant}"),
    )
    .delivered(Delivery::Answered)
    .source("codec:as3")
}

/// What the program sees of the parts that the comparison leaves open.
fn incomplete(key: ObjectRef, attempt: &str, open: &[String]) -> Audit {
    let field = |path: &String| FieldAudit {
        path: path.clone(),
        baseline: String::new(),
        after: String::new(),
        current: String::new(),
        standing: Standing::NotProven,
    };
    Audit {
        key,
        attempt: attempt.into(),
        verdict: Verdict::Incomplete,
        source: "as3".into(),
        revision: None,
        fence_generation: None,
        fields: open.iter().map(field).collect(),
    }
}

/// Whether a task failed and can have changed the device before that.
fn is_unknown(task: &Task) -> bool {
    let mut results = task.results.iter().map(|one| one.outcome);
    let has_failure = results.clone().any(|one| matches!(one, Result_::Failed(_)));
    has_failure
        && results.any(|one| matches!(one, Result_::Success | Result_::Failed(Failure::Unknown)))
}

/// The rest of a stored declaration is of the last request, also of one for
/// another tenant or of a comparison.
fn only_tenant(tenant: &str, declaration: &Json) -> Json {
    serde_json::json!({"class": "ADC", tenant: declaration[tenant]})
}

fn properties(change: &ObjectChange) -> impl Iterator<Item = String> {
    let names = change.properties.iter();
    names.map(|name| format!("{} {}", change.path, name))
}

/// Why a comparison after a lost task does not prove the deployment.
fn unsettled(review: &Review, now: &[ObjectChange]) -> Option<Problem> {
    let other: Vec<_> = now
        .iter()
        .filter(|one| !one.is_only_secrets())
        .map(|one| format!("{} {}", one.kind, one.path))
        .collect();
    if !other.is_empty() {
        return Some(unknown(&format!(
            "the device still differs from the declaration: {}",
            other.join(", ")
        )));
    }
    // AS3 always shows a secret as changed. Only another change that is there
    // now proves that the declaration reached the device.
    let proof = review.changes.iter().any(|one| !one.is_only_secrets());
    (!now.is_empty() && !proof).then(|| {
        unknown(
            "the deployment changes only secrets, and no comparison shows if the device has them",
        )
    })
}

fn other_tenants(tenant: &str, others: &str) -> Problem {
    unknown(&format!(
        "the request for {tenant} also changed or removed other tenants: {others}. Restore them, then recover the run"
    ))
}

fn evidence(drift: Vec<String>) -> Evidence {
    Evidence {
        revision: None,
        digest: None,
        drift,
        clear: vec![],
        audit: None,
    }
}

fn failed_outcome(tenant: &str, failed: &TenantResult, receipt: &Receipt) -> Outcome {
    let problem = refusal(tenant, failed);
    match failed.outcome {
        Result_::Failed(Failure::Unknown) => in_doubt(Some(receipt), problem),
        _ => Outcome::Refused {
            step: None,
            problem,
        },
    }
}

/// The error of a request that AS3 refused. The text of the device can have a
/// secret, so only the number of its message goes in.
fn refusal(tenant: &str, failed: &TenantResult) -> Problem {
    let Result_::Failed(failure) = failed.outcome else {
        return unknown("AS3 gave no failure");
    };
    let mut problem = match failure {
        Failure::Busy => Problem::new(
            Class::Conflict,
            "bigip.as3.busy",
            "AS3 runs another request, and it did not start this one: send it again later",
        ),
        Failure::Changed => changed(tenant),
        Failure::Invalid => Problem::new(
            Class::Invalid,
            "bigip.as3.invalid",
            format!("the installed AS3 does not accept the declaration of {tenant}"),
        ),
        Failure::Unsupported => Problem::new(
            Class::Unsupported,
            "bigip.as3.unsupported",
            "the installed AS3 cannot deploy on this version of BIG-IP, and it changed nothing",
        ),
        Failure::Refused => Problem::new(
            Class::Refused,
            "bigip.commit.failed",
            format!(
                "BIG-IP refused the configuration of {tenant}. The run lists its temporary files, and those that stay on the device"
            ),
        ),
        Failure::Unknown => unknown("AS3 failed and does not say what it changed"),
    };
    problem.native.status = Some(failed.code);
    problem.native.message_id.clone_from(&failed.message_id);
    if problem.delivery != Delivery::MaybeDelivered {
        problem = problem.delivered(Delivery::Answered);
    }
    problem.target(format!("/{tenant}")).source("codec:as3")
}

fn changed(tenant: &str) -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.changed",
        format!("the stored declaration of {tenant} changed after the comparison"),
    )
}

fn partition_stays(tenant: &str) -> Problem {
    unknown(&format!(
        "the partition /{tenant} is still there after the removal"
    ))
}

fn unknown(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
        .delivered(Delivery::MaybeDelivered)
        .source("codec:as3")
}

fn in_doubt(receipt: Option<&Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        next_check: next_check(),
        receipt: receipt.cloned(),
        cause,
    }
}

fn invalid() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "invalid request for an AS3 tenant",
    )
}

fn bad_reply(unknown: UnknownReply) -> Problem {
    Problem::new(Class::Integrity, "bigip.rest.reply", unknown.to_string())
        .delivered(Delivery::Answered)
        .source("codec:as3")
}

/// The problem without the text of the device, which can have a secret.
fn safe_error(mut error: Problem) -> Problem {
    if is_no_kind(&error) {
        "bigip.rest.no-kind".clone_into(&mut error.code);
    }
    error.native.text = None;
    error.source("codec:as3")
}

#[cfg(test)]
mod tests;
