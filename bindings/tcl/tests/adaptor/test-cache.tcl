# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of caches and lists of drivers. test-adaptor.tcl runs them.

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
    return [::bigip::CachedDriver new $driver -max_age 3600 {*}$args]
}

proc ::adaptor_test::load_pool {device args} {
    variable pool
    return [$device load -keys [list [list ltm/pool $pool]] {*}$args]
}

proc ::adaptor_test::ratio_of {device args} {
    variable pool
    variable web1
    return [[dict get [[[load_pool $device {*}$args] get ltm::Pool $pool] members] $web1] ratio]
}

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
        set start [clock seconds]
        load_pool $device
        set answered [clock seconds]
        set requests $calls
        change_elsewhere $lab 5

        set view [load_pool $device]
        same [ratio_of $device] 2 "the kept ratio"
        same $calls $requests requests
        same [expr {[$view read_at] >= $start && [$view read_at] <= $answered}] 1 "time of the answer"
        same [llength [$device caches]] 1 caches
        set cache [lindex [$device caches] 0]
        foreach name {entries bytes hits misses} {same [expr {[dict get $cache $name] > 0}] 1 $name}
        same [dict get $cache writes] 0 writes

        # With no age the device answers, and the cache keeps the new answer.
        same [ratio_of $device -max_age 0] 5 "the ratio of the device"
        same [ratio_of $device] 5 "the new kept ratio"
        change_elsewhere $lab 6
        same [ratio_of $device -max_age 3600.5] 5 "the ratio of the last hour"
        $device clear_caches
        same [dict get [lindex [$device caches] 0] entries] 0 "entries after clear_caches"
        same [ratio_of $device] 6 "the ratio after clear_caches"
        foreach age {-1 soon {} NaN} {
            refused {BIGIP INVALID bigip.tcl.argument} {load_pool $device -max_age $age}
        }
    }
    $lab destroy
}

proc ::adaptor_test::names_come_from_the_cache {} {
    variable calls
    variable pool
    set lab [fixture]
    with_device device [cached [exchange_driver [list ::adaptor_test::send $lab]]] {
        set refs [list [list ltm/pool $pool]]
        same [$device names ltm::Pool] $refs names
        set requests $calls
        same [$device names ltm/pool -timeout 10000] $refs "kept names"
        same $calls $requests requests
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
        same [ratio_of $device] 2 "the kept ratio"

        # The value before the change is that of the device, and not the kept one.
        set tx [$device transaction]
        $tx set $key [list members $web1 ratio] 7
        $tx load
        same [dict get [lindex [dict get [$tx preview] changes] 0] before] 5 "the ratio before the change"

        # An adoption finds that the device changed after the kept view.
        refused {BIGIP STALE bigip.adopt.changed} {adopt $device $key shop -expected $kept}

        # The write empties the cache.
        set outcome [commit_ratio $device 7]
        same [ratio_of $device] 7 "the ratio after the write"

        # A revert finds a later change by another program, although the cache does not have it.
        change_elsewhere $lab 9
        same [ratio_of $device] 7 "the kept ratio after the write"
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
    same [ratio_of $device] 4 "the ratio after the recovery"
    $adaptor destroy
    $lab destroy
}

proc ::adaptor_test::caches_and_lists_nest {} {
    set lab [fixture]
    set rest [fixture_driver $lab]
    set tmsh [::bigip::TmshDriver new [::bigip::Connection fixture $lab]]
    foreach {tree caches} [list \
        [cached [::bigip::DriverList new $rest $tmsh] -max_bytes 1048576] 1 \
        [::bigip::DriverList new [cached $rest] $tmsh] 1 \
        [cached [::bigip::DriverList new [cached $rest] [cached $tmsh]]] 3] {
        with_device device $tree {
            same [llength [$device caches]] $caches caches
            load_pool $device
            foreach ratio {11 12} {
                commit_ratio $device $ratio
                same [ratio_of $device] $ratio "the ratio after a write"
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
        ::bigip::Adaptor open [dict create east-a [::bigip::DriverList new $rest $rest]]
    }
    with_device device [::bigip::DriverList new $rest $main] {same [ratio_of $device] 2 ratio}
    $lab destroy
}

proc ::adaptor_test::a_cache_and_a_list_check_their_arguments {} {
    set lab [fixture]
    set rest [fixture_driver $lab]
    set tmui [::bigip::TmuiDriver new [::bigip::Connection https bigip.example:443 admin]]
    foreach script {
        {::bigip::DriverList new}
        {::bigip::DriverList new $rest nothing}
        {::bigip::CachedDriver new $tmui -max_age 5}
        {::bigip::CachedDriver new $rest}
        {::bigip::CachedDriver new $rest -max_age -1}
        {::bigip::CachedDriver new $rest -max_age 5 -max_bytes 0}
        {::bigip::CachedDriver new $rest -max_age 5 -name cache}
    } {
        refused {BIGIP INVALID bigip.tcl.argument} $script
    }
    foreach {seconds ms} {0 0 0.0001 1 1.5 1500 300 300000 Inf {}} {same [::bigip::_age $seconds] $ms "$seconds s"}
    [::bigip::CachedDriver new $rest -max_age Inf] destroy
    $lab destroy
}
