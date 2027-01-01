# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

namespace eval ::bigip::http_probe {
    namespace export observe
    namespace ensemble create
}

# One native request, with a literal socket address and separate HTTP authority.
proc ::bigip::http_probe::observe {endpoint authority vantage scope_revision args} {
    set options [::bigip::_options $args {
        -resource / -http_host {} -leaf_sha256 {} -protocol http11 -method head
        -trust tls -timeout 5000 -ca_pem {}
    }]
    set values {}
    foreach key {-resource -http_host -leaf_sha256 -protocol -method -trust -timeout -ca_pem} {
        lappend values [dict get $options $key]
    }
    package require bigip::native 1.0
    return [::bigip::_adaptor observe_http_probe $endpoint $authority $vantage $scope_revision {*}$values]
}
