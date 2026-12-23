# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Opens a driver for the device in the environment. The other examples use it.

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

# Reads objects of one device. The options are those of `$device load`.
proc connect::load {driver args} {
    variable providers
    set adaptor [::bigip::Adaptor open [dict create site $driver] -providers $providers]
    try {
        return [[$adaptor device site] load {*}$args]
    } finally {
        $adaptor destroy
    }
}

# Reads one object of a device.
proc connect::object {driver kind name} {
    set key [list $kind $name]
    return [get [load $driver -keys [list $key]] $key]
}

# Finds an object that the device has.
proc connect::get {view key} {
    if {![dict exists $view objects $key] || [dict get $view objects $key presence] ne "present"} {
        error "$key is not available"
    }
    return [dict get $view objects $key]
}

# The value of a field that the object must have.
proc connect::value {object name} {
    set value [optional $object $name]
    if {$value eq {}} {error "[dict get $object key] has no $name"}
    return $value
}

# The value of a field, or an empty value if the object has none. A field that the driver did not
# read is an error.
proc connect::optional {object name} {
    if {[dict exists $object fields $name]} {
        switch -- [dict get $object fields $name state] {
            known {return [dict get $object fields $name value]}
            null - unset {return {}}
        }
    }
    error "[dict get $object key]: the $name is not known"
}

# The generation of an object.
proc connect::revision {object} {
    return [expr {[dict exists $object revision] ? [dict get $object revision] : "-"}]
}
