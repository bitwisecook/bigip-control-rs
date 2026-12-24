# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The value of a database variable in its own type. It mirrors
# bindings/python/tests/model/test_variables.py.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::variables_test {
    variable archive [file normalize [file join [file dirname [info script]] .. .. .. .. \
        fixtures variables backup.ucs]]
    variable Db ::bigip::model::sys::Db
}

proc ::variables_test::same {found expected what} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

# Each variable of a saved configuration, by name.
proc ::variables_test::variables {connection format} {
    variable Db
    set adaptor [::bigip::Adaptor open \
        [dict create saved [::bigip::ArchiveDriver new $connection -format $format]]]
    $connection destroy
    try {
        return [::bigip::model::all_in $Db [[$adaptor device saved] load -kind sys/db]]
    } finally {
        $adaptor destroy
    }
}

proc ::variables_test::saved {} {
    variable archive
    return [variables [::bigip::Connection file $archive] ucs]
}

proc ::variables_test::each_value_and_default_has_its_own_type {} {
    variable Db
    set found [saved]
    same [$Db value [dict get $found lab.switch]] enable text
    foreach {name value default} {
        lab.switch 1 0
        lab.color green blue
        lab.count 17 -1
        lab.large 7 18446744073709551615
        lab.address 192.0.2.1%2 {}
    } {
        set variable [dict get $found $name]
        same [$Db typed_value $variable] $value "$name value"
        same [$Db typed_default $variable] $default "$name default"
        same [$Db is_outside_range $variable] [expr {$name eq "lab.count"}] "$name outside"
        same [$Db is_default_outside_range $variable] 0 "$name default outside"
    }
}

proc ::variables_test::the_device_gives_the_range {} {
    variable Db
    set found [saved]
    same [$Db permits [dict get $found lab.color]] \
        {type words words {blue green} min {} max {} text {one of blue, green}} color
    set count [$Db permits [dict get $found lab.count]]
    same [list [dict get $count type] [dict get $count min] [dict get $count max]] {integer -1 16} count
    same [dict get [$Db permits [dict get $found lab.large]] max] {} large
    same [dict get [$Db permits [dict get $found lab.address]] type] address address
}

proc ::variables_test::the_value_of_a_secret_is_an_error_without_the_value {} {
    variable Db
    set secret [dict get [saved] lab.password]
    if {![catch {$Db typed_value $secret} message options]} {
        error "the value of a secret has no error"
    }
    if {[string match *hunter2* "$message $options"]} {
        error "the error shows the secret"
    }
    same [dict get [$Db permits $secret] type] text secret
}

proc ::variables_test::an_scf_gives_no_range {} {
    variable Db
    set text "#TMSH-VERSION: 21.1.0\n\nsys db lab.switch {\n    value \"enable\"\n}\n"
    set variable [dict get [variables [::bigip::Connection bytes saved.scf $text] scf] lab.switch]
    same [$Db value $variable] enable value
    foreach command {typed_value typed_default is_outside_range permits} {
        if {![catch {$Db $command $variable} message options]} {
            error "$command succeeded without a range"
        }
        same [lrange [dict get $options -errorcode] 0 2] {BIGIP INVALID bigip.view.not-loaded} $command
    }
}

::variables_test::each_value_and_default_has_its_own_type
::variables_test::the_device_gives_the_range
::variables_test::the_value_of_a_secret_is_an_error_without_the_value
::variables_test::an_scf_gives_no_range
puts "Tcl [info patchlevel]: database variables verified"
