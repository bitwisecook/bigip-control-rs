# SPDX-License-Identifier: MIT

# Compare two versions of a declared application, and check the change on a device.
#
# An application service groups the objects of one application. The program reads the device with
# iControl REST. It changes nothing.
#
#   tclsh declared.tcl /Common/shop.app/shop

source [file join [file dirname [info script]] .. connect.tcl]
if {$argc != 1} {error "usage: declared.tcl APPLICATION"}
lassign $argv application

# Describe the application: one pool with one member.
proc shop {application description} {
    set member [::bigip::Value dict [dict create name [::bigip::Value text 192.0.2.10:80]]]
    set pool [::bigip::DeclaredResource new tm:ltm:pool [dict create \
        name [::bigip::Value text web] \
        description [::bigip::Value text $description] \
        members [::bigip::Value list [list $member]]]]
    return [::bigip::Declaration new $application [list $pool]]
}

# Open the driver. The planner works without a device.
set driver [connect::rest]
# Compare the two versions. The plan has only the differences.
set planner [::bigip::Application new]
try {
    set plan [$planner plan_declared [shop $application before] [shop $application after]]
    # Find the applications of the device, and show which device replied.
    set found [$driver declared_applications -providers $connect::providers]
    set device [$found device]
    puts "[$device member] [$device version] [$device build]"
    puts [join [$found applications] \n]
    # Read the objects of this application, if the device has it.
    set observed [[$driver declared_application $application -providers $connect::providers] application]
    if {$observed ne {}} {
        foreach resource [$observed resources] {
            puts "[$resource kind] [$resource path]"
        }
    }
    # Show each change of the plan.
    foreach change [$plan changes] {
        puts [concat [$change kind] [$change name] [$change properties]]
    }
    # Check the plan on the device. A blocker is a reason not to make the change.
    set check [$driver check_declared $plan -providers $connect::providers]
    puts "ready [expr {[$check ready] ? "true" : "false"}]"
    foreach blocker [$check blockers] {
        puts [$blocker message]
    }
    # Show the properties that the program could not compare with the device.
    set comparison [$check comparison]
    if {$comparison ne {}} {
        foreach row [$comparison unconfirmed] {
            puts "[$row kind] [$row name] [$row property]"
        }
    }
} trap BIGIP {message options} {
    # Put the code of the error before its message, so that the user can find it in the manual.
    set code [dict get $options -errorcode]
    return -code error -errorcode $code "[lindex $code 2]: $message"
} finally {
    $planner destroy
    $driver destroy
}
