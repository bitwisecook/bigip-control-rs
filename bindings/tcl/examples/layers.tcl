# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
} else {
    lappend auto_path [file normalize [file join [file dirname [info script]] .. .. .. dist tcl]]
}
package require bigip::binding 2.0

set bridge [::bigip::Bridge new]
try {
    foreach path $argv {
        set input [open $path r]
        try {
            fconfigure $input -encoding utf-8
            set request [read $input]
        } finally {
            close $input
        }
        puts [$bridge invoke $request]
    }
} finally {
    $bridge destroy
}
