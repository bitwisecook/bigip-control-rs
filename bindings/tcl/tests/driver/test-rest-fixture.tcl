# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

set connection [::bigip::Connection https 127.0.0.1:$::env(BIGIP_REST_FIXTURE_PORT) reader -verify_tls 0]
set driver [::bigip::RestDriver new $connection]
set providers {credentials password}
proc password {authority account} {return fixture}
try {
    set collection [$driver route /mgmt/tm/ltm/virtual -providers $providers]
    set reply [$collection get {} [dict create {$select} name,partition,destination,pool {$top} 10]]
    set virtualServers [dict get [$reply body] items]
    if {[$reply status] != 200 || [llength $virtualServers] != 1 ||
        [dict get [lindex $virtualServers 0] name] ne "checkout"} {
        error "unexpected virtual server collection"
    }
    set cookies {}
    foreach header [$reply headers] {
        lassign $header name value
        if {[string equal -nocase $name "set-cookie"]} {lappend cookies $value}
    }
    if {$cookies ne {a=1 b=2}} {error "unexpected collection cookies: $cookies"}

    set objectKey /Tenant/Apps/checkout
    set instance [$driver route {/mgmt/tm/ltm/virtual/{resource-id}} -providers $providers]
    set reply [$instance get [list $objectKey]]
    if {[$reply status] != 200 || [dict get [$reply body] fullPath] ne $objectKey} {
        error "unexpected virtual server instance"
    }
    if {![regexp {^  \{"name": "checkout",.*\}  $} [$reply bytes]]} {
        error "instance bytes changed"
    }
    foreach reply [list [$collection options] [$instance options [list $objectKey]]] {
        if {[$reply status] != 204 || {allow {GET, OPTIONS}} ni [$reply headers] || [$reply bytes] ne {}} {
            error "unexpected virtual server OPTIONS"
        }
    }
} finally {
    $driver destroy
}
