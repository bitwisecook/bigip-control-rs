#!/usr/bin/env tclsh
# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

# Select all routes on one HTTPS binding. Opening the adaptor does no I/O.
set https [::bigip::Connection https bigip.example ops]
set shell [::bigip::Connection shell_over_rest $https]
set tmsh [::bigip::TmshDriver new $shell]
set tmui [::bigip::TmuiDriver new $https]
set asm [::bigip::Connection asm_shell $shell]
set routed [::bigip::RoutedDriver new $tmsh \
    -tmui $tmui -asm-shell $asm -zonerunner-shell $shell]

foreach object [list $tmsh $tmui $asm $shell $https] {
    $object destroy
}

set adaptor [::bigip::Adaptor open [dict create east-a $routed]]
$routed destroy
try {
    puts "Registered [[$adaptor device east-a] authority]"
} finally {
    $adaptor destroy
}
