# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

namespace eval ucs_fixture {
    variable bytes [binary format H* 8c7665726966696564206172636869766520626f6479000aff207461696c]
    variable sha256 69f72de01d4453d7e6fdc93bf4c3088c254835b9fb286931e9ea263e96bde403
    variable request [dict create member machineId:edge version 21.1.0.4 build 0.0.3 \
        name reviewed.ucs size 30 sha256 $sha256]
    variable parts 0
    variable changed 0
    variable close_on_read {}
    variable writes 0

    proc reply {request} {
        variable bytes
        variable parts
        variable changed
        variable close_on_read
        if {[dict get $request method] ne "GET"} {error "expected a read"}
        switch -- [dict get $request target] {
            /mgmt/tm/auth/user/ucs-reader {
                set body {{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}}
            }
            /mgmt/tm/sys/version {
                set body {{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}}
            }
            /mgmt/tm/cm/device {
                set body {{"items":[{"selfDevice":true,"machineId":"edge"}]}}
            }
            /mgmt/shared/file-transfer/ucs-downloads/reviewed.ucs {
                set range [dict get [dict get $request headers] content-range]
                incr parts
                if {$parts == 1 && $range eq "0-29/0"} {
                    if {$close_on_read ne {}} {
                        close $close_on_read
                        set close_on_read {}
                    }
                    set part [string range $bytes 0 24]
                    return [dict create status 200 headers {Content-Range 0-24/30} body $part]
                }
                if {$parts != 2 || $range ne "25-29/0"} {error "unexpected subsequent range $range"}
                set part [expr {$changed ? " fail" : [string range $bytes 25 end]}]
                return [dict create status 200 headers {Content-Range 25-29/30} body $part]
            }
            default {error "unexpected request $request"}
        }
        return [dict create status 200 body $body]
    }

    proc refusal {command expected} {
        if {![catch {uplevel 1 $command} message options]} {error "expected refusal"}
        set code [dict get $options -errorcode]
        if {[lindex $code 0] ne "BIGIP" || [lindex $code 2] ne $expected} {
            error "unexpected refusal $code: $message"
        }
    }

    proc cancel_staging {method channel args} {
        variable writes
        switch -- $method {
            initialize {return {initialize finalize watch write}}
            watch - finalize {return}
            write {
                incr writes
                if {$writes == 1} {interp cancel}
                return [string length [lindex $args 0]]
            }
        }
        error "unexpected reflected channel method $method"
    }

    set exchange [::bigip::Exchange new ::ucs_fixture::reply -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set qualified [$connection with_account ucs-reader]
    set driver [::bigip::RestDriver new $qualified]
    set adaptor [::bigip::Adaptor open [dict create east $driver]]
    set device [$adaptor device east]

    set channel [file tempfile destination]
    try {
        if {![catch {$device download_encrypted_ucs $request $channel 30}]} {
            error "accepted text output"
        }
        fconfigure $channel -translation binary
        set receipt [$device download_encrypted_ucs $request $channel 30 -timeout 5000]
        foreach key {member version build size sha256} {
            if {[dict get $receipt $key] ne [dict get $request $key]} {error "wrong receipt field $key"}
        }
        set reader [open $destination rb]
        try {
            if {[read $reader] ne $bytes || $parts != 2} {error "wrong staged bytes or missing flush"}
        } finally {close $reader}
        seek $channel 0
        set parts 0
        set changed 1
        refusal {$device download_encrypted_ucs $request $channel 30} bigip.file.digest
        if {$parts != 2} {error "wrong part count for the changed archive"}
    } finally {
        close $channel
        file delete $destination
    }

    set parts 0
    set close_on_read [file tempfile destination]
    fconfigure $close_on_read -translation binary
    try {
        refusal {$device download_encrypted_ucs $request $close_on_read 30} bigip.file.sink
        if {$parts != 1 || $close_on_read ne {} || [file size $destination] != 0} {
            error "wrote after the caller closed the staging channel"
        }
    } finally {
        if {$close_on_read ne {}} {close $close_on_read}
        file delete $destination
    }

    set parts 0
    set channel [chan create write ::ucs_fixture::cancel_staging]
    fconfigure $channel -translation binary -buffering none
    try {
        if {![catch {$device download_encrypted_ucs $request $channel 30} message options]} {
            error "cancelled staging returned a receipt"
        }
        if {[lrange [dict get $options -errorcode] 0 1] ne {TCL CANCEL} || $writes != 1 || $parts != 1} {
            error "wrong interrupted staging outcome: $options, $writes writes, $parts parts"
        }
    } finally {
        # The reflected channel can replay its cancellation error when closed.
        catch {close $channel}
    }

    foreach object [list $device $adaptor $driver $qualified $connection $exchange] {$object destroy}
}

puts "Tcl encrypted UCS: verified receipt, binary output, digest mismatch, channel closure and cancellation"
