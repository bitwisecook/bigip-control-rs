// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shared wire decoder for BIG-IP TMM iRule profiler records.

use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Frame {
    Event,
    Rule,
    RuleVm,
    Command,
    CommandVm,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Entry(Frame),
    Exit(Frame),
    Opcode,
    Variable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record<'a> {
    pub kind: Kind,
    pub event: &'a str,
    /// The clock value supplied by TMM. Callers must establish its units.
    pub raw_time: u64,
    pub virtual_path: &'a str,
    pub subject: &'a str,
    pub tmm: &'a str,
    /// The identifier as written. The prefix alone does not establish its radix.
    pub flow: &'a str,
    pub tuple: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line<'a> {
    Record(Record<'a>),
    CaptureNotice,
    Malformed,
    Other,
}

/// Decode a profiler payload or a native TMM log line containing one.
#[must_use]
pub fn decode(line: &str) -> Line<'_> {
    let line = line.trim();
    let payload = line
        .split_once(" tmm[")
        .and_then(|(_, tail)| tail.split_once("]: "))
        .map_or(line, |(_, payload)| payload);
    if payload.contains(",RP_") {
        parse_record(payload).map_or(Line::Malformed, Line::Record)
    } else if payload.contains("record limit") || payload.contains("max records") {
        Line::CaptureNotice
    } else {
        Line::Other
    }
}

fn parse_record(payload: &str) -> Option<Record<'_>> {
    let mut fields = payload.splitn(4, ',');
    let raw_time = fields.next()?.parse().ok()?;
    let event = fields.next()?;
    let kind = match event {
        "RP_EVENT_ENTRY" => Kind::Entry(Frame::Event),
        "RP_EVENT_EXIT" => Kind::Exit(Frame::Event),
        "RP_RULE_ENTRY" => Kind::Entry(Frame::Rule),
        "RP_RULE_EXIT" => Kind::Exit(Frame::Rule),
        "RP_RULE_VM_ENTRY" => Kind::Entry(Frame::RuleVm),
        "RP_RULE_VM_EXIT" => Kind::Exit(Frame::RuleVm),
        "RP_CMD_VM_ENTRY" => Kind::Entry(Frame::CommandVm),
        "RP_CMD_VM_EXIT" => Kind::Exit(Frame::CommandVm),
        "RP_CMD_ENTRY" => Kind::Entry(Frame::Command),
        "RP_CMD_EXIT" => Kind::Exit(Frame::Command),
        "RP_CMD_BYTECODE" => Kind::Opcode,
        "RP_VAR_MOD" => Kind::Variable,
        _ => return None,
    };
    let virtual_path = fields.next()?;
    let tail = fields.next()?;
    // The subject may contain commas. Six final fields make up the endpoint tuple.
    let mut separators = tail.rmatch_indices(',');
    let (tuple_start, _) = separators.nth(5)?;
    let (prefix, tuple) = tail.split_at(tuple_start);
    let (prefix, flow) = prefix.rsplit_once(',')?;
    let (subject, tmm) = prefix.rsplit_once(',')?;
    let flow_id = flow.strip_prefix("0x")?;
    if !virtual_path.starts_with('/')
        || subject.is_empty()
        || tmm.parse::<u32>().is_err()
        || flow_id.is_empty()
        || !flow_id.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    Some(Record {
        kind,
        event,
        raw_time,
        virtual_path,
        subject,
        tmm,
        flow,
        tuple: tuple.strip_prefix(',')?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_profiler_log_keeps_tuple_and_comma_in_subject() {
        let line = "Jan 1 00:00:00 host info tmm[123]: 1798801841591160,RP_VAR_MOD,/Common/app,value,one,5373,0x70371423149056,192.0.2.1,50002,2,2001:db8::1,443,0";
        let Line::Record(record) = decode(line) else {
            panic!("expected profiler record");
        };
        assert_eq!(record.kind, Kind::Variable);
        assert_eq!(record.subject, "value,one");
        assert_eq!(record.flow, "0x70371423149056");
        assert_eq!(record.tuple, "192.0.2.1,50002,2,2001:db8::1,443,0");
        assert_eq!(record.raw_time, 1_798_801_841_591_160);
    }

    #[test]
    fn non_records_keep_replay_diagnostics() {
        assert_eq!(decode("normal LTM log message"), Line::Other);
        assert_eq!(decode("profiler reached record limit"), Line::CaptureNotice);
        assert_eq!(decode("123,RP_EVENT_ENTRY,/Common/app"), Line::Malformed);
    }
}
