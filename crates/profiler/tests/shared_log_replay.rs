// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_profiler::{RecordOrder, ReplayScope, replay};

#[test]
fn native_log_replay_keeps_opcode_attribution() {
    let flow = "5373,0x70371423149056,192.0.2.1,50002,2,2001:db8::1,443,0";
    let log = [
        "1,RP_EVENT_ENTRY,/Common/app,HTTP_REQUEST",
        "2,RP_RULE_ENTRY,/Common/app,/Common/router",
        "3,RP_VAR_MOD,/Common/app,value,one",
        "4,RP_CMD_BYTECODE,/Common/app,push1",
        "5,RP_RULE_EXIT,/Common/app,/Common/router",
        "6,RP_EVENT_EXIT,/Common/app,HTTP_REQUEST",
    ]
    .map(|payload| format!("Jan 1 00:00:00 host info tmm[123]: {payload},{flow}"))
    .join("\n");
    let scope = ReplayScope {
        virtual_path: "/Common/app",
        rule: "/Common/router",
        event: "HTTP_REQUEST",
    };

    let result = replay(&log, &scope, RecordOrder::OldestFirst);
    assert_eq!(result.malformed_lines, [] as [usize; 0]);
    assert_eq!(result.incomplete_events, 0);
    assert_eq!(result.frames.len(), 2);
    assert_eq!(result.instructions.len(), 1);
    assert_eq!(result.instructions[0].line, 4);
    assert_eq!(result.instructions[0].parent, 1);
    assert_eq!(result.instructions[0].opcode, "push1");
}
