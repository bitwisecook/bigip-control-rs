# SPDX-License-Identifier: MIT

package require bigip::binding 2.0

# Stop the wait for a commit, and then continue the same run. This procedure takes the place of a
# slow device: it holds the first write, and it counts the commits.
proc hold_first_write {fixture delay request} {
    if {[dict get $request method] ne "GET" && !$::held_write} {
        set ::held_write 1
        after $delay
    }
    if {[dict get $request method] eq "PATCH" &&
        [string first /mgmt/tm/transaction/ [dict get $request target]] >= 0} {
        incr ::commit_sends
    }
    return [$fixture answer $request]
}

# Make a pool with one member. The device is only in memory.
set pool /P/checkout
set member /P/web1:8443
set wait_ms 600
set ::held_write 0
set ::commit_sends 0
set fixture [::bigip::FixtureDevice new $pool [dict create $member 2]]
# Open an adaptor that sends each request through the procedure.
set exchange [::bigip::Exchange new [list hold_first_write $fixture [expr {2 * $wait_ms}]]]
set connection [::bigip::Connection exchange $exchange]
set driver [::bigip::RestDriver new $connection]
$connection destroy
set adaptor [::bigip::Adaptor open [dict create east $driver]]

try {
    set device [$adaptor device east]
    # Put the new ratio in the draft, and read the present state of the pool.
    set tx [$device transaction -request-id timed-pool-change]
    $tx set [$device ref ltm/pool $pool] [list members $member ratio] 6
    $tx load

    try {
        # The wait is shorter than the delay, so it stops. The run continues, and the error has
        # its ID.
        $tx commit -timeout $wait_ms
        error "Expected the wait to time out"
    } trap {BIGIP CANCELLED bigip.wait.timeout} {message options} {
        set code [dict get $options -errorcode]
        set run_id [dict get [lindex $code 3] run]
        puts "Commit wait: [lindex $code 2]"
    }

    # The next wait can service the exchange callbacks for this same run.
    set run [$adaptor run $run_id]
    set outcome [$run outcome -timeout 10000]
    # It is the same run. The device got one commit, and it has the new ratio.
    if {!$::held_write || [$run id] ne [[$tx run] id] || ![$outcome committed] ||
        [$fixture ratio $pool $member] != 6 || [$fixture commits] != 1 || $::commit_sends != 1} {
        error "Expected the original run to commit once and set the ratio to 6"
    }
    puts "Recovered: [dict get [$run status] state]"
    puts "Commit requests: $::commit_sends"
} finally {
    $adaptor destroy
    $driver destroy
    $exchange destroy
    $fixture destroy
}
