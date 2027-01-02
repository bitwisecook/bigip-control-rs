// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Staged copies (layers.md "Names and records of copies"). A change of an
//! owner that traffic uses goes to a copy under a new name, and the switch
//! changes the users to the copy.
//!
//! - **Names.** A copy is `<name>_g<digest>`: the logical name, then `_g`,
//!   then 12 hexadecimal digits of the digest of the staged content. A stage
//!   of the same content gives the same name, so a stage is idempotent.
//! - **Generations.** The data group `bigip_gen_<key>`, in the partition of
//!   the logical resource, records `current` and `previous`. The switch
//!   changes it with the references, in one native transaction. The lock of
//!   the logical key keeps other cooperating writers off it, so the codec
//!   reads it just before the switch and picks a create or a change.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Presence, Value};
use bigip_planner::{Change, Operation};
use bigip_transport::{HttpExchange, HttpRequest};
use serde_json::{Value as Json, json};

use crate::codec::asm::AsmCodec;
use crate::lock::GroupChange;
use crate::port::{
    Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit, epoch_now, next_check,
};

pub mod access;
pub mod successor;

/// The route of a unit that stages a copy of a WAF policy.
pub const WAF_COPY_ROUTE: &str = "route:waf-copy:1";

/// The route of the unit that changes the record of generations.
pub const GENERATION_ROUTE: &str = "route:generation:1";

const EXPORT_PATH: &str = "/mgmt/tm/asm/tasks/export-policy";
const IMPORT_PATH: &str = "/mgmt/tm/asm/tasks/import-policy";

/// How long a stage follows the export and the import task.
const FOLLOW: std::time::Duration = std::time::Duration::from_secs(120);

/// How long the stage waits for the mark that the first apply of a new
/// policy leaves. On the lab device it comes after about five seconds.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(15);

/// The logical name: the name without the suffix of a generation.
#[must_use]
pub fn logical_name(name: &str) -> &str {
    match name.rsplit_once("_g") {
        Some((logical, digest))
            if digest.len() == 12 && digest.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            logical
        }
        _ => name,
    }
}

/// The name of the copy of `name` with this content digest.
#[must_use]
pub fn copy_name(name: &str, digest: &str) -> String {
    format!(
        "{}_g{}",
        logical_name(name),
        &digest[..digest.len().min(12)]
    )
}

/// The logical resource of a key: the same kind, with the logical name.
#[must_use]
pub fn logical(key: &ObjectRef) -> ObjectRef {
    ObjectRef::new(
        key.kind.clone(),
        logical_name(key.name.as_deref().unwrap_or_default()),
    )
}

/// The name of the data group that records the generations of a logical
/// resource.
#[must_use]
pub fn generation_group(key: &ObjectRef) -> String {
    format!("bigip_gen_{}", crate::lock::digest(&logical(key)))
}

/// The unit that stages a copy of `source` as `copy`.
#[must_use]
pub fn waf_copy_unit(source: &ObjectRef, copy: &ObjectRef) -> Unit {
    let name = copy.name.as_deref().unwrap_or_default();
    Unit {
        key: copy.clone(),
        route: WAF_COPY_ROUTE.into(),
        driver: None,
        guarantee: Guarantee::Atomic,
        baseline: None,
        baseline_digest: name.into(),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![Step::Rest {
            method: "POST".into(),
            path: IMPORT_PATH.into(),
            body: json!({"source": source.name.as_deref().unwrap_or_default(), "fullPath": name}),
        }],
        footprint: vec![copy.to_string()],
        expect: vec![],
        needs: vec![Need {
            kind: copy.kind.path(),
            operation: "copy".into(),
            route: WAF_COPY_ROUTE.into(),
        }],
        operations: vec![],
    }
}

/// The original and its copy, for a unit that stages a copy.
#[must_use]
pub fn staged(unit: &Unit) -> Option<(ObjectRef, ObjectRef)> {
    if ![WAF_COPY_ROUTE, access::ACCESS_COPY_ROUTE].contains(&unit.route.as_str()) {
        return None;
    }
    let [Step::Rest { body, .. }] = unit.steps.as_slice() else {
        return None;
    };
    let original = ObjectRef::new(unit.key.kind.clone(), body["source"].as_str()?);
    Some((original, unit.key.clone()))
}

