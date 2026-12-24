# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The links between the objects of a view, over fixtures/tls-path/backup.ucs.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::links_test {}

proc ::links_test::same {found expected {what value}} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

proc ::links_test::refused {prefix script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $prefix, but the script succeeded"}
    set code [dict get $options -errorcode]
    if {[lrange $code 0 [llength $prefix]-1] ne $prefix} {error "expected $prefix, not $code: $message"}
}

# A device over an archive in the folder fixtures.
proc ::links_test::archive {format file} {
    set root [file normalize [file join [file dirname [info script]] .. .. .. ..]]
    set driver [::bigip::ArchiveDriver new [::bigip::Connection file [file join $root fixtures $file]] -format $format]
    return [[::bigip::Adaptor open [dict create backup $driver]] device backup]
}

proc ::links_test::a_virtual_server_leads_to_its_certificate_and_key {view} {
    foreach {name serial match} {/Shop/checkout 4A0FC301 1 /Shop/mismatch 9B21 0} {
        lassign [pair $view $name] certificate key
        same [$certificate serial_number] $serial "serial number"
        same [$certificate matches $key] $match "match of $name"
        if {[$certificate not_after] <= [clock seconds]} {error "$name has an old certificate"}
    }
    lassign [pair $view /Shop/locked] certificate key
    refused {BIGIP UNSUPPORTED bigip.view.not-readable} {$certificate matches $key}
    refused {BIGIP INVALID bigip.tcl.argument} {$certificate matches [$key name]}
}

proc ::links_test::pair {view name} {
    set profiles [[$view get ltm::Virtual $name] profiles ltm::ProfileClientSsl]
    same [llength $profiles] 1 "client SSL profiles"
    set entry [lindex [dict values [[lindex $profiles 0] cert_key_chain]] 0]
    return [list [$entry cert] [$entry key]]
}

proc ::links_test::an_object_knows_its_users_and_its_parent {view} {
    lassign [pair $view /Shop/checkout] certificate
    set users [$certificate used_by ltm::ProfileClientSslCertKeyChain]
    same [lsort [lmap user $users {[$user parent] name}]] {/Shop/locked-tls /Shop/shop-tls} users
    same [$certificate used_by ltm::Virtual] {} "users of another class"
    same [[$view get ltm::Virtual /Shop/checkout] parent] {} "parent of a virtual server"
}

proc ::links_test::a_missing_object_differs_from_one_that_was_not_loaded {view} {
    same [$view find ltm::Virtual /Shop/nothing] {} "an object that is not there"
    same [llength [$view all ltm::Virtual]] 3 "virtual servers"
    same [$view all ltm::Pool] {} pools
}

proc ::links_test::a_field_that_is_not_set_is_empty {view} {
    set server [$view get ltm::Virtual /Shop/checkout]
    same [$server description] {} description
    same [$server default_pool] {} "default pool"
    same [$server names default_pool] {} "name of the default pool"
    same [[$server destination] port] 443 port
    same [$server destination] [$server destination] "the value of a second read"
}

proc ::links_test::a_link_shows_why_it_leads_nowhere {device} {
    set server [[$device load -kinds ltm::Virtual] get ltm::Virtual /Shop/checkout]
    same [$server names profiles] {/Common/tcp /Shop/shop-tls} names
    refused {BIGIP INVALID bigip.view.not-loaded} {$server profiles}
    # Each link has its own object or its own error.
    lassign [$server links profiles] tcp tls
    same [lindex [dict get $tcp errorcode] 2] bigip.view.not-loaded "code of the first link"
    same [[dict get $tls object] name] /Shop/shop-tls "object of the second link"
}

proc ::links_test::a_network_has_the_text_of_the_device {} {
    set address [::bigip::IPAddress new 10.200.0.1]
    foreach {text prefix contains} {
        10.1.2.3 32 0  10.1.2.3/32 32 0  10.1.2.3%5/8 8 1  10.0.0.0/9 9 0  any 0 1  ::/0 0 0  any6 0 0
    } {
        set network [::bigip::IPNetwork new $text]
        same [list [$network text] [$network prefix] [$network contains $address]] [list $text $prefix $contains] $text
        $network destroy
    }
    foreach {text family host domain} {any6 6 :: {}  any 4 0.0.0.0 {}  192.0.2.1%7 4 192.0.2.1 7} {
        set value [::bigip::IPAddress new $text]
        same [list [$value text] [$value family] [::ip::normalize [$value address]] [$value route_domain]] \
            [list $text $family [::ip::normalize $host] $domain] $text
        $value destroy
    }
    $address destroy
}

apply {{} {
    set device [archive ucs tls-path/backup.ucs]
    set view [$device load -kinds ltm::Virtual \
        -follow {profiles.cert_key_chain.cert profiles.cert_key_chain.key}]
    a_virtual_server_leads_to_its_certificate_and_key $view
    an_object_knows_its_users_and_its_parent $view
    a_missing_object_differs_from_one_that_was_not_loaded $view
    a_field_that_is_not_set_is_empty $view
    a_link_shows_why_it_leads_nowhere $device
    a_network_has_the_text_of_the_device
} ::links_test}
puts "Tcl [info patchlevel]: model links verified"
