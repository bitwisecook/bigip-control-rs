# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::matrix {
    variable pool /P/checkout
    variable web1 /P/web1:8443
    variable faults {
        rest-transaction {PATCH /mgmt/tm/transaction/}
        rest-read {GET /mgmt/tm/ltm/pool}
    }
    variable sends 0
}

proc ::matrix::send {lab fault action status body request} {
    variable sends
    lassign $fault method path
    if {[dict get $request method] ne $method || [string first $path [dict get $request target]] < 0} {
        return [$lab answer $request]
    }
    incr sends
    if {$action eq "apply"} {$lab answer $request}
    if {$status == 0} {error "no reply"}
    return [dict create status $status headers {Content-Type application/json} body $body]
}

# The value of a script, or the fields of the error of the library.
proc ::matrix::result {script} {
    if {![catch {uplevel 1 $script} value options]} {return $value}
    lassign [dict get $options -errorcode] library type code fields
    if {$library ne "BIGIP"} {return -options $options $value}
    set kind [expr {$type eq "IN-DOUBT" ? "in-doubt" : "error"}]
    set retryable [expr {[::bigip::retryable $options] ? "true" : "false"}]
    return [join [list $kind [dict get $fields class] $code [dict get $fields delivery] \
        [dict get $fields retry] $retryable] ,]
}

proc ::matrix::ended {outcome} {
    return [expr {[$outcome committed] ? "committed" : "unchanged"}]
}

proc ::matrix::write {adaptor lab} {
    variable pool
    variable web1
    set device [$adaptor device east-a]
    set tx [$device transaction]
    $tx set [$device ref ltm/pool $pool] [list members $web1 ratio] 5
    $tx load
    dict set out result [result {ended [$tx commit]}]
    dict set out applied [expr {[$lab ratio $pool $web1] == 5 ? "true" : "false"}]
    set run [$tx run]
    dict set out state [dict get [$run status] state]
    if {[dict get $out state] eq "in-doubt"} {
        $adaptor recover
        set run [$adaptor run [$run id]]
        dict set out recovered [result {ended [$run outcome]}]
        dict set out recovered_state [dict get [$run status] state]
    }
    return $out
}

proc ::matrix::read {adaptor} {
    variable pool
    set device [$adaptor device east-a]
    set key [$device ref ltm/pool $pool]
    return [dict create result [result {
        dict get [[$device load -keys [list $key]] to_dict] objects $key presence
    }]]
}

proc ::matrix::main {} {
    variable pool
    variable web1
    variable faults
    variable sends
    while {[gets stdin line] >= 0} {
        lassign [split $line \t] name action status body
        set route [lindex [split $name /] 0]
        set lab [::bigip::FixtureDevice new $pool [dict create $web1 2]]
        set sends 0
        set exchange [::bigip::Exchange new \
            [list ::matrix::send $lab [dict get $faults $route] $action $status $body]]
        set driver [::bigip::RestDriver new [::bigip::Connection exchange $exchange]]
        set adaptor [::bigip::Adaptor open [dict create east-a $driver]]
        set fields [expr {$route eq "rest-read" ? [read $adaptor] : [write $adaptor $lab]}]
        dict set fields sends $sends
        set out [list $name]
        dict for {field value} $fields {lappend out $field=$value}
        puts [join $out \t]
        $adaptor destroy
        $driver destroy
        $lab destroy
    }
}

::matrix::main
