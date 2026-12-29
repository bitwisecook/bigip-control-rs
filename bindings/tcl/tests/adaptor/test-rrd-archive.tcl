# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

namespace eval rrd_fixture {
    variable origin [dict create authority east member mémber version 21.1.0 build 0.0.4 boot_id boot-a]
    variable image [binary format H* 525244003030303300ff1234567890]
    variable digest bdee91c299f27d49a802e13236f2118b3b4f206fb01a9741caabcaa45fe5507b

    proc check {condition} {
        if {![uplevel 1 [list expr $condition]]} {error "raw RRD assertion failed: $condition"}
    }

    proc refused {name script} {
        if {![catch {uplevel 1 $script} message options]} {error "accepted instead of $name"}
        if {[lindex [dict get $options -errorcode] 2] ne $name} {
            error "expected $name, got [dict get $options -errorcode]: $message"
        }
    }

    oo::class create Provider {
        variable first last bytes receipt reads opens closes origins offset mode
        constructor {{fault {}}} {
            set mode $fault
            set first $::rrd_fixture::origin
            set last $first
            set bytes $::rrd_fixture::image
            set receipt [dict create origin $first dataset cpu consistency immutable-snapshot \
                length [string length $bytes] sha256 $::rrd_fixture::digest]
            switch -- $mode {
                boot {dict set last boot_id boot-b}
                quota {append bytes \x00}
                digest {dict set receipt sha256 [string repeat 0 64]}
            }
            set opens 0
            set origins 0
            set closes 0
            set reads {}
            set offset 0
        }

        method origin {} {
            incr origins
            if {$origins == 1} {return $first}
            return $last
        }
        method open {expected dataset max_bytes} {
            ::rrd_fixture::check {$expected eq $first && $dataset eq "cpu"}
            ::rrd_fixture::check {$max_bytes == [string length $::rrd_fixture::image]}
            incr opens
            return [self]
        }
        method read {limit} {
            lappend reads $limit
            switch -- $mode {
                read {error "private provider failure"}
                slow {after 60}
                destroy {$::rrd_fixture::device destroy; set mode {}}
            }
            set chunk [string range $bytes $offset [expr {$offset + min(7, $limit) - 1}]]
            incr offset [string length $chunk]
            return [binary format a* $chunk]
        }
        method receipt {} {return $receipt}
        method close {} {incr closes}
        method counts {} {return [list $origins $opens $closes [lindex $reads end]]}
    }

    proc unwanted {request} {error "raw RRD used the device driver"}
    proc copy {provider args} {
        variable device
        variable origin
        variable image
        return [$device rrd_archive $origin cpu [string length $image] $provider {*}$args]
    }

    proc run {} {
        variable device
        variable origin
        variable image
        set exchange [::bigip::Exchange new ::rrd_fixture::unwanted]
        set connection [::bigip::Connection exchange $exchange]
        set driver [::bigip::RestDriver new $connection]
        set adaptor [::bigip::Adaptor open [dict create east $driver]]
        set device [$adaptor device east]
        try {
            set good [Provider new]
            try {
                set image_out [copy $good]
                check {[dict get $image_out bytes] eq $image}
                check {[dict get $image_out receipt] eq [$good receipt]}
                check {[$good counts] eq {2 1 1 1}}
                set wrong [dict replace $origin authority west]
                set untouched [Provider new]
                try {
                    refused bigip.device.identity-changed {
                        $device rrd_archive $wrong cpu [string length $image] $untouched
                    }
                    check {[$untouched counts] eq {0 0 0 {}}}
                } finally {$untouched destroy}
            } finally {$good destroy}
            foreach {mode code} {
                boot bigip.device.identity-changed
                quota bigip.rrd.archive-size
                digest bigip.rrd.archive-receipt
                read bigip.rrd.archive-provider
            } {
                set fixture [Provider new $mode]
                try {
                    refused $code {copy $fixture}
                    check {[lindex [$fixture counts] 2] == 1}
                } finally {$fixture destroy}
            }
            set slow [Provider new slow]
            try {
                if {![catch {copy $slow -timeout 20}]} {error "returned after timeout"}
                check {[lindex [$slow counts] 2] == 1}
            } finally {$slow destroy}
            set destroyer [Provider new destroy]
            try {
                set finished [copy $destroyer]
                check {[dict get $finished bytes] eq $image}
                check {[$destroyer counts] eq {2 1 1 1}}
            } finally {$destroyer destroy}
        } finally {
            $adaptor destroy
            $driver destroy
            $connection destroy
            $exchange destroy
        }
        check {[dict get $image_out bytes] eq $image}
        puts "Tcl raw RRD: ok"
    }
}

rrd_fixture::run
