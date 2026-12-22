# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads one object of any kind, and prints the fields that the source has.

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc != 3} {error "usage: object.tcl rest|ssh|shell|FILE KIND NAME"}
lassign $argv from kind name
switch -- $from {
    rest {set driver [connect::rest]}
    ssh {set driver [connect::tmsh ssh]}
    shell {set driver [connect::tmsh rest]}
    default {set driver [::bigip::ArchiveDriver new [::bigip::Connection file $from]]}
}
try {
    set object [connect::object $driver $kind $name]
    puts [dict get $object key]
    dict for {field content} [dict get $object fields] {
        switch -- [dict get $content state] {
            known - opaque {puts [list $field [dict get $content value]]}
            unread {puts "$field is not known"}
        }
    }
} finally {
    $driver destroy
}
