# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads a virtual server with its pool, monitors and iRules from an archive.

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc < 2} {error "usage: archive.tcl scf|ucs|qkview PATH ?FOLDER?"}
lassign $argv format path folder
if {$folder eq {}} {set folder /Tenant/App}

# Shows the mode of a wide IP or a DNS pool, and the names of its pools or members.
proc answers {object mode} {
    puts [concat [lindex [dict get $object key] 0] [connect::value $object $mode] \
        [lmap part [dict values [dict get $object parts]] {lindex [dict get $part key] 1}]]
}

set driver [::bigip::ArchiveDriver new [::bigip::Connection file $path] -format $format]
set view [connect::load $driver -kind ltm/virtual -follow {default-pool.monitor rules}]
set virtual [connect::get $view [list ltm/virtual $folder/checkout]]
puts [connect::value $virtual destination]
set poolName [connect::value $virtual default-pool]
set pool [connect::get $view [list ltm/pool $poolName]]
puts $poolName
foreach name [connect::value $virtual rules] {
    puts $name
    puts [connect::value [connect::get $view [list ltm/rule $name]] code]
}
dict for {name member} [dict get $pool parts] {
    puts "$name [connect::value $member node]"
}

set policy [::bigip::MonitorPolicy parse [connect::value $pool monitor]]
puts [$policy mode]
dict for {key monitor} [dict get $view objects] {
    lassign $key kind name
    # A monitor name does not tell its kind.
    if {[string match ltm/monitor/* $kind] && $name in [$policy monitors]} {
        puts [list [file tail $kind] [connect::value $monitor interval] [connect::value $monitor timeout]]
    }
}

answers [connect::object $driver gtm/wideip/a $folder/checkout.example.test] pool-lb-mode
dict for {key object} [dict get [connect::load $driver -kind gtm/pool/a] objects] {
    if {[lindex $key 0] eq "gtm/pool/a"} {answers $object load-balancing-mode}
}

# A QKView can leave data out. Then the field is unread.
set omitted [connect::get $view [list ltm/virtual $folder/without-rules]]
set state [expr {[dict exists $omitted fields rules] ? [dict get $omitted fields rules state] : "unread"}]
puts [expr {$state eq "unset" ? "no rules" : "rules are unread"}]
$policy destroy
$driver destroy
