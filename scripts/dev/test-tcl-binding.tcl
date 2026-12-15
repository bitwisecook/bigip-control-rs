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
set adaptor [::bigip::Adaptor new $source -bridge $bridge -authority east]
set planner [::bigip::Estate new $bridge]
set app [::bigip::Application new $bridge]
set profiler [::bigip::Profiler new $bridge]

set policy [$adaptor monitor_policy /Common/tcp]
if {[dict get $policy mode] ne "all_of" || [dict get $policy monitors] ne "/Common/tcp"} {
    error "unexpected monitor policy: $policy"
}
set quorum [$adaptor parse_monitor_policy {min 1 of { /Common/Checkout/tcp /Common/https }}]
if {[$quorum mode] ne "at_least" || [$quorum minimum] != 1 ||
    [$quorum monitors] ne {/Common/Checkout/tcp /Common/https}} {
    error "unexpected typed monitor policy: [$quorum to_dict]"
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


set vs [$adaptor virtual_server /Common/checkout]
set pool [$vs pool]
set link [$vs pool_link]
set member [lindex [$pool members] 0]
set endpoint [$member endpoint]
if {$pool ne [$adaptor pool /Common/checkout-backend] || [[$vs id] authority] ne "east" ||
    [$adaptor resolve [$vs id]] ne $vs ||
    [$link parent] ne $vs || [$link target] ne $pool || [$link parent_prop] ne "pool" ||
    [$member parent] ne $pool || [$member parent_prop] ne "members" ||
    [[$vs partition] name] ne "Common" || [[$vs folder] path] ne "/Common" ||
    [[$vs destination] port] != 443 || [$member name] ne "/Common/192.0.2.20:8443" ||
    [$endpoint ip] ne "192.0.2.20" || [$endpoint port] != 8443 ||
    [lindex [$pool destinations] 0] ne $endpoint ||
    [[lindex [$pool monitors] 0] path] ne "/Common/checkout-tcp"} {
    error "unexpected TclOO object graph"
}
set scoped [$adaptor endpoint {/Common/App/nested/[2001:db8::21%0]:any}]
if {[$scoped family] != 6 || [$scoped ip] ne "2001:db8::21" ||
    [[$scoped route_domain_object] id] != 0 || [$scoped route_domain] ne "0" || [$scoped port] ne "0" || [$scoped port_spelling] ne "any" ||
    [[[$scoped folder] parent] path] ne "/Common/App" ||
    [[$scoped folder] segments] ne {App nested}} {
    error "endpoint lost a route domain, wildcard or folder"
}
set fqdn [$adaptor endpoint backend.example.net]
if {[$fqdn address] ne "backend.example.net" || [$fqdn port] ne {} ||
    [$fqdn route_domain] ne {} || [$fqdn ip] ne {}} {
    error "an omitted endpoint component did not stay empty"
}
set unknown [$adaptor observe [$adaptor profile /Common/unsupported] {missing}]
if {[[$unknown observation] state] ni {absent unknown}} {error "unexpected identity-only projection"}
set obs [$vs observe {destination}]
if {[[$obs observation] state] ne "present" || [$obs writer] ne {}} {error "typed observation failed"}

set m [::bigip::Manifest new $deploymentManifest]
set site [lindex [$m sites] 0]
set mId [$m publication]
if {[[$site listener] kind] ne "virtual" || [$mId kind] ne "wide_ip"} {
    error "manifest did not return linked TclOO values"
}
set publicationPath [$mId path]
set publicationFolder [$publicationPath folder]
if {![info object isa typeof $publicationPath ::bigip::ObjectPath] ||
    [$publicationPath text] ne "/Common/checkout.example.net" ||
    [$publicationPath name] ne "checkout.example.net" ||
    [$publicationFolder path] ne "/Common" ||
    [[$publicationPath partition] name] ne "Common" ||
    [$mId path] ne $publicationPath} {
    error "qualified identity did not expose a stable TclOO object path"
}
set qualified [::bigip::ObjectId from_path east pool /Tenant/App/backend]
if {[$qualified partition] ne "Tenant" || [[$qualified path] name] ne "backend" ||
    [catch {::bigip::ObjectId from_path east pool backend}] != 1} {
    error "constructing an ObjectId did not validate and derive its partition"
}
$qualified destroy
set dnsIdentity [::bigip::ObjectId new {authority dns kind wide_ip partition Common name checkout.example.net}]
set mismatched [::bigip::ObjectId new {authority dns kind wide_ip partition Common name /Tenant/checkout.example.net}]
if {[$dnsIdentity path] ne {} || [$dnsIdentity name] ne "checkout.example.net" || [$mismatched path] ne {}} {
    error "authority-only name was treated as a qualified path"
}
$dnsIdentity destroy
$mismatched destroy
set connected [$planner preview_with_drivers $m [dict create east $source]]
if {[[lindex [$connected diagnostics] 0] id] eq {}} {
    error "connected preview lost typed diagnostic identity"
}
set checkTarget [::bigip::FixtureBackend new $deploymentBaseline [dict create reject $mId]]
if {![[$planner check_deployment $m $checkTarget] ready]} {error "unexpected typed preflight blocker"}
set result [$planner deploy $m $checkTarget]
set restored [[lindex [$result writes] end] object]
if {[$result mode] ne "rolled_back" || [$restored kind] ne "monitor" ||
    [[$restored path] name] ne "checkout-tcp"} {
    error "typed deployment outcome did not preserve compensation receipts"
}
$checkTarget destroy
set r [::bigip::Release new $release]
set plan [$app plan $r]
set first [lindex [$plan stages] 0]
set allocation [dict get [$first allocations] east]
set greenFound 0
foreach entry [$allocation after] {
    if {[[[$entry target] path] name] eq "checkout-green" && [$entry basis_points] == 500} {
        set greenFound 1
    }
}
if {[$first promotion] || !$greenFound} {
    error "application stages did not expose typed traffic allocations"
}
set cap [::bigip::Capture new {virtual_path /Common/vs rule /Common/r event HTTP_REQUEST records {}}]
if {[[$profiler replay $cap] frames] ne {}} {error "expected an empty TclOO replay"}
set bytecode [::bigip::BytecodeRecord new $selected]
set dis [$profiler disassemble $bytecode]
if {[[lindex [$dis instructions] 0] mnemonic] eq {} || ![llength [[$dis control_flow] blocks]]} {
    error "typed disassembly did not expose its instructions and blocks"
}
foreach input [list $bytecode $cap $r $m] {$input destroy}
if {[info object isa object $publicationPath] || [info object isa object $publicationFolder]} {
    error "destroying the manifest left owned paths or folders alive"
}

oo::class create ScriptedRest {
    method call {operation shape input} {
        if {$operation ne "rest_inspect" || $shape ne "inspection" ||
            [dict get $input route] ne {/mgmt/tm/ltm/virtual/{resource-id}} ||
            [dict get $input method] ni {GET HEAD OPTIONS} ||
            [dict get $input parameters] ne {/Common/checkout}} {
            error "unexpected TclOO route call"
        }
        return [dict create status 200 headers {{content-type application/json}} \
            encoding json body {name checkout}]
    }
}
set restFixture [ScriptedRest new]
set restDriver [::bigip::IControlRest new {host test.invalid username reader password fixture}]
set routes [::bigip::Adaptor new $restDriver $restFixture]
set route [$routes route {/mgmt/tm/ltm/virtual/{resource-id}}]
foreach verb {get head options} {
    set reply [$route $verb {/Common/checkout}]
    if {[$reply status] != 200 || [dict get [$reply body] name] ne "checkout" || [$reply encoding] ne "json"} {
        error "typed REST response did not preserve the body"
    }
}
$routes destroy
$restFixture destroy
$restDriver destroy
ScriptedRest destroy

set modelFile [file join $::env(BIGIP_TCL_PACKAGE_DIR) "model-[pid].scf"]
set file [open $modelFile w]
puts $file {
    ltm pool /Common/App/backend {
        members {
            /Common/App/named:8443 { address 192.0.2.45%7 }
            /Common/App/unresolved:8443 { }
            /Common/App/no-port { address 192.0.2.46 }
        }
    }
}
close $file
set namedDriver [::bigip::SCF new $modelFile]
set namedAdaptor [::bigip::Adaptor new $namedDriver]
try {
    set namedPool [$namedAdaptor pool /Common/App/backend]
    lassign [$namedPool members] named unresolved noPort
    if {[$named name] ne "/Common/App/named:8443" ||
        [[$named endpoint] address] ne "192.0.2.45" ||
        [[$named endpoint] route_domain] != 7 ||
        [$unresolved endpoint] ne {} ||
        [[$noPort endpoint] port] ne {} ||
        [llength [$namedPool destinations]] != 2} {
        error "pool member identity and endpoint did not stay distinct"
    }
} finally {
    $namedAdaptor destroy
    $namedDriver destroy
    file delete $modelFile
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

if {[info object isa object $vs] || [info object isa object $endpoint] ||
    [info object isa object $result] || [info object isa object $dis]} {
    error "destroying TclOO owners left child commands"
}
