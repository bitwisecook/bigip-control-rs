# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The adaptor layer: open an adaptor, get the device of an authority, load objects into a view, and
# change them through a transaction, which gives a durable run and its outcome. Each handle with
# state is a TclOO object, and each result without state is a typed dictionary or list.
#
#   set connection [::bigip::Connection exchange [::bigip::Exchange new $command]]
#   set adaptor [::bigip::Adaptor open [dict create east-a [::bigip::RestDriver new $connection]]]
#   set device [$adaptor device east-a]
#   set pool [$device key ltm/pool /Common/checkout]
#   set view [$device load -keys [list $pool]]
#   set tx [$device transaction -request-id change-1]
#   $tx set $pool {members /Common/web1:80 ratio} 5
#   set outcome [$tx commit]
#
# An object owns the objects that it gives: an adaptor its devices and runs, a device its
# transactions, a transaction its runs, prepared transactions and outcomes. Destroy an object to free its handle and the
# objects that it owns.
#
# An error has -errorcode {BIGIP TYPE code fields}. TYPE is the class in capitals, such as INVALID
# or STALE, or IN-DOUBT or PARTIAL. code is the stable code, such as bigip.preview.pending. fields
# is a dictionary with the class, the kind, the retry advice, the delivery, retryable, in_doubt and
# attempts, the number of failed tries. It also has these fields where they apply: the run, the
# attempt, the winner, the operation, the device, the source, the step that the device refused,
# retry_after in seconds, the HTTP status, and errno, the POSIX name of the class, such as
# ECONNREFUSED. An error in doubt and a partial error have no errno. cause is the fields and the
# message of the error of the layer below.
#
# A wait takes -timeout ms, and 0 has no limit. The limit ends the wait, never the run: the error
# then has the code bigip.wait.timeout, the type CANCELLED, and the run in its fields. interp
# cancel also ends a wait, with the error of the cancel. A Tcl exchange, resolver or credentials
# command runs only on the thread of its interpreter: during the wait of its command, or later in the event loop or in the
# next wait of that thread.
#
# This file has the parts that each class of the layer uses: errors, options, and the handle of
# the native extension. adaptor.tcl, device.tcl, transaction.tcl, run.tcl and fixture.tcl have
# the classes, transport/connection.tcl the connections and driver/driver.tcl the drivers.

namespace eval ::bigip::adaptor {}

# Gives an error of the binding, in the form of an error of the library.
proc ::bigip::_invalid {message {code bigip.tcl.argument}} {
    return -level 2 -code error -errorcode [list BIGIP INVALID $code [dict create class invalid \
        kind error code $code retry never delivery not-sent retryable 0]] $message
}

# Writes one warning for each deprecated name.
proc ::bigip::_deprecated {name replacement} {
    variable deprecated
    if {![info exists deprecated($name)]} {
        set deprecated($name) 1
        puts stderr "bigip: $name is deprecated: use $replacement"
    }
}

# Reads the options of a method. `allowed` is a dictionary from each option to its default.
proc ::bigip::_options {arguments allowed} {
    if {[llength $arguments] % 2} {
        ::bigip::_invalid "each option needs a value: $arguments"
    }
    set options $allowed
    foreach {option value} $arguments {
        if {![dict exists $allowed $option]} {
            ::bigip::_invalid "unknown option $option: use [join [dict keys $allowed] {, }]"
        }
        dict set options $option $value
    }
    return $options
}

# A value that another resource gives later, for converge and add. Qualify refuses the
# transaction until a later edit gives the value.
proc ::bigip::pending {source} {
    return [list @bigip/pending $source]
}

# The answer of the retry rule for the options of a caught error: true if the same call can run
# again.
proc ::bigip::retryable {options} {
    set code [expr {[dict exists $options -errorcode] ? [dict get $options -errorcode] : {}}]
    if {[lindex $code 0] ne "BIGIP" || [llength $code] < 4} {return 0}
    set fields [lindex $code 3]
    if {[catch {dict exists $fields retryable} found] || !$found} {return 0}
    return [dict get $fields retryable]
}

# The driver that gave a field of an observation: the source of the observation, or the driver
# of its sources.
proc ::bigip::source_of {observation name} {
    if {[dict exists $observation sources $name]} {
        return [dict get $observation sources $name]
    }
    return [dict get $observation source]
}

# Throws the error of a record, such as the record of an error in another process. The error has
# the same -errorcode as the error of a call.
proc ::bigip::raise {record} {
    package require bigip::native 1.0
    tailcall ::bigip::_adaptor raise $record
}

# A handle of the native extension. The destructor frees it.
oo::class create ::bigip::adaptor::Handle {
    superclass ::bigip::Owned
    variable handle

    constructor {name} {
        set handle $name
    }
    destructor {
        if {[info exists handle]} {
            catch {::bigip::_adaptor free $handle}
        }
    }
    method Handle {} {return $handle}
    method Native {operation args} {
        tailcall ::bigip::_adaptor $operation $handle {*}$args
    }
    method Timeout {arguments} {
        return [dict get [::bigip::_options $arguments {-timeout 0}] -timeout]
    }
}
