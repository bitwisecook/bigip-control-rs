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
set native [::bigip::Client new]
if {[dict get [::json::json2dict [$native invoke $request]] result mode] ne "all_of"} {
    error "native JSON compatibility failed"
}
$native destroy

set legacy [::bigip::Bridge new]
if {[dict get [::json::json2dict [$legacy invoke $request]] result mode] ne "all_of"} {
    error "legacy Tcl client name did not call the native extension"
}
$legacy destroy
foreach class {::bigip::Client ::bigip::Bridge} {
    if {![catch {$class new /does-not-exist} message options] ||
        [lrange [dict get $options -errorcode] 0 2] ne {BIGIP INVALID bigip.tcl.argument}} {
        error "the client must refuse an executable override: $message"
    }
}

set unicode [encoding convertfrom utf-8 [binary format H* f09f9a8000c3a9]]
if {![catch {::bigip::_native_call $unicode {{0 {}}}} message options] ||
    [lrange [dict get $options -errorcode] 0 2] ne {BIGIP UNSUPPORTED bigip.protocol.operation} ||
    $message ne "unknown operation $unicode"} {
    error "native error did not preserve Unicode and embedded NUL"
}

set source [::bigip::ArchiveDriver new [::bigip::Connection file [file join $root fixtures estate checkout.scf]]]
set client [::bigip::Client new]
set planner [::bigip::Estate new $client]
set app [::bigip::Application new $client]
set profiler [::bigip::Profiler new $client]

set policy [::bigip::MonitorPolicy parse /Common/tcp $client]
if {[$policy mode] ne "all_of" || [$policy monitors] ne "/Common/tcp"} {
    error "unexpected monitor policy: [$policy to_dict]"
}
set quorum [::bigip::MonitorPolicy parse {min 1 of { /Common/Checkout/tcp /Common/https }}]
if {[$quorum mode] ne "at_least" || [$quorum minimum] != 1 ||
    [$quorum monitors] ne {/Common/Checkout/tcp /Common/https}} {
    error "unexpected typed monitor policy: [$quorum to_dict]"
}
foreach object [list $policy $quorum] {$object destroy}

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