/// The unit that records `current` and `previous` for a logical resource,
/// in the form that makes the data group. The codec picks the form that
/// changes it when the data group exists.
#[must_use]
pub fn generation_unit(key: &ObjectRef, current: &str, previous: &str, tmsh: bool) -> Unit {
    let partition = crate::lock::partition(key);
    let name = generation_group(key);
    let change = GroupChange::Create {
        partition: partition.clone(),
        name: name.clone(),
        records: records(current, previous),
    };
    let group = ObjectRef::new("ltm/data-group/internal", &format!("/{partition}/{name}"));
    Unit {
        key: group.clone(),
        route: GENERATION_ROUTE.into(),
        driver: None,
        guarantee: Guarantee::Atomic,
        baseline: None,
        baseline_digest: format!("{current} {previous}"),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![if tmsh { change.tmsh() } else { change.rest() }],
        footprint: vec![group.to_string()],
        expect: vec![],
        needs: vec![],
        operations: vec![],
    }
}

fn records(current: &str, previous: &str) -> Vec<(String, String)> {
    vec![
        ("current".into(), current.into()),
        ("previous".into(), previous.into()),
    ]
}

/// The unit with each record of generations in the form for the device:
/// a change when `exists` finds the data group. A unit with no record of
/// generations comes back the same.
///
/// # Errors
/// The problem of `exists`.
pub fn with_generations(
    unit: &Unit,
    exists: impl Fn(&str, &str) -> Result<bool, Problem>,
) -> Result<Unit, Problem> {
    let mut unit = unit.clone();
    resolve(&mut unit, &exists)?;
    for one in &mut unit.joined {
        resolve(one, &exists)?;
    }
    Ok(unit)
}

/// Gives a unit of [`GENERATION_ROUTE`] the step for the device. Its key
/// names the data group, and its digest holds `current` and `previous`.
fn resolve(
    unit: &mut Unit,
    exists: &impl Fn(&str, &str) -> Result<bool, Problem>,
) -> Result<(), Problem> {
    if unit.route != GENERATION_ROUTE {
        return Ok(());
    }
    let full = unit.key.name.as_deref().unwrap_or_default();
    let (partition, name) = full
        .trim_start_matches('/')
        .split_once('/')
        .unwrap_or(("Common", full));
    let (current, previous) = unit
        .baseline_digest
        .split_once(' ')
        .unwrap_or((&unit.baseline_digest, ""));
    let (partition, name) = (partition.to_owned(), name.to_owned());
    let records = records(current, previous);
    let tmsh = unit.steps.iter().any(|s| matches!(s, Step::Tmsh { .. }));
    let change = if exists(&partition, &name)? {
        GroupChange::Records {
            partition,
            name,
            records,
        }
    } else {
        GroupChange::Create {
            partition,
            name,
            records,
        }
    };
    unit.steps = vec![if tmsh { change.tmsh() } else { change.rest() }];
    Ok(())
}

/// The kinds whose objects a read of this kind reads in full, so that a
/// staged copy finds its users: the LTM policies of a WAF policy, and the
/// virtual servers of an access profile.
#[must_use]
pub fn user_kinds(kind: &bigip_object::Kind) -> Vec<bigip_object::Kind> {
    if crate::codec::asm::is_policy(kind) {
        return vec![bigip_object::Kind::new("ltm/policy")];
    }
    match crate::cycle::cycle_of(kind) {
        Some(cycle) if cycle.apply == crate::cycle::Apply::Increment => {
            vec![bigip_object::Kind::new("ltm/virtual")]
        }
        _ => vec![],
    }
}

/// True when the observation of a WAF policy shows a virtual server that
/// uses it.
#[must_use]
pub fn attached(observation: &Observation) -> bool {
    ["virtualServers", "virtual-servers", "manualVirtualServers"]
        .iter()
        .any(|field| match observation.field(field) {
            FieldState::Opaque(text) => !text.trim().is_empty(),
            state => matches!(state.value(), Some(Value::List(items)) if !items.is_empty()),
        })
}

/// Each action of an LTM policy in the view that names `waf` as its WAF
/// policy: the LTM policy, the rule and the action.
#[must_use]
pub fn waf_users(
    baselines: &BTreeMap<ObjectRef, Observation>,
    waf: &str,
) -> Vec<(ObjectRef, String, String)> {
    let name = |key: &ObjectRef| key.name.as_deref().unwrap_or_default().to_owned();
    waf_actions(baselines)
        .filter(|(.., named)| **named == *waf)
        .map(|(policy, rule, action, _)| (policy.clone(), name(rule), name(action)))
        .collect()
}

