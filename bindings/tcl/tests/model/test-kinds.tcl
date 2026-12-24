# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The commands of the kinds of the catalogue, over the fixture device. It mirrors
# bindings/python/tests/model/test_kinds.py.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::kinds_test {
    variable pool /P/checkout
    variable web1 /P/web1:8443
    variable web2 /P/web2:8443
}

proc ::kinds_test::same {found expected {what value}} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

# Runs a script that must fail with an -errorcode that starts with `prefix`. Returns the options.
proc ::kinds_test::refused {prefix script} {
    if {![catch {uplevel 1 $script} message options]} {
        error "expected $prefix, but the script succeeded"
    }
    set code [dict get $options -errorcode]
    if {[lrange $code 0 [llength $prefix]-1] ne $prefix} {
        error "expected $prefix, not $code: $message"
    }
    return $options
}

# Runs a script with a fixture device and its adaptor: `lab`, `device` and `key` are set.
proc ::kinds_test::with_fixture {script} {
    variable pool
    variable web1
    variable web2
    upvar 1 lab lab device device key key
    set lab [::bigip::FixtureDevice new $pool [dict create $web1 2 $web2 3]]
    set connection [::bigip::Connection fixture $lab]
    set adaptor [::bigip::Adaptor open [dict create east-a [::bigip::RestDriver new $connection]]]
    $connection destroy
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]
        uplevel 1 $script
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

proc ::kinds_test::a_command_reads_typed_fields_of_an_observation {} {
    variable pool
    variable web1
    variable web2
    with_fixture {
        set view [$device load -keys [list $key]]
        set observation [dict get $view objects $key]
        # The first use of a command loads its module.
        set Pool ::bigip::model::ltm::Pool
        same [$Pool name $observation] $pool name
        same [$Pool key $observation] $key key
        same [$Pool load_balancing_mode $observation] round-robin mode
        same [$Pool description $observation] {} description
        same [$Pool field_state $observation description] unset "description state"
        set members [$Pool members $observation]
        same [lsort [dict keys $members]] [list $web1 $web2] members
        set PoolMembers ::bigip::model::ltm::PoolMembers
        same [$PoolMembers ratio [dict get $members $web1]] 2 "ratio of web1"
        same [$PoolMembers ratio [dict get $members $web2]] 3 "ratio of web2"
        same [$PoolMembers node [dict get $members $web1]] /P/web1 node
        same [dict keys [::bigip::model::all_in $Pool $view]] [list $pool] all_in
    }
}

proc ::kinds_test::a_field_that_the_load_did_not_read_is_an_error_not_empty {} {
    with_fixture {
        set observation [dict get [$device load -keys [list $key]] objects $key]
        same [::bigip::model::ltm::Pool field_state $observation traffic-acceleration-status] unread "traffic-acceleration-status state"
        set options [refused {BIGIP INVALID bigip.view.not-loaded} {
            ::bigip::model::ltm::Pool traffic_acceleration_status $observation
        }]
        same [dict get [lindex [dict get $options -errorcode] 3] retry] refresh retry
    }
}

proc ::kinds_test::a_command_refuses_an_observation_or_a_key_of_another_kind {} {
    with_fixture {
        set observation [dict get [$device load -keys [list $key]] objects $key]
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::model::ltm::Virtual name $observation}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::model::ltm::Virtual description {}}
        set tx [$device transaction]
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::model::ltm::VirtualEdit description $tx $key x}
        # A misspelt field is an error, and so is a prefix of a field.
        refused {TCL LOOKUP SUBCOMMAND} {::bigip::model::ltm::Pool descripton $observation}
        refused {TCL LOOKUP SUBCOMMAND} {::bigip::model::ltm::Pool desc $observation}
    }
}

proc ::kinds_test::an_edit_command_sets_and_clears_through_the_transaction {} {
    variable pool
    variable web1
    variable web2
    with_fixture {
        set tx [$device transaction]
        set PoolEdit ::bigip::model::ltm::PoolEdit
        $PoolEdit members $tx $key $web1 ratio 7
        $PoolEdit members $tx $key $web2 clear_ratio
        refused {BIGIP INVALID bigip.tcl.argument} {$PoolEdit members $tx $key $web1 ratio seven}
        refused {BIGIP INVALID bigip.tcl.argument} {$PoolEdit members $tx $key $web1 no_such_field 1}
        same [[$tx commit] committed] 1 committed
        same [$lab ratio $pool $web1] 7 "ratio of web1"
        same [$lab ratio $pool $web2] 1 "ratio of web2"
    }
}

proc ::kinds_test::an_edit_of_a_pool_field_is_in_the_preview {} {
    # The fixture device writes only members, so this checks the preview.
    with_fixture {
        set tx [$device transaction]
        # A text field keeps a decimal text as text.
        ::bigip::model::ltm::PoolEdit description $tx $key 123
        $tx load
        set changes [dict get [$tx preview] changes]
        same [llength $changes] 1 changes
        same [dict get [lindex $changes 0] path] description path
        same [dict get [lindex $changes 0] value] 123 value
    }
}

proc ::kinds_test::a_field_that_the_device_sets_has_no_edit {} {
    set reads [dict keys [namespace ensemble configure ::bigip::model::ltm::Virtual -map]]
    set edits [dict keys [namespace ensemble configure ::bigip::model::ltm::VirtualEdit -map]]
    if {"fw_active" ni $reads || "fw_active" in $edits} {
        error "fw_active is in the reads and not in the edits"
    }
    set edits [dict keys [namespace ensemble configure ::bigip::model::ltm::PoolEdit -map]]
    if {"load_balancing_mode" ni $edits || "clear_load_balancing_mode" ni $edits} {
        error "the edit of a pool has no load_balancing_mode"
    }
    same [list [::bigip::model::ltm::Pool kind] [::bigip::model::ltm::PoolEdit kind]] {ltm/pool ltm/pool} kinds
    same [::bigip::model::ltm::Pool access] manage access
}

proc ::kinds_test::every_module_loads {} {
    if {![string match sha256:* [::bigip::model::catalogue]]} {
        error "no digest of the catalogue"
    }
    foreach module [::bigip::model::modules] {
        foreach command [::bigip::model::require $module] {
            if {[namespace which $command] eq {}} {
                error "$command is not a command"
            }
        }
    }
    refused {BIGIP INVALID bigip.tcl.argument} {::bigip::model::require no_such_module}
}

::kinds_test::a_command_reads_typed_fields_of_an_observation
::kinds_test::a_field_that_the_load_did_not_read_is_an_error_not_empty
::kinds_test::a_command_refuses_an_observation_or_a_key_of_another_kind
::kinds_test::an_edit_command_sets_and_clears_through_the_transaction
::kinds_test::an_edit_of_a_pool_field_is_in_the_preview
::kinds_test::a_field_that_the_device_sets_has_no_edit
::kinds_test::every_module_loads
puts "Tcl [info patchlevel]: model kinds verified"
