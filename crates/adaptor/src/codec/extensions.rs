// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The local iApps LX package manager, a device baseline engine.

use std::collections::BTreeSet;

use bigip_call::{Call, Class, Delivery, Native as NativeProblem, Problem, RetryClass};
use bigip_object::{Input, ObjectRef};
use bigip_planner::baseline::extensions::{
    self as model, Action, DOWNLOADS, Package, Workloads, custody_folder,
};
use bigip_transport::{HttpExchange, HttpRequest, ShellCarrier as _, ShellRequest};
use bigip_transport_shell_over_rest::ShellOverRest;
use serde_json::{Value as Json, json};

use super::rest::RestCodec;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::baseline::TaskId;
use crate::files::Digest;
use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

/// The one-send route for a device-wide LX package operation.
pub(crate) const ROUTE: &str = "route:rest-extension-package:1";
const TASKS: &str = "/mgmt/shared/iapp/package-management-tasks";
/// The exit status of the custody script for other bytes, and for a folder
/// that another account can use.
const DIFFERS: i32 = 4;
const FOLDER: i32 = 5;
const QUERY_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

impl<E: HttpExchange> RestCodec<E> {
    pub(super) fn extensions_read_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        let value = if *key == model::key() {
            json!(self.query_extensions(call)?).to_string()
        } else if *key == model::workloads_key() {
            self.extension_workloads(call).as_str().to_owned()
        } else {
            return Err(invalid_unit());
        };
        let mut input = Input::new(key.kind.clone(), key.name.as_deref().unwrap_or_default());
        input.words.insert(model::STATE.into(), value.into());
        // A QUERY allocates a new task ID on each request. Its generation
        // is not a version of the installed package inventory.
        batch.inputs.push(Native {
            input,
            revision: None,
        });
        Ok(())
    }

    fn extension_workloads(&self, call: &Call) -> Workloads {
        use bigip_application::iapps_lx::State;
        match self.read_lx_catalogue(call) {
            Ok(blocks) if blocks.iter().all(|block| block.state == State::Template) => {
                Workloads::Empty
            }
            Ok(_) => Workloads::Present,
            Err(_) => Workloads::Unknown,
        }
    }

    fn query_extensions(&self, call: &Call) -> Result<Vec<Package>, Problem> {
        let task = self.start_extension_task(call, &json!({"operation": "QUERY"}), "QUERY")?;
        // A query creates an asynchronous record but does not change
        // installed packages. Bound this read even when the Call has no deadline.
        let reply = crate::task::wait(call, QUERY_LIMIT, unfinished, || {
            self.extension_task(call, &task, "QUERY")
        })?;
        if unfinished(&reply) {
            return Err(pending("the extension inventory query is still running"));
        }
        if reply["status"] != "FINISHED" {
            return Err(bad_reply(
                "the package manager did not finish the inventory query",
            ));
        }
        inventory(&reply)
    }

    fn start_extension_task(
        &self,
        call: &Call,
        body: &Json,
        operation: &str,
    ) -> Result<TaskId, Problem> {
        let request = HttpRequest::new("POST", TASKS).json(&body.to_string());
        let reply = self
            .driver
            .send(call, &request, RetryClass::Once)
            .map_err(safe_error)?;
        if reply["operation"] != operation {
            return Err(bad_reply(
                "the package manager returned a different operation",
            ));
        }
        reply["id"]
            .as_str()
            .and_then(|value| TaskId::parse(value).ok())
            .ok_or_else(|| bad_reply("the package manager did not give a task UUID"))
    }

    fn extension_task(&self, call: &Call, task: &TaskId, operation: &str) -> Result<Json, Problem> {
        let path = format!("{TASKS}/{}", task.as_str());
        let reply = self.driver.get(call, &path).map_err(safe_error)?;
        if reply["operation"] != operation
            || !reply["id"]
                .as_str()
                .is_some_and(|id| id.eq_ignore_ascii_case(task.as_str()))
        {
            return Err(bad_reply("the package manager returned a different task"));
        }
        Ok(reply)
    }

    pub(super) fn extension_submit(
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
        let Some((action, expected_digest)) = checked_action(unit) else {
            return not_sent(invalid_unit());
        };
        if let Some(refused) = crate::port::unguarded(unit) {
            return refused;
        }
        let device = match self.driver.appliance_identity(call) {
            Ok(device) => device,
            Err(problem) => return not_sent(safe_error(problem)),
        };
        let live = match crate::read_codec(
            call,
            "extension packages",
            self,
            &Read::key(unit.key.clone()),
        ) {
            Ok(view) => view,
            Err(problem) => return not_sent(problem),
        };
        if live.observation(&unit.key).is_none_or(|observation| {
            baseline_digest(observation) != unit.baseline_digest
                || model::inventory(observation)
                    .is_none_or(|items| !matches!(action.needs_change(&items), Ok(true)))
        }) {
            return Outcome::NotCommitted {
                proof: Proof::Stale,
                cause: Problem::new(
                    Class::Stale,
                    "bigip.preview.changed",
                    "installed extension packages changed before submission",
                ),
            };
        }
        let custody = if matches!(action, Action::Uninstall(_)) {
            None
        } else {
            match self.take_custody(call, &action, expected_digest) {
                Ok(custody) => Some(custody),
                Err(problem) => return not_sent(problem.delivered(Delivery::NotSent)),
            }
        };
        if action.displaces_installed()
            && let Err(problem) = self.extension_workloads(call).check()
        {
            return not_sent(problem.delivered(Delivery::NotSent));
        }
        if let Err(problem) = self
            .driver
            .verify_appliance(call, &device, "extension packages")
        {
            return not_sent(safe_error(problem));
        }
        let pending = Receipt::ExtensionPackage {
            sent: true,
            task: None,
            device: Some(device.clone()),
            custody: custody.clone(),
        };
        if let Err(problem) = recorder.receipt(attempt, &pending) {
            return not_sent(problem);
        }
        let task = match self.start_extension_task(
            call,
            &body(&action, expected_digest),
            operation(&action),
        ) {
            Ok(task) => task,
            Err(problem) if problem.delivery == Delivery::NotSent => return not_sent(problem),
            Err(problem) => return uncertain(Some(&pending), problem),
        };
        let receipt = Receipt::ExtensionPackage {
            sent: true,
            task: Some(task),
            device: Some(device),
            custody,
        };
        if let Err(problem) = recorder.receipt(attempt, &receipt) {
            return uncertain(Some(&pending), problem);
        }
        self.extension_resolve(call, unit, attempt, Some(&receipt))
    }

    /// Runs one custody script and reads the evidence that it prints.
    fn custody(&self, call: &Call, script: String, expected: &Digest) -> Result<String, Problem> {
        let shell = ShellOverRest::new(
            bigip_driver_rest::RestDriver::new(self.driver.exchange())
                .with_classifier(crate::classify),
        );
        let reply = shell
            .run(call, &ShellRequest::new(script))
            .map_err(|error| {
                Problem::new(
                    error.class,
                    &error.code,
                    "the device shell did not take custody of the staged extension RPM",
                )
            })?;
        let digest = |message| Err(Problem::new(Class::Integrity, "bigip.file.digest", message));
        let refused = |message| Err(Problem::new(Class::Invalid, "bigip.file.shell", message));
        match reply.exit {
            Some(0) => {}
            Some(DIFFERS) => {
                return digest("the staged extension RPM digest differs from the reviewed digest");
            }
            Some(FOLDER) => {
                return refused(
                    "the private folder for the extension RPM has another owner or mode",
                );
            }
            _ => return refused("the device has no readable copy of the staged extension RPM"),
        }
        let text = String::from_utf8_lossy(&reply.stdout);
        let lines: Vec<_> = text.lines().filter(|line| !line.is_empty()).collect();
        let stamp = |line: &str| {
            line.split(':').count() >= 4
                && line
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || b":. +-".contains(&byte))
        };
        match lines.as_slice() {
            [folder, file, sum]
                if stamp(folder)
                    && stamp(file)
                    && sum.split_whitespace().next() == Some(expected.as_str()) =>
            {
                Ok(format!("{folder}\n{file}"))
            }
            _ => digest("the device gave no matching digest of the private extension RPM"),
        }
    }

    /// Copies the staged RPM to a private folder, and checks the copy there.
    fn take_custody(
        &self,
        call: &Call,
        action: &Action,
        expected: Option<&str>,
    ) -> Result<String, Problem> {
        let expected = expected.ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.file.digest-form",
                "extension install and upgrade require an expected staged RPM SHA-256 digest",
            )
        })?;
        let expected = Digest::from_hex(expected)?;
        self.custody(call, custody_script(action, expected.as_str()), &expected)
    }

    /// Shows that nothing changed the private copy since its digest matched.
    /// A write, a rename or a replacement gives another change time or inode.
    fn verify_custody(
        &self,
        call: &Call,
        action: &Action,
        expected: Option<&str>,
        custody: Option<&str>,
    ) -> Result<(), Problem> {
        if matches!(action, Action::Uninstall(_)) {
            return Ok(());
        }
        let (Some(expected), Some(custody)) = (expected, custody) else {
            return Err(pending(
                "the package submission has no custody evidence of its RPM",
            ));
        };
        let expected = Digest::from_hex(expected)?;
        let script = evidence_script(action, expected.as_str());
        if self.custody(call, script, &expected)? == custody {
            return Ok(());
        }
        Err(pending(
            "the private RPM changed after its digest check, so the installed bytes are unknown",
        ))
    }

    pub(super) fn extension_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some((action, expected_digest)) = checked_action(unit) else {
            return uncertain(receipt, invalid_unit());
        };
        let Some(Receipt::ExtensionPackage {
            sent: true,
            task: Some(task),
            device,
            custody,
        }) = receipt
        else {
            return uncertain(
                receipt,
                pending("the package submission has no attributable task UUID"),
            );
        };
        let Some(device) = device else {
            return uncertain(
                receipt,
                pending("the package submission has no bound appliance identity"),
            );
        };
        if let Err(problem) = self
            .driver
            .verify_appliance(call, device, "extension packages")
        {
            return uncertain(receipt, safe_error(problem));
        }
        let reply = crate::task::wait(call, crate::task::LIMIT, unfinished, || {
            self.extension_task(call, task, operation(&action))
        });
        let reply = match reply {
            Ok(reply) => reply,
            Err(problem) => return uncertain(receipt, problem),
        };
        if let Err(problem) = check_finished_task(&reply, action.package()) {
            return uncertain(receipt, problem);
        }
        if let Err(problem) =
            self.verify_custody(call, &action, expected_digest, custody.as_deref())
        {
            return uncertain(receipt, problem);
        }
        let installed = match self.query_extensions(call) {
            Ok(installed) => installed,
            Err(problem) => return uncertain(receipt, problem),
        };
        if let Err(problem) = self
            .driver
            .verify_appliance(call, device, "extension packages")
        {
            return uncertain(receipt, safe_error(problem));
        }
        if !action.satisfied(&installed) {
            return uncertain(
                receipt,
                pending("installed packages disagree with the finished task"),
            );
        }
        let field = |package: &model::PackageId, before: &str, after: &str| FieldAudit {
            path: package.to_string(),
            baseline: before.into(),
            after: after.into(),
            current: after.into(),
            standing: Standing::After,
        };
        let fields = match &action {
            Action::Install(id) => vec![field(id, "absent", "installed")],
            Action::Uninstall(id) => vec![field(id, "installed", "absent")],
            Action::Upgrade(upgrade) => vec![
                field(upgrade.previous(), "installed", "absent"),
                field(upgrade.replacement(), "absent", "installed"),
            ],
        };
        let audit = Audit {
            key: unit.key.clone(),
            attempt: attempt.into(),
            verdict: Verdict::Incomplete,
            source: "iapps-lx-packages".into(),
            revision: None,
            fence_generation: None,
            fields,
        };
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision: None,
                digest: None,
                drift: vec![],
                clear: vec![],
                audit: Some(audit),
            },
        }
    }
}

