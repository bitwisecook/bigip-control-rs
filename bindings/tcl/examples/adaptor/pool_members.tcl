# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads the members of a pool in one load.

source [file join [file dirname [info script]] .. connect.tcl]

set withMonitor [expr {$argc == 2 && [lindex $argv 1] eq "--with-monitor"}]
if {$argc != 1 && !$withMonitor} {
    error "usage: pool_members.tcl QUALIFIED_POOL ?--with-monitor?"
}

proc or_dash {value} {return [expr {$value eq {} ? "-" : $value}]}

set driver [connect::rest]
try {
    set pool [connect::object $driver ltm/pool [lindex $argv 0]]
    if {![dict exists $pool fields members] || [dict get $pool fields members state] ne "known"} {
        error "the member list of [lindex $argv 0] is not known"
    }
    dict for {name member} [dict get $pool parts] {
        set endpoint [::bigip::Endpoint of_member $member]
        if {$endpoint eq {} || [$endpoint ip] eq {}} {
            puts "$name -"
        } else {
            puts "$name [$endpoint ip] [or_dash [$endpoint route_domain]] [or_dash [$endpoint port]]"
        }
    }
    if {$withMonitor} {
        set policy [::bigip::MonitorPolicy parse [connect::value $pool monitor]]
        set minimum [$policy minimum]
        puts "policy [$policy mode][expr {$minimum in {{} null} ? {} : ":$minimum"}]"
        puts "revision [connect::revision $pool]"
        foreach monitor [$policy monitors] {puts "monitor $monitor"}
    }
} finally {
    $driver destroy
}
