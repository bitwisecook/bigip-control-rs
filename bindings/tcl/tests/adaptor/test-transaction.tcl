# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of a transaction, a prepared transaction, a run and an outcome. test-adaptor.tcl runs
# them.

proc ::adaptor_test::a_transaction_commits_and_reverts {} {
    variable pool
    variable web1
    variable web2
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        set key [$device ref ltm/pool $pool]
        set document {{"partition":"P","name":"shop","resources":[{"kind":"tm:ltm:pool","properties":{"name":"web"}}]}}
        set draft [$device declared_workload $document payments -request-id shop]
        same [$draft request_id] shop "declared request ID"
        $draft destroy
        set as3 {{"class":"ADC","schemaVersion":"3.50.0","Shop":{"class":"Tenant","Web":{"class":"Application","template":"generic"}}}}
        set draft [$device as3_workload $as3 Shop payments -request-id shop-as3]
        same [$draft request_id] shop-as3 "AS3 request ID"
        same [dict get [$draft preview] ready] 0 "AS3 before comparison"
        refused {BIGIP INVALID bigip.preview.path} {$device as3_workload $as3 Other payments}
        refused {BIGIP} {$draft compare -timeout 2000}
        same [$draft run] {} "AS3 run before admission"
        same [$lab writes] 0 "writes on unsupported AS3 device"
        $draft destroy
        set tx [$device transaction -request-id change-1]
        same [$tx request_id] change-1 "request ID"
        $tx set $key [list members $web1 ratio] 5
        refused {BIGIP INVALID bigip.tcl.argument} {$tx set $key [list members $web1 ratio] [::bigip::value null]}

        set unread [$tx preview]
        same [dict get $unread ready] 0 "ready before the load"
        if {[string first "\"requirements\":\[\"ltm pool $pool\"\]" [dict get $unread json]] < 0} {
            error "the preview has no requirements: [dict get $unread json]"
        }

        $tx load
        set preview [$tx preview]
        same [dict get $preview ready] 1 ready
        same [llength [dict get $preview changes]] 1 changes
        set change [lindex [dict get $preview changes] 0]
        same [dict get $change classification] managed_change classification
        same [dict get $change key] $key "change key"
        same [lindex [dict get $change path] 1] $web1 "change path"
        same [dict get $change before] 2 before
        same [list [dict get $change operation] [dict get $change value]] {set 5} edit
        same [string length [dict get $preview digest]] 64 digest
        same [$tx check] {} check

        same [$tx run] {} "run before the admission"
        set outcome [$tx commit]
        same [$outcome committed] 1 committed
        if {[$outcome attempt] eq {}} {error "the outcome has no attempt"}
        same [$lab ratio $pool $web1] 5 "web1 after the commit"
        same [$lab ratio $pool $web2] 1 "web2 after the commit"

        set run [$tx run]
        same [$tx run] $run "cached run"
        set found [$adaptor run [$run id]]
        set status [$found status]
        same [dict get $status state] committed state
        same [dict get $status id] [$run id] "status ID"
        same [[$outcome run] id] [$run id] "outcome run"

        set reverted [$outcome revert -timeout 10000]
        same [$reverted committed] 1 "revert committed"
        same [$lab ratio $pool $web1] 2 "web1 after the revert"

        $tx destroy
        if {[info object isa object $outcome] || [info object isa object $run]} {
            error "destroying the transaction left its outcome or its run"
        }
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

proc ::adaptor_test::a_named_entry_is_added_or_deleted {} {
    variable pool
    variable web1
    variable web2
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        set key [$device ref ltm/pool $pool]
        set web3 [::bigip::part $key ltm/pool/members /P/web3:8443]
        same $web3 [list ltm/pool/members /P/web3:8443 $key] "key of a part"

        # The key of a part from a view names the same member.
        set view [$device load -keys [list $key]]
        set member [dict get [$view to_dict] objects $key parts $web1 key]
        same $member [::bigip::part $key ltm/pool/members $web1] "key from a view"
        set tx [$device transaction -request-id members-1]
        $tx add $web3 {ratio 5}
        $tx delete $member
        refused {BIGIP INVALID bigip.tcl.argument} {$tx delete [list ltm/pool/members $web1 $key more]}
        $tx load
        set preview [$tx preview]
        same [dict get $preview ready] 1 ready
        same [lmap change [dict get $preview changes] {dict get $change key}] [list $web3 $member] "changed keys"
        same [[$tx commit] committed] 1 committed
        same [list [$lab ratio $pool /P/web3:8443] [$lab ratio $pool $web2]] {5 1} "ratios after the commit"
        set view [$device load -keys [list $key]]
        same [lsort [dict keys [dict get [$view to_dict] objects $key parts]]] [list $web2 /P/web3:8443] "members after the commit"
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

proc ::adaptor_test::edits_converge_pending_and_a_stored_preview {} {
    variable pool
    variable web1
    set lab [fixture]
    set adaptor [open_fixture $lab]
    set other {}
    try {
        set device [$adaptor device east-a]
        set key [$device ref ltm/pool $pool]

        set later [$device transaction]
        $later converge $key [dict create description [::bigip::pending "the cloud address"]]
        $later load
        set options [refused {BIGIP} {$later qualify}]
        same [lindex [dict get $options -errorcode] 2] bigip.preview.pending code
        same [dict get [lindex [dict get $options -errorcode] 3] code] bigip.preview.pending "code field"

        set planned [$device transaction -request-id plan-1]
        $planned set $key [list members $web1 ratio] 7
        $planned load
        set stored [$planned stored]
        if {[string first {"digest"} $stored] < 0} {error "the stored preview has no digest"}

        set other [open_fixture $lab]
        set again [$other device east-a]
        set restored [$again restore $stored]
        set outcome [$restored commit]
        same [$outcome committed] 1 "restored commit"
        same [$lab ratio $pool $web1] 7 "web1 after the restored commit"
        refused {BIGIP} {$again restore {{"version":0}}}
    } finally {
        $adaptor destroy
        if {$other ne {}} {$other destroy}
        $lab destroy
    }
}

proc ::adaptor_test::each_edit_and_each_wait {} {
    variable pool
    variable web1
    variable web2
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        set key [$device ref ltm/pool $pool]

        # Submit gives the run without a wait, and the run gives the outcome.
        set tx [$device transaction -request-id submit-1]
        $tx set $key [list members $web2 ratio] [::bigip::value number 4]
        set run [$tx submit]
        same [$tx run] $run "run of a submit"
        set outcome [$run outcome -timeout 10000]
        same [$outcome committed] 1 "outcome of a submit"
        same [$lab ratio $pool $web2] 4 "web2 after the submit"
        same [dict get [$run status] state] committed "state of a submit"
        same [dict get [$run stop] id] [$run id] "status of a stop"
        same [$adaptor recover] {} "recovery with no open run"

        # A transaction with the same values commits nothing.
        set again [$device transaction]
        $again set $key [list members $web2 ratio] 4
        same [[$again commit] committed] 0 "commit of the same values"

        # The other edits, in a preview.
        $lab add_monitor /P/old-probe 5
        set edits [$device transaction]
        $edits clear $key [list members $web1 ratio]
        $edits pending $key description "the cloud address"
        set monitor [$device ref ltm/monitor/http /P/new-probe]
        $edits add $monitor [dict create interval 7 description [::bigip::value text 42]]
        $edits delete [$device ref ltm/monitor/http /P/old-probe]
        $edits converge $key [dict create description [::bigip::value null]] -managed {description}
        $edits load
        set preview [$edits preview]
        set operations [lmap change [dict get $preview changes] {dict get $change operation}]
        set classes [lmap change [dict get $preview changes] {dict get $change classification}]
        foreach operation {clear add delete} {
            if {$operation ni $operations} {error "the preview has no $operation: $operations"}
        }
        if {"pending" ni $classes} {error "the preview has no pending value: $classes"}
        same [dict get $preview ready] 0 "ready with a blocker"
        same [lmap problem [$edits check] {dict get $problem code}] bigip.units.field "problems of a check"
        same [lmap blocker [dict get $preview blockers] {dict get $blocker class}] unsupported "class of a blocker"
        refused {BIGIP INVALID bigip.tcl.argument} {$edits set $key {description} [::bigip::value number 1.5]}
        refused {BIGIP INVALID bigip.tcl.argument} {$edits converge $key {} -manage {description}}
        refused {BIGIP INVALID bigip.tcl.argument} {$edits load -timeout soon}
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

# A transaction of an access policy item and a pool member. The item is an apply cycle, so the
# change has a switch.
proc ::adaptor_test::switch_transaction {device caption ratio} {
    variable pool
    variable web1
    set tx [$device transaction]
    $tx set [$device ref apm/policy/policy-item /P/portal_ent] {caption} [::bigip::value text $caption]
    $tx set [$device ref ltm/pool $pool] [list members $web1 ratio] $ratio
    return $tx
}

proc ::adaptor_test::a_prepared_transaction_switches_on_commit_or_stops {} {
    variable pool
    variable web1
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        $lab add_portal /P/portal
        set device [$adaptor device east-a]

        set tx [switch_transaction $device Begin 7]
        $tx set_hold_limit 120
        refused {BIGIP INVALID bigip.tcl.argument} {$tx set_hold_limit -1}
        set prepared [$tx prepare]
        same [$lab ratio $pool $web1] 2 "web1 after the prepare"
        same [$lab locks] 6 "locks after the prepare"
        same [dict get [$prepared preview] ready] 1 "ready of the prepared preview"
        set run [$prepared run]
        same [$prepared run] $run "cached prepared run"
        same [dict get [$run status] state] prepared "state of a prepared run"
        same [[$tx run] id] [$run id] "run of the transaction"
        set outcome [$prepared commit -timeout 10000]
        same [$outcome committed] 1 "prepared commit"
        same [$lab ratio $pool $web1] 7 "web1 after the commit"
        same [$lab locks] 0 "locks after the commit"
        # A commit uses the handle up.
        set options [refused {BIGIP CONFLICT bigip.prepare.done} {$prepared stop}]
        same [dict get [lindex [dict get $options -errorcode] 3] class] conflict "class of a second use"
        $tx destroy
        if {[info object isa object $prepared]} {error "destroying the transaction left its prepared transaction"}

        # A stop gives up the locks and leaves traffic alone.
        set second [switch_transaction $device Again 3]
        set prepared [$second prepare]
        set status [$prepared stop]
        same [dict get $status state] stopped "state after the stop"
        same [dict get $status cause class] cancelled "class of the cause"
        same [$lab ratio $pool $web1] 7 "web1 after the stop"
        same [$lab locks] 0 "locks after the stop"
        refused {BIGIP CONFLICT bigip.prepare.done} {$prepared commit}
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

# An owner that traffic uses changes by a copy, or in place on request.
proc ::adaptor_test::an_owner_that_traffic_uses_changes_by_copy_or_in_place {} {
    variable pool
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        $lab add_portal /P/portal
        $lab serve /P/vs /P/portal
        set device [$adaptor device east-a]
        set item [$device ref apm/policy/policy-item /P/portal_ent]
        set profile [$device ref apm/profile/access /P/portal]

        set tx [$device transaction]
        $tx set $item caption Begin
        refused {BIGIP INVALID} {$tx activation $profile maybe}
        $tx activation $profile in-place
        $tx load
        set preview [$tx preview]
        same [dict get $preview ready] 1 "ready of the in-place preview"
        set owners [dict get $preview in_place]
        same [llength $owners] 1 "owners in place"
        if {[string first "before the switch" [dict get [lindex $owners 0] reason]] < 0} {
            error "the reason does not give the effect: [dict get [lindex $owners 0] reason]"
        }
        same [[$tx commit -timeout 10000] committed] 1 "in-place commit"
        # In place: the virtual server keeps the profile, with no copy.
        same [$lab virtual_profiles /P/vs] 2 "profiles of the virtual server"

        same [$device present_copy $profile] {} "copy of a profile with no copy"

        # An edit of an original can follow its copy.
        set first [$device transaction]
        $first activation $profile copy
        $first set $item caption First
        $first load
        same [[$first commit -timeout 10000] committed] 1 "commit by copy"
        set copy [$device present_copy $profile -timeout 10000]
        same [string match /P/portal_g* [lindex [dict get $copy key] 1]] 1 "name of the copy"
        same [string length [dict get $copy version]] 64 "length of the version"
        set second [$device transaction]
        $second follow_copies
        $second set $item caption Second
        $second load
        same [dict get [$second preview] ready] 1 "ready of the followed change"

        # A kind without a choice of activation is a blocker.
        set other [$device transaction]
        $other activation [$device ref ltm/pool $pool] copy
        $other load
        set blockers [dict get [$other preview] blockers]
        same [llength $blockers] 1 "blockers of a pool activation"
        same [dict get [lindex $blockers 0] code] bigip.activation.kind "code of the blocker"
    } finally {
        $adaptor destroy
        $lab destroy
    }
}
