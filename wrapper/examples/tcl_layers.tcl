# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path [file normalize [file join [file dirname [info script]] .. tcl]]
package require bigip::binding 1.0

foreach path $argv {
    set input [open $path r]
    try {
        fconfigure $input -encoding utf-8
        set request [read $input]
    } finally {
        close $input
    }
    puts [::bigip::invoke $request]
}
