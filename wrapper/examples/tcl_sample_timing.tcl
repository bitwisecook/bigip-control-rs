# SPDX-License-Identifier: MIT

package require bigip::binding 2.0
if {$argc != 1} {error "usage: tcl_sample_timing.tcl RULE"}
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
    $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]
set driver [::bigip::IControlRest new [dict create host $host port $port verify_tls $verify \
    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]]
set adaptor [::bigip::Adaptor new $driver]
try {
    set rule [$adaptor rule [lindex $argv 0]]
    set sample [$rule sample_timing]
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
} finally {
    $adaptor destroy
    $driver destroy
}
