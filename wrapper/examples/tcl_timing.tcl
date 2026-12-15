# SPDX-License-Identifier: MIT

package require bigip::binding 2.0
if {$argc != 2} {error "usage: tcl_timing.tcl RULE STATS.json"}
lassign $argv rule path
set file [open $path r]
try {
    fconfigure $file -encoding utf-8
    set document [read $file]
} finally {
    close $file
}

set profiler [::bigip::Profiler new]
try {
    set timing [$profiler parse_timing $rule $document]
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
