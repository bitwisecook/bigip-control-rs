# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

if {[info exists ::env(BIGIP_TMSH_TRANSPORT)] && $::env(BIGIP_TMSH_TRANSPORT) eq "rest"} {
    set host $::env(BIGIP_HOST)
    set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
        $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]
    set driver [::bigip::TMSH new [dict create host $host username $::env(BIGIP_USERNAME) \
        password $::env(BIGIP_PASSWORD) port $::env(BIGIP_REST_PORT) verify_tls $verify] rest]
} else {
    set driver [::bigip::TMSH new [dict create host 127.0.0.1 username reader password fixture \
        port $::env(BIGIP_SSH_FIXTURE_PORT) known_hosts $::env(BIGIP_SSH_FIXTURE_KNOWN_HOSTS)]]
}
set appliance [::bigip::Adaptor new $driver]
try {
    set virtual [[$appliance virtual_server /Tenant/App/checkout] read_configuration]
    set destination [$virtual destination]
    if {[$destination address] ne "2001:db8::10" ||
        [$destination route_domain] ne "0" || [$destination port] != 443} {
        error "unexpected virtual server destination"
    }
    set rule [lindex [$virtual rules] 0]
    if {![string match *HTTP_REQUEST* [$rule source]]} {error "unexpected rule source"}

    set pool [$virtual pool]
    set member [lindex [$pool members] 0]
    set endpoint [$member endpoint]
    if {[$pool name] ne "backend" || [$endpoint address] ne "192.0.2.21" || [$endpoint port] != 8443} {
        error "unexpected pool member"
    }
    if {[[$pool monitor_policy] mode] ne "all_of"} {error "unexpected monitor policy"}
    set monitor [lindex [$pool monitors] 0]
    if {[$monitor type] ne "tcp" || [$monitor interval] != 5 || [$monitor timeout] != 16} {
        error "unexpected TCP monitor"
    }
} finally {
    $appliance destroy
    $driver destroy
}
