# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads the destination, the pool and the iRules of a virtual server in one load.

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc < 1 || $argc > 2 || ($argc == 2 && [lindex $argv 1] ne "--tmsh")} {
    error "usage: virtual_configuration.tcl QUALIFIED_VIRTUAL ?--tmsh?"
}
set driver [expr {$argc == 2 ? [connect::tmsh rest] : [connect::rest]}]
try {
    set virtual [connect::object $driver ltm/virtual [lindex $argv 0]]
    set destination [::bigip::Endpoint new [connect::value $virtual destination]]
    set domain [$destination route_domain]
    set rules [connect::optional $virtual rules]
    puts "[$destination address] [expr {$domain eq {} ? {-} : $domain}] [$destination port] [connect::revision $virtual]"
    set pool [connect::optional $virtual default-pool]
    puts "pool [expr {$pool eq {} ? {-} : $pool}]"
    foreach rule $rules {puts "rule $rule"}
} finally {
    $driver destroy
}
