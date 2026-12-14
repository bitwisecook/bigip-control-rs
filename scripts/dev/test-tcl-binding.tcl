# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0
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
                        lappend members [::bigip::value dict [dict create \
                            name [::bigip::value text [dict get $member name]] \
                            address [::bigip::value text [dict get $member address]]]]
                    } else {
                        lappend members [::bigip::value text $member]
                    }
                }
                dict set properties $key [::bigip::value list $members]
            } elseif {$key eq "monitor_policy"} {
                set monitors [lmap monitor [dict get $value monitors] {::bigip::value text $monitor}]
                dict set properties $key [::bigip::value dict [dict create \
                    mode [::bigip::value text [dict get $value mode]] \
                    monitors [::bigip::value list $monitors]]]
            } elseif {$key in {interval timeout}} {
                dict set properties $key [::bigip::value number $value]
            } else {
                dict set properties $key [::bigip::value text $value]
            }
        }
        dict set object desired [::bigip::value dict $properties]
        lappend objects $object
    }
    dict set manifest objects $objects
    return $manifest
}

# Every client and the raw compatibility method must work without exec.
rename ::exec {}
set request {{"version":1,"operation":"monitor_policy","input":"/Common/tcp"}}
set native [::bigip::Bridge new]
if {[dict get [::json::json2dict [$native invoke $request]] result mode] ne "all_of"} {
    error "native JSON compatibility failed"
}
$native destroy

set unicode [encoding convertfrom utf-8 [binary format H* f09f9a8000c3a9]]
if {![catch {::bigip::_native_call $unicode {{0 {}}}} message options] ||
    [dict get $options -errorcode] ne {BIGIP unknown_operation} ||
    $message ne "unknown operation $unicode"} {
    error "native error did not preserve Unicode and embedded NUL"
}

set source [::bigip::SCF new [file join $root docs design f5 examples checkout.scf]]
set bridge [::bigip::Bridge new]
set adaptor [::bigip::Adaptor new $source $bridge]
set planner [::bigip::Estate new $bridge]
set app [::bigip::Application new $bridge]
set profiler [::bigip::Profiler new $bridge]

set policy [$adaptor monitor_policy /Common/tcp]
if {[dict get $policy mode] ne "all_of" || [dict get $policy monitors] ne "/Common/tcp"} {
    error "unexpected monitor policy: $policy"
}

set estate [::json::json2dict [fixture docs/design/f5/examples/checkout-estate.json]]
dict set estate manifest [prepare_manifest [dict get $estate manifest]]
set preview [$planner preview [dict get $estate manifest] [dict get $estate observed]]
if {[dict get [lindex $preview end] id kind] ne "wide_ip"} {
    error "unexpected estate preview: $preview"
}

set release [::json::json2dict [fixture docs/design/f5/examples/checkout-two-site-release.json]]
dict set release topology [prepare_manifest [dict get $release topology]]
set stages [dict get [$app plan $release] stages]
if {[llength $stages] != 2 || ![dict get [lindex $stages end] promotion]} {
    error "unexpected release stages: $stages"
}

set replay [$profiler replay [dict create virtual_path /Common/vs rule /Common/r event HTTP_REQUEST records ""]]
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
set disassembly [$profiler disassemble $selected]
if {![llength [dict get $disassembly instructions]]} {
    error "expected disassembled instructions"
}

if {![catch {$adaptor monitor_policy {invalid monitor expression}} message options] ||
    [dict get $options -errorcode] ne {BIGIP invalid_request}} {
    error "expected a structured bridge rejection"
}
set rehearsal [::json::json2dict [fixture docs/design/f5/examples/checkout-rehearsal.json]]
dict set rehearsal manifest [prepare_manifest [dict get $rehearsal manifest]]
set complete [$planner rehearse $rehearsal]
if {[dict get $complete mode] ne "complete" || [llength [dict get $complete writes]] != 6} {
    error "rehearsal did not publish the fixture: $complete"
}
dict set rehearsal reject [dict get $rehearsal manifest publication]
set rollback [$planner rehearse $rehearsal]
if {[dict get $rollback mode] ne "rolled_back" || [dict get $rollback pending] ne {} ||
    [llength [dict get $rollback writes]] != 11} {
    error "failed publication did not compensate: $rollback"
}
foreach item [dict get $rollback observed] {
    if {[dict get $item observation state] ne "versioned_absent"} {
        error "rollback left a fixture object: $item"
    }
}

