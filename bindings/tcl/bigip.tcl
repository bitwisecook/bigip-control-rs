# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

package require Tcl 8.6 9.0

namespace eval ::bigip {
    variable shapes {
        object_id {authority text partition text kind text name text}
        authority {kind text writer text members {list text}}
        object {id object_id desired json requires {list object_id} borrowed bool}
        site {name text listener object_id dns_member object_id}
        manifest {application text revision text authorities {map authority} sites {list site} publication object_id objects {list object}}
        observation {state text revision text owner text value json restorable bool}
        observed {id object_id observation observation}
        estate {manifest manifest observed {list observed}}
        rehearsal {manifest manifest observed {list observed} reject object_id fail_verification object_id rollback_after_apply bool block_drain bool agents {map secret_map}}
        driver {kind text path text format text passphrase text host text port uint username text password text verify_tls bool timeout_seconds number tmsh bool known_hosts text}
        connected_estate {manifest manifest drivers {map driver}}
        rest_binding {route text parameters {list text} query {map text}}
        inspection {driver driver method text route text parameters {list text} query {map text}}
        projection {driver driver id object_id fields {list text} writer text}
        ingress {listener object_id blue object_id green object_id}
        rollout {strategy text stages {list {map uint}}}
        release {topology manifest blue_revision text green_revision text ingress {map ingress} rollout rollout}
        timing {rule text document text}
        timing_sample {driver driver rule text}
        connection_sample {driver driver listener_port uint}
        declared_plan {previous json desired json}
        declared_compare {declaration json response json}
        declared_rehearse {previous json desired json current json fault text}
        estate_secrets {manifest manifest}
        secret_lookup {map secret_map application text tokens {list json}}
        secret_field {component text object text field text}
        secret_write {driver driver target secret_field token json value text}
        declared_list {driver driver}
        declared_read {driver driver application text}
        declared_change {driver driver previous json desired json}
        declared_apply {driver driver previous json desired json only_writer bool}
        replay {virtual_path text rule text event text records text newest_first bool}
        record {code_hex text source_hex text command_count uint literal_hex {list text} command_map_hex text command_map_offsets {list uint}}
    }
}

