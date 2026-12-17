# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

oo::class create ::bigip::Profiler {
    superclass ::bigip::Layer

    method parse_timing {rule document} {
        my own ::bigip::RuleTiming [my call profile_timing_decode timing [dict create rule $rule document $document]]
    }

    method replay {capture} {
        return [my result $capture Replay [my call profile_replay replay $capture]]
    }

    method disassemble {record} {
        return [my result $record Disassembly [my call profile_disassemble record $record]]
    }
}
