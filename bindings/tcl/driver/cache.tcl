# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Caches and lists of drivers. Each one is a driver too, so they nest in any order: a cache in front of
# a list, a list of caches, or a list in a list. Each one keeps its own copy of the drivers that it
# gets, so you can destroy them after.
#
#   set both [::bigip::DriverList new $rest $tmsh]
#   set driver [::bigip::CachedDriver new $both -max_age 300]

# An age in seconds as a whole number of milliseconds. A part of a millisecond counts as one, so only 0
# is 0. Inf is an empty value: each age.
proc ::bigip::_age {seconds} {
    if {![string is double -strict $seconds] || $seconds != $seconds || $seconds < 0} {
        return -level 2 -code error -errorcode [list BIGIP INVALID bigip.tcl.argument [dict create class invalid \
            kind error code bigip.tcl.argument retry never delivery not-sent retryable 0]] \
            "-max_age takes a number of seconds from 0, not $seconds"
    }
    return [expr {$seconds > 9e15 ? {} : entier(ceil($seconds * 1000))}]
}

# Keeps the answers of a driver, in memory only. A load can then give data that is not new, which is
# your choice. It gives no kept answer to a transaction, a readback, an adoption or a recovery, and it
# keeps no secret and no archive. A write of the adaptor empties it.
#
#   -max_age    The longest time to keep an answer, in seconds. You must give it.
#   -max_bytes  The approximate limit of the memory. Without it, the limit is 64 MiB.
oo::class create ::bigip::CachedDriver {
    superclass ::bigip::adaptor::Handle

    constructor {driver args} {
        package require bigip::native 1.0
        set options [::bigip::_options $args {-max_age {} -max_bytes 67108864}]
        set bytes [dict get $options -max_bytes]
        if {![string is entier -strict $bytes] || $bytes <= 0} {
            ::bigip::_invalid "-max_bytes takes a number of bytes from 1, not $bytes"
        }
        next [::bigip::_adaptor driver_cached [::bigip::_driver_handle $driver "the driver of a cache"] \
            [::bigip::_age [dict get $options -max_age]] $bytes]
    }
}

# Makes one driver from drivers that reach the same device, in order. A read uses the first driver that
# answers, and the next one gives the fields that the first does not give. A write goes through the first
# driver that can carry it. The list makes sure that all of them reach one device.
oo::class create ::bigip::DriverList {
    superclass ::bigip::adaptor::Handle

    constructor {args} {
        package require bigip::native 1.0
        if {[llength $args] == 0} {::bigip::_invalid "a list of drivers needs a driver"}
        next [::bigip::_adaptor driver_list [lmap driver $args {
            ::bigip::_driver_handle $driver "a driver of a list"
        }]]
    }
}
