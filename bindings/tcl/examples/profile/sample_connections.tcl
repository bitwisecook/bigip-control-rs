# SPDX-License-Identifier: MIT

source [file join [file dirname [info script]] .. connect.tcl]
if {$argc != 1} {error "usage: sample_connections.tcl LISTENER_PORT"}
set driver [connect::rest]
try {
    set sample [$driver sample_connections [lindex $argv 0] -providers $connect::providers]
    set device [$sample device]
    set table [$sample table]
    puts [join [list [$device member] [$device version] [$device build]] " "]
    if {[$table warning] ne {}} {
        puts [$table warning]
    }
    foreach row [$table connections] {
        set client [$row client]
        set ip [$client address_object]
        set domain [$ip route_domain]
        puts [join [list [$client ip] [expr {$domain eq {} ? "-" : $domain}] \
            [[$row listener] ip] [[$table query] listener_port]] " "]
        set origin [$row origin]
        if {$origin ne {}} {
            puts [join [list [$origin ip] [expr {[$origin port] eq {} ? "false" : "true"}]] " "]
        }
        set clientLeg [$row client_leg]
        set originLeg [$row origin_leg]
        set counters [list [$clientLeg bytes_received] [$originLeg bytes_sent] [$originLeg packets_received]]
        puts [join [lmap value $counters {expr {$value eq {} ? "-" : $value}}] " "]
    }
} trap BIGIP {message options} {
    set code [dict get $options -errorcode]
    return -code error -errorcode $code "[lindex $code 2]: $message"
} finally {
    $driver destroy
}