/// Each action of an LTM policy in the view that names a WAF policy: the LTM
/// policy, the rule, the action and the name.
fn waf_actions(
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> impl Iterator<Item = (&ObjectRef, &ObjectRef, &ObjectRef, Box<str>)> {
    baselines
        .iter()
        .filter(|(key, seen)| key.kind.path() == "ltm/policy" && seen.presence == Presence::Present)
        .flat_map(|(key, seen)| seen.parts.values().map(move |rule| (key, rule)))
        .flat_map(|(key, rule)| rule.parts.values().map(move |action| (key, rule, action)))
        .filter(|(.., action)| action.key.kind.path() == "ltm/policy/rules/actions")
        .filter_map(|(key, rule, action)| match action.field("policy") {
            FieldState::Known {
                value: Value::Text(text),
                ..
            } => Some((key, &rule.key, &action.key, text)),
            _ => None,
        })
}

/// The device groups with `asm-sync` enabled, from the name and the setting of
/// each group. The trust group is on every device, so a list without it is not
/// complete.
///
/// # Errors
/// A list that is not complete, or a group without the setting.
pub(crate) fn waf_sync_groups<'a>(
    groups: impl Iterator<Item = (String, Option<&'a str>)>,
) -> Result<BTreeSet<String>, Problem> {
    let incomplete = |what: String| {
        Err(Problem::new(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            what,
        ))
    };
    let mut on = BTreeSet::new();
    let mut complete = false;
    for (name, setting) in groups {
        complete |= name == "/Common/device_trust_group";
        match setting {
            Some("enabled") => {
                on.insert(name);
            }
            Some("disabled") => {}
            _ => return incomplete(format!("the device group {name} shows no asm-sync")),
        }
    }
    if !complete {
        return incomplete("the list of the device groups is not complete".into());
    }
    Ok(on)
}

/// Why a change of a WAF policy that traffic uses is not safe on this device. The
/// WAF synchronisation of BIG-IP replaces the WAF configuration of a unit with that
/// of another one. A copy has another name there, so BIG-IP makes it again with
/// default values. A change in place gets its old value back.
///
/// # Errors
/// The problem of a call that ended.
pub(crate) fn waf_sync_problem(
    call: &Call,
    source: &dyn crate::Source,
    preview: &crate::Preview,
) -> Result<Option<Problem>, Problem> {
    let mut units = preview.units_for_execution().iter().flat_map(Unit::each);
    let copy = units.find(|unit| unit.route == WAF_COPY_ROUTE);
    let copied = copy.map(|unit| logical(&unit.key).to_string());
    let mut in_place = preview.in_place.iter().filter_map(|one| {
        let policies = preview.units_for_execution().iter().flat_map(Unit::each);
        let mut policies = policies.filter(|unit| unit.route == crate::codec::asm::ROUTE);
        policies.find_map(|unit| {
            let name = unit.key.to_string();
            (one.target.as_deref() == Some(&*name)).then_some(name)
        })
    });
    let (original, way, synchronised, unread, effect) = if let Some(original) = copied {
        (
            original,
            "through a copy",
            "bigip.copy.synchronised",
            "bigip.copy.sync-unread",
            "replace the copy on the other unit with a policy that has default values",
        )
    } else if let Some(original) = in_place.next() {
        (
            original,
            "in place",
            IN_PLACE_SYNCHRONISED,
            IN_PLACE_UNREAD,
            "later replace the change with the old values of another unit",
        )
    } else {
        return Ok(None);
    };
    let refuse = |code: &str, text: String| {
        let problem = Problem::new(Class::Unsupported, code, text);
        Ok(Some(problem.target(original.clone())))
    };
    let unreadable = |why: &str| {
        refuse(
            unread,
            format!(
                "{original} changes {way}, which is not safe where a device group has asm-sync enabled, and this setting cannot be read: {why}"
            ),
        )
    };
    match source.waf_sync_groups(call) {
        Ok(Some(groups)) if groups.is_empty() => Ok(None),
        Ok(Some(groups)) => {
            let groups: Vec<_> = groups.into_iter().collect();
            refuse(
                synchronised,
                format!(
                    "{original} changes {way}, and asm-sync is enabled in the device group {}: the WAF synchronisation of BIG-IP can {effect}, so disable asm-sync there first",
                    groups.join(", ")
                ),
            )
        }
        Ok(None) => unreadable("the source does not show the device groups"),
        Err(problem) if matches!(problem.class, Class::Cancelled | Class::Deadline) => Err(problem),
        Err(problem) => unreadable(&problem.message),
    }
}

const IN_PLACE_SYNCHRONISED: &str = "bigip.activation.synchronised";
const IN_PLACE_UNREAD: &str = "bigip.activation.sync-unread";

/// Whether [`waf_sync_problem`] stops these edits. A revert in place goes on,
/// because without it a program could not take its change back.
pub(crate) fn waf_sync_stops(problem: &Problem, edits: &[bigip_planner::Edit]) -> bool {
    let in_place = [IN_PLACE_SYNCHRONISED, IN_PLACE_UNREAD].contains(&&*problem.code);
    let is_revert = edits.iter().any(|edit| {
        matches!(edit, bigip_planner::Edit::AsNamed { key }
            if problem.target.as_deref() == Some(&*key.to_string()))
    });
    !(in_place && is_revert)
}

/// The WAF policy that a step of [`retarget_step`] attaches, if it is one.
#[must_use]
pub fn attaches(step: &Step) -> Option<String> {
    match step {
        Step::Rest { method, path, body }
            if method == "PATCH" && path.contains("/rules/") && path.contains("/actions/") =>
        {
            body.get("policy").and_then(Json::as_str).map(str::to_owned)
        }
        Step::Tmsh { command } if command.starts_with("modify ltm policy ") => {
            let words = bigip_conf_tree::tmsh::words(command);
            words
                .windows(4)
                .find(|w| w[..3] == ["asm", "enable", "policy"])
                .map(|w| w[3].clone())
        }
        _ => None,
    }
}

/// The display of each effect of the switch that a unit has: the device
/// changes an object that the plan does not write, or ends sessions.
#[must_use]
pub fn switch_effects(unit: &Unit) -> Vec<String> {
    let attached = unit.steps.iter().filter_map(attaches);
    let attached = attached.map(|waf| ("asm/policy", waf));
    let replaced = access::replaces(&unit.steps).map(|from| ("apm/profile/access", from));
    let effects = crate::catalogue().switch_effects();
    attached
        .chain(replaced)
        .flat_map(|(kind, name)| {
            effects
                .iter()
                .filter(move |effect| &*effect.kind == kind)
                .map(move |effect| {
                    format!(
                        "effect: {} ({name})",
                        effect.display.as_deref().unwrap_or(&effect.name)
                    )
                })
        })
        .collect()
}

/// The partition and the name of the data group of generations of a copy.
#[must_use]
pub fn generation_place(copy: &ObjectRef) -> (String, String) {
    let full = copy.name.as_deref().unwrap_or_default();
    let partition = full
        .trim_start_matches('/')
        .split_once('/')
        .map_or("Common", |(p, _)| p);
    (partition.to_owned(), generation_group(&logical(copy)))
}

/// The copies of a logical object in a listed collection that `keep` does
/// not name. The logical object itself is not a copy.
#[must_use]
pub fn old_copies(listed: &Json, logical: &str, keep: &[String]) -> Vec<String> {
    listed["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["fullPath"].as_str())
        .filter(|name| *name != logical && logical_name(name) == logical)
        .filter(|name| !keep.iter().any(|k| k == name))
        .map(str::to_owned)
        .collect()
}

/// The draft that a unit made or wrote and did not publish, if it is one.
#[must_use]
pub fn made_draft(unit: &Unit) -> Option<ObjectRef> {
    if !unit.operations.is_empty() || unit.needs.iter().any(|n| n.operation == "publish") {
        return None;
    }
    crate::cycle::cycle_of(&unit.key.kind)?.draft_of(&unit.key)
}

/// Whether the draft of `made` still has what the run put there, so that no other
/// writer changed it, or `None` for a draft that is gone. `publish` is the unit that
/// did not put it into effect.
///
/// # Errors
/// The problem of the read.
pub fn own_draft(
    source: &dyn crate::Source,
    call: &Call,
    made: &Unit,
    publish: &Unit,
) -> Result<Option<bool>, Problem> {
    let Some(draft) = made_draft(made) else {
        return Ok(None);
    };
    let owner = &made.key;
    let keys = crate::Read::keys([draft.clone(), owner.clone()]);
    let view = crate::read_once(call, "draft", source, &keys)?;
    let found = view.observation(&draft);
    match found.map(|found| &found.presence) {
        Some(Presence::Present) => {}
        Some(Presence::Absent) => return Ok(None),
        _ => return Ok(Some(false)),
    }
    let creates = |op: &Operation| op.target == *owner && matches!(op.change, Change::Create(_));
    if !publish.operations.iter().any(creates) {
        let published = view.observation(owner);
        let same = found
            .zip(published)
            .is_some_and(|(a, b)| same_content(a, b));
        return Ok(Some(same));
    }
    let mut written = Unit {
        key: draft.clone(),
        joined: vec![],
        ..publish.clone()
    };
    for op in &mut written.operations {
        op.target = moved(&op.target, owner, &draft);
    }
    let removal = Unit {
        operations: vec![Operation {
            target: draft,
            field: None,
            change: Change::Delete,
            inverse: Change::Irreversible,
        }],
        ..written.clone()
    };
    let changed = crate::port::overtaken(source, call, &[written], &[], &[removal])?;
    Ok(Some(changed.is_empty()))
}

fn moved(key: &ObjectRef, from: &ObjectRef, to: &ObjectRef) -> ObjectRef {
    if key == from {
        return to.clone();
    }
    let parent = key.parent.as_deref();
    ObjectRef {
        parent: parent.map(|parent| Box::new(moved(parent, from, to))),
        ..key.clone()
    }
}

/// Whether two objects of one kind have equal settings and entries, apart from what
/// only the device sets.
fn same_content(a: &Observation, b: &Observation) -> bool {
    let set = |of: &Observation| -> BTreeMap<Box<str>, FieldState> {
        let fields = of.fields.iter();
        fields
            .filter(|(name, state)| !bigip_planner::parts::is_reported(&of.key.kind, name, state))
            .map(|(name, state)| (name.clone(), state.clone()))
            .collect()
    };
    let parts = |of: &Observation| -> Vec<Box<str>> { of.parts.keys().cloned().collect() };
    let alike = |a: &FieldState, b: &FieldState| match (a.value(), b.value()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    };
    let (left, right) = (set(a), set(b));
    left.len() == right.len()
        && left
            .iter()
            .all(|(name, state)| right.get(name).is_some_and(|other| alike(state, other)))
        && parts(a) == parts(b)
        && a.parts
            .values()
            .zip(b.parts.values())
            .all(|(a, b)| same_content(a, b))
}

/// The step that points one action of an LTM policy at a WAF policy.
#[must_use]
pub fn retarget_step(policy: &ObjectRef, rule: &str, action: &str, waf: &str, tmsh: bool) -> Step {
    let name = policy.name.as_deref().unwrap_or_default();
    if tmsh {
        Step::Tmsh {
            command: format!(
                "modify ltm policy {name} rules modify {{ {rule} {{ actions modify {{ {action} {{ asm enable policy {waf} }} }} }} }}"
            ),
        }
    } else {
        Step::Rest {
            method: "PATCH".into(),
            path: format!(
                "{}/rules/{rule}/actions/{action}",
                crate::codec::rest::RestCodec::<crate::preview::NoExchange>::object_path(policy)
            ),
            body: json!({"policy": waf}),
        }
    }
}

fn bare() -> Evidence {
    Evidence {
        revision: None,
        digest: None,
        drift: vec![],
        clear: vec![],
        audit: None,
    }
}

impl<X: HttpExchange> AsmCodec<X> {
    /// Stages the copy that a unit of [`WAF_COPY_ROUTE`] names: an export of
    /// the source, then an import under the name of the copy. A copy that
    /// exists is the same content, so the stage is done.
    #[must_use]
    pub fn stage_copy(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause: Problem| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        let Some(Step::Rest { body, .. }) = unit.steps.first() else {
            return not_sent(Problem::new(
                Class::Invalid,
                "bigip.units.step",
                "a copy names its source",
            ));
        };
        let (source, copy) = (
            body["source"].as_str().unwrap_or_default().to_owned(),
            body["fullPath"].as_str().unwrap_or_default().to_owned(),
        );
        match self.policy_id(call, &copy) {
            Ok(Some(_)) => {
                return Outcome::Committed {
                    attempt: attempt.into(),
                    readback: bare(),
                };
            }
            Ok(None) => {}
            Err(cause) => return not_sent(cause.operation("adaptor.stage")),
        }
        let id = match self.policy_id(call, &source) {
            Ok(Some(id)) => id,
            Ok(None) => {
                return not_sent(Problem::new(
                    Class::NotFound,
                    "bigip.waf.policy",
                    format!("{source} does not exist"),
                ));
            }
            Err(cause) => return not_sent(cause.operation("adaptor.stage")),
        };
        // A minimal export keeps the template of the source; the import
        // places the copy by the path at the top of its request.
        let export = json!({
            "filename": "bigip-copy.json",
            "format": "json",
            "inline": true,
            "minimal": true,
            "policyReference": {"link": format!("https://localhost{}/{id}", crate::codec::asm::POLICIES)},
        });
        let document = match self.task(call, EXPORT_PATH, &export) {
            Ok(task) => task["result"]["file"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            Err(cause) => return not_sent(cause),
        };
        let renamed = rename(&document, &copy);
        let import = json!({"file": renamed, "fullPath": copy});
        let receipt = Receipt::Apply {
            owner: unit.key.clone(),
            task: None,
            active_before: None,
            sent: true,
            at: Some(epoch_now()),
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return not_sent(cause);
        }
        let in_doubt = |cause| Outcome::InDoubt {
            receipt: Some(receipt.clone()),
            next_check: next_check(),
            cause,
        };
        match self.task(call, IMPORT_PATH, &import) {
            Ok(_) => match self.settle(call, &copy) {
                Ok(()) => self.resolve_copy(call, &copy, attempt, None),
                Err(cause) => in_doubt(cause),
            },
            Err(cause) if cause.delivery == Delivery::NotSent => not_sent(cause),
            Err(cause) => in_doubt(cause),
        }
    }

    /// The outcome of a stage from the policies and the imports that the service
    /// lists. With the receipt of an import that the service does not list, an
    /// absent copy is no proof until the request can no longer arrive.
    #[must_use]
    pub fn resolve_copy(
        &self,
        call: &Call,
        copy: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let in_doubt = |cause: Problem| Outcome::InDoubt {
            receipt: receipt.cloned(),
            next_check: next_check(),
            cause,
        };
        // An import whose reply was lost can still run: the copy is not
        // there yet, and a second import would make another policy.
        let imports = self
            .driver()
            .get(call, &format!("{IMPORT_PATH}?%24select=id,fullPath,status"));
        let imports: Vec<bool> = match &imports {
            Ok(tasks) => tasks["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|task| task["fullPath"].as_str() == Some(copy))
                .map(crate::codec::asm::is_final)
                .collect(),
            Err(cause) if bigip_driver_rest::is_absent(cause) => vec![],
            Err(cause) => return in_doubt(cause.clone()),
        };
        if imports.contains(&false) {
            return in_doubt(
                Problem::new(
                    Class::Unavailable,
                    "bigip.waf.import-running",
                    format!("the import of {copy} has not ended"),
                )
                .delivered(Delivery::MaybeDelivered),
            );
        }
        match self.policy_id(call, copy) {
            Ok(Some(_)) => Outcome::Committed {
                attempt: attempt.into(),
                readback: bare(),
            },
            Ok(None) => match receipt {
                Some(Receipt::Apply { sent: true, at, .. })
                    if imports.is_empty() && !crate::port::expired(*at) =>
                {
                    in_doubt(crate::port::possibly_delivered())
                }
                _ => Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause: Problem::new(
                        Class::Refused,
                        "bigip.waf.copy",
                        format!("no import of {copy} runs, and the copy does not exist"),
                    ),
                },
            },
            Err(cause) => in_doubt(cause),
        }
    }

    /// Removes each copy of a logical WAF policy that `keep` does not name.
    /// The source keeps its name, and stays.
    ///
    /// # Errors
    /// The problem of the WAF service.
    pub fn remove_old_copies(
        &self,
        call: &Call,
        logical: &str,
        keep: &[String],
    ) -> Result<(), Problem> {
        let listed = self.driver().get(
            call,
            &format!("{}?%24select=fullPath", crate::codec::asm::POLICIES),
        )?;
        for name in old_copies(&listed, logical, keep) {
            self.remove_copy(call, &name)?;
        }
        Ok(())
    }

    /// Removes a staged copy that no virtual server uses. A copy that is
    /// gone is removed.
    ///
    /// # Errors
    /// The problem of the WAF service.
    pub fn remove_copy(&self, call: &Call, copy: &str) -> Result<(), Problem> {
        let Some(id) = self.policy_id(call, copy)? else {
            return Ok(());
        };
        let path = format!("{}/{id}", crate::codec::asm::POLICIES);
        let policy = self.driver().get(
            call,
            &format!("{path}?%24select=virtualServers,manualVirtualServers"),
        )?;
        let used = ["virtualServers", "manualVirtualServers"]
            .iter()
            .any(|field| policy[*field].as_array().is_some_and(|a| !a.is_empty()));
        if used {
            return Ok(());
        }
        let request = HttpRequest::new("DELETE", &path);
        match self
            .driver()
            .send(call, &request, crate::steps::WAF_COPY_DELETE.class)
        {
            Err(problem) if !bigip_driver_rest::is_absent(&problem) => Err(problem),
            _ => Ok(()),
        }
    }

    /// Applies a new copy until it stays applied. The device marks a new
    /// policy modified again a moment after its first apply, and a second
    /// apply settles it. The copy is not attached yet, so traffic does not
    /// see these applies.
    fn settle(&self, call: &Call, copy: &str) -> Result<(), Problem> {
        let Some(id) = self.policy_id(call, copy)? else {
            return Ok(());
        };
        let link = json!({"policyReference": {
            "link": format!("https://localhost{}/{id}", crate::codec::asm::POLICIES)
        }});
        let modified = || -> Result<bool, Problem> {
            let path = format!("{}/{id}?%24select=isModified", crate::codec::asm::POLICIES);
            Ok(self.driver().get(call, &path)?["isModified"].as_bool() == Some(true))
        };
        self.task(call, crate::codec::asm::APPLY_PATH, &link)?;
        let start = bigip_call::clock::Instant::now();
        while !modified()? {
            if start.elapsed() >= SETTLE {
                return Ok(());
            }
            call.check()?;
            bigip_call::clock::sleep(std::time::Duration::from_secs(1))?;
        }
        self.task(call, crate::codec::asm::APPLY_PATH, &link)?;
        Ok(())
    }

    /// Starts a task and follows it until it ends.
    fn task(&self, call: &Call, path: &str, body: &Json) -> Result<Json, Problem> {
        let request = HttpRequest::new("POST", path).json(&body.to_string());
        let task = self
            .driver()
            .send(call, &request, crate::steps::WAF_TASK.class)?;
        let id = task["id"].as_str().unwrap_or_default().to_owned();
        let task = if crate::codec::asm::is_final(&task) {
            task
        } else {
            self.driver().follow(
                call,
                &format!("{path}/{id}"),
                FOLLOW,
                crate::codec::asm::is_final,
            )?
        };
        // The service keeps each task, with the whole policy document,
        // until a client deletes it.
        if crate::codec::asm::is_final(&task) && !id.is_empty() {
            let request = HttpRequest::new("DELETE", format!("{path}/{id}"));
            let _ = self
                .driver()
                .send(call, &request, crate::steps::WAF_TASK_DELETE.class);
        }
        match task["status"].as_str() {
            Some("COMPLETED") => Ok(task),
            status => Err(Problem::new(
                Class::Refused,
                "bigip.waf.task",
                format!(
                    "the task {path} ended {}: {}",
                    status.unwrap_or("without a status"),
                    task["result"]["message"].as_str().unwrap_or_default()
                ),
            )
            .delivered(Delivery::Answered)),
        }
    }
}

/// The exported document with the name and path of the copy.
fn rename(document: &str, copy: &str) -> String {
    let Ok(mut doc) = serde_json::from_str::<Json>(document) else {
        return document.to_owned();
    };
    if let Some(policy) = doc.get_mut("policy").and_then(Json::as_object_mut) {
        let last = copy.rsplit('/').next().unwrap_or(copy);
        policy.insert("name".into(), json!(last));
        policy.insert("fullPath".into(), json!(copy));
    }
    doc.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_name_keeps_the_logical_name() {
        let copy = copy_name("/P/waf1", "0123456789abcdef");
        assert_eq!(copy, "/P/waf1_g0123456789ab");
        assert_eq!(logical_name(&copy), "/P/waf1");
        assert_eq!(
            copy_name(&copy, "fedcba9876543210"),
            "/P/waf1_gfedcba987654"
        );
        assert_eq!(logical_name("/P/web_gate"), "/P/web_gate");
    }
}
