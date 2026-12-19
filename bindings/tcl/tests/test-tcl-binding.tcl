# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0
package require json
package require json::write

set root [file normalize [file join [file dirname [info script]] .. .. ..]]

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

# The native package must not start a process, so a call to exec is an error.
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

set source [::bigip::SCF new [file join $root fixtures estate checkout.scf]]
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

set estate [::json::json2dict [fixture fixtures/estate/checkout-estate.json]]
dict set estate manifest [prepare_manifest [dict get $estate manifest]]
set preview [$planner preview [dict get $estate manifest] [dict get $estate observed]]
if {[dict get [lindex $preview end] id kind] ne "gtm/wideip/a"} {
    error "unexpected estate preview: $preview"
}

set release [::json::json2dict [fixture fixtures/estate/checkout-two-site-release.json]]
dict set release topology [prepare_manifest [dict get $release topology]]
set stages [dict get [$app plan $release] stages]
if {[llength $stages] != 2 || ![dict get [lindex $stages end] promotion]} {
    error "unexpected release stages: $stages"
}

set replay [$profiler replay [dict create virtual_path /Common/vs rule /Common/r event HTTP_REQUEST records ""]]
if {[dict get $replay frames] ne {}} {
    error "unexpected replay for an empty capture: $replay"
}

set path fixtures/profiler/opcode-probe.jsonl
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
set rehearsal [::json::json2dict [fixture fixtures/estate/checkout-rehearsal.json]]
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
set unknown [$adaptor observe [$adaptor object ltm/profile/http /Common/unsupported] {missing}]
if {[[$unknown observation] state] ni {absent unknown}} {error "unexpected identity-only projection"}
set obs [$vs observe {destination}]
if {[[$obs observation] state] ne "present" || [$obs writer] ne {}} {error "typed observation failed"}

