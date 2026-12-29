# SPDX-License-Identifier: MIT

# Make a plan for an estate or for an application from a JSON document.
#
# The program sends one request to the native client and shows the reply. It does not connect to a device.
#
#   tclsh plan.tcl estate_preview fixture.json

lappend auto_path [file normalize [file join [file dirname [info script]] .. .. .. .. dist tcl]]
package require bigip::binding 2.0
package require json
package require json::write

if {$argc != 2 || [lindex $argv 0] ni {estate_preview estate_rehearse application_plan}} {
    puts stderr "usage: tclsh plan.tcl estate_preview|estate_rehearse|application_plan fixture.json"
    exit 2
}

lassign $argv operation filename
# Read the document. It has the desired objects and the observed objects.
set input [open $filename r]
try {
    set document [read $input]
} finally {
    close $input
}
# Put the document into a request of the binding protocol.
set request [::json::write object version 1 operation [::json::write string $operation] input $document]
set client [::bigip::Client new]
try {
    # Run the request. An error of the operation is in the reply.
    set reply [$client invoke $request]
    set envelope [::json::json2dict $reply]
    if {[dict exists $envelope error]} {
        error [dict get $envelope error message]
    }
    puts $reply
} finally {
    $client destroy
}
