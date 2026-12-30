# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

proc require {condition message} {
    if {![uplevel 1 [list expr $condition]]} {error $message}
}

proc expect {code script} {
    if {[catch {uplevel 1 $script} message options] != 1} {error "expected $code"}
    if {[lrange [dict get $options -errorcode] 0 [expr {[llength $code] - 1}]] ne $code} {
        return -options $options $message
    }
    return $message
}

proc attribute {sni member digest socket evidence} {
    set ::borrowed $socket
    require {[$socket remaining] > 0} "missing borrowed deadline"
    require {[dict get $evidence observation sni] eq $sni} "unexpected SNI mode"
    require {[dict get $evidence observation verification_name] eq "localhost"} "unexpected verified name"
    set local [dict get $evidence local]
    set peer [dict get $evidence peer]
    require {[dict get $local port] != [dict get $peer port]} "unexpected live socket tuple"
    require {"[dict get $peer ip]:[dict get $peer port]" eq $::endpoint} "unexpected peer address"
    return [dict create member $member selector_digest $digest]
}

proc unknown {socket evidence} {
    return {}
}

proc refused {socket evidence} {
    rename $socket ::renamed_tls_socket
    if {[info exists ::env(BIGIP_TCL_BAD_ATTRIBUTION)]} {
        return [dict create member lab2 wrong_field evidence]
    }
    return -code error -errorcode {FIXTURE ATTRIBUTION REFUSED} "attribution refused"
}

proc unexpected {args} {
    error "attribution must not run"
}

require {$argc == 3 && $::env(PATH) eq {}} "expected endpoint and two PEM roots with an empty PATH"
lassign $argv endpoint roots unrelated
set trust [::bigip::Adaptor tls_serving_trust_revision $roots]
set now [clock seconds]
set scope [string repeat 1 64]
set digest [string repeat 2 64]
set named [dict create member lab2 listener /Common/shop selector irule selector_object /Common/choose server_name localhost]
set fallback [dict create member lab2 listener /Common/shop selector default-profile]
set paths [list $named $fallback]
set wrong [dict create serial 2 sha256 [string repeat 0 64]]
set required [lmap path $paths {
    dict create path $path selector_digest $digest verification_name localhost trust_revision $trust
}]
set request [dict create generation order-1 scope_revision $scope expected_leaf $wrong required $required \
    evidence_not_before $now leaf_expires_at [expr {$now + 60}] max_evidence_age 60]
set options [list -ca_pem $roots -timeout 3000]
set proofs {}
foreach path $paths sni {named omit} {
    set proof [::bigip::Adaptor observe_tls_serving $request $path $endpoint [list attribute $sni lab2 $digest] {*}$options]
    require {[dict get $proof path] eq $path && [dict get $proof serving_member] eq "lab2"} "scope lost"
    require {[dict get $proof selector_digest] eq $digest} "selector evidence lost"
    require {[dict get $proof verified_name] eq "localhost" && [dict get $proof trust_revision] eq $trust} "trust evidence lost"
    require {[dict get $proof chain_verified] && [dict get $proof fresh_handshake]} "handshake evidence lost"
    require {[dict get $proof leaf serial] eq "2"} "wrong leaf serial"
    require {[dict get $proof observed_at] >= $now && [dict get $proof observed_at] <= [clock seconds]} "wrong observation time"
    require {[info commands $borrowed] eq {}} "borrowed socket command survived"
    lappend proofs $proof
}

proc verify {request paths digest expected_leaf proofs} {
    set time [clock seconds]
    set configured [lmap path $paths {dict create path $path observed_at $time selector_digest $digest leaf $expected_leaf}]
    set inventory [dict create scope_revision [dict get $request scope_revision] complete 1 selections $configured]
    return [::bigip::Adaptor verify_tls_rollout [dict replace $request expected_leaf $expected_leaf] $inventory $proofs $time]
}

set leaf [dict get [lindex $proofs 0] leaf]
set held [verify $request $paths $digest $wrong $proofs]
require {![dict get $held complete]} "wrong served leaf did not hold"
foreach row [dict get $held selections] {
    require {[dict get $row status] eq "wrong-served-leaf"} "wrong served leaf was misclassified"
}
set verified [verify $request $paths $digest $leaf $proofs]
require {[dict get $verified complete]} "matching fresh receipts did not verify"
set missing [::bigip::Adaptor observe_tls_serving $request $named $endpoint unknown {*}$options]
require {![dict exists $missing serving_member] && ![dict exists $missing selector_digest]} "unknown attribution was invented"
set held [verify $request $paths $digest $leaf [lreplace $proofs 0 0 $missing]]
require {[dict get [lindex [dict get $held selections] 0] status] eq "unverified-member"} "unknown member did not hold"

if {[info exists ::env(BIGIP_TCL_BAD_ATTRIBUTION)]} {
    expect {BIGIP INVALID bigip.tcl.argument} {
        ::bigip::Adaptor observe_tls_serving $request $fallback $endpoint refused {*}$options
    }
} else {
    set message [expect {FIXTURE ATTRIBUTION REFUSED} {
        ::bigip::Adaptor observe_tls_serving $request $fallback $endpoint refused {*}$options
    }]
    require {$message eq "attribution refused"} "callback error text changed"
}
require {[info commands ::renamed_tls_socket] eq {}} "renamed borrowed socket command survived"
expect {BIGIP INTEGRITY bigip.transport.certificate} {
    ::bigip::Adaptor observe_tls_serving $request $fallback $endpoint unexpected -ca_pem $unrelated
}
expect {BIGIP INVALID bigip.c.argument} {
    ::bigip::Adaptor observe_tls_serving $request [dict replace $named member lab3] $endpoint unexpected {*}$options
}
expect {BIGIP INVALID bigip.tcl.argument} {
    ::bigip::Adaptor observe_tls_serving $request $named $endpoint {} {*}$options
}
expect {BIGIP INVALID bigip.tcl.argument} {
    ::bigip::Adaptor observe_tls_serving $request $named $endpoint unexpected -ca_pem $roots -timeout 0
}

puts $trust
puts [dict get $leaf sha256]