set deploymentManifest [dict get $rehearsal manifest]
set deploymentBaseline [dict get $rehearsal observed]
set backend [::bigip::FixtureBackend new $deploymentBaseline]
set check [$planner check_deployment $deploymentManifest $backend]
if {![dict get $check ready] || [dict get $check blockers] ne {}} {
    error "deployment preflight did not qualify the fixture: $check"
}
if {[dict get [$planner deploy $deploymentManifest $backend] mode] ne "complete"} {
    error "fixture deploy did not publish"
}
$backend destroy
set backend [::bigip::FixtureBackend new $deploymentBaseline \
    [dict create reject [dict get $deploymentManifest publication]]]
set outcome [$planner deploy $deploymentManifest $backend]
if {[dict get $outcome mode] ne "rolled_back" || [dict get $outcome pending] ne {} ||
    [llength [dict get $outcome writes]] != 11} {
    error "fixture deploy did not compensate: $outcome"
}
$backend destroy
set check [$planner check_deployment $deploymentManifest [dict create east $source]]
if {[dict get $check ready] || ![llength [dict get $check blockers]]} {
    error "an archive unexpectedly qualified a connected deployment"
}
if {![catch {$planner deploy $deploymentManifest [dict create east $source]} message options] ||
    [dict get $options -errorcode] ne {BIGIP deployment_blocked}} {
    error "connected deployment did not fail closed: $message"
}

set manifest [dict get $rehearsal manifest]
set listener [dict get [lindex [dict get $manifest sites] 0] listener]
set observed [$adaptor observe $listener {pool}]
if {[dict get $observed observation value pool] ne "/Common/checkout-backend"} {
    error "expected a managed SCF observation: $observed"
}
set preview [$planner preview_with_drivers $manifest [dict create east $source]]
if {[llength [dict get $preview diagnostics]] != 3 ||
    [dict get [lindex [dict get $preview steps] end] action] ne "blocked"} {
    error "connected preview did not block publication: $preview"
}


set rest [::bigip::IControlRest new {host test.invalid username reader password fixture}]
set restClient [::bigip::Adaptor new $rest]
if {![catch {$restClient rest_inspect POST /mgmt/tm/ltm/virtual} message options] ||
    [dict get $options -errorcode] ne {BIGIP invalid_request}} {
    error "REST inspection accepted a mutation"
}

set tmsh [::bigip::TMSH new {host test.invalid} rest]
if {[dict get [$tmsh configuration] kind] ne "rest" ||
    ![dict get [$tmsh configuration] tmsh]} {
    error "REST carrier did not select tmsh"
}
foreach {class format} {UCS ucs QKView qkview} {
    set archive [::bigip::$class new fixture]
    if {[dict get [$archive configuration] format] ne $format} {
        error "unexpected archive format"
    }
    $archive destroy
}
foreach object [list $tmsh $restClient $rest $profiler $app $planner $adaptor] {
    $object destroy
}
if {![info object isa object $bridge] || ![info object isa object $source]} {
    error "destroying a client destroyed a shared object"
}
$bridge destroy
$source destroy

set v4 [::bigip::IPAddress new 192.0.2.10 0]
set v6 [::bigip::IPAddress new 2001:db8::1 7]
set network [::bigip::IPNetwork new 192.0.2.15/24]
set defaultNetwork [::bigip::IPNetwork new ::/0]
if {[$v4 endpoint any /Common/App] ne "/Common/App/192.0.2.10%0:0" ||
    [$v4 endpoint] ne "192.0.2.10%0" ||
    [$v6 endpoint 443] ne {[2001:0db8:0000:0000:0000:0000:0000:0001%7]:443} ||
    [$network cidr] ne "192.0.2.0/24" || ![$network contains $v4] ||
    [$network contains $v6] || ![$defaultNetwork contains $v6]} {
    error "unexpected address, endpoint or network"
}
foreach host {127.1 ::: 192.0.2.1/24 300.0.0.1} {
    if {![catch {::bigip::IPAddress new $host}]} {
        error "invalid address accepted: $host"
    }
}
foreach cidr {192.0.2.1/33 ::/129 192.0.2.1/24/24} {
    if {![catch {::bigip::IPNetwork new $cidr}]} {
        error "invalid network accepted: $cidr"
    }
}
foreach object [list $v4 $v6 $network $defaultNetwork] {
    $object destroy
}
puts "Tcl [info patchlevel]: native operations, managed reads and estate compensation verified"
