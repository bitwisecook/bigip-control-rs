# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

proc password {authority account} {return $::password}
proc same {found expected} {
    if {$found ne $expected} {error "expected $expected, not $found"}
}

if {[info exists ::env(BIGIP_TMSH_TRANSPORT)] && $::env(BIGIP_TMSH_TRANSPORT) eq "rest"} {
    set host $::env(BIGIP_HOST)
    set password $::env(BIGIP_PASSWORD)
    set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
        $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]
    set connection [::bigip::Connection shell_over_rest [::bigip::Connection https \
        $host:$::env(BIGIP_REST_PORT) $::env(BIGIP_USERNAME) -verify_tls $verify]]
} else {
    set password fixture
    set connection [::bigip::Connection ssh 127.0.0.1:$::env(BIGIP_SSH_FIXTURE_PORT) reader \
        $::env(BIGIP_SSH_FIXTURE_KNOWN_HOSTS)]
}
set driver [::bigip::TmshDriver new $connection]
set adaptor [::bigip::Adaptor open [dict create site $driver] -providers {credentials password}]
proc read_one {kind name} {
    set key [list $kind $name]
    return [dict get [[$::adaptor device site] load -keys [list $key]] objects $key]
}
try {
    set virtual [read_one ltm/virtual /Tenant/App/checkout]
    set destination [::bigip::Endpoint new [dict get $virtual fields destination value]]
    same [list [$destination address] [$destination route_domain] [$destination port]] {2001:db8::10 0 443}
    set rule [read_one ltm/rule [lindex [dict get $virtual fields rules value] 0]]
    if {![string match *HTTP_REQUEST* [dict get $rule fields code value]]} {error "unexpected rule source"}

    set pool [read_one ltm/pool [dict get $virtual fields default-pool value]]
    same [lindex [dict get $pool key] 1] /Tenant/App/backend
    set endpoint [::bigip::Endpoint of_member [lindex [dict values [dict get $pool parts]] 0]]
    same [list [$endpoint address] [$endpoint port]] {192.0.2.21 8443}
    set policy [::bigip::MonitorPolicy parse [dict get $pool fields monitor value]]
    same [$policy mode] all_of
    set monitor [read_one ltm/monitor/tcp [lindex [$policy monitors] 0]]
    same [list [dict get $monitor fields interval value] [dict get $monitor fields timeout value]] {5 16}
} finally {
    $adaptor destroy
    $driver destroy
    $connection destroy
}