set m [::bigip::Manifest new $deploymentManifest]
set site [lindex [$m sites] 0]
set mId [$m publication]
if {[[$site listener] kind] ne "ltm/virtual" || [$mId kind] ne "gtm/wideip/a"} {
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
set qualified [::bigip::ObjectId from_path east ltm/pool /Tenant/App/backend]
if {[$qualified partition] ne "Tenant" || [[$qualified path] name] ne "backend" ||
    [catch {::bigip::ObjectId from_path east ltm/pool backend}] != 1} {
    error "constructing an ObjectId did not validate and derive its partition"
}
$qualified destroy
set dnsIdentity [::bigip::ObjectId new {authority dns kind gtm/wideip/a name checkout.example.net}]
set nested [::bigip::ObjectId new {authority dns kind gtm/wideip/a name /Tenant/checkout.example.net}]
if {[$dnsIdentity path] ne {} || [$dnsIdentity partition] ne {} || [$dnsIdentity name] ne "checkout.example.net" ||
    [$nested partition] ne "Tenant"} {
    error "authority-only name was treated as a qualified path"
}
$dnsIdentity destroy
$nested destroy
set connected [$planner preview_with_drivers $m [dict create east $source]]
if {[[lindex [$connected diagnostics] 0] id] eq {}} {
    error "connected preview lost typed diagnostic identity"
}
set checkTarget [::bigip::FixtureBackend new $deploymentBaseline [dict create reject $mId]]
if {![[$planner check_deployment $m $checkTarget] ready]} {error "unexpected typed preflight blocker"}
set result [$planner deploy $m $checkTarget]
set restored [[lindex [$result writes] end] object]
if {[$result mode] ne "rolled_back" || [$restored kind] ne "ltm/monitor/tcp" ||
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
    # Members come in name order. BIG-IP stores a port for each member, so a member
    # without one has no endpoint.
    lassign [$namedPool members] named noPort unresolved
    if {[$named name] ne "/Common/App/named:8443" ||
        [[$named endpoint] address] ne "192.0.2.45" ||
        [[$named endpoint] route_domain] != 7 ||
        [$unresolved endpoint] ne {} ||
        [$noPort name] ne "/Common/App/no-port" || [$noPort endpoint] ne {} ||
        [llength [$namedPool destinations]] != 1} {
        error "pool member identity and endpoint did not stay distinct"
    }
} finally {
    $namedAdaptor destroy
    $namedDriver destroy
    file delete $modelFile
}

proc shop {description {application /Common/shop} {settings {}}} {
    set pool [::bigip::DeclaredResource new tm:ltm:pool [dict create \
        name [::bigip::value text web] description [::bigip::value text $description]]]
    return [::bigip::Declaration new $application [list $pool] $settings]
}
set before [shop before]
set after [shop after]
set plan [$app plan_declared $before $after]
set change [lindex [$plan changes] 0]
if {[$plan application] ne "/Common/shop" || [$plan action] ne "replace" ||
    [$plan previous] ne $before || [$plan desired] ne $after ||
    [$change name] ne "web" || [$change action] ne "update" || [$change properties] ne "description"} {
    error "unexpected application plan"
}
foreach {previous desired action} [list $after $before replace {} $after create $after {} delete $after $after unchanged] {
    if {[[$app plan_declared $previous $desired] action] ne $action} {
        error "expected the action $action"
    }
}
set rule [::bigip::DeclaredResource new tm:ltm:rule [dict create name [::bigip::value text web]] \
    [dict create fromData [::bigip::value dict [dict create text [::bigip::value text a]]]]]
set loaded [$app plan_declared {} [::bigip::Declaration new /Common/shop [list $rule]]]
if {[$loaded action] ne "create"} {
    error "unexpected plan for an object with other fields"
}
if {![catch {::bigip::DeclaredResource new tm:ltm:rule {} [dict create kind [::bigip::value text other]]}]} {
    error "accepted a setting that replaces the kind"
}
set empty [::bigip::Declaration new /Common/shop {}]
set generated [::bigip::Declaration new /Common/shop [list [::bigip::DeclaredResource new tm:ltm:pool \
    [dict create name [::bigip::value text web] generation [::bigip::value number 4]]]]]
foreach {pair detail} [list {{} {}} {reason no_declaration} \
        [list $before [shop after /Common/other]] \
        {desired /Common/other previous /Common/shop reason applications} \
        [list {} $empty] {application /Common/shop reason no_resources} \
        [list {} $generated] {kind tm:ltm:pool name web property generation reason read_only}] {
    if {![catch {$app plan_declared {*}$pair} message options]} {
        error "accepted declarations that do not make a plan"
    }
    lassign [dict get $options -errorcode] origin code found
    if {$origin ne "BIGIP" || $code ne "invalid_request" || [lsort -stride 2 $found] ne $detail} {
        error "unexpected error code: [dict get $options -errorcode]"
    }
}
if {![[[$app rehearse_declared $plan] comparison] confirmed]} {
    error "unexpected rehearsal"
}
foreach {choice outcome delivery} [list [list current [shop other /Common/other]] blocked NotSent \
        {fault refuse} refused Answered {fault lose_response} uncertain MaybeDelivered] {
    if {![catch {$app rehearse_declared $plan $choice} message options]} {
        error "expected the outcome $outcome"
    }
    set detail [lindex [dict get $options -errorcode] 2]
    if {[dict get $detail outcome] ne $outcome || [dict get $detail delivery] ne $delivery ||
        [dict get $detail application] ne "/Common/shop" ||
        [dict exists $detail blockers] != ($outcome eq "blocked") ||
        ($outcome eq "uncertain" && [llength [dict get $detail observed resources]] != 2)} {
        error "unexpected failure: $detail"
    }
}
set compared [$app compare_declared $after {{"name": "/Common/shop", "partition": "Common", "resources": [
    {"kind": "tm:ltm:pool", "properties": {"fullPath": "/Common/shop/web", "description": "other"}}]}}]
if {[[lindex [[$compared application] resources] 0] path] ne "/Common/shop/web" ||
    [[lindex [[$compared comparison] unconfirmed] 0] doubt] ne "different"} {
    error "unexpected comparison"
}
foreach arguments [list {after shop} {after /Common/app/shop} \
                       [list after /Common/shop [dict create partition [::bigip::value text Other]]]] {
    if {![catch {shop {*}$arguments}]} {
        error "accepted an application or a setting that is not valid: $arguments"
    }
}
set check [::bigip::DeclaredCheck new {ready false device {member one version 21.1.0 build 0.0.26}
    blockers {{reason missing_partition partition Store message {no Store}}
              {reason missing_resource resource {kind tm:ltm:pool name web} message {no web}}}
    comparison {missing {} unexpected {} unconfirmed {{kind tm:ltm:pool name web property monitor doubt not_reported}} incomplete 1}}]
lassign [$check blockers] partition resource
if {[$partition partition] ne "Store" || [$partition resource] ne {} ||
    [[$resource resource] name] ne "web" || [[$check comparison] confirmed] || ![[$check comparison] incomplete] ||
    [[lindex [[$check comparison] unconfirmed] 0] doubt] ne "not_reported"} {
    error "unexpected application check"
}
$check destroy

set rest [::bigip::IControlRest new {host test.invalid username reader password fixture}]
set restClient [::bigip::Adaptor new $rest]
if {![catch {$restClient rest_inspect POST /mgmt/tm/ltm/virtual} message options] ||
    [dict get $options -errorcode] ne {BIGIP invalid_request}} {
    error "REST inspection accepted a mutation"
}

# The public settings have no password or passphrase.
foreach driver [list $rest [::bigip::UCS new fixture {passphrase sentinel}]] {
    set public [$driver configuration]
    if {[dict exists $public password] || [dict exists $public passphrase]} {
        error "the settings show a credential: $public"
    }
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

# A secret token, the resolvers, the map of an agent, and the values that a driver gets.
set value sentinel-hunter2
set toml {
[sources.vault-prod]
kind = "vault"
address = "https://vault.shop.example:8200"
allow = [{ application = "checkout", locations = ["kv/shop/*"] }]

[secrets.checkout-probe]
source = "vault-prod"
secret = "kv/shop/probe#password"
version = "3"
}
proc refused {code script} {
    if {![catch {uplevel 1 $script} message options] ||
        [lrange [dict get $options -errorcode] 0 [llength $code]-1] ne $code} {
        error "expected $code: $message"
    }
    if {[string first $::value $message] >= 0} {error "the error has the secret"}
    # Tcl also keeps the arguments of each call.
    if {[lindex $code 1] eq "SECRET" &&
        [string first sentinel [list $options $::errorInfo [info errorstack]]] >= 0} {
        error "the error options have the secret"
    }
}
proc same {found expected} {
    if {$found ne $expected} {error "expected $expected, not $found"}
}
set probe [::bigip::SecretToken new checkout-probe]
set located [::bigip::SecretToken new kv/shop/probe {source vault-prod version 12}]
if {[$located text] ne "kv/shop/probe in vault-prod version 12" || [$probe text] ne "checkout-probe" ||
    [$probe source] ne {} || [$located version] ne "12"} {
    error "unexpected secret token"
}
set map [::bigip::SecretMap new $toml]
if {[$map sources] ne {vault-prod vault} || [$map names] ne "checkout-probe"} {
    error "unexpected secret map"
}
set lookup [$map lookup checkout $probe]
foreach {field expected} {
    application checkout kind vault location kv/shop/probe#password source vault-prod version 3
    settings {address https://vault.shop.example:8200}
} {
    same [dict get $lookup $field] $expected
}
set lookup [$map lookup checkout [::bigip::SecretToken new kv/shop/probe {source vault-prod}]]
same [dict get $lookup version] {}
refused {BIGIP SECRET not_allowed} {$map lookup bank $probe}
refused {BIGIP SECRET unknown_secret} {$map lookup checkout [::bigip::SecretToken new other]}
refused {BIGIP SECRET invalid_token} {$map lookup checkout [::bigip::SecretToken new "two words"]}
refused {BIGIP invalid_request} {::bigip::SecretMap new "${toml}password = \"$value\""}
refused {BIGIP invalid_request} {::bigip::SecretMap new "token = $value"}

proc store {answer lookup} {return $answer}
proc password {lookup} {return $::value}
proc broken {lookup} {error $::value}
set agent [::bigip::SecretAgent new $map [list vault [list store $value]]]
$agent check checkout $probe
set kept [$agent with checkout $probe secret {
    if {[$secret reveal] ne $value || [$secret length] != [string length $value]} {error "unexpected secret"}
    set secret
}]
if {[info object isa object $kept] || [info exists secret]} {error "the agent kept a secret"}
proc absent {lookup} {throw {BIGIP SECRET not_found} "$::value is not here"}
foreach {code command} {
    resolver_failed broken resolver_failed {store} not_found absent
    invalid_value {store {}} invalid_value {store {$M$sentinel}}
} {
    set other [::bigip::SecretAgent new $map [list vault $command]]
    refused [list BIGIP SECRET $code] {$other check checkout $probe}
    $other destroy
}
set other [::bigip::SecretAgent new $map {}]
refused {BIGIP SECRET no_resolver} {$other check checkout $probe}
$other destroy

# The files and the arguments have the same cases in each language.
proc lookup {location {version {}}} {
    return [dict create location $location source {} version $version kind {} settings {} application {}]
}
proc finds {resolver location expected} {
    set status [catch {uplevel #0 [list {*}$resolver [lookup $location]]} found options]
    if {$expected eq "null"} {
        same [list $status [dict get $options -errorcode]] {1 {BIGIP SECRET not_found}}
    } else {
        same [list $location $status $found] [list $location 0 $expected]
    }
}
set secretFixtures [file join $root fixtures secrets]
set cases [::json::json2dict [fixture fixtures/secrets/expected.json]]
set given [dict get $cases arguments given]
set savedArguments $argv
set argv $given
set dotenv [::bigip::DotEnvSecretResolver [file join $secretFixtures example.env]]
set pairs [::bigip::KeyValueSecretResolver [file join $secretFixtures example.properties]]
foreach {resolver expected} [list \
    $dotenv [dict get $cases example.env] $pairs [dict get $cases example.properties] \
    [::bigip::ArgumentSecretResolver] [dict get $cases arguments expected] \
    [::bigip::ArgumentSecretResolver ::given] [dict get $cases arguments expected]] {
    dict for {location result} $expected {finds $resolver $location $result}
    if {[string first sentinel $resolver] >= 0} {error "a resolver shows a value"}
    refused NONE {{*}$resolver [lookup plain 2]}
}
set argv $savedArguments
finds [::bigip::DotEnvSecretResolver [file join $secretFixtures example.env] KV_] shop-api-key sentinel-path
dict for {name place} [dict get $cases failures] {
    set command [expr {[file extension $name] eq ".env" ? "DotEnvSecretResolver" : "KeyValueSecretResolver"}]
    if {![catch {{*}[::bigip::$command [file join $secretFixtures $name]] [lookup good]} message options] ||
        ![string match "$place *" $message] || [string first sentinel [list $message $options]] >= 0} {
        error "unexpected failure: $message"
    }
}
foreach refusedArguments [dict get $cases arguments refused] {
    refused NONE {::bigip::ArgumentSecretResolver ::refusedArguments}
}
set chain [::bigip::ChainSecretResolver absent $pairs {store last}]
finds $chain equals sentinel=one=two
finds $chain absent last

# Only the driver gets the value, and it gives it only to one request.
oo::class create Device {
    variable requests answer
    constructor {{state {return {state encrypted}}}} {
        set requests {}
        set answer $state
    }
    method call {operation shape input} {
        lappend requests $operation [dict get $input value]
        eval $answer
    }
    method requests {} {return $requests}
}
proc write {device resolver {token {}} {driver {::bigip::IControlRest}} {transport {}}} {
    if {$token eq {}} {set token $::probe}
    set source [$driver new {host test.invalid username writer password fixture} {*}$transport -secrets $resolver]
    set adaptor [::bigip::Adaptor new $source -bridge $device]
    try {
        return [$adaptor write_secret "ltm monitor http" /Common/probe password $token]
    } finally {
        $adaptor destroy
        $source destroy
    }
}
dict for {location variable} [dict get $cases environment] {
    set ::env($variable) $value
    set ::env(BIGIP_$variable) prefixed
    set token [::bigip::SecretToken new $location]
    set device [Device new]
    same [write $device [::bigip::EnvSecretResolver] $token] encrypted
    write $device [::bigip::EnvSecretResolver BIGIP_] $token
    same [$device requests] [list secret_write $value secret_write prefixed]
    unset ::env($variable) ::env(BIGIP_$variable)
}
same [write [Device new {return {state not_shown}}] password {} ::bigip::TMSH] not_shown

# An agent is the resolver of a driver, and its errors keep their reasons.
proc where {lookup} {return "[dict get $lookup location] [dict get $lookup version]"}
set shop [::bigip::SecretAgent new $map {vault where}]
set device [Device new]
write $device [$shop for_application checkout]
write $device [$shop for_application checkout] [::bigip::SecretToken new kv/shop/other {source vault-prod version 4}]
same [$device requests] {secret_write {kv/shop/probe#password 3} secret_write {kv/shop/other 4}}
# In a chain, the next resolver gets only a secret that the source does not have.
set device [Device new]
foreach {resolvers application expected} {
    {vault absent} checkout {} {vault absent} bank not_allowed
    {vault broken} checkout resolver_failed {} checkout no_resolver
} {
    set other [::bigip::SecretAgent new $map $resolvers]
    set chain [::bigip::ChainSecretResolver [$other for_application $application] {store next}]
    if {$expected eq {}} {
        same [write $device $chain] encrypted
        refused {BIGIP SECRET not_found} {$other get $application $probe}
        refused {BIGIP SECRET not_found} {write $device [$other for_application $application]}
    } else {
        refused [list BIGIP SECRET $expected] {write $device $chain}
    }
    $other destroy
}
same [$device requests] {secret_write next}
set unused [Device new]
refused {BIGIP SECRET not_allowed} {write $unused [$shop for_application bank]}
refused {BIGIP SECRET no_resolver} {write $unused {}}
refused {BIGIP SECRET not_found} {write $unused absent}
refused {BIGIP SECRET resolver_failed} {
    write $unused [::bigip::ChainSecretResolver [::bigip::KeyValueSecretResolver \
        [file join $secretFixtures no-name.properties]] password]
}
refused NONE {write $unused broken "checkout probe"}
refused {BIGIP invalid_request} {write $unused broken {} ::bigip::TMSH rest}
set archive [::bigip::SCF new absent.scf]
set adaptor [::bigip::Adaptor new $archive -bridge $unused]
refused {BIGIP invalid_request} {$adaptor write_secret "ltm monitor http" /Common/probe password $probe}
same [$unused requests] {}
refused {BIGIP SECRET refused} {
    write [Device new {
        return -code error -errorcode {BIGIP conflict {secret {reason refused delivery Answered}}} "it is not valid"
    }] password
}
# The library refuses a field that is not for a secret, before it opens a connection.
set driver [::bigip::IControlRest new {host test.invalid username writer password fixture} -secrets password]
set unsafe [::bigip::Adaptor new $driver]
refused {BIGIP invalid_request} {$unsafe write_secret "ltm monitor http" /Common/probe description $probe}
if {[string first sentinel [list $options $::errorInfo [info errorstack]]] >= 0} {
    error "the error options have the secret"
}
foreach object [list $adaptor $archive $unsafe $driver] {$object destroy}

# A failed read keeps the password of the driver out of the error, its trace and its stack.
# The settings of a driver are not arguments of a call that Tcl records.
set driver [::bigip::IControlRest new {host test.invalid port 9 username u password sentinel-hunter2 timeout_seconds 1}]
set reader [::bigip::Adaptor new $driver]
foreach script {
    {[$reader pool /C/p] members}
    {$reader observe {kind ltm/pool name /C/p} x}
    {$reader tmsh {component {ltm pool}}}
} {
    if {![catch $script message options]} {error "expected an error: $script"}
    if {[string first sentinel [list $message $options $::errorInfo [info errorstack]]] >= 0} {
        error "the error of $script has the password"
    }
}
foreach object [list $reader $driver] {$object destroy}

# A driver that is a Tcl command, which is also the device.
namespace eval device {
    variable identity [dict create \
        /mgmt/tm/sys/version {{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}} \
        /mgmt/tm/cm/device {{"items":[{"selfDevice":true,"machineId":"lab"}]}}]
    variable changes {}
    variable before {}
}
proc device::send {name request} {
    variable identity
    variable changes
    variable before
    if {[namespace current] ne "::device" || $name ne "two words"} {error "unexpected call"}
    if {[lsort [dict keys $request]] ne {body headers method target}} {error "unexpected request"}
    set path [lindex [split [dict get $request target] ?] 0]
    eval $before
    set headers [list Set-Cookie a=1 Set-Cookie b=é]
    if {[dict exists $identity $path]} {
        return [dict create status 200 headers $headers body [dict get $identity $path]]
    }
    if {$path ne "/mgmt/tm/ltm/monitor/http/~Common~probe"} {
        return {status 404 body {{"code":404,"message":"The requested object was not found."}}}
    }
    if {[dict get $request method] eq "PATCH"} {
        lappend changes [dict get $request headers] [dict get $request body]
    }
    set secret [expr {[llength $changes] ? {,"password":"$M$ab$sealed"} : {}}]
    set kind {"kind":"tm:ltm:monitor:http:httpstate","name":"probe","fullPath":"/Common/probe"}
    return [dict create status 200 body "{$kind$secret}"]
}
# The device is in this process.
set source [::bigip::Exchange new {device::send {two words}} -secrets password -verify_tls 1]
set adaptor [::bigip::Adaptor new $source]
# An exchange that does not say that it verifies the appliance gets no secret.
set unverified [::bigip::Adaptor new [::bigip::Exchange new {device::send {two words}} -secrets password]]
refused {BIGIP SECRET not_written} {$unverified write_secret "ltm monitor http" /Common/probe password $probe}
proc version {} {return [$::adaptor rest_inspect GET /mgmt/tm/sys/version]}
proc secret {{object /Common/probe}} {
    return [$::adaptor write_secret "ltm monitor http" $object password $::probe]
}
set reply [version]
same [dict get $reply status] 200
same [dict get $reply headers] [list {set-cookie a=1} [list set-cookie b=é]]
same [$source failure] {}

set plain $value
set value sentinel-é€
same [secret] encrypted
set value $plain
same [dict get [lindex $device::changes 0] content-type] application/json
same [encoding convertfrom utf-8 [lindex $device::changes 1]] "{\"password\":\"sentinel-é€\"}"
refused {BIGIP SECRET not_written} {secret /Common/absent}
set device::changes {}

# The text of an error in the command is only in the method `failure`.
foreach {before failed} [list \
    {throw {SHOP LOST} $::value} {{SHOP LOST} sentinel} {return -level 0 -code break} {} \
    {return {status 200 body}} {} {return {headers {}}} {} {return {status 2000}} {} {return {status 20x}} {} \
    {return {status 200 headers a}} {} [list return [dict create status 200 body €]] {} \
] {
    set device::before $before
    if {![catch version message options]} {error "the exchange accepted a failure"}
    same [dict get $options -errorcode] {BIGIP driver_error}
    if {[string first sentinel [list $message $options $::errorInfo [info errorstack]]] >= 0} {
        error "the error has the text of the command"
    }
    if {![string match "*: the command of the exchange failed" $message]} {error "unexpected message: $message"}
    lassign [$source failure] text details
    if {$text eq {} && [dict get $details -code] != 3} {error "the exchange has no failure"}
    if {$failed ne {}} {
        same [dict get $details -errorcode] [lindex $failed 0]
        if {![string match [lindex $failed 1]* $text]} {error "unexpected failure: $text"}
    }
}
foreach headers [list {{not a name} text} [list X-Text two\nlines] [list X-Text €]] {
    set device::before [list return [dict create status 200 headers $headers]]
    refused {BIGIP driver_error} version
    same [$source failure] {}
}
set device::before {if {[dict get $request method] eq "PATCH"} {error $::value}}
refused {BIGIP SECRET uncertain} secret
same [lindex [$source failure] 0] $value

# The command can use another adaptor, and its errors do not change the caller.
set device::before {
    set ::device::before {}
    catch {$::adaptor rest_inspect GET /mgmt/tm/absent}
    ::version
}
same [dict get [version] status] 200
same $device::changes {}

refused {BIGIP invalid_request} {$source configuration}
refused {BIGIP invalid_request} {
    $adaptor apply_declared [[::bigip::Application new] plan_declared {} {}]
}
set program [::bigip::Adaptor new $source -bridge [::bigip::Bridge new /absent/bridge]]
refused {BIGIP invalid_request} {$program rest_inspect GET /mgmt/tm/sys/version}
foreach object [list $program $adaptor $source] {$object destroy}

set secretManifest [prepare_manifest [dict get [::json::json2dict [fixture \
    fixtures/estate/checkout-rehearsal.json]] manifest]]
set secretObjects [lmap object [dict get $secretManifest objects] {
    if {[dict get $object id kind] eq "ltm/virtual"} {
        dict set object desired [::bigip::Value dict [dict create password [::bigip::SecretToken new other]]]
    }
    set object
}]
dict set secretManifest objects $secretObjects
set secretEstate [::bigip::Estate new]
set secretObserved [lmap object $secretObjects {
    dict create id [dict get $object id] observation {state versioned_absent revision 1}
}]
set found [$secretEstate secrets $secretManifest]
if {[dict keys $found] ne "east" || [[lindex [dict get $found east] 0] text] ne "other"} {
    error "unexpected estate secrets"
}
foreach {options expected} [list {} 0 [list agents [dict create east $map]] 1] {
    set backend [::bigip::FixtureBackend new $secretObserved $options]
    set reasons [lmap blocker [dict get [$secretEstate check_deployment $secretManifest $backend] blockers] {
        dict get $blocker reason
    }]
    if {([lsearch $reasons "*the secret map has no secret other"] >= 0) != $expected} {
        error "unexpected secret blockers: $reasons"
    }
}

puts "Tcl [info patchlevel]: native operations, managed reads and estate compensation verified"

# The adaptor layer: adaptor, device, view, transaction, run and outcome.
source [file join [file dirname [info script]] adaptor test-adaptor.tcl]
source [file join [file dirname [info script]] model test-kinds.tcl]

if {[info object isa object $vs] || [info object isa object $endpoint] ||
    [info object isa object $result] || [info object isa object $dis]} {
    error "destroying TclOO owners left child commands"
}
