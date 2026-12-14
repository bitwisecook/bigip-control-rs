# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 1.0
package require json
package require json::write

set root [file normalize [file join [file dirname [info script]] .. ..]]

proc fixture {path} {
    global root
    set file [open [file join $root $path] r]
    try {
        fconfigure $file -encoding utf-8
        return [read $file]
    } finally {
        close $file
    }
}

proc prepare_manifest {manifest} {
    set objects {}
    foreach object [dict get $manifest objects] {
        set properties {}
        dict for {key value} [dict get $object desired] {
            if {$key eq "members"} {
                set members {}
                foreach member $value {
                    if {[dict exists $member name]} {
                        lappend members [::json::write object \
                            name [::json::write string [dict get $member name]] \
                            address [::json::write string [dict get $member address]]]
                    } else {
                        lappend members [::json::write string $member]
                    }
                }
                lappend properties $key [::json::write array {*}$members]
            } else {
                lappend properties $key [::json::write string $value]
            }
        }
        dict set object desired [::json::write object {*}$properties]
        lappend objects $object
    }
    dict set manifest objects $objects
    return $manifest
}

set policy [::bigip::monitor_policy /Common/tcp]
if {[dict get $policy mode] ne "all_of" || [dict get $policy monitors] ne "/Common/tcp"} {
    error "unexpected monitor policy: $policy"
}

set estate [::json::json2dict [fixture docs/design/f5/examples/checkout-estate.json]]
dict set estate manifest [prepare_manifest [dict get $estate manifest]]
set preview [::bigip::preview_estate $estate]
if {[dict get [lindex $preview end] id kind] ne "wide_ip"} {
    error "unexpected estate preview: $preview"
}

set release [::json::json2dict [fixture docs/design/f5/examples/checkout-two-site-release.json]]
dict set release topology [prepare_manifest [dict get $release topology]]
set stages [dict get [::bigip::plan_application $release] stages]
if {[llength $stages] != 2 || ![dict get [lindex $stages end] promotion]} {
    error "unexpected release stages: $stages"
}

set replay [::bigip::replay_profile [dict create virtual_path /Common/vs rule /Common/r event HTTP_REQUEST records ""]]
if {[dict get $replay frames] ne {}} {
    error "unexpected replay for an empty capture: $replay"
}

set path scripts/dev/bigip-probes/results/bigip-21-follow-up/tmm-bytecode/opcode-probe.jsonl
set record [::json::json2dict [lindex [split [fixture $path] \n] 0]]
set required {code_hex source_hex command_count literal_hex command_map_hex command_map_offsets}
set selected {}
foreach field $required {
    if {[dict exists $record $field]} {
        dict set selected $field [dict get $record $field]
    }
}
set disassembly [::bigip::disassemble_profile $selected]
if {![llength [dict get $disassembly instructions]]} {
    error "expected disassembled instructions"
}

if {![catch {::bigip::monitor_policy {invalid monitor expression}} message options] ||
    [dict get $options -errorcode] ne {BIGIP invalid_request}} {
    error "expected a structured bridge rejection"
}
puts "Verified all five typed Tcl operations"
