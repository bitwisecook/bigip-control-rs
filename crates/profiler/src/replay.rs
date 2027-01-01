// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_profile_log::{Kind, Line, Record, decode};
use serde::Serialize;

use super::Counter;

#[derive(Clone, Copy, Debug)]
pub enum RecordOrder {
    OldestFirst,
    NewestFirst,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ReplayScope<'a> {
    pub virtual_path: &'a str,
    pub rule: &'a str,
    pub event: &'a str,
}

pub use bigip_profile_log::Frame;

#[derive(Clone, Debug, Serialize)]
pub struct Occurrence {
    pub frame: Frame,
    pub subject: String,
    pub parent: Option<usize>,
    pub first_line: usize,
    pub last_line: Option<usize>,
    pub first_raw_time: Counter,
    pub last_raw_time: Option<Counter>,
    pub flow: String,
    pub tmm: String,
}

#[derive(Debug, Serialize)]
pub struct OpcodeOccurrence {
    pub opcode: String,
    pub parent: usize,
    pub line: usize,
}

#[derive(Debug, Serialize)]
pub struct StackCount {
    pub stack: Vec<String>,
    pub count: Counter,
}

#[derive(Debug, Default, Serialize)]
pub struct Replay {
    pub frames: Vec<Occurrence>,
    #[serde(skip)]
    pub(crate) complete_events: Vec<usize>,
    pub instructions: Vec<OpcodeOccurrence>,
    pub command_stacks: Vec<StackCount>,
    pub opcode_stacks: Vec<StackCount>,
    pub malformed_lines: Vec<usize>,
    pub incomplete_events: usize,
    pub unattributed_records: usize,
    pub capture_notices: Vec<usize>,
}

type Counts = BTreeMap<Vec<String>, u64>;

#[derive(Default)]
struct Event {
    frames: Vec<Occurrence>,
    open: Vec<usize>,
    instructions: Vec<OpcodeOccurrence>,
    commands: Counts,
    opcodes: Counts,
    last_time: u64,
    invalid: bool,
    foreign_depth: usize,
}

/// Returns the frames, instructions and stack counts in one captured log.
///
/// The times in the log give an order, and not a duration. Stack counts contain
/// only complete and unambiguous events in the requested scope.
#[must_use]
pub fn replay(log: &str, scope: &ReplayScope<'_>, order: RecordOrder) -> Replay {
    let mut totals = Totals::default();
    let mut active = BTreeMap::new();
    let lines: Vec<_> = log.lines().enumerate().collect();
    let mut lines = lines.into_iter();
    while let Some((line, text)) = match order {
        RecordOrder::OldestFirst => lines.next(),
        RecordOrder::NewestFirst => lines.next_back(),
    } {
        if let Some(record) = parse_line(text, line + 1, &mut totals.output) {
            let number = line + 1;
            if record.virtual_path != scope.virtual_path {
                continue;
            }
            let key = (record.tmm, record.flow, record.tuple);
            match record.kind {
                Kind::Entry(Frame::Event) => {
                    if let Some(event) = active.remove(&key) {
                        totals.interrupt(event);
                    }
                    if record.subject == scope.event {
                        let mut event = Event {
                            last_time: record.raw_time,
                            ..Event::default()
                        };
                        event.open_frame(Frame::Event, &record, number);
                        active.insert(key, event);
                    }
                }
                Kind::Exit(Frame::Event) => {
                    if let Some(mut event) = active.remove(&key) {
                        event.process(
                            &record,
                            number,
                            scope.rule,
                            &mut totals.output.unattributed_records,
                        );
                        if record.subject == scope.event {
                            totals.close(event);
                        } else {
                            totals.interrupt(event);
                        }
                    } else if record.subject == scope.event {
                        totals.output.incomplete_events += 1;
                    }
                }
                _ => {
                    if let Some(event) = active.get_mut(&key) {
                        event.process(
                            &record,
                            number,
                            scope.rule,
                            &mut totals.output.unattributed_records,
                        );
                    }
                }
            }
        }
    }
    for event in active.into_values() {
        totals.interrupt(event);
    }
    totals.into_replay()
}

fn parse_line<'a>(line: &'a str, number: usize, output: &mut Replay) -> Option<Record<'a>> {
    match decode(line) {
        Line::Record(record) => Some(record),
        Line::Malformed => {
            output.malformed_lines.push(number);
            None
        }
        Line::CaptureNotice => {
            output.capture_notices.push(number);
            None
        }
        Line::Other => None,
    }
}

impl Event {
    fn open_frame(&mut self, frame: Frame, record: &Record<'_>, number: usize) {
        if self.open.len() >= 256 {
            self.invalid = true;
            return;
        }
        let index = self.frames.len();
        self.frames.push(Occurrence {
            frame,
            subject: record.subject.into(),
            parent: self.open.last().copied(),
            first_line: number,
            last_line: None,
            first_raw_time: Counter(record.raw_time),
            last_raw_time: None,
            flow: record.flow.into(),
            tmm: record.tmm.into(),
        });
        self.open.push(index);
    }

