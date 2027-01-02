// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The firewall rules of AFM. A rule is an entry of its policy, and one
//! compiler of the device puts the changes of every policy into effect.
//!
//! By default the device compiles and deploys after each commit, so the
//! apply only waits. In on-demand mode the apply starts each phase that
//! waits for it. A `run` also takes the changes of other writers, so a plan
//! is refused while something waits.

use std::collections::BTreeMap;
use std::time::Duration;

use bigip_call::clock::Instant;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_conf_tree::tmsh;
use bigip_object::{
    Activation, Applier, Input, Kind, ObjectRef, Observation, Presence, Unapplied, Value,
};
use bigip_planner::{Change, Operation, Plan};
use serde_json::{Value as Json, json};

use crate::Batch;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::cycle::{Apply, cycle_of};
use crate::port::{
    Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit, next_check,
};

/// The route of the apply of the firewall.
pub const ROUTE: &str = "route:firewall-apply:1";
const POLICY: &str = "security/firewall/policy";
const RULE: &str = "security/firewall/policy/rules";
const SCHEDULE: &str = "security/firewall/schedule";
/// The object with the mode of the compile.
const COMPILATION: &str = "security/firewall/on-demand-compilation";
/// The address lists in the source of a rule.
const SOURCE_LISTS: &str = "source-address-lists";
/// The longest wait for the compile and the deploy.
const LIMIT: Duration = Duration::from_secs(300);

pub(crate) fn is_policy(kind: &Kind) -> bool {
    kind.path() == POLICY
}

pub(crate) fn is_rule(kind: &Kind) -> bool {
    kind.path() == RULE
}

/// The reply of a policy, where each rule has the address lists of its source
/// as a field of its own.
pub(crate) fn flat(kind: &Kind, reply: &Json) -> Option<Json> {
    if !is_policy(kind) {
        return None;
    }
    let mut reply = reply.clone();
    let rules = reply.pointer_mut("/rulesReference/items");
    for rule in rules.and_then(Json::as_array_mut).into_iter().flatten() {
        let source = rule.get_mut("source").and_then(Json::as_object_mut);
        let lists = source.and_then(|source| {
            source.remove("addressListsReference");
            source.remove("addressLists")
        });
        rule["source.addressLists"] = lists.unwrap_or_else(|| json!([]));
    }
    Some(reply)
}

/// Refuses a create and a delete of a rule: a new rule needs a place among the
/// others, and no codec writes one yet.
pub(crate) fn check_entry(op: &Operation) -> Result<(), Problem> {
    if is_rule(&op.target.kind) && op.field.is_none() {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.units.field",
            "no route adds or removes a firewall rule yet: change a rule that exists",
        )
        .target(op.target.to_string()));
    }
    Ok(())
}

/// Puts a value with the name `source.addressLists` in its object.
pub(crate) fn nested(word: &str, value: Json) -> (String, Json) {
    match word.split_once('.') {
        Some((outer, inner)) => (outer.to_owned(), json!({ inner: value })),
        None => (word.to_owned(), value),
    }
}

/// The setting of the source of a rule for tmsh, from the text of its lists.
pub(crate) fn tmsh_setting(kind: &Kind, name: &str, value: &str) -> Option<String> {
    (is_rule(kind) && name == SOURCE_LISTS).then(|| match value {
        "none" => "source { address-lists none }".to_owned(),
        lists => format!("source {{ address-lists replace-all-with {lists} }}"),
    })
}

fn inside(text: &str) -> Option<&str> {
    text.trim().strip_prefix('{')?.strip_suffix('}')
}

/// Moves the address lists of the source of each rule, which tmsh prints in
/// one block, to their own field.
pub(crate) fn tmsh_rules(input: &mut Input, folder: &str) {
    for rule in input.parts.iter_mut().filter(|part| is_rule(&part.kind)) {
        let mut lists = Vec::new();
        let blocks = rule.lists.remove("source").unwrap_or_default();
        let rest = rule.lists.entry("source".into()).or_default();
        for setting in blocks
            .iter()
            .flat_map(|block| tmsh::settings(inside(block).unwrap_or_default()))
        {
            if setting.key == "address-lists" {
                lists = names(&setting.value, folder);
            } else {
                rest.push(format!("{} {}", setting.key, setting.value).into());
            }
        }
        rule.lists.insert(SOURCE_LISTS.into(), lists);
    }
}

