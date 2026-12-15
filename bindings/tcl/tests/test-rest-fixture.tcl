# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

set driver [::bigip::IControlRest new [dict create host 127.0.0.1 username reader password fixture \
    port $::env(BIGIP_REST_FIXTURE_PORT) verify_tls false]]
set appliance [::bigip::Adaptor new $driver]
try {
    set collection [$appliance route /mgmt/tm/ltm/virtual]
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
    set instance [$appliance route {/mgmt/tm/ltm/virtual/{resource-id}}]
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
    $appliance destroy
    $driver destroy
}
