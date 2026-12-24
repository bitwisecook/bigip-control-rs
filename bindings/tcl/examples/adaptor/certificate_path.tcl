# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show the certificate and the key of each client SSL profile of a virtual server.
#
# The program reads a UCS archive. It does not connect to a device, and it changes nothing.
#
#   tclsh certificate_path.tcl backup.ucs /Shop/checkout

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

if {$argc != 2} {error "usage: certificate_path.tcl ARCHIVE VIRTUAL_SERVER"}
lassign $argv archive name

# Open the archive as a device. A live device uses the same steps after this one.
set driver [::bigip::ArchiveDriver new [::bigip::Connection file $archive] -format ucs]
set adaptor [::bigip::Adaptor open [dict create backup $driver]]
set device [$adaptor device backup]

# Load the virtual servers and all the objects on the two paths.
# This is the only step that reads. The steps after it use the view.
set view [$device load -kinds ltm::Virtual \
    -follow {profiles.cert_key_chain.cert profiles.cert_key_chain.key}]
set server [$view find ltm::Virtual $name]
if {$server eq {}} {error "$archive has no virtual server $name"}

# A virtual server can have many profiles, for example TCP and HTTP.
# Use only the client SSL profiles, because they hold the certificates for clients.
foreach profile [$server profiles ltm::ProfileClientSsl] {
    # A profile can have more than one pair, for example one for RSA and one for ECDSA.
    foreach entry [dict values [$profile cert_key_chain]] {
        # Follow the links to the certificate and to the key.
        set certificate [$entry cert]
        set key [$entry key]
        if {$certificate eq {} || $key eq {}} continue
        puts "certificate [$certificate name] [$certificate serial_number]"

        # Make sure that the two match. The library compares the public key of each file.
        # It never shows the key. A key with a passphrase gives an error, because it cannot be read.
        puts [expr {[$certificate matches $key] ? "the pair matches" : "the pair does not match"}]
    }
}

# Free the adaptor. It owns the device, the view and each object.
$adaptor destroy
$driver destroy
