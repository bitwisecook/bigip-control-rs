// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_profiler::{
    Counter, RecordOrder, ReplayScope, TimingDecodeError, parse_rule_timing, replay,
};
use serde_json::Value;

const API_CAPTURE: &str = include_str!("../../../fixtures/rest-stats.jsonl");
const REPLAY_CAPTURE: &str = include_str!("../../../fixtures/profiler/rule-trace.txt");
const RULE: &str = "/Common/checkout_rule";

fn evidence(kind: &str, index: usize) -> Value {
    API_CAPTURE
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            line.starts_with('{')
                .then(|| serde_json::from_str::<Value>(line).ok())
                .flatten()
        })
        .filter(|row| row.get("kind").and_then(Value::as_str) == Some(kind))
        .nth(index)
        .unwrap()
}

#[test]
fn saved_timing_rejects_malformed_and_ambiguous_documents() {
    let before = evidence("tm:ltm:rule:rulestats", 0);
    assert!(parse_rule_timing(RULE, &before.to_string()).is_ok());
    assert!(matches!(
        parse_rule_timing(RULE, "{"),
        Err(TimingDecodeError::Json(_))
    ));
    let mut duplicated = before;
    let entries = duplicated["entries"].as_object_mut().unwrap();
    let repeated = entries.values().next().unwrap().clone();
    entries.insert("duplicate".into(), repeated);
    assert!(matches!(
        parse_rule_timing(RULE, &duplicated.to_string()),
        Err(TimingDecodeError::Shape(_))
    ));
}

#[test]
fn replay_counts_completed_scoped_frames_in_either_delivery_order() {
    let scope = ReplayScope {
        virtual_path: "/Common/trace_vs",
        rule: "/Common/trace_rule",
        event: "HTTP_REQUEST",
    };
    let result = replay(REPLAY_CAPTURE, &scope, RecordOrder::OldestFirst);
    assert_eq!(result.incomplete_events, 0);
    assert_eq!(result.command_stacks.len(), 1);
    assert_eq!(result.command_stacks[0].stack.last().unwrap(), "HTTP::path");
    assert_eq!(result.command_stacks[0].count, Counter(1));
    assert!(
        result
            .opcode_stacks
            .iter()
            .any(|row| row.stack.last().unwrap() == "push1" && row.count == Counter(3))
    );
    let instructions: Vec<_> = result
        .instructions
        .iter()
        .map(|step| (step.line, step.opcode.as_str()))
        .collect();
    assert_eq!(
        instructions,
        [
            (4, "push1"),
            (5, "push1"),
            (6, "invokeStk1"),
            (11, "push1"),
            (12, "starts_with"),
            (13, "storeScalarStk"),
            (15, "done"),
        ],
    );
    let two_events = format!("{}\n{REPLAY_CAPTURE}", REPLAY_CAPTURE.trim_end());
    let twice = replay(&two_events, &scope, RecordOrder::OldestFirst);
    assert_eq!(twice.instructions.len(), 14);
    let next = &twice.instructions[7];
    assert_eq!(next.line, REPLAY_CAPTURE.lines().count() + 4);
    assert_eq!(
        next.parent,
        result.frames.len() + result.instructions[0].parent
    );
    assert_eq!(twice.frames[next.parent].first_line, next.line - 1);
    let newest = REPLAY_CAPTURE.lines().rev().collect::<Vec<_>>().join("\n");
    let reverse = replay(&newest, &scope, RecordOrder::NewestFirst);
    assert_eq!(reverse.command_stacks[0].count, Counter(1));
    assert_eq!(reverse.instructions[0].opcode, "push1");
    assert_eq!(
        reverse.instructions[0].line,
        REPLAY_CAPTURE.lines().count() - 3
    );
    let incomplete = REPLAY_CAPTURE
        .lines()
        .take(7)
        .collect::<Vec<_>>()
        .join("\n");
    let result = replay(&incomplete, &scope, RecordOrder::OldestFirst);
    assert_eq!(result.incomplete_events, 1);
    assert_eq!(result.command_stacks.len(), 0);
    assert_eq!(result.opcode_stacks.len(), 0);
    assert_eq!(result.instructions.len(), 3);
}