/// The names in a list such as `{ Common/a /P/b }`, as full paths.
fn names(text: &str, folder: &str) -> Vec<Box<str>> {
    tmsh::words(text)
        .into_iter()
        .filter(|word| !matches!(word.as_str(), "{" | "}" | "none"))
        .map(|word| {
            if word.starts_with('/') {
                word.into()
            } else {
                format!("{}/{word}", folder.trim_end_matches('/')).into()
            }
        })
        .collect()
}

/// What the compiler of the firewall does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Quiescent,
    PendingCompilation,
    PendingDeployment,
    /// It compiles or deploys.
    Working,
    /// The failure, in the word of the device.
    Failed(&'static str),
}

const STATES: [(&str, State); 8] = [
    ("quiescent", State::Quiescent),
    ("pending-compilation", State::PendingCompilation),
    ("being-compiled", State::Working),
    ("pending-deployment", State::PendingDeployment),
    ("being-deployed", State::Working),
    ("failed-compilation", State::Failed("failed-compilation")),
    ("failed-deployment", State::Failed("failed-deployment")),
    ("pccd-failed", State::Failed("pccd-failed")),
];

impl State {
    /// The state of its word in a reply.
    pub(crate) fn read(word: Option<&str>) -> Result<Self, Problem> {
        STATES
            .iter()
            .find(|(name, _)| Some(*name) == word)
            .map(|(_, state)| *state)
            .ok_or_else(|| unreadable("the state"))
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Failed(word) => word,
            _ => STATES
                .iter()
                .find(|(_, state)| *state == self)
                .map_or("unknown", |(name, _)| name),
        }
    }

    /// The phase that waits for a `run` in on-demand mode.
    fn phase(self) -> Option<Phase> {
        match self {
            Self::PendingCompilation => Some(Phase::Compile),
            Self::PendingDeployment => Some(Phase::Deploy),
            _ => None,
        }
    }
}

/// A phase of the apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Compile,
    Deploy,
}

impl Phase {
    /// The object that has the mode of the phase and starts it. The current
    /// state shows the mode under the same name.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Compile => "on-demand-compilation",
            Self::Deploy => "on-demand-rule-deploy",
        }
    }

    fn step(self, tmsh: bool) -> Step {
        if tmsh {
            return Step::Tmsh {
                command: format!("run security firewall {}", self.name()),
            };
        }
        Step::Rest {
            method: "POST".into(),
            path: format!("/mgmt/tm/security/firewall/{}", self.name()),
            body: json!({"command": "run"}),
        }
    }
}

/// The compiler of the firewall through one driver.
pub(crate) trait Compiler {
    fn source(&self) -> &'static str;
    fn state(&self, call: &Call) -> Result<State, Problem>;
    /// Whether the device has no firewall module, after `state` gave this
    /// problem. Then nothing has to be put into effect.
    fn is_missing(&self, call: &Call, problem: &Problem) -> bool;
    /// True when the phase waits for a `run`.
    fn on_demand(&self, call: &Call, phase: Phase) -> Result<bool, Problem>;
    fn start(&self, call: &Call, step: &Step) -> Result<(), Problem>;
}

pub(crate) fn unreadable(what: &str) -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.cycle.unknown",
        format!("the device did not show {what} of the firewall"),
    )
}

/// The mode in a reply: `enabled` waits for a `run`.
pub(crate) fn mode(word: Option<&str>) -> Result<bool, Problem> {
    match word {
        Some("enabled") => Ok(true),
        Some("disabled") => Ok(false),
        _ => Err(unreadable("the mode")),
    }
}

/// The word after a label of the current state, as tmsh prints it with
/// `field-fmt`.
pub(crate) fn labelled<'t>(text: &'t str, label: &str) -> Option<&'t str> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix(label)?.strip_prefix(' '))
        .map(str::trim)
}

fn covered(kind: &Kind) -> bool {
    cycle_of(kind).is_some_and(|cycle| cycle.apply == Apply::Run)
}

