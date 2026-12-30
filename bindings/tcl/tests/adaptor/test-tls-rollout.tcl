# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0
package require json
package require sha256

namespace eval ::tls_rollout_test {
    variable name checkout.fixture.example
    variable fixtures [file normalize [file join [file dirname [info script]] .. .. .. .. fixtures]]
    if {[info exists ::env(BIGIP_FIXTURES)]} {set fixtures $::env(BIGIP_FIXTURES)}
}

proc ::tls_rollout_test::same {actual expected message} {
    if {$actual ne $expected} {error "$message: expected $expected, found $actual"}
}

proc ::tls_rollout_test::fixture {file} {
    variable fixtures
    set channel [open [file join $fixtures tls $file] r]
    try {
        return [::json::json2dict [read $channel]]
    } finally {
        close $channel
    }
}

proc ::tls_rollout_test::digest {value} {
    return [::sha2::sha256 -hex $value]
}

# The handoff supplies the serials and observation times. Other proof inputs are synthetic.
proc ::tls_rollout_test::leaf {serial} {
    return [dict create serial $serial sha256 [digest $serial]]
}

proc ::tls_rollout_test::path {target} {
    variable name
    set kind [dict get $target selector]
    set result [dict create member [dict get $target device_id] listener [dict get $target virtual_server]]
    switch -- $kind {
        sni {dict set result server_name $name}
        no-sni {set kind default-profile}
        irule {
            dict set result selector_object /Common/fixture
            dict set result server_name $name
        }
        default {error "unexpected fixture selector: $kind"}
    }
    dict set result selector $kind
    return $result
}

proc ::tls_rollout_test::revision {stage} {
    set revision [dict get $stage coverage inventory_revision]
    same [string range $revision 0 8] scope-v1: "inventory revision format"
    return [string range $revision 9 end]
}

proc ::tls_rollout_test::times {stage epoch} {
    return [lmap proof [dict get $stage proofs] {expr {$epoch + [dict get $proof observed_at]}}]
}

proc ::tls_rollout_test::input {record stage {epoch 0}} {
    variable name
    set generation [dict get $record replacement_serial]
    set trust [digest "fixture trust policy"]
    set held [dict get $record held]
    set verified [dict get $record verified]
    set required [lmap target [dict get $record initial_selectors] {
        dict create path [path $target] selector_digest [digest [dict get $target selector]]             verification_name $name trust_revision $trust
    }]
    set request [dict create generation $generation scope_revision [revision $held] expected_leaf [leaf $generation]         evidence_not_before [::tcl::mathfunc::min {*}[times $held $epoch]]         leaf_expires_at [expr {[::tcl::mathfunc::max {*}[times $verified $epoch]] + 1}] max_evidence_age 120 required $required]
    set scope [revision $stage]
    set configured {}
    set proofs {}
    foreach row [dict get $stage proofs] {
        set target [dict get $row selector]
        set path [path $target]
        set at [expr {$epoch + [dict get $row observed_at]}]
        set selector [digest [dict get $target selector]]
        lappend configured [dict create path $path observed_at $at selector_digest $selector             leaf [leaf [dict get $row configured_serial]]]
        lappend proofs [dict create path $path generation $generation scope_revision $scope             serving_member [dict get $path member] observed_at $at fresh_handshake 1             leaf [leaf [dict get $row served_serial]] selector_digest $selector chain_verified 1             trust_revision $trust verified_name $name]
    }
    set inventory [dict create scope_revision $scope complete 1 selections $configured]
    return [list $request $inventory $proofs [::tcl::mathfunc::max {*}[times $stage $epoch]]]
}

proc ::tls_rollout_test::replay {record count} {
    if {![dict get $record one_recovered_order]} {error "fixture must have one recovered order"}
    set held [::bigip::Adaptor verify_tls_rollout {*}[input $record [dict get $record held]]]
    same [dict get $held complete] 0 "hold"
    same [dict get $held scope_holds] {} "scope holds"
    same [llength [dict get $held selections]] $count "selection count"
    set failed [lmap item [dict get $held selections] {
        if {[dict get $item status] eq "verified"} continue
        list [dict get $item path member] [dict get $item path selector] [dict get $item status]
    }]
    same $failed {{lab2 irule wrong-served-leaf}} "served leaf mismatch"

    lassign [input $record [dict get $record verified] 9223372036854775808] request inventory proofs now
    set verified [::bigip::Adaptor verify_tls_rollout $request $inventory $proofs $now]
    same [dict get $verified complete] 1 "complete"
    same [dict get $verified evaluated_at] $now "unsigned evaluation time"
    same [dict get $verified reviewed_scope_revision] [dict get $request scope_revision] "reviewed revision"
    same [dict get $verified observed_scope_revision] [dict get $inventory scope_revision] "observed revision"
    set defaults 0
    foreach item [dict get $verified selections] {
        same [dict get $item status] verified "path result"
        if {[dict get $item path selector] eq "default-profile"} {
            incr defaults
            same [dict exists $item path server_name] 0 "no SNI on default selection"
        }
    }
    same $defaults [expr {$count - 4}] "default selections"
    set end [::bigip::Adaptor verify_tls_rollout $request $inventory $proofs 18446744073709551615]
    same [dict get $end evaluated_at] 18446744073709551615 "maximum unsigned evaluation time"
    if {"outside-validity" ni [dict get $end scope_holds]} {error "maximum time must be outside validity"}
}

proc ::tls_rollout_test::check_invalid {command} {
    if {![catch {uplevel 1 $command} message options]} {error "malformed evidence accepted"}
    same [lrange [dict get $options -errorcode] 0 1] {BIGIP INVALID} "typed TLS error"
}

proc ::tls_rollout_test::scope_and_errors {record} {
    lassign [input $record [dict get $record verified]] request inventory proofs now
    set held [::bigip::Adaptor verify_tls_rollout $request [dict replace $inventory complete 0]         [lmap proof $proofs {
            if {[dict get $proof path selector] eq "default-profile"} continue
            set proof
        }] $now]
    same [dict get $held scope_holds] incomplete-inventory "held inventory"
    set missing [lsearch -all -exact [lmap row [dict get $held selections] {dict get $row status}] missing-handshake]
    same [llength $missing] 2 "missing default handshakes"

    foreach value {-1 18446744073709551616 10.5} {
        check_invalid [list ::bigip::Adaptor verify_tls_rollout $request $inventory $proofs $value]
    }
    set bad $request
    dict set bad expected_leaf sha256 wrong
    check_invalid [list ::bigip::Adaptor verify_tls_rollout $bad $inventory $proofs $now]
    set bad [dict replace $request generation "order\u0000other"]
    check_invalid [list ::bigip::Adaptor verify_tls_rollout $bad $inventory $proofs $now]
    check_invalid [list ::bigip::Adaptor verify_tls_rollout [dict remove $request generation] $inventory $proofs $now]
}

::tls_rollout_test::replay [::tls_rollout_test::fixture fleet-renewal-evidence.json] 4
set ::tls_rollout_test::defaults [::tls_rollout_test::fixture fleet-default-sni-evidence.json]
::tls_rollout_test::replay $::tls_rollout_test::defaults 6
::tls_rollout_test::scope_and_errors $::tls_rollout_test::defaults
puts "Tcl [info patchlevel]: fleet TLS rollout replays, unsigned time and input errors verified"
