# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The front door in Tcl: an adaptor, a device, a load, and a transaction with its run and outcome,
# over the fixture device. It mirrors bindings/c/tests/adaptor/front_test.c.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::front_test {
    variable pool /P/checkout
    variable web1 /P/web1:8443
    variable web2 /P/web2:8443
    variable calls 0
}

proc ::front_test::same {found expected {what value}} {
    if {$found ne $expected} {error "$what: expected $expected, not $found"}
}

# Runs a script that must fail with an -errorcode that starts with `prefix`. Returns the options.
proc ::front_test::refused {prefix script} {
    if {![catch {uplevel 1 $script} message options]} {
        error "expected $prefix, but the script succeeded"
    }
    set code [dict get $options -errorcode]
    if {[lrange $code 0 [llength $prefix]-1] ne $prefix} {
        error "expected $prefix, not $code: $message"
    }
    return $options
}

proc ::front_test::fixture {} {
    variable pool
    variable web1
    variable web2
    return [::bigip::FixtureDevice new $pool [dict create $web1 2 $web2 1]]
}

proc ::front_test::open_fixture {lab} {
    return [::bigip::Adaptor open [dict create east-a [list fixture $lab]]]
}

proc ::front_test::a_load_gives_a_typed_view {} {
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

proc ::front_test::a_transaction_commits_and_reverts {} {
    variable pool
    variable web1
    variable web2
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]
        set tx [$device transaction -request-id change-1]
        same [$tx request_id] change-1 "request ID"
        $tx set $key [list members $web1 ratio] 5
        refused {BIGIP INVALID bigip.tcl.argument} {$tx set $key [list members $web1 ratio] [::bigip::value null]}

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

proc ::front_test::edits_converge_pending_and_a_stored_preview {} {
    variable pool
    variable web1
    set lab [fixture]
    set adaptor [open_fixture $lab]
    set other {}
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]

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

proc ::front_test::each_edit_and_each_wait {} {
    variable pool
    variable web1
    variable web2
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]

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
        set edits [$device transaction]
        $edits clear $key [list members $web1 ratio]
        $edits pending $key description "the cloud address"
        set monitor [$device key ltm/monitor/http /P/new-probe]
        $edits add $monitor [dict create interval 7 description [::bigip::value text 42]]
        $edits delete [$device key ltm/monitor/http /P/old-probe]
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
proc ::front_test::switch_transaction {device caption ratio} {
    variable pool
    variable web1
    set tx [$device transaction]
    $tx set [$device key apm/policy/policy-item /P/portal_ent] {caption} [::bigip::value text $caption]
    $tx set [$device key ltm/pool $pool] [list members $web1 ratio] $ratio
    return $tx
}

proc ::front_test::a_prepared_transaction_switches_on_commit_or_stops {} {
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
        same [dict get [$prepared stop] state] stopped "state after the stop"
        same [$lab ratio $pool $web1] 7 "web1 after the stop"
        same [$lab locks] 0 "locks after the stop"
        refused {BIGIP CONFLICT bigip.prepare.done} {$prepared commit}
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

# An owner that traffic uses changes by a copy, or in place on request.
proc ::front_test::an_owner_that_traffic_uses_changes_by_copy_or_in_place {} {
    variable pool
    set lab [fixture]
    set adaptor [open_fixture $lab]
    try {
        $lab add_portal /P/portal
        $lab serve /P/vs /P/portal
        set device [$adaptor device east-a]
        set item [$device key apm/policy/policy-item /P/portal_ent]
        set profile [$device key apm/profile/access /P/portal]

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

        # A kind without a choice of activation is a blocker.
        set other [$device transaction]
        $other activation [$device key ltm/pool $pool] copy
        $other load
        set blockers [dict get [$other preview] blockers]
        same [llength $blockers] 1 "blockers of a pool activation"
        same [dict get [lindex $blockers 0] code] bigip.activation.kind "code of the blocker"
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

# An ordered profile: tmsh of the fixture first, then iControl REST through a driver in Tcl.
proc ::front_test::an_ordered_profile_reads_and_writes_through_its_first_driver {} {
    variable pool
    variable web1
    variable calls
    set lab [fixture]
    set calls 0
    set profile [list ordered [list tmsh $lab] [list rest [list ::front_test::send $lab]]]
    set adaptor [::bigip::Adaptor open [dict create east-a $profile]]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]

        # The first driver answers, and gives each field that it reads.
        set view [$device load -keys [list $key]]
        set observed [dict get $view objects $key]
        same [dict get $observed source] tmsh source
        set name [lindex [dict keys [dict get $observed fields]] 0]
        same [::bigip::source_of $observed $name] tmsh "source of $name"
        same [dict get $observed sources] {} sources
        same [dict get $observed parts $web1 source] tmsh "source of a part"
        foreach difference [dict get $view differences] {
            same [dict get $difference source] tmsh "source of the kept value"
            if {[dict size [dict get $difference others]] == 0} {error "a difference has no other driver"}
            same [dict exists [dict get $view objects [dict get $difference key] differences] \
                [dict get $difference field]] 1 "difference of the observation"
        }

        # tmsh carries the whole change, so it is one switch and has no groups.
        set tx [$device transaction -request-id ordered-1]
        $tx set $key [list members $web1 ratio] 5
        $tx load
        same [dict get [$tx preview] groups] {} groups
        $tx accept_ordered
        set outcome [$tx commit]
        same [$outcome committed] 1 "ordered commit"
        same [$lab ratio $pool $web1] 5 "web1 after the ordered commit"
        # REST only read the identity, which each driver gives, to compare.
        same $calls 1 "requests of the REST driver"
        $outcome accept_ordered
    } finally {
        $adaptor destroy
    }
    try {
        refused {BIGIP INVALID bigip.profile.drivers} {
            ::bigip::Adaptor open [dict create east-a [list ordered [list fixture $lab] {archive a.scf {}}]]
        }
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a ordered]}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a [list tmsh nothing]]}
    } finally {
        $lab destroy
    }
}

