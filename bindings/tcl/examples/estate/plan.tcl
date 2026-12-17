# SPDX-License-Identifier: MIT

lappend auto_path [file normalize [file join [file dirname [info script]] .. .. .. .. dist tcl]]
package require bigip::binding 2.0
package require json
package require json::write

if {$argc != 2 || [lindex $argv 0] ni {estate_preview estate_rehearse application_plan}} {
    puts stderr "usage: tclsh plan.tcl estate_preview|estate_rehearse|application_plan fixture.json"
    exit 2
}

lassign $argv operation filename
set input [open $filename r]
try {
    set document [read $input]
} finally {
    close $input
}
set request [::json::write object version 1 operation [::json::write string $operation] input $document]
set bridge [::bigip::Bridge new]
try {
    set reply [$bridge invoke $request]
    set envelope [::json::json2dict $reply]
    if {[dict exists $envelope error]} {
        error [dict get $envelope error message]
    }
    puts $reply
} finally {
    $bridge destroy
}
