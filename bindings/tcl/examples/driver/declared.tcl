# SPDX-License-Identifier: MIT

package require bigip::binding 2.0
if {$argc ni {1 2}} {error "usage: declared.tcl APPLICATION ?--apply?"}
lassign $argv application option
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
    $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]

proc shop {application description} {
    set member [::bigip::Value dict [dict create name [::bigip::Value text 192.0.2.10:80]]]
    set pool [::bigip::DeclaredResource new tm:ltm:pool [dict create \
        name [::bigip::Value text web] \
        description [::bigip::Value text $description] \
        members [::bigip::Value list [list $member]]]]
    return [::bigip::Declaration new $application [list $pool]]
}

set driver [::bigip::IControlRest new [dict create host $host port $port verify_tls $verify \
    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]]
set adaptor [::bigip::Adaptor new $driver]
set planner [::bigip::Application new]
try {
    set plan [$planner plan_declared [shop $application before] [shop $application after]]
    if {$option eq "--apply"} {
        set applied [$adaptor apply_declared $plan true]
        puts "[$applied application] [$applied action]"
    } else {
        set found [$adaptor declared_applications]
        set device [$found device]
        puts "[$device member] [$device version] [$device build]"
        puts [join [$found applications] \n]
        set observed [[$adaptor declared_application $application] application]
        if {$observed ne {}} {
            foreach resource [$observed resources] {
                puts "[$resource kind] [$resource path]"
            }
        }
        foreach change [$plan changes] {
            puts [concat [$change kind] [$change name] [$change properties]]
        }
        set check [$adaptor check_declared $plan]
        puts "ready [expr {[$check ready] ? "true" : "false"}]"
        foreach blocker [$check blockers] {
            puts [$blocker message]
        }
        set comparison [$check comparison]
        if {$comparison ne {}} {
            foreach row [$comparison unconfirmed] {
                puts "[$row kind] [$row name] [$row property]"
            }
        }
    }
} trap BIGIP {message options} {
    set code [dict get $options -errorcode]
    return -code error -errorcode $code "[lindex $code 1]: $message"
} finally {
    $planner destroy
    $adaptor destroy
    $driver destroy
}
