# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT
# Fields that hold nested blocks, over fixtures/blocks.scf.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::blocks_test {}

proc ::blocks_test::same {found expected what} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

proc ::blocks_test::load {} {
    set file [file normalize [file join [file dirname [info script]] .. .. .. .. fixtures blocks.scf]]
    set driver [::bigip::ArchiveDriver new [::bigip::Connection file $file] -format scf]
    set device [[::bigip::Adaptor open [dict create backup $driver]] device backup]
    return [$device load -kinds {ltm::ProfileHttp net::DnsResolver net::TunnelsTunnel apm::PolicyPolicyItem}]
}

proc ::blocks_test::one_block_has_typed_fields_and_links {view} {
    # The file leaves out the block, so each of its fields is unknown.
    set plain [[$view get ltm::ProfileHttp /Common/plain] explicit_proxy]
    same [catch {$plain enabled} message options] 1 "a field that the file does not give"
    same [lindex [dict get $options -errorcode] 2] bigip.view.not-provided "error code"
    set proxy [[$view get ltm::ProfileHttp /Common/proxy] explicit_proxy]
    same [$proxy enabled] 1 enabled
    same [$proxy host_names] {proxy.example.com proxy.example.net} "host names"
    same [[$proxy parent] name] /Common/proxy "owner of the block"
    same [[$proxy tunnel_name] name] /Common/clients tunnel
}

proc ::blocks_test::blocks_with_names_are_a_dictionary_at_each_depth {view} {
    set zones [[$view get net::DnsResolver /Common/names] forward_zones]
    same [dict keys $zones] {example.com example.net} zones
    set servers [[dict get $zones example.com] nameservers]
    same [dict keys $servers] {192.0.2.53:53 192.0.2.54:53} "name servers"
}

proc ::blocks_test::blocks_without_names_keep_their_order {view} {
    set rules [[$view get apm::PolicyPolicyItem /Common/start] rules]
    same [lmap rule $rules {$rule caption}] {Successful fallback} captions
    same [lmap rule $rules {[$rule next_item] name}] {/Common/allow /Common/deny} "next items"
}

apply {{} {
    set view [load]
    one_block_has_typed_fields_and_links $view
    blocks_with_names_are_a_dictionary_at_each_depth $view
    blocks_without_names_keep_their_order $view
} ::blocks_test}
puts "Tcl [info patchlevel]: model blocks verified"
