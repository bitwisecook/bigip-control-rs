# SPDX-License-Identifier: MIT

source [file join [file dirname [info script]] .. connect.tcl]
if {$argc != 1} {error "usage: sample_timing.tcl RULE"}
set driver [connect::rest]
try {
    set sample [$driver sample_timing [lindex $argv 0] -providers $connect::providers]
    set device [$sample device]
    set timing [$sample timing]
    puts [join [list [$device member] [$device version] [$device build]] " "]
    set warning [$timing warning]
    puts [expr {$warning eq {} ? "-" : $warning}]
    foreach row [$timing events] {
        set columns [lmap method {executions min_cycles aborts} {
            set value [$row $method]
            expr {$value eq {} ? "-" : $value}
        }]
        puts [join [list [$row event] {*}$columns] " "]
    }
} trap BIGIP {message options} {
    set code [dict get $options -errorcode]
    return -code error -errorcode $code "[lindex $code 2]: $message"
} finally {
    $driver destroy
}
