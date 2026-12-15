# SPDX-License-Identifier: MIT

package require bigip::binding 2.0
set withMonitor [expr {$argc == 2 && [lindex $argv 1] eq "--with-monitor"}]
if {$argc != 1 && !$withMonitor} {
    error "usage: tcl_pool_members.tcl QUALIFIED_POOL ?--with-monitor?"
}
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
    $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]
set driver [::bigip::IControlRest new [dict create host $host port $port verify_tls $verify \
    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]]
set appliance [::bigip::Adaptor new $driver]
try {
    set pool [$appliance pool [lindex $argv 0]]
    if {$withMonitor} {
        set configuration [$pool read_configuration]
        set members [$configuration members]
    } else {
        set members [$pool members]
    }
    foreach member $members {
        set endpoint [$member endpoint]
        if {$endpoint eq {}} {
            puts "[$member name] -"
            continue
        }
        set scope [$endpoint route_domain]
        set port [$endpoint port]
        puts [join [list [$member name] [$endpoint ip] \
            [expr {$scope eq {} ? "-" : $scope}] [expr {$port eq {} ? "-" : $port}]] " "]
    }
    if {$withMonitor} {
        set policy [$configuration monitor_policy]
        set mode [$policy mode]
        set minimum [$policy minimum]
        puts [expr {$minimum eq {} ? "policy $mode" : "policy ${mode}:$minimum"}]
        puts "revision [$configuration revision]"
        foreach monitor [$policy monitors] {puts "monitor $monitor"}
    }
} finally {
    $appliance destroy
    $driver destroy
}
