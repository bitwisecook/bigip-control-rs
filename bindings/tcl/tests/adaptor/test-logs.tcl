# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0
package require tcltest 2

namespace eval ::log_test {
    namespace import ::tcltest::test

    proc open {source} {
        return [::bigip::adaptor::LogReader new $source site machineId:lab 21.1.0.4 0.0.3]
    }

    test audit-log-bounded {Rejected chunks retain partial audit input and evidence outlives the reader} -body {
        set reader [open audit]
        set head {Dec 28 04:14:30 foreign-host notice tmsh[4]: 01420002:5: AUDIT - pid=4 status=}
        append head {[Command OK] }
        set tail "cmd_data=modify ltm pool /Common/backend description never-retained\n"
        set at 100123
        try {
            set empty [dict get [$reader push {} $at] evidence]
            set headOnly [dict get [$reader push $head $at] evidence]
            catch {$reader push [binary format x16385] $at} message sizeError
            catch {$reader push $tail -1} message timeError
            catch {$reader push "\u0100" $at} message bytesError
            set batch [$reader push $tail $at]
        } finally {
            $reader destroy
        }
        list $empty $headOnly [lrange [dict get $sizeError -errorcode] 0 2] \
            [lrange [dict get $timeError -errorcode] 0 2] [lrange [dict get $bytesError -errorcode] 0 2] \
            $batch [info object isa object $reader]
    } -result {{} {} {BIGIP INVALID bigip.c.argument} {BIGIP INVALID bigip.tcl.argument} {BIGIP INVALID bigip.tcl.argument} {origin {source audit authority site member machineId:lab version 21.1.0.4 build 0.0.3} received_at_ms 100123 evidence {{kind modified code 01420002 pool /Common/backend}}} 0}

    test ltm-log-gaps {Interrupted and oversized lines are dropped before fresh monitor evidence} -body {
        set reader [open ltm]
        set head {Dec 24 03:55:37 foreign-host notice mcpd[4]: }
        set tail "01070638:5: Pool /Common/backend member 192.0.2.20:443 monitor status down.\n"
        set at 100123
        try {
            set partial [dict get [$reader push $head $at] evidence]
            set gap [dict get [$reader interrupted $at] evidence]
            set orphan [dict get [$reader push $tail $at] evidence]
            set limit [dict get [$reader push [binary format x16384] $at] evidence]
            set events [dict get [$reader push "overflow\n$head$tail" $at] evidence]
        } finally {
            $reader destroy
        }
        list $partial $gap $orphan $limit $events
    } -result {{} {{kind interrupted}} {} {} {{kind oversize-frame} {kind monitor-down code 01070638 pool /Common/backend member 192.0.2.20:443}}}

    test log-invalid-origin {Reject NUL identity and unknown source without creating a reader} -body {
        catch {::bigip::adaptor::LogReader new audit "site\x00extra" lab version build} message badOrigin
        catch {open other} message badSource
        list [lrange [dict get $badOrigin -errorcode] 0 2] [lrange [dict get $badSource -errorcode] 0 2]
    } -result {{BIGIP INVALID bigip.tcl.argument} {BIGIP INVALID bigip.tcl.argument}}

    test log-reader-interpreter-ownership {Deleting an interpreter releases a live reader with a partial record} -body {
        set child [interp create]
        try {
            $child eval [list set auto_path $::auto_path]
            $child eval {
                package require bigip::binding 2.0
                set reader [::bigip::adaptor::LogReader new ltm site lab version build]
                dict get [$reader push partial 100] evidence
            }
        } finally {
            interp delete $child
        }
    } -result {}
}

set failures $::tcltest::numTests(Failed)
::tcltest::cleanupTests
if {$failures != 0} {exit 1}
