# SPDX-License-Identifier: MIT

if {[llength $argv] ni {2 3}} {
    error {usage: tclsh tcl_monitor_policy.tcl PACKAGE_DIRECTORY CONFIG.scf ?EXPRESSION?}
}
lassign $argv package config expression
lappend auto_path [file normalize $package]
package require bigip::binding 2.0
if {[llength $argv] == 2} {
    set expression {min 1 of { /Common/Checkout/tcp /Common/https }}
}
set driver [::bigip::SCF new $config]
try {
    set adaptor [::bigip::Adaptor new $driver]
    try {
        set policy [$adaptor parse_monitor_policy $expression]
        puts [list [$policy mode] [$policy minimum]]
        foreach monitor [$policy monitors] {
            puts $monitor
        }
    } finally {
        $adaptor destroy
    }
} finally {
    $driver destroy
}
