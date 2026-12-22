# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads the description of a pool through tmsh, and changes it.

source [file join [file dirname [info script]] .. connect.tcl]

proc show {driver pool} {
    set output [$driver read [dict create component {ltm pool} name $pool] -providers $connect::providers]
    foreach entry [dict get $output entries] {
        puts "$pool has description [dict get $entry settings description]"
    }
}

if {$argc != 2} {error "usage: tmsh_change.tcl pool description"}
lassign $argv pool description
set driver [connect::tmsh [connect::setting BIGIP_TMSH_TRANSPORT ssh]]
set writer [$driver writer -providers $connect::providers]
try {
    show $driver $pool
    set change [dict create verb modify component {ltm pool} name $pool \
        arguments [list word description word $description]]
    $writer transaction [list $change] validate ;# the device finds the errors, and changes nothing
    $writer run $change
    show $driver $pool
} trap BIGIP {message options} {
    puts stderr "[dict get [lindex [dict get $options -errorcode] 3] delivery]: $message"
    exit 1
} finally {
    $driver destroy
}
