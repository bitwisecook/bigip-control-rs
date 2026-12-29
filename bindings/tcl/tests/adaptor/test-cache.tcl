# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of caches and ordered drivers. test-adaptor.tcl runs them.

# Runs a script with the device of a driver, and then destroys the adaptor.
proc ::adaptor_test::with_device {name driver script} {
    upvar 1 $name device
    set adaptor [::bigip::Adaptor open [dict create east-a $driver]]
    set device [$adaptor device east-a]
    try {
        uplevel 1 $script
    } finally {
        $adaptor destroy
    }
}

proc ::adaptor_test::cached {driver args} {
    return [::bigip::CachedDriver new $driver 3600000 {*}$args]
}

proc ::adaptor_test::load_pool {device args} {
    variable pool
    return [$device load -keys [list [list ltm/pool $pool]] {*}$args]
}

proc ::adaptor_test::load_kept {device {max_age_ms 3600000}} {
    variable pool
    return [$device load_kept $max_age_ms -keys [list [list ltm/pool $pool]]]
}

proc ::adaptor_test::ratio_in {view} {
    variable pool
    variable web1
    return [[dict get [[$view get ltm::Pool $pool] members] $web1] ratio]
}

proc ::adaptor_test::ratio_of {device} {return [ratio_in [load_pool $device]]}

proc ::adaptor_test::kept_ratio {device args} {return [ratio_in [load_kept $device {*}$args]]}

proc ::adaptor_test::ordered {args} {return [::bigip::ListDriver new $args]}

proc ::adaptor_test::commit_ratio {device ratio} {
    variable pool
    variable web1
    set tx [$device transaction]
    $tx set [list ltm/pool $pool] [list members $web1 ratio] $ratio
    return [$tx commit]
}

# A change by another program, which the caches of this one do not see.
proc ::adaptor_test::change_elsewhere {lab ratio} {
    with_device other [fixture_driver $lab] {commit_ratio $other $ratio}
}

proc ::adaptor_test::a_kept_answer_serves_a_load {} {
    variable calls
    set lab [fixture]
    with_device device [cached [exchange_driver [list ::adaptor_test::send $lab]]] {
        set start [clock milliseconds]
        load_pool $device
        set answered [clock milliseconds]
        set requests $calls
        change_elsewhere $lab 5

        set view [load_kept $device]
        same [ratio_in $view] 2 "the kept ratio"
        same $calls $requests requests
        same [expr {[$view read_at] >= $start && [$view read_at] <= $answered}] 1 "time of the answer"
        same [llength [$device caches]] 1 caches
        set cache [lindex [$device caches] 0]
        foreach name {entries bytes hits misses} {same [expr {[dict get $cache $name] > 0}] 1 $name}
        same [dict get $cache writes] 0 writes

        # A plain load asks the device, and the cache keeps the new answer.
        same [ratio_of $device] 5 "the ratio of the device"
        same [kept_ratio $device] 5 "the new kept ratio"
        change_elsewhere $lab 6
        same [kept_ratio $device] 5 "the ratio of the last hour"
        same [kept_ratio $device 0] 6 "the ratio with no age"
        change_elsewhere $lab 7
        $device clear_caches
        same [dict get [lindex [$device caches] 0] entries] 0 "entries after clear_caches"
        same [kept_ratio $device] 7 "the ratio after clear_caches"
    }
    $lab destroy
}

proc ::adaptor_test::names_use_the_cache_on_request {} {
    variable calls
    variable pool
    set lab [fixture]
    with_device device [cached [exchange_driver [list ::adaptor_test::send $lab]]] {
        set refs [list [list ltm/pool $pool]]
        same [$device names ltm::Pool] $refs names
        set requests $calls
        same [$device names_kept ltm/pool 3600000 -timeout 10000] $refs "kept names"
        same $calls $requests requests
        same [$device names ltm/pool] $refs "fresh names"
        same [expr {$calls > $requests}] 1 "the device answered"
        refused {BIGIP INVALID bigip.tcl.argument} {$device names_kept ltm/pool -1}
        refused BIGIP {$device names ltm/no-such-kind}
    }
    $lab destroy
}

