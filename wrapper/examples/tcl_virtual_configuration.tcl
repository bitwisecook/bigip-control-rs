# SPDX-License-Identifier: MIT

package require bigip::binding 2.0
set usage "usage: tcl_virtual_configuration.tcl QUALIFIED_VIRTUAL ?--tmsh?"
if {$argc < 1 || $argc > 2 || ($argc == 2 && [lindex $argv 1] ne "--tmsh")} {error $usage}
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
    $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]
set connection [dict create host $host port $port verify_tls $verify \
    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]
if {$argc == 2} {
    set driver [::bigip::TMSH new $connection rest]
} else {
    set driver [::bigip::IControlRest new $connection]
}
set appliance [::bigip::Adaptor new $driver]
try {
    set readback [[$appliance virtual_server [lindex $argv 0]] read_configuration]
    set endpoint [$readback destination]
    set domain [$endpoint route_domain]
    set port [$endpoint port]
    if {$domain eq {}} {set domain -}
    if {$port eq {}} {set port -}
    puts "[$endpoint address] $domain $port [$readback revision]"
    set pool [$readback pool]
    puts "pool [expr {$pool eq {} ? {-} : [$pool path]}]"
    foreach rule [$readback rules] {puts "rule [$rule path]"}
} finally {
    $appliance destroy
    $driver destroy
}
