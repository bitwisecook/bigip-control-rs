# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

namespace eval ::bigip::tls {
    namespace export probe_handshake inspect_handshake
    namespace ensemble create
}

# One fresh verified handshake. A literal endpoint and the verified DNS name are separate.
proc ::bigip::tls::probe_handshake {endpoint verification_name args} {
    set options [::bigip::_options $args {-sni named -ca_pem {} -timeout 3000}]
    package require bigip::native 1.0
    return [::bigip::_adaptor probe_tls_handshake $endpoint $verification_name \
        [dict get $options -sni] [dict get $options -ca_pem] [dict get $options -timeout]]
}

# Run a command prefix with the borrowed socket command and owned evidence.
proc ::bigip::tls::inspect_handshake {endpoint verification_name inspector args} {
    set options [::bigip::_options $args {-sni named -ca_pem {} -timeout 3000}]
    package require bigip::native 1.0
    return [::bigip::_adaptor inspect_tls_handshake $endpoint $verification_name \
        [dict get $options -sni] [dict get $options -ca_pem] [dict get $options -timeout] $inspector]
}
