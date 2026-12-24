# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Run by bindings/tests/test_refused_registration.py, with the library of refusing_library.py. It
# uses the internal commands, because only they keep the value that the program gives. The count of
# the references of a value is then the same before and after.

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0
package require bigip::native 1.0

proc references {name} {
    upvar 1 $name value
    if {![regexp {refcount of (\d+)} [::tcl::unsupported::representation $value] -> count]} {
        error "Tcl gives no count of references"
    }
    return $count
}

proc register {exchange secrets credentials} {
    set connection [::bigip::_adaptor connection_exchange $exchange 0]
    try {
        set driver [::bigip::_adaptor driver rest $connection]
        try {
            ::bigip::_adaptor open [dict create east-a [list $driver]] \
                [dict create secrets $secrets credentials $credentials]
        } finally {
            ::bigip::_adaptor free $driver
        }
    } finally {
        ::bigip::_adaptor free $connection
    }
}

foreach name {exchange secrets credentials} {
    set $name [string cat $name _of_the_program]
    set before($name) [references $name]
}
if {![catch {register $exchange $secrets $credentials} message]} {
    error "the library did not refuse the registration"
}
if {![regexp {the exchange|the resolver failed|did not take the credentials} $message]} {error $message}
# Tcl keeps the arguments of the last error in its error stack, so make another error.
catch {error "another error"}
foreach name {exchange secrets credentials} {
    if {[references $name] != $before($name)} {error "something still holds the $name"}
}
puts released