#[test]
fn matched_bytecode_recovers_both_branch_arms_and_the_fused_loop_jump() {
    use bigip_profiler::attribute;

    let scope = ReplayScope {
        virtual_path: "/Common/checkout_vs",
        rule: "/Common/checkout_branch",
        event: "HTTP_REQUEST",
    };
    let capture = include_str!("../../../fixtures/profiler/branch-trace.txt");
    let bytecode = include_str!("../../../fixtures/profiler/branch-rule.jsonl");
    let trace = replay(capture, &scope, RecordOrder::OldestFirst);
    assert_eq!(trace.incomplete_events, 0);
    let attribution = serde_json::to_value(attribute(&trace, bytecode).unwrap()).unwrap();
    assert_eq!(attribution["exact"], 2);
    assert_eq!(attribution["ambiguous"], 0);
    let branches = attribution["branches"].as_array().unwrap();
    assert_eq!(branches[0]["pc"], 22);
    assert_eq!(branches[0]["taken"], "1");
    assert_eq!(branches[0]["fallthrough"], "1");
    assert_eq!(branches[1]["pc"], 67);
    assert_eq!(branches[1]["taken"], "6");
    assert_eq!(branches[1]["fallthrough"], "2");
    assert_eq!(attribution["lines"][0]["line"], 1);
    let instructions = attribution["instructions"].as_array().unwrap();
    assert_eq!(
        instructions.iter().find(|row| row["pc"] == 22).unwrap()["executions"],
        "2"
    );
    assert_eq!(
        instructions.iter().find(|row| row["pc"] == 67).unwrap()["executions"],
        "8"
    );
    let truncated: String = capture.lines().take(12).collect::<Vec<_>>().join("\n");
    let trace = replay(&truncated, &scope, RecordOrder::OldestFirst);
    let attribution = serde_json::to_value(attribute(&trace, bytecode).unwrap()).unwrap();
    assert_eq!(attribution["exact"], 0);
    assert_eq!(attribution["incomplete"], 1);
}

#[test]
fn disassembly_links_identical_opcodes_to_distinct_command_ranges() {
    use bigip_profiler::disassemble;

    let bytecode = include_str!("../../../fixtures/profiler/branch-rule.jsonl");
    let data = serde_json::to_value(disassemble(bytecode).unwrap()).unwrap();
    let listing = data["instructions"].as_array().unwrap();
    let instruction = |pc| listing.iter().find(|row| row["pc"] == pc).unwrap();
    let handler = data["handler_source"].as_str().unwrap();
    let left = instruction(24);
    let right = instruction(33);
    assert_eq!(left["mnemonic"], "push1");
    assert_eq!(left["operands"], right["operands"]);
    assert_eq!(left["literal_index"], 5);
    assert_eq!(left["source"]["start_byte"], 97);
    assert_eq!(right["source"]["start_byte"], 143);
    assert_eq!(&handler[97..121], &handler[143..167]);
    assert_eq!(left["source"]["end_byte"], 121);
    assert_eq!(right["source"]["end_byte"], 167);
    assert_eq!(instruction(22)["target_pc"], 33);
    assert_eq!(instruction(22)["fallthrough_pc"], 24);
    assert_eq!(instruction(22)["source"]["end_line"], 7);
    assert_eq!(instruction(67)["operands"][0]["value"], -18);
    assert_eq!(instruction(67)["target_pc"], 49);
    let control = &data["control_flow"];
    let blocks = control["blocks"].as_array().unwrap();
    assert_eq!(blocks[0], serde_json::json!({"start_pc":0, "end_pc":22}));
    let edges = control["edges"].as_array().unwrap();
    assert_eq!(edges[0]["from_pc"], 0);
    assert_eq!(edges[0]["to_pc"], 33);
    assert_eq!(edges[0]["kind"], "taken");
    assert_eq!(edges[1]["to_pc"], 24);
    assert_eq!(edges[1]["kind"], "fallthrough");
    assert_ne!(edges[0]["lane"], edges[1]["lane"]);
    assert!(
        edges
            .iter()
            .any(|edge| edge["from_pc"] == 61 && edge["to_pc"] == 49)
    );
    assert!(instruction(71)["source"].is_null());
    assert!(instruction(24)["executions"].is_null());
}

#[test]
fn unsupported_replay_opcode_keeps_its_disassembly_and_utf8_source_range() {
    use bigip_profiler::{attribute, disassemble};

    let bytecode = serde_json::json!({
        "code_hex": "0800",
        "source_hex": hex::encode("é😀"),
        "command_count": 1,
        "command_map_hex": "00010006",
        "command_map_offsets": [0, 1, 2, 3],
    })
    .to_string();
    let listing = serde_json::to_value(disassemble(&bytecode).unwrap()).unwrap();
    assert_eq!(listing["instructions"][0]["mnemonic"], "evalStk");
    assert_eq!(listing["instructions"][0]["source"]["end_byte"], 6);
    assert_eq!(listing["instructions"][1]["mnemonic"], "done");
    let scope = ReplayScope {
        virtual_path: "/Common/vs",
        rule: "/Common/r",
        event: "HTTP_REQUEST",
    };
    let trace = replay("", &scope, RecordOrder::OldestFirst);
    let result = serde_json::to_value(attribute(&trace, &bytecode).unwrap()).unwrap();
    assert_eq!(result["replay_unsupported"], serde_json::json!(["evalStk"]));
    assert_eq!(result["instructions"], listing["instructions"]);
}
