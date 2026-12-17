// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Matches the instructions in a trace to the bytecode of the deployed handler.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::{
    Counter, Frame, Replay,
    bytecode::{BytecodeError, Code, Control, Disassembly, Handler, Instruction},
};

const MAX_RECORDS: usize = 4_096;
const MAX_STATES: usize = 128;

const UNKNOWN_PARENT: BytecodeError =
    BytecodeError::Invalid("the replay has a record without its frame");

#[derive(Debug, Serialize)]
pub struct Attribution {
    #[serde(flatten)]
    pub disassembly: Disassembly,
    pub replay_unsupported: Vec<&'static str>,
    pub exact: usize,
    pub ambiguous: usize,
    pub unmatched: usize,
    pub incomplete: usize,
    pub lines: Vec<SourceCount>,
    pub branches: Vec<BranchCount>,
}

#[derive(Debug, Serialize)]
pub struct SourceCount {
    pub line: usize,
    pub instructions: Counter,
}

#[derive(Debug, Serialize)]
pub struct BranchCount {
    pub pc: usize,
    pub line: Option<usize>,
    pub target_pc: usize,
    pub fallthrough_pc: usize,
    pub taken: Counter,
    pub fallthrough: Counter,
}

/// The results for all the events of one replay.
#[derive(Default)]
struct Matches {
    exact: usize,
    ambiguous: usize,
    unmatched: usize,
    incomplete: usize,
    executions: BTreeMap<usize, u64>,
    lines: BTreeMap<usize, u64>,
    branches: BTreeMap<usize, Choices>,
}

#[derive(Default)]
struct Choices {
    taken: u64,
    fallthrough: u64,
}

/// Counts the executions of each line and the choices at each branch. Line
/// numbers are relative to the handler.
///
/// The trace and the bytecode must come from the same deployed handler, on
/// BIG-IP 21.1.0.1.
///
/// # Errors
/// Returns an error if the record is malformed or contains an unknown
/// instruction.
pub fn attribute(replay: &Replay, bytecode: &str) -> Result<Attribution, BytecodeError> {
    let handler = Handler::decode(serde_json::from_str(bytecode)?)?;
    let replay_unsupported: Vec<_> = handler
        .code
        .values()
        .filter(|inst| matches!(inst.control, Control::Unsupported))
        .map(|inst| inst.mnemonic)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut matches = Matches {
        incomplete: replay.incomplete_events,
        ..Matches::default()
    };
    if replay_unsupported.is_empty() {
        matches.count(replay, &handler.code)?;
    }
    let lines = matches
        .lines
        .into_iter()
        .map(|(line, count)| SourceCount {
            line,
            instructions: Counter(count),
        })
        .collect();
    let branches = matches
        .branches
        .into_iter()
        .filter_map(|(pc, choices)| {
            let instruction = &handler.code[&pc];
            let Control::Branch(target_pc) = instruction.control else {
                return None;
            };
            Some(BranchCount {
                pc,
                line: instruction.source.map(|source| source.start_line),
                target_pc,
                fallthrough_pc: instruction.next,
                taken: Counter(choices.taken),
                fallthrough: Counter(choices.fallthrough),
            })
        })
        .collect();
    Ok(Attribution {
        // Without an exact match, a count of zero would look like a result.
        disassembly: handler.disassembly((matches.exact > 0).then_some(&matches.executions)),
        replay_unsupported,
        exact: matches.exact,
        ambiguous: matches.ambiguous,
        unmatched: matches.unmatched,
        incomplete: matches.incomplete,
        lines,
        branches,
    })
}

impl Matches {
    fn count(&mut self, replay: &Replay, code: &Code) -> Result<(), BytecodeError> {
        let mut records = Records::group(replay)?;
        let gaps: BTreeSet<_> = replay
            .malformed_lines
            .iter()
            .chain(&replay.capture_notices)
            .copied()
            .collect();
        for id in &replay.complete_events {
            let frame = replay.frames.get(*id).ok_or(UNKNOWN_PARENT)?;
            let end = frame
                .last_line
                .ok_or(BytecodeError::Invalid("a complete event has no last line"))?;
            let from = frame.first_line.min(end);
            let to = frame.first_line.max(end);
            if gaps.range(from..=to).next().is_some() {
                self.incomplete += 1;
                continue;
            }
            if records.outside_vm.contains(id) || records.vm_counts.get(id) != Some(&1) {
                self.unmatched += 1;
                continue;
            }
            match follow(code, &records.in_vm.remove(id).unwrap_or_default()) {
                Outcome::Exact(path) => self.add(code, path),
                Outcome::Ambiguous => self.ambiguous += 1,
                Outcome::Unmatched => self.unmatched += 1,
            }
        }
        Ok(())
    }

    fn add(&mut self, code: &Code, path: Vec<Step>) {
        self.exact += 1;
        for step in path {
            *self.executions.entry(step.pc).or_default() += 1;
            if let Some(source) = code[&step.pc].source {
                *self.lines.entry(source.start_line).or_default() += 1;
            }
            if let Some(taken) = step.taken {
                let choices = self.branches.entry(step.pc).or_default();
                *if taken {
                    &mut choices.taken
                } else {
                    &mut choices.fallthrough
                } += 1;
            }
        }
    }
}

