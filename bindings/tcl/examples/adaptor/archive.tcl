# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show a virtual server with its pool, monitors and iRules from an archive, and then the DNS objects.
#
# The program reads an SCF, UCS or QKView file. It does not connect to a device.
#
#   tclsh archive.tcl ucs backup.ucs /Tenant/App

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc < 2} {error "usage: archive.tcl scf|ucs|qkview PATH ?FOLDER?"}
lassign $argv format path folder
if {$folder eq {}} {set folder /Tenant/App}

# Open the archive as a device.
set driver [::bigip::ArchiveDriver new [::bigip::Connection file $path] -format $format]
set device [connect::device $driver]

# Load the virtual servers, and follow the links to the pools, their monitors and the iRules.
# The steps after this one use the view.
set view [$device load -kinds ltm::Virtual -follow {default_pool.monitor rules}]
set server [$view get ltm::Virtual $folder/checkout]
puts [[$server destination] text]

# Follow the link to the pool, and show each iRule with its code.
set pool [$server default_pool]
puts [$pool name]
foreach rule [$server rules] {
    puts [$rule name]
    puts [$rule definition]
}

# Show each member of the pool with its node. The names of a link do not need the node in the view.
dict for {name member} [$pool members] {
    puts "$name [$member names node]"
}

# Show how the pool uses its monitors, and the times of each monitor in seconds.
puts [[$pool monitor] mode]
foreach link [$pool links monitor] {
    set monitor [dict get $link object]
    puts [list [file tail [$monitor kind]] [$monitor interval] [$monitor timeout]]
}

# Load the DNS objects. A wide IP has pools, and a DNS pool has members.
set dns [$device load -kinds {gtm::WideipA gtm::PoolA}]
set name [$dns get gtm::WideipA $folder/checkout.example.test]
puts [concat [$name kind] [$name pool_lb_mode] [dict keys [$name pools]]]
foreach pool [$dns all gtm::PoolA] {
    puts [concat [$pool kind] [$pool load_balancing_mode] [dict keys [$pool members]]]
}

# A QKView can leave data out. The state then tells that the field is not known.
set omitted [$view get ltm::Virtual $folder/without-rules]
puts [expr {[$omitted field_state rules] eq "unset" ? "no rules" : "rules are unread"}]
$driver destroy