# An interpreter that is deleted frees its handles, also with a driver in Tcl.
proc ::front_test::a_deleted_interpreter_frees_its_handles {} {
    set child [interp create]
    try {
        $child eval [list set auto_path $::auto_path]
        $child eval {
            package require bigip::binding 2.0
            set lab [::bigip::FixtureDevice new /P/checkout {/P/web1:8443 2}]
            proc send {request} {$::lab answer $request}
            set adaptor [::bigip::Adaptor open [dict create east-a [list rest send]]]
            set device [$adaptor device east-a]
            set tx [$device transaction]
            $tx set [$device key ltm/pool /P/checkout] {members /P/web1:8443 ratio} 3
            $tx commit
        }
    } finally {
        interp delete $child
    }
}

# A driver of the program in Tcl: it gives each request to the fixture.
proc ::front_test::send {lab request} {
    variable calls
    incr calls
    if {![dict exists $request method] || ![dict exists $request target]} {
        error "the request has no method or target"
    }
    $lab answer $request
}

# A resolver in Tcl. The value is a dummy.
proc ::front_test::resolve {lookup} {
    if {[dict get $lookup location] ne "probe-v1"} {
        throw {BIGIP SECRET not_found} "no such secret"
    }
    return dummy-one
}

proc ::front_test::a_driver_in_tcl_carries_a_secret {} {
    variable calls
    set plain [fixture]
    set lab [$plain verified]
    $lab add_monitor /P/probe 5
    set calls 0
    set adaptor [::bigip::Adaptor open \
        [dict create east-a [list rest [list ::front_test::send $lab] -verify_tls 1]] \
        -providers [dict create secrets ::front_test::resolve]]
    try {
        set device [$adaptor device east-a]
        set probe [$device key ltm/monitor/http /P/probe]
        set tx [$device transaction]
        $tx secret $probe password [::bigip::SecretToken new probe-v1]
        $tx load
        set preview [$tx preview]
        if {[string first dummy $preview] >= 0} {error "the preview has the secret"}
        # No record gives the secret that it replaces, so the step has no inverse: the preview
        # says so, and the commit needs an accept.
        set steps [dict get $preview irreversible]
        same [llength $steps] 1 "irreversible steps"
        same [dict get [lindex $steps 0] code] bigip.preview.irreversible "irreversible code"
        same [dict get [lindex $steps 0] target] "ltm monitor http /P/probe" "irreversible target"
        if {[string first password [dict get [lindex $steps 0] reason]] < 0} {
            error "the reason does not name the field"
        }
        set options [refused {BIGIP INVALID bigip.qualify.irreversible} {$tx commit}]
        $tx accept_irreversible
        $tx forbid_irreversible
        set options [refused {BIGIP INVALID bigip.call.irreversible} {$tx commit}]

        set tx [$device transaction]
        $tx secret $probe password [::bigip::SecretToken new probe-v1]
        $tx accept_irreversible
        # The library calls the driver and the resolver on its own thread for a wait with a
        # limit. They run on the thread of this interpreter, in the wait.
        set outcome [$tx commit -timeout 10000]
        same [$outcome committed] 1 "secret committed"
        same [$lab has_password /P/probe] 1 "the fixture has the password"
        if {$calls == 0} {error "the driver in Tcl got no request"}

        set options [refused {BIGIP} {$outcome revert}]
        same [lindex [dict get $options -errorcode] 2] bigip.revert.irreversible "revert code"
        $outcome accept_irreversible
        $outcome forbid_irreversible
        if {[string first dummy $options] >= 0} {error "the error has the secret"}

        # The library refuses a second call while it waits for the driver.
        proc ::front_test::reenter {device request} {
            $device load -kind ltm/pool
        }
        set nested [::bigip::Adaptor open [dict create east-a \
            [list rest [list ::front_test::reenter $device]]]]
        try {
            set options [refused {BIGIP} {[$nested device east-a] load -kind ltm/pool}]
            same [dict get [lindex [dict get $options -errorcode] 3] delivery] maybe-delivered \
                "delivery of a driver without an answer"
        } finally {
            $nested destroy
        }
    } finally {
        $adaptor destroy
        $lab destroy
        $plain destroy
    }
}

