# SPDX-License-Identifier: MIT

package require bigip::binding 2.0

proc lose_commit_reply {fixture request} {
    set response [$fixture answer $request]
    if {[dict get $request method] eq "PATCH" &&
        [string first /mgmt/tm/transaction/ [dict get $request target]] >= 0} {
        incr ::commit_sends
        error "The fixture dropped the commit reply"
    }
    return $response
}

set pool /P/checkout
set member /P/web1:8443
set ::commit_sends 0
set fixture [::bigip::FixtureDevice new $pool [dict create $member 2]]
set exchange [::bigip::Exchange new [list lose_commit_reply $fixture]]
set connection [::bigip::Connection exchange $exchange]
set driver [::bigip::RestDriver new $connection]
$connection destroy
set adaptor [::bigip::Adaptor open [dict create east $driver]]

try {
    set device [$adaptor device east]
    set tx [$device transaction]
    $tx set [$device ref ltm/pool $pool] [list members $member ratio] 5
    $tx load
    set preview [$tx preview]
    if {![dict get $preview ready] || [$tx run] ne {} || [$fixture ratio $pool $member] != 2} {
        error "Expected one ready draft and an unchanged fixture before admission"
    }

    try {
        $tx commit
        error "Expected an uncertain result"
    } trap {BIGIP IN-DOUBT} {message options} {
        set fields [lindex [dict get $options -errorcode] 3]
        set run_id [dict get $fields run]
        puts "Commit reply: [dict get $fields delivery]"
    }

    # Reopen the named run. Its outcome resolves the reply in doubt.
    set run [$adaptor run $run_id]
    if {[$run id] ne $run_id || [dict get [$run status] state] ne "in-doubt"} {
        error "Expected the same run in doubt"
    }
    set outcome [$run outcome]
    if {![$outcome committed] || $::commit_sends != 1} {
        error "Expected a recovered commit and one native commit request"
    }
    puts "Recovered: [dict get [$run status] state]"
    puts "Commit requests: $::commit_sends"
} finally {
    $adaptor destroy
    $driver destroy
    $exchange destroy
    $fixture destroy
}