fn operation(action: &Action) -> &'static str {
    match action {
        Action::Install(_) | Action::Upgrade(_) => "INSTALL",
        Action::Uninstall(_) => "UNINSTALL",
    }
}

fn body(action: &Action, digest: Option<&str>) -> Json {
    match action {
        Action::Install(_) | Action::Upgrade(_) => json!({
            "operation": operation(action),
            "packageFilePath": digest.map_or_else(
                || staged_path(action),
                |digest| custody_path(action, digest),
            ),
        }),
        Action::Uninstall(id) => json!({
            "operation": operation(action),
            "packageName": id.as_str(),
        }),
    }
}

fn staged_path(action: &Action) -> String {
    format!("{DOWNLOADS}/{}.rpm", action.package())
}

fn custody_path(action: &Action, digest: &str) -> String {
    format!("{}/{}.rpm", custody_folder(digest), action.package())
}

/// Prints the identity and the change time of the folder and the copy around
/// one digest. The planner validated every character of both paths.
fn evidence_script(action: &Action, digest: &str) -> String {
    format!(
        "d='{}'; f='{}'; \
         [ -f \"$f\" ] && [ ! -L \"$f\" ] || exit 3; \
         a=$(stat -c '%d:%i:%s:%z' -- \"$d\" \"$f\") && h=$(sha256sum -- \"$f\") && \
         [ \"$a\" = \"$(stat -c '%d:%i:%s:%z' -- \"$d\" \"$f\")\" ] || exit 3; \
         echo \"$a\"; echo \"$h\"",
        custody_folder(digest),
        custody_path(action, digest),
    )
}

