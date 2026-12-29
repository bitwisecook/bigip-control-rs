# SPDX-License-Identifier: MIT

# Preview or rehearse the deployment of one application on an LTM device and a DNS device.
#
# An estate is a group of devices that the program changes in the correct order. The program reads
# an archive or live devices for a preview. It uses devices in memory for a rehearsal. It never
# changes a real device.
#
#   tclsh estate.tcl scf checkout.scf
#   tclsh estate.tcl rest
#   tclsh estate.tcl fixture-rollback

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
} else {
    lappend auto_path [file normalize [file join [file dirname [info script]] .. .. .. .. dist tcl]]
}
package require bigip::binding 2.0

# Describe one object: its fields, and the objects that must be there before it.
proc desired {id properties requires} {
    ::bigip::DesiredObject new [dict create id $id desired [::bigip::Value dict $properties] requires $requires]
}

# Open a driver for a live device. The settings are in the environment.
proc rest {prefix} {
    ::bigip::RestDriver new [::bigip::Connection https $::env(${prefix}_HOST):443 $::env(${prefix}_USERNAME)]
}

# The library gives the host and the port of the connection, as in `rest`.
proc password {host account} {
    foreach prefix {EAST DNS} {
        if {$host eq "$::env(${prefix}_HOST):443"} {return $::env(${prefix}_PASSWORD)}
    }
    error "no password for $host"
}

# Select the devices. "scf" reads an archive, and "rest" reads two live devices.
set operation [lindex $argv 0]
if {$argc == 2 && [lindex $argv 0] eq "scf"} {
    set eastWriter east-a
    set dnsWriter dns-a
    set connections [dict create east [::bigip::ArchiveDriver new [::bigip::Connection file [lindex $argv 1]]]]
} elseif {$argc == 1 && $operation in {fixture fixture-rollback}} {
    set eastWriter east-a
    set dnsWriter dns-a
    set connections {}
} elseif {$argc == 1 && $operation eq "rest"} {
    set eastWriter $::env(EAST_WRITER)
    set dnsWriter $::env(DNS_WRITER)
    set connections [dict create east [rest EAST] dns [rest DNS]]
} else {
    puts stderr "usage: tclsh estate.tcl scf checkout.scf | rest | fixture | fixture-rollback"
    exit 2
}

# Name each object with its device. The names tell the library where to put each object.
set pool [::bigip::ObjectId from_path east ltm/pool /Common/checkout-backend]
set listener [::bigip::ObjectId from_path east ltm/virtual /Common/checkout]
set member [::bigip::ObjectId from_path dns gtm/server/virtual-servers /Common/checkout-east]
set dnsPool [::bigip::ObjectId from_path dns gtm/pool/a /Common/checkout-a]
set publication [::bigip::ObjectId from_path dns gtm/wideip/a /Common/checkout.example.net]
set recordA [dict create record_type [::bigip::Value text A]]

# Describe the objects. The virtual server needs its pool, and the DNS objects need the virtual
# server. Thus clients get the address only after the service is ready.
set objects [list \
    [desired $pool [dict create members [::bigip::Value list [list \
        [::bigip::Value text 192.0.2.20:8443]]]] {}] \
    [desired $listener [dict create destination [::bigip::Value text 192.0.2.10:443] \
        pool [::bigip::Value text [$pool name]]] [list $pool]] \
    [desired $member [dict create destination [::bigip::Value text 192.0.2.10:443]] [list $listener]] \
    [desired $dnsPool $recordA [list $member]] \
    [desired $publication $recordA [list $dnsPool]]]

# Tell which device of each group accepts the changes.
set eastMembers [list $eastWriter]
if {[info exists ::env(EAST_PEER)] && $::env(EAST_PEER) ne {}} {
    lappend eastMembers $::env(EAST_PEER)
}
set authorities [dict create \
    east [dict create kind ltm writer $eastWriter members $eastMembers] \
    dns [dict create kind dns writer $dnsWriter members [list $dnsWriter]]]
# Put all the data in one manifest.
set manifest [::bigip::Manifest new [dict create application checkout revision r1 authorities $authorities \
    sites [list [dict create name east listener $listener dns_member $member]] \
    publication $publication objects $objects]]

set estate [::bigip::Estate new]
try {
    switch -- $operation {
        fixture - fixture-rollback {
            # Start with devices that have none of the objects.
            set observed [lmap object $objects {
                dict create id [$object id] observation {state versioned_absent revision fixture-absence}
            }]
            set options {}
            # Let the last write fail, to see how the library restores the objects before it.
            if {$operation eq "fixture-rollback"} {
                dict set options reject $publication
            }
            set backend [::bigip::FixtureBackend new $observed $options]
            try {
                # Check the devices first. A blocker is a reason not to start.
                set check [$estate check_deployment $manifest $backend]
                if {![$check ready]} {
                    error [lmap blocker [$check blockers] {$blocker reason}]
                }
                # Deploy the objects, and show each write in its order.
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
        default {
            # Compare the manifest with the devices, and show the steps of a deployment.
            set preview [$estate preview_with_drivers $manifest $connections \
                -providers {credentials password}]
            foreach step [$preview steps] {
                puts "[$step action] [[$step id] name]"
            }
            foreach diagnostic [$preview diagnostics] {
                puts stderr [$diagnostic message]
            }
        }
    }
} finally {
    # Free the objects of the library.
    $estate destroy
    $manifest destroy
    foreach object [concat $objects [list $pool $listener $member $dnsPool $publication]] {$object destroy}
    dict for {authority driver} $connections {$driver destroy}
}
