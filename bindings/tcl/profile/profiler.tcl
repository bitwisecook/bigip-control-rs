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

# Reads the timing counters of an iRule. If the device changes during the read, the sample fails.
oo::define ::bigip::RestDriver method sample_timing {rule args} {
    return [my own ::bigip::TimingSample [my Invoke profile_timing_sample timing_sample [dict create rule $rule] $args]]
}

# Reads the two legs of the connections to a listener port. The account must have permission to read
# the connection table. If the device changes during the read, the sample fails.
oo::define ::bigip::RestDriver method sample_connections {listenerPort args} {
    return [my own ::bigip::ConnectionSample \
        [my Invoke connection_sample connection_sample [dict create listener_port $listenerPort] $args]]
}

# Reads a bounded absolute interval and verifies the appliance before and after the read.
oo::define ::bigip::RestDriver method rrd_history {dataset start end resolution args} {
    set input [dict create dataset $dataset start $start end $end resolution $resolution]
    return [my own ::bigip::RrdSample [my Invoke rrd_history rrd_history $input $args]]
}

# Unknown values use an empty element, as in other optional Tcl fields.
oo::define ::bigip::RrdRow method values {} {
    return [lmap value [my read values -] {expr {$value eq "null" ? {} : $value}}]
}
