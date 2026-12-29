# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the destination, the pool and the iRules of a virtual server.
#
# The program reads a device with iControl REST, or with tmsh over iControl REST. It changes nothing.
#
#   tclsh virtual_configuration.tcl /Common/checkout --tmsh

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc < 1 || $argc > 2 || ($argc == 2 && [lindex $argv 1] ne "--tmsh")} {
    error "usage: virtual_configuration.tcl QUALIFIED_VIRTUAL ?--tmsh?"
}
set driver [expr {$argc == 2 ? [connect::tmsh rest] : [connect::rest]}]
try {
    set server [connect::object $driver ltm::Virtual [lindex $argv 0]]

    # The library parses the destination into its address, route domain and port. A link gives the
    # name of its object, also if the program did not read that object.
    set destination [$server destination]
    set pool [$server names default_pool]
    set rules [$server names rules]
    puts "[$destination address] [connect::or_dash [$destination route_domain]] [$destination port]\
        [connect::revision $server]"

    # Show the names of the pool and of each iRule, in the order that BIG-IP runs them.
    puts "pool [connect::or_dash $pool]"
    foreach rule $rules {puts "rule $rule"}
} finally {
    $driver destroy
}