    fn process(
        &mut self,
        record: &Record<'_>,
        number: usize,
        rule: &str,
        unattributed: &mut usize,
    ) {
        self.invalid |= self.last_time > record.raw_time;
        self.last_time = record.raw_time;
        if self.invalid {
            return;
        }
        let has_rule = self.open.iter().any(|&index| {
            let frame = &self.frames[index];
            matches!(frame.frame, Frame::Rule | Frame::RuleVm) && frame.subject == rule
        });
        if matches!(record.kind, Kind::Entry(Frame::Rule | Frame::RuleVm))
            && (self.foreign_depth != 0 || record.subject != rule)
        {
            self.invalid |= has_rule;
            self.foreign_depth += 1;
            *unattributed += 1;
            return;
        }
        if self.foreign_depth != 0 && !matches!(record.kind, Kind::Exit(Frame::Event)) {
            if matches!(record.kind, Kind::Exit(Frame::Rule | Frame::RuleVm)) {
                self.foreign_depth -= 1;
            }
            *unattributed += 1;
            return;
        }
        let belongs = match record.kind {
            Kind::Entry(Frame::Rule | Frame::RuleVm) | Kind::Exit(Frame::Rule | Frame::RuleVm) => {
                record.subject == rule
            }
            Kind::Exit(Frame::Event) => true,
            _ => has_rule,
        };
        if !belongs {
            *unattributed += 1;
            return;
        }
        match record.kind {
            Kind::Entry(frame) => {
                self.open_frame(frame, record, number);
                if frame == Frame::CommandVm {
                    let path = self.stack();
                    *self.commands.entry(path).or_default() += 1;
                }
            }
            Kind::Exit(expected) => {
                if let Some(frame) = self.open.last().map(|&index| &mut self.frames[index])
                    && frame.frame == expected
                    && frame.subject == record.subject
                {
                    frame.last_line = Some(number);
                    frame.last_raw_time = Some(Counter(record.raw_time));
                    self.open.pop();
                } else {
                    self.invalid = true;
                }
            }
            Kind::Opcode => {
                if let Some(&parent) = self.open.last() {
                    self.instructions.push(OpcodeOccurrence {
                        opcode: record.subject.into(),
                        parent,
                        line: number,
                    });
                }
                let mut path = self.stack();
                path.push(record.subject.into());
                *self.opcodes.entry(path).or_default() += 1;
            }
            Kind::Variable => {}
        }
    }

    fn stack(&self) -> Vec<String> {
        self.open
            .iter()
            .map(|&index| &self.frames[index])
            .filter(|frame| matches!(frame.frame, Frame::Event | Frame::Rule | Frame::CommandVm))
            .map(|frame| frame.subject.clone())
            .collect()
    }
}

/// The result until now. The stack counts become rows only at the end, because
/// events share them.
#[derive(Default)]
struct Totals {
    output: Replay,
    commands: Counts,
    opcodes: Counts,
}

impl Totals {
    /// Adds an event that has its exit record.
    fn close(&mut self, event: Event) {
        if event.invalid || !event.open.is_empty() || event.foreign_depth != 0 {
            self.interrupt(event);
            return;
        }
        self.output.complete_events.push(self.output.frames.len());
        add_counts(&mut self.commands, event.commands);
        add_counts(&mut self.opcodes, event.opcodes);
        self.append(event.frames, event.instructions);
    }

    /// Adds an event that is not complete. Its frames are useful, but its counts
    /// would be too low.
    fn interrupt(&mut self, event: Event) {
        self.output.incomplete_events += 1;
        self.append(event.frames, event.instructions);
    }

    /// Changes each parent from a position in the event to one in the output.
    fn append(&mut self, frames: Vec<Occurrence>, instructions: Vec<OpcodeOccurrence>) {
        let base = self.output.frames.len();
        self.output
            .instructions
            .extend(instructions.into_iter().map(|mut instruction| {
                instruction.parent += base;
                instruction
            }));
        self.output
            .frames
            .extend(frames.into_iter().map(|mut frame| {
                frame.parent = frame.parent.map(|index| base + index);
                frame
            }));
    }

    fn into_replay(self) -> Replay {
        Replay {
            command_stacks: as_stacks(self.commands),
            opcode_stacks: as_stacks(self.opcodes),
            ..self.output
        }
    }
}

fn add_counts(total: &mut Counts, counts: Counts) {
    for (stack, count) in counts {
        *total.entry(stack).or_default() += count;
    }
}

fn as_stacks(counts: Counts) -> Vec<StackCount> {
    counts
        .into_iter()
        .map(|(stack, count)| StackCount {
            stack,
            count: Counter(count),
        })
        .collect()
}
