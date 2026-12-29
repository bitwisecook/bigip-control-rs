# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the interval and the timeout of a TCP monitor, in seconds.
#
# The program reads a device with iControl REST. It changes nothing.
#
#   tclsh monitor_timing.tcl /Common/tcp

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc != 1} {error "usage: monitor_timing.tcl QUALIFIED_TCP_MONITOR"}
set driver [connect::rest]
try {
    # One read gives the two times and the revision, so they agree. A monitor without one of them is an error.
    set monitor [connect::object $driver ltm::MonitorTcp [lindex $argv 0]]
    foreach field {interval timeout} {
        if {[$monitor $field] eq {}} {error "the monitor has no $field"}
    }
    puts [list [$monitor interval] [$monitor timeout] [connect::revision $monitor]]
} finally {
    $driver destroy
}
