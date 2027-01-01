# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The classes of the documents of the engines, over fixtures/documents.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::documents_test {
    variable fixtures [file normalize [file join [file dirname [info script]] .. .. .. .. fixtures]]
}

proc ::documents_test::same {found expected {what value}} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

proc ::documents_test::refused {code script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $code, but the script succeeded"}
    same [lindex [dict get $options -errorcode] 2] $code $message
    return $message
}

proc ::documents_test::read_file {name} {
    variable fixtures
    set channel [open [file join $fixtures documents $name]]
    fconfigure $channel -encoding utf-8
    try {return [read $channel]} finally {close $channel}
}

proc ::documents_test::class_of {object} {return [info object class $object]}

proc ::documents_test::a_service_leads_to_its_certificate_and_key {} {
    set document [::bigip::document::parse as3 [read_file as3.json] as3::Adc]
    foreach finding [$document findings] {
        if {[dict get $finding level] eq "error"} {error $finding}
    }
    set service [lindex [$document all as3::ServiceHttps] 0]
    set entry [lindex [[$service server_tls] certificates] 0]
    set certificate [$entry certificate]
    same [class_of $certificate] ::bigip::document::as3::Certificate
    same [$certificate certificate] "fixture certificate"
    same [$certificate private_key] fixture-hush-key
    set user [lindex [[$certificate node] used_by] 0]
    same [dict get $user path] /shop/web/tls/certificates/0/certificate
    same [dict get $user object] $entry
    set web [dict get [[dict get [[$document root] objects] shop] objects] web]
    set pool [$service pool]
    same $pool [dict get [$web objects] pool]
    same $pool [$document at /shop/web/pool]
    same [$document at /shop/web/none] {}
    lassign [$pool monitors] word health
    same $word http
    same [$health receive] ok
    same [[$health node] parent] $web
    same [list [[$health node] name] [[$health node] path]] {health /shop/web/health}
    same [$document all as3::Monitor] [list $health]
    $document destroy
    same [info object isa object $service] 0 "an object of a destroyed document"
}

proc ::documents_test::each_value_has_its_form {} {
    set document [::bigip::document::parse as3 [read_file as3.json]]
    set service [lindex [$document all as3::ServiceHttps] 0]
    lassign [$service virtual_addresses] first second
    same [list [$first text] [$second prefix]] {192.0.2.10 128}
    same [$service virtual_port] 443
    set pool [$service pool]
    same [$pool load_balancing_mode] least-connections-member
    same [expr {"least-connections-member" in [as3_class Pool words load_balancing_mode]}] 1
    same [[[$document root] controls] archive_timestamp] 1798137000000
    same [list [$pool minimum_members_active] [$pool label]] {1 {}}
    same [list [[$pool node] given loadBalancingMode] [[$pool node] given minimumMembersActive]] {1 0}
    if {[catch {$pool label x} message options] == 0} {error "a read took an argument"}
    same [lindex [dict get $options -errorcode] 1] WRONGARGS
    $document destroy
}

proc ::documents_test::as3_class {name args} {
    return [[::bigip::document::class as3::$name] {*}$args]
}

