# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Loads the native library of the package in the current folder. A second try gives the same error.
set auto_path [linsert $auto_path 0 [pwd]]
catch {package require bigip::native 1.0}
if {[catch {package require bigip::native 1.0} message options]} {
    puts stderr "[dict get $options -errorcode]: $message"
    exit 1
}
