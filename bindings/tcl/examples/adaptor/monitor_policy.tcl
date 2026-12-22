# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Parses the monitor expression of a pool. It does not connect to a device.

package require bigip::binding 2.0
if {$argc > 1} {error "usage: monitor_policy.tcl ?EXPRESSION?"}
set expression [expr {$argc ? [lindex $argv 0] : "min 1 of { /Common/Checkout/tcp /Common/https }"}]

set policy [::bigip::MonitorPolicy parse $expression]
puts [list [$policy mode] [$policy minimum]]
foreach monitor [$policy monitors] {
    puts $monitor
}
$policy destroy