proc ::documents_test::a_link_finds_its_object_in_a_view {} {
    variable fixtures
    set document [::bigip::document::parse as3 [read_file as3.json]]
    set link [[lindex [$document all as3::ServiceHttps] 0] profile_http]
    same [list [$link path] [$link kinds]] {/Common/http ltm/profile/http}
    set driver [::bigip::ArchiveDriver new [::bigip::Connection file [file join $fixtures checkout.scf]] -format scf]
    set device [[::bigip::Adaptor open [dict create east-a $driver]] device east-a]
    set view [$device load -kinds ltm::Pool]
    set pool [lindex [$view all ltm::Pool] 0]
    set link [::bigip::document::DeviceLink new [$pool name] ltm/pool]
    same [$link find $view] $pool
    set none [::bigip::document::DeviceLink new /Common/none ltm/pool]
    refused bigip.view.not-found {$none find $view}
    foreach kinds {ltm/profile/http ltm/monitor/* {}} {
        set none [::bigip::document::DeviceLink new /Common/none $kinds]
        refused bigip.view.not-loaded {$none find $view}
    }
}

proc ::documents_test::parse_takes_the_class_of_one_block {} {
    set monitor {{"class": "Monitor", "monitorType": "http"}}
    foreach class {as3::MonitorHttp as3::Monitor} {
        set document [::bigip::document::parse as3 $monitor $class]
        same [class_of [$document root]] ::bigip::document::as3::MonitorHttp
    }
    refused bigip.document.type {::bigip::document::parse as3 $monitor as3::MonitorTcp}
    refused bigip.tcl.argument {::bigip::document::parse as3 $monitor onboarding::Vlan}
    refused bigip.tcl.argument {::bigip::document::parse as3 $monitor as3::None}
    refused bigip.tcl.argument {::bigip::document::parse none $monitor}
    set message [refused bigip.call.argument {::bigip::document::parse as3 "{\"passphrase\": \"hush"}]
    if {[string match *hush* $message]} {error "the error shows a secret"}
}

proc ::documents_test::a_block_gives_its_native_object {} {
    set document [::bigip::document::parse onboarding [read_file do.json]]
    set own [lindex [$document all onboarding::SelfIp] 0]
    set address [$own object]
    same [list [$address kind] [$address name]] {net/self /Common/internal-self}
    same [$address vlan] [[$own vlan] object]
    same [[[$own vlan] object] tag] 4094
    same [llength [[[$document root] view] all net::Vlan]] 2
    same [[$own traffic_group] path] /Common/traffic-group-local-only
    set document [::bigip::document::parse declarative_api [read_file declared.json]]
    lassign [[$document root] resources] server unknown pool
    same [[$server object] default_pool] [$pool object]
    refused bigip.declared.kind {$unknown object}
}

proc ::documents_test::a_fault_is_an_error_at_the_read {} {
    set document [::bigip::document::parse onboarding [read_file do-faults.json]]
    refused bigip.document.type {[$document at /Common/wrong-type] tag}
    refused bigip.document.no-object {[$document at /Common/no-value] tag}
    refused bigip.document.missing {[$document at /Common/no-vlan] vlan}
    foreach name {later-class later-word} {
        same [class_of [$document at /Common/$name]] ::bigip::document::UnknownBlock
    }
    foreach block [$document all Block] {
        if {[string match *hush* [[$block node] text]]} {error "a path shows a secret"}
    }
    if {[string match *hush* [$document findings]]} {error "a finding shows a secret"}
}

proc ::documents_test::each_engine_has_its_classes {} {
    set json {{"name": "mine/other", "parameters": {"size": 5}}}
    same [dict get [[[::bigip::document::parse fast $json] root] parameters] size] 5
    set json {{"name": "shop", "template": "/Common/f5.http"}}
    same [[[[::bigip::document::parse iapps $json] root] template] kinds] sys/application/template
    set json {{"name": "shop", "inputProperties": [{"id": "port", "type": "NUMBER", "value": 80}]}}
    set input [lindex [[[::bigip::document::parse iapps_lx $json] root] input_properties] 0]
    same [$input value] 80
    # A property must not replace a method of the runtime.
    foreach engine {as3 declarative_api onboarding fast iapps iapps_lx} {
        foreach class [::bigip::document::classes $engine] {
            foreach name [$class properties] {
                if {$name in {node destroy my self next own}} {error "$class has the property $name"}
            }
        }
    }
}

foreach test [lsort [info procs ::documents_test::*]] {
    if {[string match *_* [namespace tail $test]] && [namespace tail $test] ni {read_file class_of as3_class}} {$test}
}
puts "Tcl documents: ok"
