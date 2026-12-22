# SPDX-License-Identifier: MIT

source [file join [file dirname [info script]] .. connect.tcl]
if {$argc != 1} {error "usage: declared.tcl APPLICATION"}
lassign $argv application

proc shop {application description} {
    set member [::bigip::Value dict [dict create name [::bigip::Value text 192.0.2.10:80]]]
    set pool [::bigip::DeclaredResource new tm:ltm:pool [dict create \
        name [::bigip::Value text web] \
        description [::bigip::Value text $description] \
        members [::bigip::Value list [list $member]]]]
    return [::bigip::Declaration new $application [list $pool]]
}

set driver [connect::rest]
set planner [::bigip::Application new]
try {
    set plan [$planner plan_declared [shop $application before] [shop $application after]]
    set found [$driver declared_applications -providers $connect::providers]
    set device [$found device]
    puts "[$device member] [$device version] [$device build]"
    puts [join [$found applications] \n]
    set observed [[$driver declared_application $application -providers $connect::providers] application]
    if {$observed ne {}} {
        foreach resource [$observed resources] {
            puts "[$resource kind] [$resource path]"
        }
    }
    foreach change [$plan changes] {
        puts [concat [$change kind] [$change name] [$change properties]]
    }
    set check [$driver check_declared $plan -providers $connect::providers]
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
} trap BIGIP {message options} {
    set code [dict get $options -errorcode]
    return -code error -errorcode $code "[lindex $code 2]: $message"
} finally {
    $planner destroy
    $driver destroy
}