/// Makes the private copy once. A copy with other bytes never gets the final
/// name, and an upload cannot reach a file below the private folder.
fn custody_script(action: &Action, digest: &str) -> String {
    format!(
        "umask 077; s='{}'; d='{}'; f='{}'; \
         if [ ! -e \"$d\" ] && [ ! -L \"$d\" ]; then [ -f \"$s\" ] && mkdir -m 700 -- \"$d\" || exit 3; fi; \
         [ ! -L \"$d\" ] && [ \"$(stat -c '%u %a %F' -- \"$d\")\" = \"$(id -u) 700 directory\" ] || exit {FOLDER}; \
         if [ ! -e \"$f\" ] && [ ! -L \"$f\" ]; then \
         n=$(mktemp \"$d/XXXXXXXX\") && cat -- \"$s\" > \"$n\" || {{ rm -f -- \"$n\"; rmdir -- \"$d\"; exit 3; }}; \
         [ \"$(sha256sum < \"$n\" | cut -c1-64)\" = {digest} ] || {{ rm -f -- \"$n\"; rmdir -- \"$d\"; exit {DIFFERS}; }}; \
         chmod 400 -- \"$n\" && mv -f -- \"$n\" \"$f\" || exit 3; fi; \
         {}",
        staged_path(action),
        custody_folder(digest),
        custody_path(action, digest),
        evidence_script(action, digest),
    )
}