proc ::adaptor_test::a_write_never_uses_a_kept_answer {} {
    variable pool
    variable web1
    set lab [fixture]
    set key [list ltm/pool $pool]
    with_device device [cached [fixture_driver $lab]] {
        set kept [load_pool $device]
        change_elsewhere $lab 5
        same [kept_ratio $device] 2 "the kept ratio"

        # The value before the change is that of the device, and not the kept one.
        set tx [$device transaction]
        $tx set $key [list members $web1 ratio] 7
        $tx load
        same [dict get [lindex [dict get [$tx preview] changes] 0] before] 5 "the ratio before the change"

        # An adoption finds that the device changed after the kept view.
        refused {BIGIP STALE bigip.adopt.changed} {adopt $device $key shop -expected $kept}

        # The write empties the cache.
        set outcome [commit_ratio $device 7]
        same [kept_ratio $device] 7 "the ratio after the write"

        # A revert finds a later change by another program, although the cache does not have it.
        change_elsewhere $lab 9
        same [kept_ratio $device] 7 "the kept ratio after the write"
        refused BIGIP {$outcome revert}
        same [$lab ratio $pool $web1] 9 "the ratio of the device"
    }
    $lab destroy
}

# Loses the reply of one commit of a transaction.
proc ::adaptor_test::send_and_lose {lab request} {
    variable lose
    set reply [$lab answer $request]
    if {$lose && [dict get $request method] eq "PATCH" &&
        [string match /mgmt/tm/transaction/* [dict get $request target]]} {
        set lose 0
        error "the reply is lost"
    }
    return $reply
}

proc ::adaptor_test::a_recovery_behind_a_cache_reads_from_the_device {} {
    variable lose 0
    set lab [fixture]
    set adaptor [::bigip::Adaptor open [dict create east-a \
        [cached [exchange_driver [list ::adaptor_test::send_and_lose $lab]]]]]
    set device [$adaptor device east-a]
    same [ratio_of $device] 2 "the first ratio"
    set lose 1
    refused BIGIP {commit_ratio $device 4}
    same $lose 0 "the reply was lost"
    same [lmap run [$adaptor recover] {dict get $run state}] committed "state of the run"
    same [dict get [lindex [$device caches] 0] writes] 0 "writes in doubt"
    same [kept_ratio $device] 4 "the ratio after the recovery"
    $adaptor destroy
    $lab destroy
}

proc ::adaptor_test::caches_and_ordered_drivers_nest {} {
    set lab [fixture]
    set rest [fixture_driver $lab]
    set tmsh [::bigip::TmshDriver new [::bigip::Connection fixture $lab]]
    foreach {tree caches} [list \
        [cached [ordered $rest $tmsh] -max-bytes 1048576] 1 \
        [ordered [cached $rest] $tmsh] 1 \
        [cached [ordered [cached $rest] [cached $tmsh]]] 3] {
        with_device device $tree {
            same [llength [$device caches]] $caches caches
            load_pool $device
            foreach ratio {11 12} {
                commit_ratio $device $ratio
                same [kept_ratio $device] $ratio "the ratio after a write"
            }
        }
    }
    $lab destroy
}

proc ::adaptor_test::a_name_belongs_to_a_real_driver {} {
    variable pool
    set lab [fixture]
    set rest [fixture_driver $lab]
    set main [::bigip::RestDriver new [::bigip::Connection fixture $lab] -name main]
    with_device device [cached $main] {
        same [dict get [[[load_pool $device] get ltm::Pool $pool] to_dict] source] main source
    }
    refused {BIGIP INVALID bigip.adaptor.drivers} {
        ::bigip::Adaptor open [dict create east-a [ordered $rest $rest]]
    }
    with_device device [ordered $rest $main] {same [ratio_of $device] 2 ratio}
    $lab destroy
}
