# SPDX-License-Identifier: MIT

# Show the timing of an iRule from saved statistics.
#
# The program reads a file with the JSON response of the device. It does not connect to a device.
#
#   tclsh timing.tcl /Common/redirect stats.json

package require bigip::binding 2.0
if {$argc != 2} {error "usage: timing.tcl RULE STATS.json"}
lassign $argv rule path
# Read the statistics as UTF-8 text.
set file [open $path r]
try {
    fconfigure $file -encoding utf-8
    set document [read $file]
} finally {
    close $file
}

set profiler [::bigip::Profiler new]
try {
    # Parse the statistics. The library selects the events of this iRule.
    set timing [$profiler parse_timing $rule $document]
    # Show the number of runs, the minimum number of CPU cycles and the number of aborts of each
    # event. A value that the file does not have has a hyphen.
    foreach row [$timing events] {
        set columns [lmap method {executions min_cycles aborts} {
            set value [$row $method]
            expr {$value eq {} ? "-" : $value}
        }]
        puts [join [list [$row event] {*}$columns] " "]
    }
} finally {
    $profiler destroy
}
