#!/usr/bin/env tclsh
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

# This example registers an authority without logging in or modifying known_hosts.
set ssh [::bigip::Connection ssh bigip.example ops [file join [pwd] known_hosts]]
set bash [::bigip::BashDriver new $ssh]
set carrier [::bigip::Connection tmsh_over_bash $ssh]
set tmsh [::bigip::TmshDriver new $carrier]

$carrier destroy
$ssh destroy
set adaptor [::bigip::Adaptor open [dict create east-a $tmsh]]
$tmsh destroy

try {
    puts "Registered [[$adaptor device east-a] authority]"
} finally {
    $bash destroy
    $adaptor destroy
}
