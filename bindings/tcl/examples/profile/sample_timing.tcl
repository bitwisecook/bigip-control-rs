# SPDX-License-Identifier: MIT

# Show the timing of an iRule from a device.
#
# The program reads the statistics with iControl REST. It changes nothing.
#
#   tclsh sample_timing.tcl /Common/redirect

source [file join [file dirname [info script]] .. connect.tcl]
if {$argc != 1} {error "usage: sample_timing.tcl RULE"}
set driver [connect::rest]
try {
    # Read the statistics of the iRule. The sample also tells which device replied.
    set sample [$driver sample_timing [lindex $argv 0] -providers $connect::providers]
    set device [$sample device]
    set timing [$sample timing]
    puts [join [list [$device member] [$device version] [$device build]] " "]
    # A warning tells why the values can be wrong or incomplete.
    set warning [$timing warning]
    puts [expr {$warning eq {} ? "-" : $warning}]
    # Show the number of runs, the minimum number of CPU cycles and the number of aborts of each
    # event.
    foreach row [$timing events] {
        set columns [lmap method {executions min_cycles aborts} {
            set value [$row $method]
            expr {$value eq {} ? "-" : $value}
        }]
        puts [join [list [$row event] {*}$columns] " "]
    }
} trap BIGIP {message options} {
    # Put the code of the error before its message, so that the user can find it in the manual.
    set code [dict get $options -errorcode]
    return -code error -errorcode $code "[lindex $code 2]: $message"
} finally {
    $driver destroy
}