/// Gives each object that the compiler covers the state of the compiler, and
/// each name that is free for a new one. With a schedule comes the mode of the
/// compile, because BIG-IP does not permit both: see [`check_schedules`].
/// Without the firewall module, each object is its own owner.
pub(crate) fn activations(compiler: &dyn Compiler, call: &Call, batch: &mut Batch) {
    let present = batch.inputs.iter().filter_map(|native| {
        let name = native.input.name.as_deref()?;
        Some(ObjectRef::new(native.input.kind.clone(), name))
    });
    let keys: Vec<ObjectRef> = present
        .chain(batch.absent.iter().cloned())
        .filter(|key| covered(&key.kind))
        .collect();
    let Some(cycle) = keys.first().and_then(|key| cycle_of(&key.kind)) else {
        return;
    };
    let unapplied = match compiler.state(call) {
        Ok(State::Quiescent) => Unapplied::No,
        Ok(_) => Unapplied::Yes,
        Err(problem) if compiler.is_missing(call, &problem) => {
            for key in keys {
                let activation = Activation {
                    owner: key.clone(),
                    stored: None,
                    active: None,
                    unapplied: Unapplied::No,
                    applier: Applier::Device,
                    source: compiler.source().into(),
                };
                batch.activations.insert(key, activation);
            }
            return;
        }
        Err(_) => Unapplied::Unknown,
    };
    let modes = [Phase::Compile, Phase::Deploy].map(|phase| compiler.on_demand(call, phase));
    if let Ok(on_demand) = modes[0]
        && keys.iter().any(|key| key.kind.path() == SCHEDULE)
        && !batch
            .inputs
            .iter()
            .any(|n| n.input.kind.path() == COMPILATION)
    {
        let mut input = Input::new(COMPILATION, "");
        let word = if on_demand { "enabled" } else { "disabled" };
        input.words.insert("mode".into(), word.into());
        batch.inputs.push(crate::Native {
            input,
            revision: None,
        });
    }
    let applier = if modes.iter().all(|mode| matches!(mode, Ok(false))) {
        Applier::Device
    } else {
        Applier::Plan
    };
    for key in keys {
        let activation = Activation {
            owner: owner(&cycle.owner),
            stored: None,
            active: None,
            unapplied,
            applier,
            source: compiler.source().into(),
        };
        batch.activations.insert(key, activation);
    }
}

/// The kinds that a change of the mode of the compile reads in full.
pub(crate) fn reach(kind: &Kind) -> Option<Kind> {
    (kind.path() == COMPILATION).then(|| Kind::new(SCHEDULE))
}

/// Refuses a new schedule in on-demand mode, and on-demand mode while a
/// schedule exists. BIG-IP refuses both, with `01070734:3`.
pub(crate) fn check_schedules(plan: &mut Plan, baselines: &BTreeMap<ObjectRef, Observation>) {
    let mode = ObjectRef::new(COMPILATION, "");
    let enabled =
        |value: Option<&Value>| matches!(value, Some(Value::Text(t)) if **t == *"enabled");
    let turned = plan.operations.iter().rev().find_map(|op| {
        if op.target != mode || op.field.as_deref() != Some("mode") {
            return None;
        }
        Some(matches!(&op.change, Change::Set(value) if enabled(Some(value))))
    });
    let stored = baselines.get(&mode).and_then(|o| o.fields.get("mode"));
    if !turned.unwrap_or_else(|| enabled(stored.and_then(|state| state.value()))) {
        return;
    }
    let of_schedule = |change: fn(&Change) -> bool| {
        let operations = plan.operations.iter();
        operations
            .filter(move |op| op.target.kind.path() == SCHEDULE && change(&op.change))
            .map(|op| &op.target)
    };
    let created = of_schedule(|change| matches!(change, Change::Create(_)));
    let mut blockers: Vec<Problem> = created
        .map(|key| {
            let text = format!(
                "{key} cannot be created: the firewall compiles on demand, and BIG-IP permits no schedule in that mode; set {COMPILATION} to disabled first"
            );
            Problem::new(Class::Invalid, "bigip.firewall.schedule", text).target(key.to_string())
        })
        .collect();
    if turned == Some(true) {
        let deleted: Vec<_> = of_schedule(|change| matches!(change, Change::Delete)).collect();
        let kept = baselines.values().filter(|o| {
            o.key.kind.path() == SCHEDULE
                && o.presence == Presence::Present
                && !deleted.contains(&&o.key)
        });
        let names: Vec<_> = kept.filter_map(|o| o.key.name.as_deref()).collect();
        if !names.is_empty() {
            let text = format!(
                "the firewall cannot compile on demand while a schedule exists; delete {} first",
                names.join(", ")
            );
            let problem = Problem::new(Class::Invalid, "bigip.firewall.schedule", text);
            blockers.push(problem.target(mode.to_string()));
        }
    }
    plan.blockers.extend(blockers);
}

