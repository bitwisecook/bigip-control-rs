# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The adaptor layer in Tcl: an adaptor, a device, a load, and a transaction with its run and
# outcome, over the fixture device. It mirrors the C test in bindings/c/tests/adaptor/adaptor_test.c.
#
# This file has the helpers and the tests of the adaptor and its handles. test-device.tcl,
# test-transaction.tcl, test-connection.tcl, test-driver.tcl, test-as3.tcl, test-onboarding.tcl and
# test-cache.tcl have the tests of each type. This file runs all of them.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::adaptor_test {
    variable pool /P/checkout
    variable web1 /P/web1:8443
    variable web2 /P/web2:8443
    variable calls 0
}

proc ::adaptor_test::same {found expected {what value}} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

# Runs a script that must fail with an -errorcode that starts with `prefix`. Returns the options.
proc ::adaptor_test::refused {prefix script} {
    if {![catch {uplevel 1 $script} message options]} {
        error "expected $prefix, but the script succeeded"
    }
    set code [dict get $options -errorcode]
    if {[lrange $code 0 [llength $prefix]-1] ne $prefix} {
        error "expected $prefix, not $code: $message"
    }
    return $options
}

proc ::adaptor_test::fixture {} {
    variable pool
    variable web1
    variable web2
    return [::bigip::FixtureDevice new $pool [dict create $web1 2 $web2 1]]
}

# A REST driver over a connection. The driver keeps its own copy, so the connection goes.
proc ::adaptor_test::rest_over {connection} {
    try {
        return [::bigip::RestDriver new $connection]
    } finally {
        $connection destroy
    }
}

# The iControl REST of the fixture.
proc ::adaptor_test::fixture_driver {lab} {
    return [rest_over [::bigip::Connection fixture $lab]]
}

# A REST driver through an exchange in Tcl with the command and the options of the exchange.
proc ::adaptor_test::exchange_driver {command args} {
    return [rest_over [::bigip::Connection exchange [::bigip::Exchange new $command {*}$args]]]
}

# Opens the adaptor of the fixture. The adaptor takes a copy of the driver, so the driver goes.
proc ::adaptor_test::open_fixture {lab args} {
    set driver [fixture_driver $lab]
    try {
        return [::bigip::Adaptor open [dict create east-a $driver] {*}$args]
    } finally {
        $driver destroy
    }
}

# An interpreter that is deleted frees its handles, also with an exchange in Tcl.
proc ::adaptor_test::a_deleted_interpreter_frees_its_handles {} {
    set child [interp create]
    try {
        $child eval [list set auto_path $::auto_path]
        $child eval {
            package require bigip::binding 2.0
            set lab [::bigip::FixtureDevice new /P/checkout {/P/web1:8443 2}]
            proc send {request} {$::lab answer $request}
            set connection [::bigip::Connection exchange [::bigip::Exchange new send]]
            set adaptor [::bigip::Adaptor open [dict create east-a [::bigip::RestDriver new $connection]]]
            set device [$adaptor device east-a]
            set tx [$device transaction]
            $tx set [$device ref ltm/pool /P/checkout] {members /P/web1:8443 ratio} 3
            $tx commit
        }
    } finally {
        interp delete $child
    }
}

foreach part {device transaction connection driver as3 onboarding cache} {
    source [file join [file dirname [info script]] test-$part.tcl]
}
unset part

set ::adaptor_test::root [file normalize [file join [file dirname [info script]] .. .. .. ..]]
::adaptor_test::a_load_gives_a_typed_view
::adaptor_test::a_transaction_commits_and_reverts
::adaptor_test::a_named_entry_is_added_or_deleted
::adaptor_test::edits_converge_pending_and_a_stored_preview
::adaptor_test::each_edit_and_each_wait
::adaptor_test::a_prepared_transaction_switches_on_commit_or_stops
::adaptor_test::an_owner_that_traffic_uses_changes_by_copy_or_in_place
::adaptor_test::a_list_of_drivers_reads_and_writes_through_its_first_driver
::adaptor_test::a_composed_cache_answers_only_kept_loads
::adaptor_test::a_kept_answer_serves_a_load
::adaptor_test::names_use_the_cache_on_request
::adaptor_test::a_write_never_uses_a_kept_answer
::adaptor_test::a_recovery_behind_a_cache_reads_from_the_device
::adaptor_test::caches_and_ordered_drivers_nest
::adaptor_test::a_name_belongs_to_a_real_driver
::adaptor_test::a_driver_takes_its_options
::adaptor_test::a_routed_driver_keeps_its_bare_primary_and_bound_carriers
::adaptor_test::bash_routes_keep_the_native_ssh_binding $::adaptor_test::root
::adaptor_test::statistics_use_a_view_and_the_configured_tmctl_driver
::adaptor_test::scoped_persistence_counts_use_the_protected_driver
::adaptor_test::a_connection_takes_the_credentials_of_the_providers
::adaptor_test::an_archive_resolves_its_passphrase_only_for_an_encrypted_read [file dirname [file dirname [file dirname [file dirname [file dirname [file normalize [info script]]]]]]]
::adaptor_test::a_deleted_interpreter_frees_its_handles
::adaptor_test::an_exchange_in_tcl_carries_a_secret
::adaptor_test::the_inputs_of_an_iapp_give_a_warning
::adaptor_test::an_as3_comparison_shows_the_objects $::adaptor_test::root
::adaptor_test::the_reads_of_onboarding $::adaptor_test::root
::adaptor_test::a_secret_write_example_uses_the_native_transaction $::adaptor_test::root
::adaptor_test::a_limit_ends_a_held_wait_and_not_the_run
::adaptor_test::an_interp_cancel_ends_a_wait
::adaptor_test::an_adoption_is_a_claim_in_the_journal_and_writes_nothing
::adaptor_test::a_claim_blocks_another_owner_until_it_is_relinquished
::adaptor_test::an_adoption_needs_the_object_as_reviewed
::adaptor_test::an_archive_is_a_driver $::adaptor_test::root
source [file join [file dirname [info script]] test-certificate-expiry.tcl]
source [file join [file dirname [info script]] test-tls-rollout.tcl]
puts "Tcl [info patchlevel]: adaptor layer verified"
