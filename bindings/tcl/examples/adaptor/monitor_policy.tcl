# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Parse the monitor expression of a pool.
#
# The expression tells how many of the monitors must succeed. The program does not connect to a
# device.
#
#   tclsh monitor_policy.tcl "min 1 of { /Common/http /Common/https }"

package require bigip::binding 2.0
if {$argc > 1} {error "usage: monitor_policy.tcl ?EXPRESSION?"}
set expression [expr {$argc ? [lindex $argv 0] : "min 1 of { /Common/Checkout/tcp /Common/https }"}]

# Parse the text, and show the mode and the minimum number of monitors.
set policy [::bigip::MonitorPolicy parse $expression]
puts [list [$policy mode] [$policy minimum]]
# Show the name of each monitor.
foreach monitor [$policy monitors] {
    puts $monitor
}

# Free the parsed value.
$policy destroy
