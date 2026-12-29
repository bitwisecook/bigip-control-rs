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
        connected_estate {manifest manifest drivers json}
        rest_binding {route text parameters {list text} query {map text}}
        inspection {method text route text parameters {list text} query {map text}}
        ingress {listener object_id blue object_id green object_id}
        rollout {strategy text stages {list {map uint}}}
        release {topology manifest blue_revision text green_revision text ingress {map ingress} rollout rollout}
        timing {rule text document text}
        timing_sample {rule text}
        connection_sample {listener_port uint}
        declared_plan {previous json desired json}
        declared_compare {declaration json response json}
        declared_rehearse {previous json desired json current json fault text}
        estate_secrets {manifest manifest}
        secret_lookup {map secret_map application text tokens {list json}}
        declared_list {}
        declared_read {application text}
        declared_change {previous json desired json}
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

# The ref of a part of an object, such as a member of a pool. The object can be a ref. No I/O.
proc ::bigip::part {key kind name} {
    return [list [::bigip::model::kind $kind] $name [::bigip::model::_ref $key]]
}

proc ::bigip::_pack {node buffer {depth 0}} {
    upvar 1 $buffer tokens
    if {$depth > 128} {
        ::bigip::_invalid "typed values are limited to 128 levels"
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

    # Runs an operation that needs no device.
    method call {operation shape input} {
        set node [::bigip::_typed $shape $input]
        if {$executable eq {}} {
            package require bigip::native 1.0
            set tokens {}
            ::bigip::_pack $node tokens
            tailcall ::bigip::_native_call $operation $tokens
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
            ::bigip::_invalid "invalid BIG-IP response envelope" bigip.tcl.reply
        }
        if {[dict exists $response error]} {
            set record [dict get $response error]
            return -code error -errorcode [::bigip::_error_code $record] [dict get $record message]
        }
        return [dict get $response result]
    }
}

# The -errorcode of an error record from the bridge program.
proc ::bigip::_error_code {record} {
    set kind [dict get $record kind]
    set fields [dict create class [dict get $record class] kind $kind code [dict get $record code] \
        retry [dict get $record retry advice] delivery [dict get $record delivery] \
        retryable [expr {[dict get $record retryable] ? 1 : 0}] \
        attempts [llength [dict get $record attempts]] in_doubt [expr {$kind eq "in-doubt"}]]
    if {[dict exists $record detail]} {dict set fields detail [dict get $record detail]}
    set type [expr {$kind in {in-doubt partial} ? $kind : [dict get $fields class]}]
    return [list BIGIP [string toupper $type] [dict get $fields code] $fields]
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

    method call {operation shape input} {
        tailcall $bridge call $operation $shape $input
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

source [file join [file dirname [info script]] model values.tcl]
source [file join [file dirname [info script]] model model.tcl]
source [file join [file dirname [info script]] model kinds.tcl]
source [file join [file dirname [info script]] model edit.tcl]
source [file join [file dirname [info script]] secret secrets.tcl]
source [file join [file dirname [info script]] adaptor handle.tcl]
source [file join [file dirname [info script]] transport exchange.tcl]
source [file join [file dirname [info script]] transport connection.tcl]
source [file join [file dirname [info script]] driver driver.tcl]
source [file join [file dirname [info script]] driver cache.tcl]
source [file join [file dirname [info script]] driver rest.tcl]
source [file join [file dirname [info script]] driver declared.tcl]
source [file join [file dirname [info script]] driver tmsh.tcl]
source [file join [file dirname [info script]] adaptor adaptor.tcl]
source [file join [file dirname [info script]] adaptor view.tcl]
source [file join [file dirname [info script]] adaptor device.tcl]
source [file join [file dirname [info script]] adaptor transaction.tcl]
source [file join [file dirname [info script]] adaptor run.tcl]
source [file join [file dirname [info script]] adaptor as3.tcl]
source [file join [file dirname [info script]] adaptor fixture.tcl]
source [file join [file dirname [info script]] estate estate.tcl]
source [file join [file dirname [info script]] application application.tcl]
source [file join [file dirname [info script]] profile profiler.tcl]

package provide bigip::binding 2.0
