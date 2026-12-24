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
set device [$adaptor device site]
proc read_one {class name} {
    set ref [$::device ref $class $name]
    return [[$::device load -keys [list $ref]] get $class $name]
}
try {
    set server [read_one ltm::Virtual /Tenant/App/checkout]
    set destination [$server destination]
    same [list [$destination address] [$destination route_domain] [$destination port]] {2001:db8::10 0 443}
    set rule [read_one ltm::Rule [lindex [$server names rules] 0]]
    if {![string match *HTTP_REQUEST* [$rule definition]]} {error "unexpected rule source"}

    set pool [read_one ltm::Pool [$server names default_pool]]
    same [$pool name] /Tenant/App/backend
    set endpoint [[lindex [dict values [$pool members]] 0] endpoint]
    same [list [$endpoint address] [$endpoint port]] {192.0.2.21 8443}
    set policy [$pool monitor]
    same [$policy mode] all_of
    set monitor [read_one ltm::MonitorTcp [lindex [$policy monitors] 0]]
    same [list [$monitor interval] [$monitor timeout]] {5 16}
} finally {
    $adaptor destroy
    $driver destroy
    $connection destroy
}
