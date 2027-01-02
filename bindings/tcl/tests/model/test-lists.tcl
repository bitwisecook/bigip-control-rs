# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Fields that hold a list, and words that the catalogue does not have, over fixtures/lists.scf.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::lists_test {}

proc ::lists_test::same {found expected {what value}} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

proc ::lists_test::refused {prefix script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $prefix, but the script succeeded"}
    set code [dict get $options -errorcode]
    if {[lrange $code 0 [llength $prefix]-1] ne $prefix} {error "expected $prefix, not $code: $message"}
}

# A device over an archive in the folder fixtures.
proc ::lists_test::archive {format file} {
    set root [file normalize [file join [file dirname [info script]] .. .. .. ..]]
    set driver [::bigip::ArchiveDriver new [::bigip::Connection file [file join $root fixtures $file]] -format $format]
    return [[::bigip::Adaptor open [dict create backup $driver]] device backup]
}

proc ::lists_test::a_list_of_texts_has_each_word {view} {
    foreach {name words} {two-words {session basket} one-word session no-word {}} {
        set profile [$view get ltm::ProfileHttp /Common/$name]
        same [$profile encrypt_cookies] $words $name
        same [$profile field_state encrypt_cookies] known "state of $name"
    }
}

proc ::lists_test::an_open_set_keeps_a_new_word {view device} {
    set profile [$view get ltm::ProfileHttp2 /Common/modes]
    same [$profile activation_modes] {alpn h3} modes
    if {"npn" ni [[info object class $profile] words activation_modes]} {error "the catalogue has no word npn"}
    [[$device transaction] edit $profile] configure -activation_modes {npn h3}
}

proc ::lists_test::a_list_of_integers_or_networks_keeps_the_text_of_the_device {view} {
    set session [$view get ltm::MessageRoutingDiameterProfileSession /Common/peer]
    same [lindex [$session array_acct_application_id] 1] 4 "second application"
    # The settings of sshd are the only object of their class, so they have no name.
    set allow [[$view get sys::Sshd] allow]
    same [llength $allow] 3 allow
    same [lrange $allow 1 2] {192.0.2.5 ALL} "text of the networks"
}

proc ::lists_test::a_monitor_has_the_address_and_the_port_of_its_probes {view} {
    foreach {class name address port bare} {
        ltm::MonitorTcp own-port {} 8080 0
        ltm::MonitorHttps six 2001:db8::5 443 0
        ltm::MonitorIcmp one-host 192.0.2.5 {} 1
    } {
        set target [[$view get $class /Common/$name] destination]
        same [list [$target address] [$target port] [$target bare]] [list $address $port $bare] $name
    }
    foreach text {web *:http 192.0.2.5:70000} {
        if {![catch {::bigip::ProbeTarget new $text}]} {error "$text is the destination of a monitor"}
    }
}

apply {{} {
    set device [archive scf lists.scf]
    set view [$device load -kinds {ltm::ProfileHttp ltm::ProfileHttp2
        ltm::MessageRoutingDiameterProfileSession sys::Sshd
        ltm::MonitorTcp ltm::MonitorIcmp ltm::MonitorHttps}]
    a_list_of_texts_has_each_word $view
    an_open_set_keeps_a_new_word $view $device
    a_list_of_integers_or_networks_keeps_the_text_of_the_device $view
    a_monitor_has_the_address_and_the_port_of_its_probes $view
} ::lists_test}
puts "Tcl [info patchlevel]: model lists verified"