fn owner(kind: &Kind) -> ObjectRef {
    ObjectRef::new(kind.clone(), "/Common/current-state")
}

/// The unit that follows the stores: it waits for the device, and starts
/// each phase that waits for a `run`.
pub(crate) fn apply_unit(kind: &Kind, automatic: bool, tmsh: bool) -> Unit {
    let phases = [Phase::Compile, Phase::Deploy];
    Unit {
        key: owner(kind),
        route: ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        baseline_digest: String::new(),
        additional_baseline: None,
        steps: if automatic {
            vec![]
        } else {
            phases.map(|phase| phase.step(tmsh)).into()
        },
        footprint: vec!["the rules that the firewall enforces".into()],
        expect: vec![],
        needs: vec![Need {
            kind: kind.path(),
            operation: "apply".into(),
            route: ROUTE.into(),
        }],
        operations: vec![],
    }
}

/// Starts the phases and waits until the rules are in effect.
pub(crate) fn submit(
    compiler: &dyn Compiler,
    call: &Call,
    unit: &Unit,
    attempt: &str,
    recorder: &dyn Recorder,
) -> Outcome {
    let settle = Duration::from_secs(cycle_of(&unit.key.kind).map_or(0, |cycle| cycle.settle));
    let started = Instant::now();
    let mut last = None;
    let mut elsewhere = false;
    loop {
        let state = match compiler.state(call) {
            Ok(state) => state,
            Err(cause) => return in_doubt(last, cause),
        };
        match state {
            // The compiler needs a moment to see the commit.
            State::Quiescent if elsewhere => {
                return Outcome::Satisfied {
                    readback: evidence(compiler, unit, attempt),
                };
            }
            State::Quiescent if started.elapsed() >= settle || last.is_some() => {
                return committed(compiler, unit, attempt);
            }
            State::Failed(word) => return failed(word),
            _ => {}
        }
        if let Some(phase) = state.phase()
            && last != Some(receipt(unit, phase, true))
        {
            match compiler.on_demand(call, phase) {
                Ok(false) => {}
                Ok(true) => match start(compiler, call, unit, phase, attempt, recorder) {
                    Ok(Started::Here) => last = Some(receipt(unit, phase, true)),
                    Ok(Started::Elsewhere) => elsewhere = true,
                    Err(outcome) => return *outcome,
                },
                Err(cause) => return in_doubt(last, cause),
            }
        }
        if started.elapsed() >= LIMIT || call.check().is_err() {
            let text = format!("the firewall is still {} after the change", state.as_str());
            return in_doubt(
                last,
                Problem::new(Class::Unavailable, "bigip.commit.unknown", text),
            );
        }
        if let Err(cause) = call.sleep(Duration::from_millis(500)) {
            return in_doubt(last, cause);
        }
    }
}

enum Started {
    Here,
    /// Another writer started the phase first.
    Elsewhere,
}

/// Starts one phase, with a receipt before and after it.
fn start(
    compiler: &dyn Compiler,
    call: &Call,
    unit: &Unit,
    phase: Phase,
    attempt: &str,
    recorder: &dyn Recorder,
) -> Result<Started, Box<Outcome>> {
    let mut steps = unit.steps.iter();
    let Some(step) = steps.find(|s| **s == phase.step(s.is_tmsh())) else {
        return Err(Box::new(Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause: Problem::new(
                Class::Stale,
                "bigip.cycle.pending",
                "the firewall changed to on-demand mode after the preview, so the stored change waits for a run",
            ),
        }));
    };
    let doubt = |receipt, cause| Box::new(in_doubt(receipt, cause));
    let sent = receipt(unit, phase, false);
    recorder
        .receipt(attempt, &sent)
        .map_err(|cause| doubt(None, cause))?;
    match compiler.start(call, step) {
        Ok(()) => {}
        Err(cause) if cause.delivery == Delivery::MaybeDelivered => {
            return Err(doubt(Some(sent), cause));
        }
        Err(cause) if cause.delivery == Delivery::NotSent => {
            let none = Receipt::Apply {
                owner: unit.key.clone(),
                task: None,
                active_before: None,
                sent: false,
                at: None,
            };
            let kept = recorder.receipt(attempt, &none);
            return Err(doubt(Some(none), kept.err().unwrap_or(cause)));
        }
        // The device refuses a run when nothing waits for it: 0107199a for
        // the compile and 01071996 for the deploy.
        Err(problem) => {
            return match compiler.state(call) {
                Ok(state) if state.phase() != Some(phase) => Ok(Started::Elsewhere),
                _ => Err(Box::new(Outcome::Refused {
                    step: None,
                    problem,
                })),
            };
        }
    }
    let done = receipt(unit, phase, true);
    recorder
        .receipt(attempt, &done)
        .map_err(|cause| doubt(Some(sent), cause))?;
    Ok(Started::Here)
}

