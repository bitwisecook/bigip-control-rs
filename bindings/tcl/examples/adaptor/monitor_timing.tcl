# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads the interval and the timeout of a TCP monitor.

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc != 1} {error "usage: monitor_timing.tcl QUALIFIED_TCP_MONITOR"}
set driver [connect::rest]
try {
    set monitor [connect::object $driver ltm/monitor/tcp [lindex $argv 0]]
    puts [list [connect::value $monitor interval] [connect::value $monitor timeout] [connect::revision $monitor]]
} finally {
    $driver destroy
}
