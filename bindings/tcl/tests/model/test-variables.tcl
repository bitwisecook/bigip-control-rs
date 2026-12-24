# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The value of a database variable in its own type. It mirrors
# bindings/python/tests/model/test_variables.py.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::variables_test {}

proc ::variables_test::same {found expected {what value}} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

# The view of the variables of a saved configuration.
proc ::variables_test::load {connection format} {
    set driver [::bigip::ArchiveDriver new $connection -format $format]
    return [[[::bigip::Adaptor open [dict create saved $driver]] device saved] load -kinds sys::Db]
}

proc ::variables_test::each_value_and_default_has_its_own_type {view} {
    same [[$view get sys::Db lab.switch] value] enable
    foreach {name value default} {
        lab.switch 1 0
        lab.color green blue
        lab.count 17 -1
        lab.large 7 18446744073709551615
    } {
        set variable [$view get sys::Db $name]
        same [$variable typed_value] $value "$name value"
        same [$variable typed_default] $default "$name default"
        same [$variable is_outside_range] [expr {$name eq "lab.count"}] "$name outside"
        same [$variable is_default_outside_range] 0 "$name default outside"
    }
    set variable [$view get sys::Db lab.address]
    set address [$variable typed_value]
    same [list [$address address] [$address route_domain]] {192.0.2.1 2} address
    same [$variable typed_value] $address "the same address object"
    same [$variable typed_default] {} "address default"
}

proc ::variables_test::the_device_gives_the_range {view} {
    same [[$view get sys::Db lab.color] permits] \
        {type words words {blue green} min {} max {} text {one of blue, green}} color
    set count [[$view get sys::Db lab.count] permits]
    same [list [dict get $count type] [dict get $count min] [dict get $count max]] {integer -1 16} count
    same [dict get [[$view get sys::Db lab.large] permits] max] {} large
    same [dict get [[$view get sys::Db lab.address] permits] type] address address
}

proc ::variables_test::the_value_of_a_secret_is_an_error_without_the_value {view} {
    set secret [$view get sys::Db lab.password]
    if {![catch {$secret typed_value} message options]} {error "the value of a secret has no error"}
    if {[string match *hunter2* "$message $options"]} {error "the error shows the secret"}
    same [dict get [$secret permits] type] text secret
}

proc ::variables_test::an_scf_gives_no_range {} {
    set text "#TMSH-VERSION: 21.1.0\n\nsys db lab.switch {\n    value \"enable\"\n}\n"
    set variable [[load [::bigip::Connection bytes saved.scf $text] scf] get sys::Db lab.switch]
    same [$variable value] enable
    foreach method {typed_value typed_default is_outside_range permits} {
        if {![catch {$variable $method} message options]} {error "$method succeeded without a range"}
        same [lrange [dict get $options -errorcode] 0 2] {BIGIP UNSUPPORTED bigip.view.not-provided} $method
    }
}

apply {{} {
    set root [file normalize [file join [file dirname [info script]] .. .. .. ..]]
    set view [load [::bigip::Connection file [file join $root fixtures variables backup.ucs]] ucs]
    each_value_and_default_has_its_own_type $view
    the_device_gives_the_range $view
    the_value_of_a_secret_is_an_error_without_the_value $view
    an_scf_gives_no_range
} ::variables_test}
puts "Tcl [info patchlevel]: database variables verified"
