# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The classes of the kinds of the catalogue, over the fixture device. It mirrors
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
        set key [$device ref ltm/pool $pool]
        uplevel 1 $script
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

proc ::kinds_test::an_object_has_a_method_for_each_field {} {
    variable pool
    variable web1
    variable web2
    with_fixture {
        set view [$device load -keys [list $key]]
        # The first use of a class builds it.
        set object [$view get ltm::Pool $pool]
        same [info object class $object] ::bigip::model::ltm::Pool class
        same [$view get ltm/pool $pool] $object "the object of a kind"
        same [list [$object name] [$object kind] [$object ref]] [list $pool ltm/pool $key] identity
        same [$object load_balancing_mode] round-robin mode
        same [$object description] {} description
        same [$object field_state description] unset "description state"
        set members [$object members]
        same [lsort [dict keys $members]] [list $web1 $web2] members
        same [[dict get $members $web1] ratio] 2 "ratio of web1"
        same [[dict get $members $web1] parent] $object parent
        same [[dict get $members $web1] names node] /P/web1 "name of the node"
        same [[dict get $members $web1] endpoint] {} "endpoint of a member without an address"
        same [$view all ltm::Pool] [list $object] all
        same [$view objects] [list $object] objects
        set member [dict get $members $web1]
        $view destroy
        same [list [info object isa object $object] [info object isa object $member]] {0 0} "objects of a destroyed view"
    }
}

proc ::kinds_test::a_field_that_the_load_did_not_read_is_an_error_not_empty {} {
    variable pool
    with_fixture {
        set view [$device load -keys [list $key]]
        set object [$view get ltm::Pool $pool]
        same [$object field_state traffic_acceleration_status] unread "state"
        refused {BIGIP INVALID bigip.view.not-loaded} {$object traffic_acceleration_status}
        # So is a kind that the load did not read.
        refused {BIGIP INVALID bigip.view.not-loaded} {$view all ltm::Virtual}
        refused {BIGIP INVALID bigip.view.not-loaded} {$view find ltm::Virtual /P/web}
        refused {BIGIP INVALID bigip.view.part} {$view all ltm::PoolMember}
    }
}

proc ::kinds_test::a_wrong_name_is_an_error {} {
    variable pool
    with_fixture {
        set view [$device load -keys [list $key]]
        # The load read one pool only, so the view does not know if another one is there.
        refused {BIGIP INVALID bigip.view.not-loaded} {$view find ltm::Pool /P/none}
        set object [$view get ltm::Pool $pool]
        # A misspelt field is an error, and so is a prefix of a field.
        refused {TCL LOOKUP METHOD descripton} {$object descripton}
        refused {TCL LOOKUP METHOD desc} {$object desc}
        refused {TCL WRONGARGS} {$object description x}
        refused {TCL LOOKUP FIELD descripton} {$object names descripton}
        refused {BIGIP INVALID bigip.tcl.argument} {$object names description}
        refused {BIGIP INVALID bigip.tcl.argument} {$view get ltm::NoSuchClass x}
        refused {BIGIP INVALID bigip.tcl.argument} {$device load -kinds ltm::NoSuchClass}
    }
}

proc ::kinds_test::an_edit_changes_the_object_through_the_transaction {} {
    variable pool
    variable web1
    variable web2
    with_fixture {
        set view [$device load -keys [list $key]]
        set object [$view get ltm::Pool $pool]
        set tx [$device transaction]
        set edit [$tx edit $object]
        [$edit part members $web1] configure -ratio 7
        [$edit part members $web2] clear ratio
        refused {BIGIP INVALID bigip.tcl.argument} {[$edit part members $web1] configure -ratio seven}
        refused {TCL LOOKUP FIELD} {[$edit part members $web1] configure -no_such_field 1}
        refused {BIGIP INVALID bigip.tcl.argument} {$edit configure -members {}}
        refused {BIGIP INVALID bigip.tcl.argument} {$edit part description x}
        same [[$tx commit] committed] 1 committed
        same [$lab ratio $pool $web1] 7 "ratio of web1"
        same [$lab ratio $pool $web2] 1 "ratio of web2"

        set tx [$device transaction]
        set edit [$tx edit $object]
        set web3 [$edit add members /P/web3:8443 -ratio 5]
        same [$web3 ref] [list ltm/pool/members /P/web3:8443 $key] "ref of a new part"
        $edit remove members $web2
        $tx commit
        same [$lab ratio $pool /P/web3:8443] 5 "ratio of web3"
        set view [$device load -keys [list $object]]
        same [lsort [dict keys [[$view get ltm::Pool $pool] members]]] [list $web1 /P/web3:8443] "members after a remove"
    }
}

