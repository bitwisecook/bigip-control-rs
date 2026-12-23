# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

set bigip_tcl [package provide Tcl]
if {[package vsatisfies $bigip_tcl 8.6-9]} {
    set bigip_abi 86
} elseif {[package vsatisfies $bigip_tcl 9.0-10]} {
    set bigip_abi 90
} else {
    unset bigip_tcl
    return
}
# The version of the ABI in bindings/c/bigip/call.h. An older library has another version, or none.
set bigip_abi_version 1
package ifneeded bigip::native 1.0 [list apply {{library needed} {
    load $library Bigipnative
    set found [expr {[info commands ::bigip::_abi_version] eq {} ? "none" : [::bigip::_abi_version]}]
    if {$found ne $needed} {
        package forget bigip::native
        return -code error -errorcode {BIGIP UNSUPPORTED bigip.abi.version {class unsupported}} \
            "the native library of bigip has version $found of the ABI, and the package needs version\
            $needed: install both from the same release"
    }
}} [file join $dir libbigipnative${bigip_abi}[info sharedlibextension]] $bigip_abi_version]
package ifneeded bigip::binding 2.0 [list source [file join $dir bigip.tcl]]
unset bigip_tcl bigip_abi bigip_abi_version