# A driver that holds each write for `hold` ms, then gives the request to the fixture.
proc ::front_test::hold {lab hold request} {
    variable held
    if {[dict get $request method] ne "GET"} {
        incr held
        after $hold
    }
    $lab answer $request
}

# The limit passes while the driver holds the write, so it always ends the wait.
proc ::front_test::a_limit_ends_a_held_wait_and_not_the_run {} {
    variable pool
    variable web1
    variable held 0
    set lab [fixture]
    set adaptor [::bigip::Adaptor open [dict create east-a [list rest [list ::front_test::hold $lab 200]]]]
    try {
        set device [$adaptor device east-a]
        set tx [$device transaction -request-id held-1]
        $tx set [$device key ltm/pool $pool] [list members $web1 ratio] 6
        set before [clock milliseconds]
        set options [refused {BIGIP CANCELLED bigip.wait.timeout} {$tx commit -timeout 50}]
        if {$held == 0} {error "the driver held no write"}
        set run [$tx run]
        if {$run eq {}} {error "the limit left no run"}
        same [dict get [lindex [dict get $options -errorcode] 3] run] [$run id] "run of the limit"

        # The run continues. The event loop runs its callbacks after the wait.
        set deadline [expr {$before + 20000}]
        while {[$lab commits] == 0 && [clock milliseconds] < $deadline} {
            after 10 {set ::front_test::tick 1}
            vwait ::front_test::tick
        }
        same [$lab commits] 1 "commits in the event loop"
        set outcome [$run outcome -timeout 10000]
        same [$outcome committed] 1 "outcome after the limit"
        same [$lab ratio $pool $web1] 6 "web1 after the limit"
        same [$lab commits] 1 "commits after the outcome"
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

# A driver that cancels its interpreter on the first write, as `interp cancel` from another
# thread does while the driver runs. Tcl then cancels the driver too.
proc ::front_test::cancel {lab request} {
    variable cancelled
    if {[dict get $request method] ne "GET" && !$cancelled} {
        set cancelled 1
        interp cancel
        vwait ::front_test::never
    }
    $lab answer $request
}

proc ::front_test::an_interp_cancel_ends_a_wait {} {
    variable pool
    variable web1
    variable cancelled 0
    set lab [fixture]
    set adaptor [::bigip::Adaptor open [dict create east-a [list rest [list ::front_test::cancel $lab]]]]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]
        set tx [$device transaction -request-id cancelled-1]
        $tx set $key [list members $web1 ratio] 9
        refused {TCL CANCEL} {$tx commit}
        same $cancelled 1 "the driver cancelled"
        if {[$tx run] eq {}} {error "the cancel left no run"}
        # The cancel ended: the interpreter goes on.
        same [dict get [$device load -keys [list $key]] authority] east-a "a load after the cancel"
    } finally {
        $adaptor destroy
        $lab destroy
    }
}

