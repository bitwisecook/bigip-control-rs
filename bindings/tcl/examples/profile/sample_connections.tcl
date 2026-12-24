# SPDX-License-Identifier: MIT

# Show the connections of a virtual server, with the counters of each side.
#
# The program reads the connection table with iControl REST. It changes nothing.
#
#   tclsh sample_connections.tcl 443

source [file join [file dirname [info script]] .. connect.tcl]
if {$argc != 1} {error "usage: sample_connections.tcl LISTENER_PORT"}
set driver [connect::rest]
try {
    # Read the connections to one port. The sample also tells which device replied.
    set sample [$driver sample_connections [lindex $argv 0] -providers $connect::providers]
    set device [$sample device]
    set table [$sample table]
    puts [join [list [$device member] [$device version] [$device build]] " "]
    # A warning tells that the table can be incomplete, for example because it is too long.
    if {[$table warning] ne {}} {
        puts [$table warning]
    }
    # Show the client, the route domain and the listener of each connection.
    foreach row [$table connections] {
        set client [$row client]
        set ip [$client address_object]
        set domain [$ip route_domain]
        puts [join [list [$client ip] [expr {$domain eq {} ? "-" : $domain}] \
            [[$row listener] ip] [[$table query] listener_port]] " "]
        # Show the server that BIG-IP selected. A connection that waits for a server has none.
        set origin [$row origin]
        if {$origin ne {}} {
            puts [join [list [$origin ip] [expr {[$origin port] eq {} ? "false" : "true"}]] " "]
        }
        # Show the counters. A counter that the device did not give has a hyphen.
        set clientLeg [$row client_leg]
        set originLeg [$row origin_leg]
        set counters [list [$clientLeg bytes_received] [$originLeg bytes_sent] [$originLeg packets_received]]
        puts [join [lmap value $counters {expr {$value eq {} ? "-" : $value}}] " "]
    }
} trap BIGIP {message options} {
    # Put the code of the error before its message, so that the user can find it in the manual.
    set code [dict get $options -errorcode]
    return -code error -errorcode $code "[lindex $code 2]: $message"
} finally {
    $driver destroy
}
