# SPDX-License-Identifier: MIT

package require bigip::binding 2.0

if {$argc != 2} {error {usage: tclsh tcl_rollout.tcl FQDN GREEN_BASIS_POINTS}}
lassign $argv fqdn weight

proc id {authority kind name} {
    dict create authority $authority partition Common kind $kind name /Common/$name
}
proc desired {id values {requires {}}} {
    dict create id $id desired [::bigip::Value dict $values] requires $requires
}

set listener [id east virtual checkout]
set blue [id east pool checkout-blue]
set green [id east pool checkout-green]
set member [id dns dns_server_virtual checkout-east]
set dnsPool [id dns dns_pool checkout-a]
set publication [id dns wide_ip $fqdn]
set target [::bigip::Endpoint new {192.0.2.10%0:443}]
set a [::bigip::Value text A]

set topology [::bigip::Manifest new [dict create application checkout revision r1 \
    authorities {east {kind ltm writer east-a members east-a} dns {kind dns writer dns-a members dns-a}} \
    sites [list [dict create name east listener $listener dns_member $member]] \
    publication $publication objects [list \
        [desired $blue [dict create members [::bigip::Value list [list [::bigip::Value text 192.0.2.20:8443]]]]] \
        [desired $green [dict create members [::bigip::Value list [list [::bigip::Value text 192.0.2.21:8443]]]]] \
        [desired $listener [dict create destination $target] [list $blue $green]] \
        [desired $member [dict create destination $target] [list $listener]] \
        [desired $dnsPool [dict create record_type $a] [list $member]] \
        [desired $publication [dict create record_type $a] [list $dnsPool]]]]]

set release [::bigip::Release new [dict create topology $topology blue_revision v1 green_revision v2 \
    ingress [dict create east [dict create listener $listener blue $blue green $green]] \
    rollout [dict create strategy canary stages [list [dict create east $weight] {east 10000}]]]]
set application [::bigip::Application new]
try {
    set plan [$application plan $release]
    foreach stage [$plan stages] {
        dict for {site allocation} [$stage allocations] {
            set weights [lmap entry [$allocation after] {
                list [[$entry target] name] [$entry basis_points]
            }]
            puts [list stage [$stage stage] promotion [$stage promotion] site $site weights $weights]
        }
    }
} finally {
    $application destroy
    $release destroy
    $topology destroy
    $target destroy
}