proc ::front_test::an_archive_is_a_profile {root} {
    set file [open [file join $root fixtures estate checkout.scf] rb]
    try {
        set content [read $file]
    } finally {
        close $file
    }
    set adaptor [::bigip::Adaptor open [dict create east [list archive checkout.scf $content]]]
    try {
        set view [[$adaptor device east] load -kind ltm/pool -timeout 10000]
        set pools [lsearch -all -inline -index 0 [dict keys [dict get $view objects]] ltm/pool]
        if {[llength $pools] == 0} {error "the archive has no pool"}
        same [dict get $view objects [lindex $pools 0] source] archive "source of an archive object"
    } finally {
        $adaptor destroy
    }
}

proc ::front_test::older_names_warn {root} {
    set source [::bigip::SCF new [file join $root fixtures estate checkout.scf]]
    try {
        set older [::bigip::Adaptor new $source]
        catch {$older write_secret "ltm monitor http" /P/probe password [::bigip::SecretToken new probe-v1]}
        $older destroy
        if {![info exists ::bigip::deprecated(write_secret)]} {
            error "write_secret does not warn"
        }
    } finally {
        $source destroy
    }
}

proc ::front_test::adopt {device key owner args} {
    return [$device adopt [list $key] -owner $owner -managed members -actor ops -approval CHG-1 {*}$args]
}

proc ::front_test::an_adoption_is_a_claim_in_the_journal_and_writes_nothing {} {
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

proc ::front_test::a_claim_blocks_another_owner_until_it_is_relinquished {} {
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

proc ::front_test::an_adoption_needs_the_object_as_reviewed {} {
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

set ::front_test::root [file normalize [file join [file dirname [info script]] .. .. .. ..]]
::front_test::a_load_gives_a_typed_view
::front_test::a_transaction_commits_and_reverts
::front_test::edits_converge_pending_and_a_stored_preview
::front_test::each_edit_and_each_wait
::front_test::a_prepared_transaction_switches_on_commit_or_stops
::front_test::an_owner_that_traffic_uses_changes_by_copy_or_in_place
::front_test::an_ordered_profile_reads_and_writes_through_its_first_driver
::front_test::a_deleted_interpreter_frees_its_handles
::front_test::a_driver_in_tcl_carries_a_secret
::front_test::a_limit_ends_a_held_wait_and_not_the_run
::front_test::an_interp_cancel_ends_a_wait
::front_test::an_adoption_is_a_claim_in_the_journal_and_writes_nothing
::front_test::a_claim_blocks_another_owner_until_it_is_relinquished
::front_test::an_adoption_needs_the_object_as_reviewed
::front_test::an_archive_is_a_profile $::front_test::root
::front_test::older_names_warn $::front_test::root
puts "Tcl [info patchlevel]: front door verified"
