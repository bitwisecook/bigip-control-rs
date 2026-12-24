# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Opens a driver for the device in the environment. The other examples use this file.
#
# Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD. For SSH, set BIGIP_KNOWN_HOSTS also.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval connect {
    # The library asks for the password when it logs in.
    variable providers {credentials ::connect::password}
}

proc connect::password {authority account} {return $::env(BIGIP_PASSWORD)}

proc connect::setting {name default} {
    return [expr {[info exists ::env($name)] ? $::env($name) : $default}]
}

proc connect::https {} {
    set host $::env(BIGIP_HOST)
    # Only the fixture of the tests has a certificate that nobody signed.
    set fixture [expr {$host eq "127.0.0.1" && [setting BIGIP_REST_TEST_INSECURE 0] eq "1"}]
    set options [list -verify_tls [expr {!$fixture}]]
    # The certificate authority of your company or lab, if it is not a public one.
    if {[info exists ::env(BIGIP_CA_FILE)]} {lappend options -ca_file $::env(BIGIP_CA_FILE)}
    return [::bigip::Connection https $host:[setting BIGIP_REST_PORT 443] $::env(BIGIP_USERNAME) {*}$options]
}

# The iControl REST driver.
proc connect::rest {} {
    return [::bigip::RestDriver new [https]]
}

# The tmsh driver over `ssh`, or over `rest`: the shell of iControl REST.
proc connect::tmsh {{carrier ssh}} {
    if {$carrier eq "rest"} {
        return [::bigip::TmshDriver new [::bigip::Connection shell_over_rest [https]]]
    }
    return [::bigip::TmshDriver new [::bigip::Connection ssh \
        $::env(BIGIP_HOST):[setting BIGIP_SSH_PORT 22] $::env(BIGIP_USERNAME) $::env(BIGIP_KNOWN_HOSTS)]]
}

# Opens an adaptor for one driver, and returns its device. The adaptor stays open until the program
# ends, because it owns the device and the views.
proc connect::device {driver} {
    variable providers
    set adaptor [::bigip::Adaptor open [dict create site $driver] -providers $providers]
    return [$adaptor device site]
}

# Reads one object, with the objects at the end of the links to follow.
proc connect::object {driver class name {follow {}}} {
    set device [device $driver]
    set view [$device load -keys [list [$device ref $class $name]] -follow $follow]
    return [$view get $class $name]
}

# The generation of an object, or a hyphen if the driver does not give it.
proc connect::revision {object} {
    set facts [$object to_dict]
    return [expr {[dict exists $facts revision] ? [dict get $facts revision] : "-"}]
}

# The text of a value, or a hyphen if it is not set.
proc connect::or_dash {value} {
    return [expr {$value eq {} ? "-" : $value}]
}
