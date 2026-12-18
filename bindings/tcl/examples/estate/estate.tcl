# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
} else {
    lappend auto_path [file normalize [file join [file dirname [info script]] .. .. .. .. dist tcl]]
}
package require bigip::binding 2.0

proc desired {id properties requires} {
    ::bigip::DesiredObject new [dict create id $id desired [::bigip::Value dict $properties] requires $requires]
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
    puts stderr "usage: tclsh estate.tcl scf checkout.scf | rest | rest-check | rest-deploy | fixture | fixture-rollback"
    exit 2
}

set pool [::bigip::ObjectId from_path east ltm/pool /Common/checkout-backend]
set listener [::bigip::ObjectId from_path east ltm/virtual /Common/checkout]
set member [::bigip::ObjectId from_path dns gtm/server/virtual-servers /Common/checkout-east]
set dnsPool [::bigip::ObjectId from_path dns gtm/pool/a /Common/checkout-a]
set publication [::bigip::ObjectId from_path dns gtm/wideip/a /Common/checkout.example.net]
set recordA [dict create record_type [::bigip::Value text A]]

set objects [list \
    [desired $pool [dict create members [::bigip::Value list [list \
        [::bigip::Value text 192.0.2.20:8443]]]] {}] \
    [desired $listener [dict create destination [::bigip::Value text 192.0.2.10:443] \
        pool [::bigip::Value text [$pool name]]] [list $pool]] \
    [desired $member [dict create destination [::bigip::Value text 192.0.2.10:443]] [list $listener]] \
    [desired $dnsPool $recordA [list $member]] \
    [desired $publication $recordA [list $dnsPool]]]

set eastMembers [list $eastWriter]
if {[info exists ::env(EAST_PEER)] && $::env(EAST_PEER) ne {}} {
    lappend eastMembers $::env(EAST_PEER)
}
set authorities [dict create \
    east [dict create kind ltm writer $eastWriter members $eastMembers] \
    dns [dict create kind dns writer $dnsWriter members [list $dnsWriter]]]
set manifest [::bigip::Manifest new [dict create application checkout revision r1 authorities $authorities \
    sites [list [dict create name east listener $listener dns_member $member]] \
    publication $publication objects $objects]]

set estate [::bigip::Estate new]
try {
    switch -- $operation {
        fixture - fixture-rollback {
            set observed [lmap object $objects {
                dict create id [$object id] observation {state versioned_absent revision fixture-absence}
            }]
            set options {}
            if {$operation eq "fixture-rollback"} {
                dict set options reject $publication
            }
            set backend [::bigip::FixtureBackend new $observed $options]
            try {
                set check [$estate check_deployment $manifest $backend]
                if {![$check ready]} {
                    error [lmap blocker [$check blockers] {$blocker reason}]
                }
                set result [$estate deploy $manifest $backend]
                puts "mode [$result mode], pending [llength [$result pending]]"
                foreach receipt [$result writes] {
                    set id [$receipt object]
                    set path [$id path]
                    set name [expr {$path eq {} ? [$id name] : [$path text]}]
                    set action [expr {[$receipt restoring] ? "restore" : "apply"}]
                    puts [list $action [$id authority] $name [$receipt applied]]
                }
                if {[$result failure] ne {}} {
                    puts "failure [$result failure]"
                }
            } finally {
                $backend destroy
            }
        }
        rest-check {
            set check [$estate check_deployment $manifest $connections]
            foreach blocker [$check blockers] {
                puts [$blocker reason]
            }
        }
        rest-deploy {
            puts [[$estate deploy $manifest $connections] mode]
        }
        default {
            set preview [$estate preview_with_drivers $manifest $connections]
            foreach step [$preview steps] {
                puts "[$step action] [[$step id] name]"
            }
            foreach diagnostic [$preview diagnostics] {
                puts stderr [$diagnostic message]
            }
        }
    }
} finally {
    $estate destroy
    $manifest destroy
    foreach object [concat $objects [list $pool $listener $member $dnsPool $publication]] {$object destroy}
    dict for {authority driver} $connections {$driver destroy}
}
