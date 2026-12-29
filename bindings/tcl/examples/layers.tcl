# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Send requests of the binding protocol to the library, and show each reply.
#
# The native client takes a JSON request and gives a JSON reply. The program does not connect to a device.
#
#   tclsh layers.tcl request.json

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
} else {
    lappend auto_path [file normalize [file join [file dirname [info script]] .. .. .. dist tcl]]
}
package require bigip::binding 2.0

# Open the native client. One client can run many requests.
set client [::bigip::Client new]
try {
    # Read each file, and send its text as one request.
    foreach path $argv {
        set input [open $path r]
        try {
            fconfigure $input -encoding utf-8
            set request [read $input]
        } finally {
            close $input
        }
        # The reply has a result or an error. The program shows both.
        puts [$client invoke $request]
    }
} finally {
    # Free the native client.
    $client destroy
}
