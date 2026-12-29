# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the address and the port of each member of a pool.
#
# The program reads a device with iControl REST. It changes nothing.
#
#   tclsh pool_members.tcl /Common/web --with-monitor

source [file join [file dirname [info script]] .. connect.tcl]

set withMonitor [expr {$argc == 2 && [lindex $argv 1] eq "--with-monitor"}]
if {$argc != 1 && !$withMonitor} {
    error "usage: pool_members.tcl QUALIFIED_POOL ?--with-monitor?"
}

set driver [connect::rest]
try {
    # Read the pool. Its members come with it.
    set pool [connect::object $driver ltm::Pool [lindex $argv 0]]

    # Show each member. A member with a DNS name has no IP address, so it has a hyphen.
    dict for {name member} [$pool members] {
        set endpoint [$member endpoint]
        if {$endpoint eq {} || [$endpoint ip] eq {}} {
            puts "$name -"
        } else {
            puts "$name [$endpoint ip] [connect::or_dash [$endpoint route_domain]] [connect::or_dash [$endpoint port]]"
        }
    }

    # Show how the pool uses its monitors. With "at_least", a minimum number of them must succeed.
    if {$withMonitor} {
        set policy [$pool monitor]
        set minimum [$policy minimum]
        puts "policy [$policy mode][expr {$minimum in {{} null} ? {} : ":$minimum"}]"
        puts "revision [connect::revision $pool]"
        foreach monitor [$policy monitors] {puts "monitor $monitor"}
    }
} finally {
    $driver destroy
}
