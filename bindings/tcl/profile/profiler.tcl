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

# Finds live connections across both legs. Each role maps to a dictionary with
# ip, port or both, and optional route_domain when ip is present.
oo::define ::bigip::RestDriver method lookup_connections {endpoints maxRows args} {
    if {![regexp {^[1-9][0-9]*$} $maxRows] || [dict size $endpoints] == 0} {
        ::bigip::_invalid "give at least one connection selector and a positive row budget"
    }
    set selectors [dict map {role filter} $endpoints {
        if {$role ni {client listener translated_source origin}} {
            ::bigip::_invalid "unknown connection endpoint role: $role"
        }
        foreach key [dict keys $filter] {
            if {$key ni {ip route_domain port}} {::bigip::_invalid "unknown connection selector field: $key"}
        }
        set hasIP [dict exists $filter ip]
        set hasPort [dict exists $filter port]
        if {!$hasIP && (!$hasPort || [dict exists $filter route_domain])} {
            ::bigip::_invalid "select an IP address or port and use a route domain only with an IP address"
        }
        if {$hasPort} {
            set port [dict get $filter port]
            if {![regexp {^[1-9][0-9]*$} $port] || $port > 65535} {
                ::bigip::_invalid "a connection selector port must be an integer from 1 to 65535"
            }
        }
        if {[dict exists $filter route_domain]} {
            set domain [dict get $filter route_domain]
            if {![regexp {^(0|[1-9][0-9]*)$} $domain] || $domain > 4294967295} {
                ::bigip::_invalid "route_domain must be an unsigned 32-bit integer"
            }
        }
        set type [expr {$hasIP ? ($hasPort ? "socket" : "address") : "port"}]
        dict set filter type $type
    }]
    set query [dict create endpoints $selectors max_rows $maxRows]
    return [my own ::bigip::ConnectionLookupSample [my Invoke connection_lookup connection_lookup $query $args]]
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
