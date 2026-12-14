# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {![package vsatisfies [package provide Tcl] 9.0]} {return}
package ifneeded bigip::binding 2.0 [list source [file join $dir bigip.tcl]]
