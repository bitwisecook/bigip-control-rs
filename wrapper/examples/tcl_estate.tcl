# SPDX-License-Identifier: MIT

lappend auto_path [file normalize [file join [file dirname [info script]] .. .. dist tcl]]
package require bigip::binding 2.0

proc identify {authority kind name} {
    dict create authority $authority partition Common kind $kind name $name
}

proc desired {id properties requires} {
    dict create id $id desired [::bigip::value dict $properties] requires $requires
}

proc rest {prefix} {
    ::bigip::IControlRest new [dict create host $::env(${prefix}_HOST) \
        username $::env(${prefix}_USERNAME) password $::env(${prefix}_PASSWORD)]
}

set operation [lindex $argv 0]
if {$argc == 2 && [lindex $argv 0] eq "scf"} {
    set eastWriter east-a
    set dnsWriter dns-a
    set connections [dict create east [::bigip::SCF new [lindex $argv 1]]]
} elseif {$argc == 1 && $operation in {fixture fixture-rollback}} {
    set eastWriter east-a
    set dnsWriter dns-a
    set connections {}
} elseif {$argc == 1 && $operation in {rest rest-check rest-deploy}} {
    set eastWriter $::env(EAST_WRITER)
    set dnsWriter $::env(DNS_WRITER)
    set connections [dict create east [rest EAST] dns [rest DNS]]
} else {
    puts stderr "usage: tclsh tcl_estate.tcl scf checkout.scf | rest | rest-check | rest-deploy | fixture | fixture-rollback"
    exit 2
}

set pool [identify east pool /Common/checkout-backend]
set listener [identify east virtual /Common/checkout]
set member [identify dns dns_server_virtual /Common/checkout-east]
set dnsPool [identify dns dns_pool /Common/checkout-a]
set publication [identify dns wide_ip /Common/checkout.example.net]
set recordA [dict create record_type [::bigip::value text A]]

set objects [list \
    [desired $pool [dict create members [::bigip::value list [list \
        [::bigip::value text 192.0.2.20:8443]]]] {}] \
    [desired $listener [dict create destination [::bigip::value text 192.0.2.10:443] \
        pool [::bigip::value text /Common/checkout-backend]] [list $pool]] \
    [desired $member [dict create destination [::bigip::value text 192.0.2.10:443]] [list $listener]] \
    [desired $dnsPool $recordA [list $member]] \
    [desired $publication $recordA [list $dnsPool]]]

set eastMembers [list $eastWriter]
if {[info exists ::env(EAST_PEER)] && $::env(EAST_PEER) ne {}} {
    lappend eastMembers $::env(EAST_PEER)
}
set authorities [dict create \
    east [dict create kind ltm writer $eastWriter members $eastMembers] \
    dns [dict create kind dns writer $dnsWriter members [list $dnsWriter]]]
set manifest [dict create application checkout revision r1 authorities $authorities \
    sites [list [dict create name east listener $listener dns_member $member]] \
    publication $publication objects $objects]

set estate [::bigip::Estate new]
try {
    switch -- $operation {
        fixture - fixture-rollback {
            set observed [lmap object $objects {
                dict create id [dict get $object id] observation {state versioned_absent revision fixture-absence}
            }]
            set options {}
            if {$operation eq "fixture-rollback"} {
                dict set options reject $publication
            }
            set backend [::bigip::FixtureBackend new $observed $options]
            try {
                set check [$estate check_deployment $manifest $backend]
                if {![dict get $check ready]} {
                    error [dict get $check blockers]
                }
                set result [$estate deploy $manifest $backend]
                puts "mode [dict get $result mode], pending [llength [dict get $result pending]]"
                if {[dict get $result failure] ne "null"} {
                    puts "failure [dict get $result failure]"
                }
            } finally {
                $backend destroy
            }
        }
        rest-check {
            set check [$estate check_deployment $manifest $connections]
            foreach blocker [dict get $check blockers] {
                puts $blocker
            }
        }
        rest-deploy {
            puts [$estate deploy $manifest $connections]
        }
        default {
            set preview [$estate preview_with_drivers $manifest $connections]
            foreach step [dict get $preview steps] {
                puts "[dict get $step action] [dict get $step id]"
            }
            foreach diagnostic [dict get $preview diagnostics] {
                puts stderr $diagnostic
            }
        }
    }
} finally {
    $estate destroy
    dict for {authority driver} $connections {$driver destroy}
}
