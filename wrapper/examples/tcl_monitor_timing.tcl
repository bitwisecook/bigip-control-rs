# SPDX-License-Identifier: MIT

package require bigip::binding 2.0
if {$argc != 1} {error "usage: tcl_monitor_timing.tcl QUALIFIED_TCP_MONITOR"}
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
    $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]
set driver [::bigip::IControlRest new [dict create host $host port $port verify_tls $verify \
    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]]
set appliance [::bigip::Adaptor new $driver]
try {
    set timing [[$appliance monitor [lindex $argv 0]] read_timing]
    puts "[$timing interval] [$timing timeout] [$timing revision]"
} finally {
    $appliance destroy
    $driver destroy
}