proc ::kinds_test::changes_of {device script} {
    set tx [$device transaction]
    set edit [$tx edit {ltm/pool /P/checkout}]
    eval $script
    $tx load
    return [lmap change [dict get [$tx preview] changes] {list [lindex [dict get $change path] 0] [dict get $change value]}]
}

proc ::kinds_test::an_edit_takes_typed_values {} {
    # The fixture device writes only members, so this checks the preview.
    with_fixture {
        # A text field keeps a decimal text as text, and a Boolean becomes the word of the device.
        same [lsort [changes_of $device {$edit configure -description 123 -allow_nat false -min_active_members 2}]] \
            {{allow-nat no} {description 123} {min-active-members 2}} changes
        same [changes_of $device {$edit configure -monitor [::bigip::model::at_least 1 /Common/http /Common/tcp]}] \
            {{monitor {min 1 of { /Common/http /Common/tcp }}}} "at least one monitor"
        # One wrong value refuses the whole configure.
        same [changes_of $device {
            catch {$edit configure -description x -allow_nat perhaps}
            $edit configure -min_active_members 1
        }] {{min-active-members 1}} "a refused configure"
    }
}

proc ::kinds_test::a_link_takes_an_object_of_its_kind {} {
    variable pool
    with_fixture {
        set object [[$device load -keys [list $key]] get ltm::Pool $pool]
        set tx [$device transaction]
        set edit [$tx create ltm::Virtual /P/new -default_pool $object -rules {/P/one /P/two}]
        same [$edit ref] {ltm/virtual /P/new} "ref of a new object"
        refused {BIGIP INVALID bigip.tcl.argument} {$edit configure -rules [list $object]}
        same {default_pool} [lsearch -inline [$edit fields] default_pool] fields
    }
}

proc ::kinds_test::a_class_tells_what_the_catalogue_knows {} {
    set Pool [::bigip::model::class ltm::Pool]
    same [list [$Pool kind] [$Pool access]] {ltm/pool manage} "kind and access"
    same [$Pool words allow_nat] {yes no} words
    set Virtual [::bigip::model::class ltm::Virtual]
    if {"fw_active" ni [$Virtual fields]} {error "a virtual server has no fw_active"}
    if {"default_pool" ni [info class methods $Virtual]} {error "a virtual server has no method default_pool"}
    with_fixture {
        # A program cannot change a field that the device sets.
        set edit [[$device transaction] edit {ltm/virtual /P/web}]
        if {"fw_active" in [$edit fields]} {error "an edit has fw_active"}
        refused {BIGIP INVALID bigip.tcl.argument} {$edit configure -fw_active x}
        refused {BIGIP INVALID bigip.tcl.argument} {[$device transaction] edit {cli/history x}}
    }
}

proc ::kinds_test::every_class_builds {} {
    if {![string match sha256:* [::bigip::model::catalogue]]} {
        error "no digest of the catalogue"
    }
    foreach module [::bigip::model::modules] {
        foreach class [::bigip::model::classes $module] {
            same [::bigip::model::class $class] $class class
            same [::bigip::model::class [$class kind]] $class "class of a kind"
        }
    }
    refused {BIGIP INVALID bigip.tcl.argument} {::bigip::model::classes no_such_module}
}

foreach test [lsort [info procs ::kinds_test::*]] {
    if {[info args $test] eq {} } {$test}
}
unset test
puts "Tcl [info patchlevel]: model kinds verified"
