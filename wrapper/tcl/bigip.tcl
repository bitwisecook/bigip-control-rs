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
        rehearsal {manifest manifest observed {list observed} reject object_id fail_verification object_id rollback_after_apply bool block_drain bool}
        driver {kind text path text format text passphrase text host text port uint username text password text verify_tls bool timeout_seconds number tmsh bool known_hosts text}
        connected_estate {manifest manifest drivers {map driver}}
        inspection {driver driver method text route text parameters {list text} query {map text}}
        projection {driver driver id object_id fields {list text} writer text}
        ingress {listener object_id blue object_id green object_id}
        rollout {strategy text stages {list {map uint}}}
        release {topology manifest blue_revision text green_revision text ingress {map ingress} rollout rollout}
        replay {virtual_path text rule text event text records text newest_first bool}
        record {code_hex text source_hex text command_count uint literal_hex {list text} command_map_hex text command_map_offsets {list uint}}
    }
}

proc ::bigip::_typed {shape value} {
    variable shapes
    switch -- [lindex $shape 0] {
        text {return [list 1 $value]}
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
            return [exec -- $executable binding << $request]
        }
        package require bigip::native 1.0
        tailcall ::bigip::_native_json $request
    }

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
            return -code error -errorcode [list BIGIP [dict get $failure code]] [dict get $failure message]
        }
        return [dict get $response result]
    }
}

oo::class create ::bigip::Driver {
    variable settings

    constructor {configuration} {
        set settings $configuration
    }

    method configuration {} {
        return $settings
    }
}

oo::class create ::bigip::IControlRest {
    superclass ::bigip::Driver

    constructor {configuration} {
        next [dict replace $configuration kind rest]
    }
}

oo::class create ::bigip::TMSH {
    superclass ::bigip::Driver

    constructor {configuration {transport ssh}} {
        switch -- $transport {
            ssh {next [dict replace $configuration kind ssh]}
            rest {next [dict replace $configuration kind rest tmsh true]}
            default {error "unknown tmsh carrier: $transport"}
        }
    }
}

oo::class create ::bigip::Archive {
    superclass ::bigip::Driver

    constructor {format path {options {}}} {
        next [dict replace $options kind archive format $format path $path]
    }
}

foreach format {SCF UCS QKView} {
    oo::class create ::bigip::$format {
        superclass ::bigip::Archive
    }
    oo::define ::bigip::$format constructor {path {options {}}} \
        [format {next %s $path $options} [string tolower $format]]
}
unset format

oo::class create ::bigip::Layer {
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
    unexport call
}

oo::class create ::bigip::Adaptor {
    superclass ::bigip::Layer
    variable driver

    constructor {source {connection {}}} {
        set driver $source
        next $connection
    }

    method monitor_policy {expression} {
        my call monitor_policy text $expression
    }

    method observe {id fields {writer {}}} {
        set input [dict create driver [$driver configuration] id $id fields $fields]
        if {$writer ne {}} {
            dict set input writer $writer
        }
        my call managed_observe projection $input
    }

    method rest_inspect {method route {parameters {}} {query {}}} {
        my call rest_inspect inspection [dict create driver [$driver configuration] \
            method $method route $route parameters $parameters query $query]
    }
}

oo::class create ::bigip::FixtureBackend {
    variable baseline faults

    constructor {observed {options {}}} {
        set baseline $observed
        set faults $options
    }

    method deployment_input {manifest} {
        return [dict replace $faults manifest $manifest observed $baseline]
    }
}

oo::class create ::bigip::Estate {
    superclass ::bigip::Layer

    method preview {manifest {observed {}}} {
        my call estate_preview estate [dict create manifest $manifest observed $observed]
    }

    method preview_with_drivers {manifest drivers} {
        set settings [dict map {authority driver} $drivers {$driver configuration}]
        my call estate_preview_drivers connected_estate [dict create manifest $manifest drivers $settings]
    }

    method check_deployment {manifest target} {
        if {[info object isa typeof $target ::bigip::FixtureBackend]} {
            return [my call estate_check_fixture rehearsal [$target deployment_input $manifest]]
        }
        set settings [dict map {authority driver} $target {$driver configuration}]
        my call estate_check_deployment connected_estate [dict create manifest $manifest drivers $settings]
    }

    method deploy {manifest target} {
        if {[info object isa typeof $target ::bigip::FixtureBackend]} {
            return [my call estate_deploy_fixture rehearsal [$target deployment_input $manifest]]
        }
        set settings [dict map {authority driver} $target {$driver configuration}]
        my call estate_deploy connected_estate [dict create manifest $manifest drivers $settings]
    }

    method rehearse {fixture} {
        my call estate_rehearse rehearsal $fixture
    }
}

oo::class create ::bigip::Application {
    superclass ::bigip::Layer

    method plan {release} {
        my call application_plan release $release
    }
}

oo::class create ::bigip::Profiler {
    superclass ::bigip::Layer

    method replay {capture} {
        my call profile_replay replay $capture
    }

    method disassemble {record} {
        my call profile_disassemble record $record
    }
}

source [file join [file dirname [info script]] values.tcl]

package provide bigip::binding 2.0
