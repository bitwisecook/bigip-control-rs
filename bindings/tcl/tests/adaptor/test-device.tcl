# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of a device: a load, and the ownership claims of an adoption. test-adaptor.tcl runs
# them.

proc ::adaptor_test::a_load_gives_a_typed_view {} {
    variable pool
    variable web1
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        same [$device authority] east-a authority
        same [$adaptor device east-a] $device "cached device"
        set key [$device key ltm/pool $pool]
        same $key [list ltm/pool $pool] key

        set view [$device load -keys [list $key]]
        same [dict get $view authority] east-a "view authority"
        same [dict size [dict get $view objects]] 1 "view size"
        set observed [dict get $view objects $key]
        same [dict get $observed presence] present presence
        same [dict get $observed source] rest source
        set mode [dict get $observed fields load-balancing-mode]
        same [dict get $mode state] known "mode state"
        same [dict get $mode type] text "mode type"
        same [dict size [dict get $observed parts]] 2 parts
        set ratio [dict get $observed parts $web1 fields ratio]
        same [list [dict get $ratio type] [dict get $ratio value]] {integer 2} "web1 ratio"
        set members [dict get $observed fields members]
        same [dict get $members type] list "members type"
        same [lindex [dict get $members value] 0] $web1 "first member"
        same [dict get [$device load -keys [list $key] -timeout 5000] objects] [dict get $view objects] "load with a limit"

        set options [refused {BIGIP INVALID bigip.c.argument} {$device load}]
        set fields [lindex [dict get $options -errorcode] 3]
        same [dict get $fields class] invalid class
        same [dict get $fields retryable] 0 retryable
        same [::bigip::retryable $options] 0 "retry rule"
        refused {BIGIP INVALID bigip.key.invalid} {$device key ltm/no-such-kind /P/x}
        refused {BIGIP INVALID bigip.tcl.argument} {$device load -colour blue}
    } finally {
        $adaptor destroy
        $lab destroy
    }
    if {[info object isa object $device]} {error "destroying the adaptor left its device"}
}

proc ::adaptor_test::adopt {device key owner args} {
    return [$device adopt [list $key] -owner $owner -managed members -actor ops -approval CHG-1 {*}$args]
}

proc ::adaptor_test::an_adoption_is_a_claim_in_the_journal_and_writes_nothing {} {
    variable pool
    set lab [fixture]
    close [file tempfile journal]
    file delete $journal
    file mkdir $journal
    set profiles [dict create east-a [list fixture $lab]]
    set adaptor [::bigip::Adaptor open $profiles -providers [dict create journal $journal]]
    set later {}
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]
        set review [$device load -keys [list $key]]
        set claims [adopt $device $key shop -expected $review]
        same [llength $claims] 1 "number of claims"
        set claim [lindex $claims 0]
        same [dict get $claim authority] east-a "claim authority"
        same [dict get $claim key] $key "claim key"
        foreach {field value} {owner shop managed members actor ops approval CHG-1} {
            same [dict get $claim $field] $value "claim $field"
        }
        if {![dict exists $claim revision]} {error "the claim has no revision"}
        if {[dict get $claim digest] eq {} || [dict get $claim at] <= 0} {error "the claim has no digest or time"}
        set later [::bigip::Adaptor open $profiles -providers [dict create journal $journal]]
        same [[$later device east-a] claims [list $key]] [list $claim] "claims of another adaptor"
        same [$lab writes] 0 "writes of an adoption"
    } finally {
        if {$later ne {}} {$later destroy}
        $adaptor destroy
        $lab destroy
        file delete -force $journal
    }
}

proc ::adaptor_test::a_claim_blocks_another_owner_until_it_is_relinquished {} {
    variable pool
    variable web1
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]
        adopt $device $key shop
        foreach owner {{} billing} {
            set tx [$device transaction -owner $owner]
            $tx set $key [list members $web1 ratio] 5
            $tx load
            set blockers [dict get [$tx preview] blockers]
            same [llength $blockers] 1 "blockers of owner '$owner'"
            same [dict get [lindex $blockers 0] code] bigip.ownership.other "blocker of owner '$owner'"
            refused {BIGIP CONFLICT bigip.ownership.other} {$tx commit}
            $tx destroy
        }
        refused {BIGIP CONFLICT bigip.ownership.other} {adopt $device $key billing}
        same [$lab writes] 0 "writes while blocked"

        set tx [$device transaction -owner shop]
        $tx set $key [list members $web1 ratio] 5
        same [[$tx commit] committed] 1 "commit of the owner"
        same [$lab ratio $pool $web1] 5 "web1 after the commit of the owner"

        set gone [$device relinquish [list $key] -owner shop -actor ops -approval CHG-2]
        same [dict get [lindex $gone 0] owner] shop "relinquished owner"
        same [$device claims [list $key]] [list {}] "claims after the relinquish"
        refused {BIGIP NOT-FOUND bigip.ownership.none} {
            $device relinquish [list $key] -owner shop -actor ops -approval CHG-2
        }
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

proc ::adaptor_test::an_adoption_needs_the_object_as_reviewed {} {
    variable pool
    variable web1
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]
        set review [$device load -keys [list $key]]
        set tx [$device transaction]
        $tx set $key [list members $web1 ratio] 7
        $tx commit
        refused {BIGIP STALE bigip.adopt.changed} {adopt $device $key shop -expected $review}
        refused {BIGIP NOT-FOUND bigip.adopt.absent} {
            $device adopt [list [$device key ltm/pool /P/none]] -owner shop -actor ops -approval CHG-1
        }
        refused {BIGIP INVALID bigip.adopt.invalid} {$device adopt [list $key] -owner shop -actor ops}
        # A view read back from its text has no view of the library.
        refused {BIGIP INVALID bigip.tcl.argument} {
            adopt $device $key shop -expected [dict replace $review native [dict get $review native]x]
        }
    } finally {
        $adaptor destroy
        $lab destroy
    }
}