/// Reads what became of an attempt. It never starts a phase.
pub(crate) fn resolve(
    compiler: &dyn Compiler,
    call: &Call,
    unit: &Unit,
    attempt: &str,
    receipt: Option<&Receipt>,
) -> Outcome {
    let Some(Receipt::Apply {
        task: Some(task), ..
    }) = receipt
    else {
        return next_attempt("the attempt started no phase");
    };
    let answered = task.ends_with(ANSWERED);
    let state = match compiler.state(call) {
        Ok(state) => state,
        Err(cause) => return in_doubt(receipt.cloned(), cause),
    };
    match state {
        State::Quiescent if answered => committed(compiler, unit, attempt),
        // Another writer can start a phase too, so the state does not show
        // that this attempt did it.
        State::Quiescent => Outcome::Satisfied {
            readback: evidence(compiler, unit, attempt),
        },
        State::Failed(word) => failed(word),
        // The compile ended, so the deploy waits for its own run.
        State::PendingDeployment if task.starts_with(COMPILE) => {
            next_attempt("the deploy was not started")
        }
        _ if answered => next_attempt("the firewall is not ready"),
        _ => in_doubt(
            receipt.cloned(),
            Problem::new(
                Class::Unavailable,
                "bigip.commit.unknown",
                format!(
                    "the run was possibly delivered, and the firewall is {}",
                    state.as_str()
                ),
            )
            .delivered(Delivery::MaybeDelivered),
        ),
    }
}

const COMPILE: &str = "compile";
const ANSWERED: &str = " answered";

/// The receipt of a `run`. The device gives no task, so the receipt names the
/// phase, and whether the device answered.
fn receipt(unit: &Unit, phase: Phase, answered: bool) -> Receipt {
    let phase = match phase {
        Phase::Compile => COMPILE,
        Phase::Deploy => "deploy",
    };
    let answered = if answered { ANSWERED } else { "" };
    Receipt::Apply {
        owner: unit.key.clone(),
        task: Some(format!("{phase}{answered}")),
        active_before: None,
        sent: true,
        at: None,
    }
}

fn next_attempt(why: &str) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause: Problem::new(Class::Unavailable, "bigip.attempt.not-sent", why),
    }
}

fn in_doubt(receipt: Option<Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        receipt,
        next_check: next_check(),
        cause,
    }
}

fn failed(word: &str) -> Outcome {
    Outcome::Refused {
        step: None,
        problem: Problem::new(
            Class::Refused,
            "bigip.commit.failed",
            format!(
                "the firewall reports {word}: the change is stored, and the rules from before can still be in effect"
            ),
        ),
    }
}

fn committed(compiler: &dyn Compiler, unit: &Unit, attempt: &str) -> Outcome {
    Outcome::Committed {
        attempt: attempt.to_owned(),
        readback: evidence(compiler, unit, attempt),
    }
}

fn evidence(compiler: &dyn Compiler, unit: &Unit, attempt: &str) -> Evidence {
    let quiescent = State::Quiescent.as_str();
    Evidence {
        revision: None,
        digest: None,
        drift: vec![],
        clear: vec![],
        audit: Some(Audit {
            key: unit.key.clone(),
            attempt: attempt.to_owned(),
            verdict: Verdict::Committed,
            source: compiler.source().into(),
            revision: None,
            fence_generation: None,
            fields: vec![FieldAudit {
                path: format!("{}.state", unit.key),
                baseline: "-".into(),
                after: quiescent.into(),
                current: quiescent.into(),
                standing: Standing::After,
            }],
        }),
    }
}