if {![catch {::bigip::MonitorPolicy parse {invalid monitor expression}} message options] ||
    [lrange [dict get $options -errorcode] 0 2] ne {BIGIP INVALID bigip.protocol.invalid-request}} {
    error "expected a structured native rejection"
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
foreach method {check_deployment deploy} {
    if {![catch {$planner $method $deploymentManifest [dict create east $source]} message options] ||
        [lrange [dict get $options -errorcode] 0 2] ne {BIGIP INVALID bigip.tcl.argument}} {
        error "$method accepted drivers: $message"
    }
}

set manifest [dict get $rehearsal manifest]
set preview [$planner preview_with_drivers $manifest [dict create east $source]]
if {[llength [dict get $preview diagnostics]] != 3 ||
    [dict get [lindex [dict get $preview steps] end] action] ne "blocked"} {
    error "connected preview did not block publication: $preview"
}


set scoped [::bigip::Endpoint new {/Common/App/nested/[2001:db8::21%0]:any} $client]
if {[$scoped family] != 6 || [$scoped ip] ne "2001:db8::21" ||
    [[$scoped route_domain_object] id] != 0 || [$scoped route_domain] ne "0" || [$scoped port] ne "0" || [$scoped port_spelling] ne "any" ||
    [[[$scoped folder] parent] path] ne "/Common/App" ||
    [[$scoped folder] segments] ne {App nested}} {
    error "endpoint lost a route domain, wildcard or folder"
}
foreach {one other equal} {
    /Common/10.0.0.1%5:any /Common/10.0.0.1%5:0 1
    {[2001:db8:0::1]:443} 2001:db8::1.443 1
    10.0.0.1:443 10.0.0.1%0:443 0
    10.0.0.1:443 10.0.0.1:80 0
    10.0.0.1:443 10.0.0.1 0
    10.0.0.1:443 /Common/10.0.0.1:443 0
} {
    if {[[::bigip::Endpoint new $one] equals [::bigip::Endpoint new $other]] != $equal} {
        error "the comparison of $one and $other is not $equal"
    }
}
set fqdn [::bigip::Endpoint new backend.example.net]
if {[$fqdn address] ne "backend.example.net" || [$fqdn port] ne {} ||
    [$fqdn route_domain] ne {} || [$fqdn ip] ne {}} {
    error "an omitted endpoint component did not stay empty"
}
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
set diagnostic [lindex [$connected diagnostics] 0]
if {[$diagnostic id] eq {} || [$diagnostic code] ne "bigip.read.failed" ||
    [$diagnostic class] ne "unsupported" || [$diagnostic delivery] ne "not-sent"} {
    error "connected preview lost typed read diagnostic"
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

# A member has an endpoint only when its address is known. A name can stand for any address.
proc member {name {address {}}} {
    set fields [expr {$address eq {} ? {} : [dict create address [dict create state known type text value $address]]}]
    return [dict create key [list ltm/pool/members $name] fields $fields]
}
foreach {name address expected} {
    /Common/App/named:8443 192.0.2.45%7 {192.0.2.45 7 8443}
    /Common/2001:db8::1.443 2001:db8::1 {2001:db8::1 {} 443}
    /Common/192.0.2.20:0 {} {192.0.2.20 {} 0}
    /Common/App/unresolved:8443 {} {}
} {
    set endpoint [::bigip::Endpoint of_member [member $name $address]]
    set found [expr {$endpoint eq {} ? {} : [list [$endpoint ip] [$endpoint route_domain] [$endpoint port]]}]
    if {$found ne $expected} {error "$name: expected the endpoint $expected, not $found"}
    if {$endpoint ne {}} {$endpoint destroy}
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
    lassign [dict get $options -errorcode] origin type code fields
    if {$origin ne "BIGIP" || $type ne "INVALID" || $code ne "bigip.protocol.invalid-request" ||
        [lsort -stride 2 [dict get $fields detail]] ne $detail} {
        error "unexpected error code: [dict get $options -errorcode]"
    }
}
if {![[[$app rehearse_declared $plan] comparison] confirmed]} {
    error "unexpected rehearsal"
}
foreach {choice outcome delivery} [list [list current [shop other /Common/other]] blocked not-sent \
        {fault refuse} refused answered {fault lose_response} uncertain maybe-delivered] {
    if {![catch {$app rehearse_declared $plan $choice} message options]} {
        error "expected the outcome $outcome"
    }
    set detail [dict get [lindex [dict get $options -errorcode] 3] detail]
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

foreach object [list $scoped $fqdn $profiler $app $planner] {
    $object destroy
}
if {![info object isa object $client] || ![info object isa object $source]} {
    error "destroying a client destroyed a shared object"
}
$client destroy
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
refused {BIGIP INVALID bigip.protocol.invalid-request} {::bigip::SecretMap new "${toml}password = \"$value\""}
refused {BIGIP INVALID bigip.protocol.invalid-request} {::bigip::SecretMap new "token = $value"}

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

# Environment lookups preserve their catalogue names and prefixes.
dict for {location variable} [dict get $cases environment] {
    set ::env($variable) $value
    set ::env(BIGIP_$variable) prefixed
    finds [::bigip::EnvSecretResolver] $location $value
    finds [::bigip::EnvSecretResolver BIGIP_] $location prefixed
    unset ::env($variable) ::env(BIGIP_$variable)
}

# An agent supplies a version and location to the resolver. The chain advances
# only when the preceding resolver reports an absent value.
proc where {lookup} {return "[dict get $lookup location] [dict get $lookup version]"}
set shop [::bigip::SecretAgent new $map {vault where}]
same [$shop with checkout $probe resolved {$resolved reveal}] {kv/shop/probe#password 3}
set versioned [::bigip::SecretToken new kv/shop/other {source vault-prod version 4}]
same [$shop with checkout $versioned resolved {$resolved reveal}] {kv/shop/other 4}
$versioned destroy
$shop destroy
set other [::bigip::SecretAgent new $map {vault absent}]
finds [::bigip::ChainSecretResolver [$other for_application checkout] {store next}] checkout-probe next
refused {BIGIP SECRET not_allowed} {
    {*}[::bigip::ChainSecretResolver [$other for_application bank] {store next}] [lookup checkout-probe]
}
$other destroy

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

puts "Tcl [info patchlevel]: native operations and estate compensation verified"

# The adaptor layer: adaptor, device, view, transaction, run and outcome.
source [file join [file dirname [info script]] adaptor test-adaptor.tcl]
source [file join [file dirname [info script]] driver test-raw.tcl]
source [file join [file dirname [info script]] model test-kinds.tcl]
source [file join [file dirname [info script]] model test-links.tcl]
source [file join [file dirname [info script]] model test-lists.tcl]
source [file join [file dirname [info script]] model test-blocks.tcl]
source [file join [file dirname [info script]] model test-variables.tcl]

if {[info object isa object $result] || [info object isa object $dis]} {
    error "destroying TclOO owners left child commands"
}
