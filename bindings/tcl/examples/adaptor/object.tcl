# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the fields of one object of any kind.
#
# The program reads a device, or an archive if the first argument is a file. It changes nothing.
#
#   tclsh object.tcl rest ltm/pool /Common/web

source [file join [file dirname [info script]] .. connect.tcl]

if {$argc != 3} {error "usage: object.tcl rest|ssh|shell|FILE KIND NAME"}
lassign $argv from kind name

# Open a driver for the source.
switch -- $from {
    rest {set driver [connect::rest]}
    ssh {set driver [connect::tmsh ssh]}
    shell {set driver [connect::tmsh rest]}
    default {set driver [::bigip::ArchiveDriver new [::bigip::Connection file $from]]}
}
try {
    set object [connect::object $driver $kind $name]
    puts [$object ref]

    # Show each field that has a value, as the source gave it. The state tells if the source did not
    # give a field.
    dict for {field content} [dict get [$object to_dict] fields] {
        switch -- [dict get $content state] {
            known - opaque {puts [list $field [dict get $content value]]}
            unread {puts "$field is not known"}
        }
    }
} finally {
    $driver destroy
}
