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
package ifneeded bigip::native 1.0 [list load \
    [file join $dir libbigipnative${bigip_abi}[info sharedlibextension]] Bigipnative]
package ifneeded bigip::binding 2.0 [list source [file join $dir bigip.tcl]]
unset bigip_tcl bigip_abi
