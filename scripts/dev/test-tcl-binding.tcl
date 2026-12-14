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
            } elseif {$key eq "monitor_policy"} {
                set monitors {}
                foreach monitor [dict get $value monitors] {
                    lappend monitors [::json::write string $monitor]
                }
                lappend properties $key [::json::write object \
                    mode [::json::write string [dict get $value mode]] \
                    monitors [::json::write array {*}$monitors]]
            } elseif {$key in {interval timeout}} {
                lappend properties $key $value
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
set rehearsal [::json::json2dict [fixture docs/design/f5/examples/checkout-rehearsal.json]]
dict set rehearsal manifest [prepare_manifest [dict get $rehearsal manifest]]
set complete [::bigip::rehearse_estate $rehearsal]
if {[dict get $complete mode] ne "complete" || [llength [dict get $complete writes]] != 6} {
    error "rehearsal did not publish the fixture: $complete"
}
dict set rehearsal reject [dict get $rehearsal manifest publication]
set rollback [::bigip::rehearse_estate $rehearsal]
if {[dict get $rollback mode] ne "rolled_back" || [dict get $rollback pending] ne {} ||
    [llength [dict get $rollback writes]] != 11} {
    error "failed publication did not compensate: $rollback"
}
foreach item [dict get $rollback observed] {
    if {[dict get $item observation state] ne "versioned_absent"} {
        error "rollback left a fixture object: $item"
    }
}

set scf [dict create kind archive format scf path [file join $root docs design f5 examples checkout.scf]]
set manifest [dict get $rehearsal manifest]
set listener [dict get [lindex [dict get $manifest sites] 0] listener]
set observed [::bigip::observe [dict create driver $scf id $listener fields {pool}]]
if {[dict get $observed observation value pool] ne "/Common/checkout-backend"} {
    error "expected a managed SCF observation: $observed"
}
set preview [::bigip::preview_estate_with_drivers [dict create manifest $manifest drivers [dict create east $scf]]]
if {[llength [dict get $preview diagnostics]] != 3 ||
    [dict get [lindex [dict get $preview steps] end] action] ne "blocked"} {
    error "connected preview did not block publication: $preview"
}
puts "Verified Tcl operations, managed reads and estate compensation"

set rest [dict create kind rest host test.invalid username reader password fixture]
if {![catch {::bigip::rest_inspect [dict create driver $rest method POST route /mgmt/tm/ltm/virtual]} message options] ||
    [dict get $options -errorcode] ne {BIGIP invalid_request}} {
    error "REST inspection accepted a mutation"
}