fn inventory(reply: &Json) -> Result<Vec<Package>, Problem> {
    let entries = reply["queryResponse"]
        .as_array()
        .ok_or_else(|| bad_reply("the completed query has no package inventory"))?;
    let mut identities = BTreeSet::new();
    let mut packages = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut package: Package = serde_json::from_value(entry.clone())
            .map_err(|_| bad_reply("the package manager returned an invalid installed package"))?;
        if format!(
            "{}-{}-{}.{}",
            package.name, package.version, package.release, package.arch
        ) != package.package_name.as_str()
            || !identities.insert(package.package_name.clone())
        {
            return Err(bad_reply(
                "the inventory has inconsistent or duplicate package identities",
            ));
        }
        package.tags.sort();
        packages.push(package);
    }
    packages.sort_by(|left, right| left.package_name.cmp(&right.package_name));
    Ok(packages)
}

fn step(action: &Action, digest: Option<&str>) -> Step {
    Step::Rest {
        method: "POST".into(),
        path: TASKS.into(),
        body: body(action, digest),
    }
}

fn checked_action(unit: &Unit) -> Option<(Action, Option<&str>)> {
    let [operation] = unit.operations.as_slice() else {
        return None;
    };
    let (action, digest) = model::of_operation(operation)?;
    (unit.key == model::key() && unit.joined.is_empty() && unit.steps == [step(&action, digest)])
        .then_some((action, digest))
}

pub(super) fn unit(change: &ChangeSet) -> Result<Option<Unit>, Problem> {
    if change.operations.is_empty() {
        return Ok(None);
    }
    let ([baseline], [operation]) = (change.baselines.as_slice(), change.operations.as_slice())
    else {
        return Err(invalid_unit());
    };
    let (action, digest) = model::of_operation(operation).ok_or_else(invalid_unit)?;
    if baseline.key != model::key() {
        return Err(invalid_unit());
    }
    Ok(Some(Unit {
        key: baseline.key.clone(),
        route: ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: None,
        baseline_digest: baseline_digest(baseline),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![step(&action, digest)],
        footprint: vec!["device.extension-packages".into()],
        expect: vec![],
        needs: vec![Need {
            kind: model::KIND.into(),
            route: ROUTE.into(),
            operation: action.operation().into(),
        }],
        operations: change.operations.clone(),
    }))
}

fn pending(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
}

fn unfinished(reply: &Json) -> bool {
    matches!(reply["status"].as_str(), Some("CREATED" | "STARTED"))
}

fn check_finished_task(reply: &Json, package: &model::PackageId) -> Result<(), Problem> {
    match reply["status"].as_str() {
        Some("FINISHED") if reply["packageName"] == package.as_str() => Ok(()),
        Some("FINISHED") => Err(bad_reply("the finished task names a different package")),
        Some("FAILED" | "CANCELED") => Err(pending(
            "the package task ended without success and may have changed the device",
        )),
        _ => Err(pending(
            "the attributed package task has no confirmed result",
        )),
    }
}

fn bad_reply(message: &str) -> Problem {
    Problem::new(Class::Integrity, "bigip.rest.reply", message).delivered(Delivery::Answered)
}

fn invalid_unit() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "the package transaction needs one exact device package operation",
    )
}

fn uncertain(receipt: Option<&Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        receipt: receipt.cloned(),
        next_check: next_check(),
        cause,
    }
}

fn safe_error(error: Problem) -> Problem {
    let mut problem = Problem::new(
        error.class,
        &error.code,
        "iApps LX package manager request failed",
    );
    problem.delivery = error.delivery;
    problem.retry = error.retry;
    problem.retry_class = error.retry_class;
    problem.native = Box::new(NativeProblem {
        status: error.native.status,
        attempts: error.native.attempts,
        ..NativeProblem::default()
    });
    problem.source("codec:extension-packages")
}