# Returns a node {kind value}. The kinds are null, text, number, false, true, list, dict
# and JSON text, from 0 to 7. They must match the constants in native/src/lib.rs.
proc ::bigip::_typed {shape value} {
    variable shapes
    switch -- [lindex $shape 0] {
        text {return [list 1 $value]}
        tmsh_arguments {return [_tmsh_arguments $value]}
        secret_map {return [list 1 [$value text]]}
        uint - number {
            set pattern {^(0|[1-9][0-9]*)$}
            if {$shape eq "number"} {
                set pattern {^(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$}
            }
            if {![regexp $pattern $value]} {
                return -code error "expected an unsigned decimal $shape"
            }
            return [list 2 $value]
        }
        bool {
            if {![string is boolean -strict $value]} {
                return -code error "expected a boolean"
            }
            return [list [expr {$value ? 4 : 3}] {}]
        }
        json {
            if {[info object isa typeof $value ::bigip::Configuration]} {
                return [_typed json [$value encoded]]
            }
            if {[info object isa typeof $value ::bigip::Endpoint]} {
                return [list 1 [$value text]]
            }
            if {[string match {@bigip/value *} $value]} {
                return [lindex $value 1]
            }
            return [list 7 $value]
        }
        list {
            set encoded [lmap item $value {_typed [lindex $shape 1] $item}]
            return [list 5 $encoded]
        }
        map {
            set encoded [dict map {key item} $value {_typed [lindex $shape 1] $item}]
            return [list 6 $encoded]
        }
        default {
            if {[info object isa typeof $value ::bigip::Record]} {
                set value [$value to_dict]
            }
            if {[string match {@bigip/value *} $value]} {
                return [lindex $value 1]
            }
            set fields [dict get $shapes $shape]
            set encoded [dict map {key item} $value {
                if {![dict exists $fields $key]} {
                    return -code error "unknown $shape field: $key"
                }
                _typed [dict get $fields $key] $item
            }]
            return [list 6 $encoded]
        }
    }
}

proc ::bigip::value {type {data {}}} {
    switch -- $type {
        null {set node {0 {}}}
        text {set node [list 1 $data]}
        number {
            if {![regexp {^-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$} $data]} {
                return -code error "expected a decimal number"
            }
            set node [list 2 $data]
        }
        bool {set node [_typed bool $data]}
        list {set node [_typed {list json} $data]}
        dict {set node [_typed {map json} $data]}
        json {set node [list 7 $data]}
        default {return -code error "unknown BIG-IP value type: $type"}
    }
    return [list @bigip/value $node]
}

proc ::bigip::_pack {node buffer {depth 0}} {
    upvar 1 $buffer tokens
    if {$depth > 128} {
        return -code error -errorcode {BIGIP invalid_request} "typed values are limited to 128 levels"
    }
    lassign $node kind value
    switch -- $kind {
        5 {
            lappend tokens [list $kind [llength $value]]
            foreach child $value {
                _pack $child tokens [expr {$depth + 1}]
            }
        }
        6 {
            lappend tokens [list $kind [dict size $value]]
            dict for {key child} $value {
                lappend tokens [list 1 $key]
                _pack $child tokens [expr {$depth + 1}]
            }
        }
        default {lappend tokens $node}
    }
}

proc ::bigip::_json {node} {
    lassign $node kind value
    switch -- $kind {
        0 {return null}
        1 {return [::json::write string $value]}
        2 - 7 {return $value}
        3 {return false}
        4 {return true}
        5 {return [::json::write array {*}[lmap child $value {_json $child}]]}
        6 {
            set fields {}
            dict for {key child} $value {
                lappend fields $key [_json $child]
            }
            return [::json::write object {*}$fields]
        }
    }
}

oo::class create ::bigip::Bridge {
    variable executable

    constructor {{command {}}} {
        set executable $command
    }

    method invoke {request} {
        if {$executable ne {}} {
            return [exec -ignorestderr -- $executable binding << $request]
        }
        package require bigip::native 1.0
        tailcall ::bigip::_native_json $request
    }

    # With a command, the operation uses a driver that you write, and not one in the input.
    #
    # The `driver` of the input, or each of its `drivers`, is a Driver object. Only this method
    # reads its settings, which hold its password. Tcl would put them in the trace and the
    # error stack of an error, so an error from here keeps only its message and its code.
    method call {operation shape input {command {}} {verifies 0}} {
        try {
            my Run $operation $shape $input $command $verifies
        } on error {message options} {
            ::bigip::_settings_error $options $message
        }
    }

    method Run {operation shape input command verifies} {
        if {[dict exists $input driver]} {
            dict set input driver [::bigip::_settings [dict get $input driver]]
        }
        if {[dict exists $input drivers]} {
            dict set input drivers [dict map {authority driver} [dict get $input drivers] {
                ::bigip::_settings $driver
            }]
        }
        set node [::bigip::_typed $shape $input]
        if {$executable eq {}} {
            package require bigip::native 1.0
            set tokens {}
            ::bigip::_pack $node tokens
            if {$command ne {}} {tailcall ::bigip::_native_call $operation $tokens $command $verifies}
            tailcall ::bigip::_native_call $operation $tokens
        }
        if {$command ne {}} {
            return -code error -errorcode {BIGIP invalid_request} \
                "a driver that you write needs the native package, and not a bridge program"
        }
        package require json
        package require json::write
        set value [::bigip::_json $node]
        # This operation takes its record as JSON text, not as an object.
        if {$operation eq "profile_disassemble"} {
            set value [::json::write string $value]
        }
        set request [::json::write object version 1 operation [::json::write string $operation] input $value]
        set response [::json::json2dict [my invoke $request]]
        if {[dict get $response version] ne "1" ||
            [dict exists $response result] == [dict exists $response error]} {
            return -code error -errorcode {BIGIP INVALID_ENVELOPE} "invalid BIG-IP response envelope"
        }
        if {[dict exists $response error]} {
            set failure [dict get $response error]
            if {[dict exists $failure legacy_code]} {
                set code [list BIGIP [dict get $failure legacy_code]]
            } else {
                set code [list BIGIP [dict get $failure code]]
            }
            if {[dict exists $failure detail]} {
                lappend code [dict get $failure detail]
            }
            return -code error -errorcode $code [dict get $failure message]
        }
        return [dict get $response result]
    }
}

oo::class create ::bigip::Owned {
    variable nextChild

    method own {class args} {
        return [$class create [namespace current]::child[incr nextChild] {*}$args]
    }
    unexport own
}

oo::class create ::bigip::Layer {
    superclass ::bigip::Owned
    variable bridge ownBridge

    constructor {{connection {}}} {
        set ownBridge [expr {$connection eq {}}]
        if {$ownBridge} {
            set bridge [::bigip::Bridge new]
        } else {
            set bridge $connection
        }
    }

    destructor {
        if {$ownBridge} {
            $bridge destroy
        }
    }

    method call {operation shape input args} {
        tailcall $bridge call $operation $shape $input {*}$args
    }
    method connection {} {return $bridge}
    method result {input class data} {
        if {[info object isa typeof $input ::bigip::Record]} {
            return [my own ::bigip::$class $data]
        }
        return $data
    }
    unexport call connection result
}

source [file join [file dirname [info script]] transport drivers.tcl]
source [file join [file dirname [info script]] model values.tcl]
source [file join [file dirname [info script]] model model.tcl]
source [file join [file dirname [info script]] model kinds.tcl]
source [file join [file dirname [info script]] secret secrets.tcl]
source [file join [file dirname [info script]] driver rest.tcl]
source [file join [file dirname [info script]] driver declared.tcl]
source [file join [file dirname [info script]] driver tmsh.tcl]
source [file join [file dirname [info script]] adaptor handle.tcl]
source [file join [file dirname [info script]] transport connection.tcl]
source [file join [file dirname [info script]] driver driver.tcl]
source [file join [file dirname [info script]] adaptor adaptor.tcl]
source [file join [file dirname [info script]] adaptor tmsh.tcl]
source [file join [file dirname [info script]] adaptor device.tcl]
source [file join [file dirname [info script]] adaptor transaction.tcl]
source [file join [file dirname [info script]] adaptor run.tcl]
source [file join [file dirname [info script]] adaptor fixture.tcl]
source [file join [file dirname [info script]] estate estate.tcl]
source [file join [file dirname [info script]] application application.tcl]
source [file join [file dirname [info script]] profile profiler.tcl]

package provide bigip::binding 2.0
