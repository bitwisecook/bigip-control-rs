# SPDX-License-Identifier: MIT

package require bigip::binding 2.0
if {$argc != 1} {error "usage: tcl_sample_connections.tcl LISTENER_PORT"}
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
    $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]
set driver [::bigip::IControlRest new [dict create host $host port $port verify_tls $verify \
    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]]
set adaptor [::bigip::Adaptor new $driver]
try {
    set sample [$adaptor sample_connections [lindex $argv 0]]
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
    return -code error -errorcode $code "[lindex $code 1]: $message"
} finally {
    $adaptor destroy
    $driver destroy
}
