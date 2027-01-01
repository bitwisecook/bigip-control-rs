# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

proc require {condition message} {
    if {![uplevel 1 [list expr $condition]]} {error $message}
}

proc expect {class code script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $code"}
    if {[lrange [dict get $options -errorcode] 0 2] ne [list BIGIP $class $code]} {
        return -options $options $message
    }
}

require {$argc == 3 && $::env(PATH) eq {}} "expected endpoint and two PEM roots with an empty PATH"
lassign $argv endpoint roots unrelated
set before [clock seconds]
set named [::bigip::tls probe_handshake $endpoint localhost -ca_pem $roots]
set fallback [::bigip::tls probe_handshake $endpoint localhost -sni omit -ca_pem $roots -timeout 3000]
require {[dict get $named sni] eq "named" && [dict get $fallback sni] eq "omit"} "unexpected SNI mode"
foreach observation [list $named $fallback] {
    require {[dict get $observation endpoint] eq $endpoint} "unexpected endpoint"
    require {[dict get $observation verification_name] eq "localhost"} "unexpected verification name"
    set seconds [dict get $observation started_at seconds]
    set nanos [dict get $observation started_at nanoseconds]
    require {$seconds >= $before && $seconds <= [clock seconds]} "unexpected observation time"
    require {$nanos >= 0 && $nanos < 1000000000} "unexpected observation nanoseconds"
}
set leaf [dict get $named leaf_der]
set rootset [dict get $named trust_roots_sha256]
require {[string length $leaf] > 0 && $leaf eq [dict get $fallback leaf_der]} "invalid serving leaf"
require {[string length $rootset] == 32 && $rootset eq [dict get $fallback trust_roots_sha256]} "invalid trust fingerprint"
# Copy-on-write Tcl results must stay independent of the retained observation.
dict set fallback leaf_der test
require {[dict get $named leaf_der] eq $leaf} "another result changed the named observation"

expect INTEGRITY bigip.transport.certificate {
    ::bigip::tls probe_handshake $endpoint wrong.example -sni omit -ca_pem $roots
}
expect INTEGRITY bigip.transport.certificate {
    ::bigip::tls probe_handshake $endpoint localhost -sni omit -ca_pem $unrelated
}
expect INVALID bigip.tcl.argument {
    ::bigip::tls probe_handshake $endpoint localhost -sni o -ca_pem $roots
}
expect INVALID bigip.tcl.argument {
    ::bigip::tls probe_handshake $endpoint localhost -ca_pem $roots -timeout 0
}
expect INVALID bigip.tcl.argument {
    ::bigip::tls probe_handshake $endpoint "localhost\u0000other" -ca_pem $roots
}
# The listener has a TCP backlog but no TLS responder.
set listener [socket -server {apply {{channel address port} {close $channel}}} -myaddr 127.0.0.1 0]
try {
    set stalled 127.0.0.1:[lindex [fconfigure $listener -sockname] end]
    expect DEADLINE bigip.tls.probe-timeout {
        ::bigip::tls probe_handshake $stalled localhost -ca_pem $roots -timeout 100
    }
} finally {
    close $listener
}

fconfigure stdout -translation binary
puts -nonewline $rootset
puts -nonewline $leaf
