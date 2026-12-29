# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

set ::env(PATH) {}
lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

namespace eval association_fixture {
    variable requests 0

    proc check {condition} {
        if {![uplevel 1 [list expr $condition]]} {error "association assertion failed: $condition"}
    }

    proc refused {name script} {
        if {![catch {uplevel 1 $script} message options]} {error "accepted instead of $name"}
        if {[lindex [dict get $options -errorcode] 2] ne $name} {
            error "expected $name, got [dict get $options -errorcode]: $message"
        }
        return $message
    }

    proc unwanted {request} {
        variable requests
        incr requests
        error "association lookup issued a device request"
    }

    proc answer {expected rows lookup} {
        check {$lookup eq $expected}
        return $rows
    }

    proc reentry {estate lookup} {
        refused bigip.tcl.reentry {$estate workload_associations $lookup list}
        return {}
    }

    proc late {source lookup} {
        after 60
        return [list $source]
    }

    proc cancel {lookup} {interp cancel -- {} "association cancelled"}
    proc failure {lookup} {error "private resolver error"}

    proc destroy_during_lookup {adaptor rows lookup} {
        $adaptor destroy
        return $rows
    }

    proc run {} {
        variable requests
        set exchange [::bigip::Exchange new ::association_fixture::unwanted]
        set connection [::bigip::Connection exchange $exchange]
        set driver [::bigip::RestDriver new $connection]
        set adaptor [::bigip::Adaptor open [dict create east $driver west $driver]]
        set estate [$adaptor estate]
        set pool [[$adaptor device east] ref ltm::Pool /Tenant/pool]
        set member [list ltm/pool/members /Tenant/a:443 $pool]
        set workload [dict create provider registry name {café[error injected]}]
        set object [dict create authority east key $member]
        set peer [dict replace $object authority west]
        set match [dict create workload $workload object $object]
        set candidate [dict create workload $workload object $peer ambiguity "two owners"]
        set complete [dict create source registry revision r7 associations [list $match $candidate]]
        set partial [dict create source discovery partial_reason offline associations {}]
        set by_workload [dict create workload $workload]
        set by_object [dict create object $object]
        try {
            check {[$adaptor estate] eq $estate}
            set report [$estate workload_associations $by_workload \
                [list ::association_fixture::answer $by_workload [list $complete $partial]]]
            check {[dict get $report lookup] eq $by_workload}
            set sources {}
            foreach source [dict get $report sources] {dict set sources [dict get $source source] $source}
            check {[dict size $sources] == 2}
            check {[dict get $sources registry revision] eq "r7"}
            check {[dict get $sources registry associations] eq [list $match $candidate]}
            check {[dict get $sources discovery partial_reason] eq "offline"}
            check {![dict exists $sources discovery revision]}
            check {[llength [dict get $sources discovery associations]] == 0}
            set exact [dict replace $complete associations [list $match]]
            set reverse [$estate workload_associations $by_object \
                [list ::association_fixture::answer $by_object [list $exact]]]
            check {[dict get $reverse lookup object key] eq $member}
            check {[dict get [lindex [dict get $reverse sources] 0] associations] eq [list $match]}

            set foreign [dict replace $object authority outside]
            refused bigip.adaptor.authority {
                $estate workload_associations [dict create object $foreign] ::association_fixture::unwanted
            }
            refused bigip.observation.invalid {
                $estate workload_associations $by_object \
                    [list ::association_fixture::answer $by_object [list $complete]]
            }
            refused bigip.observation.invalid {
                $estate workload_associations $by_workload \
                    [list ::association_fixture::answer $by_workload [list $complete $complete]]
            }
            set local [dict replace $exact associations [list [dict replace $match object $foreign]]]
            refused bigip.adaptor.authority {
                $estate workload_associations $by_workload \
                    [list ::association_fixture::answer $by_workload [list $local]]
            }
            refused bigip.tcl.argument {
                $estate workload_associations [dict merge $by_workload $by_object] ::association_fixture::unwanted
            }
            refused bigip.tcl.argument {
                set nul [dict replace $workload name "checkout\x00other"]
                $estate workload_associations [dict create workload $nul] ::association_fixture::unwanted
            }
            set invalid_source [dict remove $exact associations]
            refused bigip.observation.invalid {
                $estate workload_associations $by_workload \
                    [list ::association_fixture::answer $by_workload [list $invalid_source]]
            }
            set message [refused bigip.observation.invalid {
                $estate workload_associations $by_workload ::association_fixture::failure
            }]
            check {![string match {*private resolver*} $message]}
            refused bigip.wait.timeout {
                $estate workload_associations $by_workload [list ::association_fixture::late $exact] -timeout 20
            }
            check {[catch {$estate workload_associations $by_workload ::association_fixture::cancel} message options]}
            check {[lrange [dict get $options -errorcode] 0 1] eq {TCL CANCEL}}
            check {$message eq "association cancelled"}
            set empty [$estate workload_associations $by_workload [list ::association_fixture::reentry $estate]]
            check {[dict get $empty sources] eq {}}

            set detached [$estate workload_associations $by_object \
                [list ::association_fixture::destroy_during_lookup $adaptor [list $exact]]]
            check {![info object isa object $adaptor]}
            check {[dict get $detached lookup object key] eq $member}
            check {$requests == 0}
        } finally {
            if {[info object isa object $adaptor]} {$adaptor destroy}
            $driver destroy
            $connection destroy
            $exchange destroy
        }
    }
}

association_fixture::run
puts "Tcl workload associations: ok"
