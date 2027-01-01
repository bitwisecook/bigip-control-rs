# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the pool and the certificates of each HTTPS service in an AS3 declaration.
#
# The program reads a file. It does not connect to a device, and it changes nothing.
#
#   tclsh as3_service.tcl declaration.json

package require bigip::binding 2.0

if {[llength $argv] != 1} {
    puts stderr "usage: as3_service.tcl declaration.json"
    exit 2
}

# Tell if an object has a class. A link can also lead to an object that is already on the device. It
# then gives a DeviceLink, which does not have the methods of the class. An empty string is no object.
proc is {object class} {
    return [expr {$object ne {} && [info object isa typeof $object [::bigip::document::class $class]]}]
}

# Read the file. JSON is always UTF-8.
set channel [open [lindex $argv 0]]
fconfigure $channel -encoding utf-8
set json [read $channel]
close $channel

# Read the declaration. The library finds each block, each default and each link.
set declaration [::bigip::document::parse as3 $json]

# Show what does not follow the types of AS3. The program continues, because a warning can be correct
# for another version of AS3.
foreach finding [$declaration findings] {
    puts [dict get $finding text]
}

# Take each HTTPS service, in each application of each tenant.
foreach service [$declaration all as3::ServiceHttps] {
    # The declaration does not have to give the port. Its default is then 443.
    puts "[[$service node] text], port [$service virtual_port]"

    # Follow the link to the pool.
    set pool [$service pool]
    if {[is $pool as3::Pool]} {
        puts "  pool [[$pool node] text], [$pool load_balancing_mode]"
    }

    # The service can use a client SSL profile that is already on the device. The declaration then has
    # no certificate to show.
    set tls [$service server_tls]
    if {![is $tls as3::TlsServer]} continue

    # Each entry has a link to a certificate. The certificate has its key beside it. Do not print the
    # key. Only tell if the declaration gives one.
    foreach entry [$tls certificates] {
        set certificate [$entry certificate]
        if {![is $certificate as3::Certificate]} continue
        set key [expr {[$certificate private_key] eq {} ? "without" : "with"}]
        puts "  certificate [[$certificate node] text], $key its key"
    }
}

# The declaration owns its blocks. Destroy it to free them all.
$declaration destroy
