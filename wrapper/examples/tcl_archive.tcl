# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

if {$argc < 2} {error "usage: tcl_archive.tcl scf|ucs|qkview path ?folder?"}
lassign $argv format path folder
if {$folder eq {}} {set folder /Tenant/App}
set driverClass [dict get {scf ::bigip::SCF ucs ::bigip::UCS qkview ::bigip::QKView} $format]
set driver [$driverClass new $path]
set appliance [::bigip::Adaptor new $driver]

try {
    set virtual [$appliance virtual_server "$folder/checkout"]
    puts [[$virtual destination] text]
    set pool [$virtual pool]
    if {$pool eq {}} {error "[$virtual path] has no default pool"}
    puts [$pool path]
    set rule [lindex [$virtual rules] 0]
    puts [$rule path]
    puts [$rule source]
    puts [[lindex [$pool configured_endpoints] 0] text]
    set member [lindex [$pool members] 0]
    puts [$member name]
    puts [[$member endpoint] text]
    puts [[$pool monitor_policy] mode]
    set monitor [lindex [$pool monitors] 0]
    puts [$monitor type]
    puts [$monitor interval]
    puts [$monitor timeout]
    set wideIp [$appliance wide_ip "$folder/checkout.example.test"]
    set dnsPool [lindex [$wideIp pools] 0]
    puts [$dnsPool path]
    puts [$wideIp record_type]
    puts [$dnsPool record_type]
    puts [$dnsPool member_names]
    set omitted [$appliance virtual_server "$folder/without-rules"]
    puts [[[$omitted observe {rule_paths}] observation] state]
} finally {
    $appliance destroy
    $driver destroy
}
