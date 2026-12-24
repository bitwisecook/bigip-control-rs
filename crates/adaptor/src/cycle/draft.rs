// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One draft for all changes of an LTM policy in a plan. BIG-IP keeps one draft for
//! a policy, so an edit of its rules and the switch to the copy of a WAF policy go
//! into the same draft and the same publish.

use std::collections::BTreeSet;

use bigip_conf_tree::objects::quote;
use bigip_object::{ObjectRef, Value};
use bigip_planner::policy_text::{self, ACTIONS, RULE};
use bigip_planner::{Change, Operation};
use serde_json::{Value as Json, json};

use crate::port::{Expected, Step, Unit, fence_name, in_switch};

/// The WAF policies that go to a copy, and the rules whose actions the plan writes.
#[derive(Default)]
pub(super) struct Rules {
    copies: Vec<(String, String)>,
    written: BTreeSet<(ObjectRef, String)>,
}

impl Rules {
    pub(super) fn copied(&mut self, source: &ObjectRef, copy: &ObjectRef) {
        let name = |key: &ObjectRef| key.name.as_deref().unwrap_or_default().to_owned();
        self.copies.push((name(source), name(copy)));
    }

    /// Names the copy in each action that the unit writes for a WAF policy.
    pub(super) fn write(&mut self, unit: &mut Unit) {
        for op in &unit.operations {
            if writes_actions(op) {
                let rule = op.target.name.as_deref().unwrap_or_default();
                self.written.insert((unit.key.clone(), rule.to_owned()));
            }
        }
        for (source, copy) in &self.copies {
            let mut named = false;
            for op in &mut unit.operations {
                if op.target.kind.path() != RULE {
                    continue;
                }
                match &mut op.change {
                    Change::Set(value) if op.field.as_deref() == Some(ACTIONS) => {
                        named |= rename(value, source, copy);
                    }
                    Change::Create(fields) => {
                        if let Some(value) = fields.get_mut(ACTIONS) {
                            named |= rename(value, source, copy);
                        }
                    }
                    _ => {}
                }
            }
            if !named {
                continue;
            }
            for expect in &mut unit.expect {
                if let Expected::Value(value) = &mut expect.expected
                    && expect.target.kind.path() == RULE
                    && expect.field.as_deref() == Some(ACTIONS)
                {
                    rename(value, source, copy);
                }
            }
            for step in &mut unit.steps {
                match step {
                    Step::Rest { body, .. } => rename_json(body, source, copy),
                    Step::Tmsh { command } => rename_command(command, source, copy),
                    _ => {}
                }
            }
        }
    }

    /// Whether a step of the switch is for a rule whose actions the plan writes.
    fn is_written(&self, policy: &ObjectRef, step: &Step) -> bool {
        self.written.iter().any(|(key, rule)| {
            key == policy
                && match step {
                    Step::Rest { path, .. } => path.contains(&format!("/rules/{rule}/actions/")),
                    Step::Tmsh { command } => {
                        command.contains(&format!(" rules modify {{ {rule} {{ actions modify "))
                    }
                    _ => false,
                }
        })
    }
}

fn writes_actions(op: &Operation) -> bool {
    op.target.kind.path() == RULE && op.field.as_deref().is_none_or(|field| field == ACTIONS)
}

/// Names `copy` in each action that names the WAF policy `source`.
pub(crate) fn rename(value: &mut Value, source: &str, copy: &str) -> bool {
    let Value::Text(text) = value else {
        return false;
    };
    let Ok(mut terms) = policy_text::parse(ACTIONS, text) else {
        return false;
    };
    let mut named = false;
    for term in &mut terms {
        let is_waf = term.flags().iter().any(|flag| flag == "asm");
        if is_waf
            && term
                .settings()
                .get("policy")
                .is_some_and(|name| *name == [source])
        {
            term.set("policy", vec![copy.into()]);
            named = true;
        }
    }
    if named {
        *text = policy_text::text(&terms).into();
    }
    named
}

fn rename_json(body: &mut Json, source: &str, copy: &str) {
    match body {
        Json::Object(fields) => {
            if fields.get("asm") == Some(&json!(true))
                && fields.get("policy") == Some(&json!(source))
            {
                fields.insert("policy".into(), json!(copy));
            }
            fields
                .values_mut()
                .for_each(|one| rename_json(one, source, copy));
        }
        Json::Array(items) => items
            .iter_mut()
            .for_each(|one| rename_json(one, source, copy)),
        _ => {}
    }
}

fn rename_command(command: &mut String, source: &str, copy: &str) {
    let (from, to) = (
        format!(" policy {} ", quote(source)),
        format!(" policy {} ", quote(copy)),
    );
    *command = command.replace(&from, &to);
}

fn has_need(unit: &Unit, operation: &str) -> bool {
    unit.needs.iter().any(|need| need.operation == operation)
}

/// The LTM policy that the plan publishes a second time, with the place of the first
/// publish and of the second.
fn second(units: &[Unit]) -> Option<(usize, usize)> {
    units.iter().enumerate().find_map(|(at, unit)| {
        let mut later = units.iter().skip(at + 1);
        let next = later.position(|one| one.key == unit.key && has_need(one, "publish"));
        next.filter(|_| has_need(unit, "publish"))
            .map(|next| (at, at + 1 + next))
    })
}

/// Joins the publishes of each LTM policy into the first one, with one draft. What
/// goes before the switch, such as the copy of a WAF policy, goes before the draft.
pub(super) fn join(units: &mut Vec<Unit>, rules: &Rules) {
    while let Some((first, next)) = second(units) {
        let later = units.remove(next);
        let is_draft = |unit: &Unit| unit.key == later.key && has_need(unit, "create-draft");
        if let Some(at) = units[first..next].iter().rposition(is_draft) {
            units.remove(first + at);
        }
        let from = units.iter().position(is_draft).unwrap_or(first).min(first);
        let end = units.len().min(next);
        let mut before = Vec::new();
        let mut rest = Vec::new();
        for unit in units.drain(from..end) {
            if in_switch(&unit) || unit.key == later.key {
                rest.push(unit);
            } else {
                before.push(unit);
            }
        }
        before.append(&mut rest);
        units.splice(from..from, before);
        let publish = units
            .iter_mut()
            .find(|unit| unit.key == later.key && has_need(unit, "publish"));
        if let Some(publish) = publish {
            merge(publish, later, rules);
        }
    }
}

fn merge(first: &mut Unit, mut later: Unit, rules: &Rules) {
    let digest = format!("{} {}", first.fence, later.fence);
    first.fence = fence_name(&first.key, &digest);
    // Each unit has its publish last, and one stays.
    later
        .steps
        .retain(|step| !rules.is_written(&first.key, step));
    first.steps.pop();
    first.steps.append(&mut later.steps);
    first.operations.append(&mut later.operations);
    first.expect.append(&mut later.expect);
    first.footprint.append(&mut later.footprint);
    first.footprint.dedup();
    first.needs.append(&mut later.needs);
    first.needs.sort();
    first.needs.dedup();
}