/// The instruction records of each event, by the position of its frame.
#[derive(Default)]
struct Records<'a> {
    in_vm: BTreeMap<usize, Vec<&'a str>>,
    outside_vm: BTreeSet<usize>,
    vm_counts: BTreeMap<usize, usize>,
}

impl<'a> Records<'a> {
    fn group(replay: &'a Replay) -> Result<Self, BytecodeError> {
        let mut records = Self::default();
        let mut ancestry = Vec::with_capacity(replay.frames.len());
        for (id, frame) in replay.frames.iter().enumerate() {
            let (root, in_vm) = match frame.parent {
                Some(parent) => *ancestry.get(parent).ok_or(UNKNOWN_PARENT)?,
                None => (id, false),
            };
            let rule_vm = frame.frame == Frame::RuleVm;
            if rule_vm {
                *records.vm_counts.entry(root).or_default() += 1;
            }
            ancestry.push((root, in_vm || rule_vm));
        }
        for instruction in &replay.instructions {
            let &(root, in_vm) = ancestry.get(instruction.parent).ok_or(UNKNOWN_PARENT)?;
            if in_vm {
                let group = records.in_vm.entry(root).or_default();
                group.push(&instruction.opcode);
            } else {
                records.outside_vm.insert(root);
            }
        }
        Ok(records)
    }
}

#[derive(Clone, Eq, PartialEq)]
struct Step {
    pc: usize,
    taken: Option<bool>,
}

#[derive(Clone)]
struct Path {
    pc: Option<usize>,
    steps: Vec<Step>,
}

enum Outcome {
    Exact(Vec<Step>),
    Ambiguous,
    Unmatched,
}

fn follow(code: &Code, records: &[&str]) -> Outcome {
    if records.len() > MAX_RECORDS {
        return Outcome::Ambiguous;
    }
    let mut paths = vec![Path {
        pc: Some(0),
        steps: Vec::new(),
    }];
    for mnemonic in records {
        let mut next = Vec::new();
        for mut path in paths {
            let Some(pc) = path.pc else {
                continue;
            };
            let Some(inst) = code.get(&pc).filter(|inst| inst.mnemonic == *mnemonic) else {
                continue;
            };
            path.steps.push(Step { pc, taken: None });
            match inst.control {
                Control::Done => {
                    path.pc = None;
                    next.push(path);
                }
                Control::Jump(to) => {
                    path.pc = Some(to);
                    next.push(path);
                }
                Control::Branch(to) => branch(&mut next, path, to, inst.next),
                Control::Next => forward(&mut next, code, path, inst),
                Control::Unsupported => {}
            }
            if next.len() > MAX_STATES {
                return Outcome::Ambiguous;
            }
        }
        if next.is_empty() {
            return Outcome::Unmatched;
        }
        paths = next;
    }
    let mut done = paths.into_iter().filter(|path| path.pc.is_none());
    let Some(first) = done.next() else {
        return Outcome::Unmatched;
    };
    if done.any(|path| path.steps != first.steps) {
        Outcome::Ambiguous
    } else {
        Outcome::Exact(first.steps)
    }
}

fn branch(output: &mut Vec<Path>, mut path: Path, target: usize, fallthrough: usize) {
    path.steps.last_mut().unwrap().taken = Some(false);
    path.pc = Some(fallthrough);
    output.push(path.clone());
    path.steps.last_mut().unwrap().taken = Some(true);
    path.pc = Some(target);
    output.push(path);
}

fn forward(output: &mut Vec<Path>, code: &Code, mut path: Path, inst: &Instruction) {
    path.pc = Some(inst.next);
    if let Some(successor) = code.get(&inst.next) {
        if let Control::Branch(target) = successor.control
            && matches!(
                inst.mnemonic,
                "eq" | "neq" | "lt" | "gt" | "le" | "ge" | "streq" | "strneq"
            )
        {
            path.steps.push(Step {
                pc: inst.next,
                taken: None,
            });
            branch(output, path, target, successor.next);
            return;
        }
        if successor.mnemonic == "pop"
            && (inst.mnemonic.starts_with("store") || inst.mnemonic.starts_with("incr"))
        {
            path.steps.push(Step {
                pc: inst.next,
                taken: None,
            });
            path.pc = Some(successor.next);
        }
    }
    output.push(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_opcode_streams_with_distinct_paths_are_ambiguous() {
        let code = [
            (0, "jumpFalse1", 2, Control::Branch(5)),
            (2, "push1", 4, Control::Next),
            (4, "done", 5, Control::Done),
            (5, "push1", 7, Control::Next),
            (7, "done", 8, Control::Done),
        ]
        .into_iter()
        .map(|(pc, mnemonic, next, control)| {
            (
                pc,
                Instruction {
                    opcode: 0,
                    mnemonic,
                    operand_hex: String::new(),
                    operands: Vec::new(),
                    literal_index: None,
                    next,
                    control,
                    source: None,
                },
            )
        })
        .collect();
        assert!(matches!(
            follow(&code, &["jumpFalse1", "push1", "done"]),
            Outcome::Ambiguous
        ));
        assert!(matches!(
            follow(&code, &["jumpFalse1", "push4", "done"]),
            Outcome::Unmatched
        ));
    }
}
