# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
} else {
    lappend auto_path [file normalize [file join [file dirname [info script]] .. .. .. .. dist tcl]]
}
package require bigip::binding 2.0

if {$argc != 2} {error {usage: tclsh rollout.tcl FQDN GREEN_BASIS_POINTS}}
lassign $argv fqdn weight

proc id {authority kind name} {
    dict create authority $authority kind $kind name /Common/$name
}
proc desired {id values {requires {}}} {
    dict create id $id desired [::bigip::Value dict $values] requires $requires
}
proc pool {id address} {
    set members [::bigip::Value list [list [::bigip::Value text $address]]]
    desired $id [dict create members $members]
}

set dnsPool [id dns gtm/pool/a checkout-a]
set publication [id dns gtm/wideip/a $fqdn]
set recordA [dict create record_type [::bigip::Value text A]]
set authorities {dns {kind dns writer dns-a members dns-a}}
set ingress {}
set sites {}
set dnsMembers {}
set objects {}
foreach {name address blueAddress greenAddress} {
    east 192.0.2.10 192.0.2.20 192.0.2.21
    west 198.51.100.10 198.51.100.20 198.51.100.21
} {
    set listener [id $name ltm/virtual checkout]
    set blue [id $name ltm/pool checkout-blue]
    set green [id $name ltm/pool checkout-green]
    set member [id dns gtm/server/virtual-servers checkout-$name]
    set target [::bigip::Value text ${address}%0:443]
    dict set authorities $name [dict create kind ltm writer $name-a members [list $name-a]]
    dict set ingress $name [dict create listener $listener blue $blue green $green]
    lappend sites [dict create name $name listener $listener dns_member $member]
    lappend dnsMembers $member
    lappend objects [pool $blue $blueAddress:8443] [pool $green $greenAddress:8443] \
        [desired $listener [dict create destination $target] [list $blue $green]] \
        [desired $member [dict create destination $target] [list $listener]]
}
lappend objects [desired $dnsPool $recordA $dnsMembers] [desired $publication $recordA [list $dnsPool]]

set topology [::bigip::Manifest new [dict create application checkout revision r1 \
    authorities $authorities sites $sites publication $publication objects $objects]]
set release [::bigip::Release new [dict create topology $topology blue_revision v1 green_revision v2 \
    ingress $ingress rollout [dict create strategy canary stages [list [dict create east $weight] \
        {east 10000 west 10000}]]]]
set application [::bigip::Application new]
try {
    set plan [$application plan $release]
    foreach stage [$plan stages] {
        dict for {site allocation} [$stage allocations] {
            set weights [lmap entry [$allocation after] {
                set path [[$entry target] path]
                list [$path text] [$entry basis_points]
            }]
            puts [list stage [$stage stage] promotion [$stage promotion] site $site weights $weights]
        }
    }
} finally {
    $application destroy
    $release destroy
    $topology destroy
}
