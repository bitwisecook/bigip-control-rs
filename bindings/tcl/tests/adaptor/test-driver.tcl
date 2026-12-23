# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of an exchange and a resolver in Tcl, and of the waits that run them. test-adaptor.tcl
# runs them.

# An exchange of the program in Tcl: it gives each request to the fixture.
proc ::adaptor_test::send {lab request} {
    variable calls
    incr calls
    if {![dict exists $request method] || ![dict exists $request target]} {
        error "the request has no method or target"
    }
    $lab answer $request
}

# A resolver in Tcl. The value is a dummy.
proc ::adaptor_test::resolve {lookup} {
    if {[dict get $lookup location] ne "probe-v1"} {
        throw {BIGIP SECRET not_found} "no such secret"
    }
    return dummy-one
}

proc ::adaptor_test::secret_request {lab mode request} {
    variable secret_writes
    variable secret_committed
    variable secret_value
    set body [encoding convertfrom utf-8 [dict get $request body]]
    if {[dict get $request method] eq "PATCH" && [string match */~P~probe [dict get $request target]] &&
        [dict exists [set fields [::json::json2dict $body]] password]} {
        same [dict get $fields password] $secret_value "password on the transaction route"
        incr secret_writes
        switch -- $mode {
            refused {
                set json [::json::write object code 400 message [::json::write string "refused $secret_value"]]
                return [dict create status 400 body [encoding convertto utf-8 $json]]
            }
            lost {error $secret_value}
        }
    }
    if {[dict get $request method] eq "PATCH" && [string match /mgmt/tm/transaction/* [dict get $request target]]} {
        set secret_committed 1
    }
    if {$mode eq "clear" && $secret_committed && [dict get $request method] eq "GET" &&
        [string match */~P~probe* [dict get $request target]]} {
        set json [::json::write object \
            kind [::json::write string tm:ltm:monitor:http:httpstate] \
            name [::json::write string probe] partition [::json::write string P] \
            fullPath [::json::write string /P/probe] generation 2 interval 5 \
            password [::json::write string $secret_value]]
        return [dict create status 200 body [encoding convertto utf-8 $json]]
    }
    $lab answer $request
}

proc ::adaptor_test::example_secret {lookup} {return $::adaptor_test::secret_value}
proc ::adaptor_test::example_missing_secret {lookup} {throw {BIGIP SECRET not_found} "missing"}
proc ::adaptor_test::example_invalid_secret {lookup} {return {$M$sealed}}
proc ::adaptor_test::example_unexpected_secret {lookup} {
    variable unexpected_lookups
    incr unexpected_lookups
    error "the resolver must not be used"
}

proc ::adaptor_test::a_secret_write_example_uses_the_native_transaction {root} {
    package require json
    package require json::write
    source [file join $root bindings tcl examples secret write_secret.tcl]
    variable secret_writes
    variable secret_committed
    variable secret_value {sentinel-é€}
    variable unexpected_lookups 0
    set token [::bigip::SecretToken new checkout-probe]
    try {
        foreach {mode verify resolver expect_write} {
            success 1 example_secret 1
            absent 1 example_missing_secret 0
            invalid 1 example_invalid_secret 0
            unverified 0 example_unexpected_secret 0
            refused 1 example_secret 1
            lost 1 example_secret 1
            clear 1 example_secret 1
        } {
            set lab [fixture]
            $lab add_monitor /P/probe 5
            set secret_writes 0
            set secret_committed 0
            set driver [exchange_driver [list ::adaptor_test::secret_request $lab $mode] -verify_tls $verify]
            set adaptor [::bigip::Adaptor open [dict create east-a $driver] \
                -providers [dict create secrets ::adaptor_test::$resolver]]
            try {
                set device [$adaptor device east-a]
                if {$mode eq "success"} {
                    same [commit_secret_field $device ltm/monitor/http /P/probe password $token] 1 committed
                    same [$lab has_password /P/probe] 1 "password on the device"
                    same [commit_secret_field $device ltm/monitor/http /P/probe password $token] 0 "same token"
                } else {
                    set options [refused {BIGIP} {
                        commit_secret_field $device ltm/monitor/http /P/probe password $token
                    }]
                    if {$mode eq "clear"} {
                        same [lindex [dict get $options -errorcode] 2] bigip.secret.not-encrypted "clear readback"
                    }
                    if {[string first sentinel [list $options $::errorInfo]] >= 0} {
                        error "a transaction error exposed its secret"
                    }
                    same [$lab has_password /P/probe] [expr {$mode eq "clear"}] "password after $mode"
                }
                same $secret_writes $expect_write "password writes in $mode"
                same $unexpected_lookups 0 "secret lookups on an unverified route"
            } finally {
                foreach object [list $adaptor $driver $lab] {$object destroy}
            }
        }
    } finally {
        $token destroy
    }
}

# A device with no iApp service, and a folder for it.
proc ::adaptor_test::iapp_reply {request} {
    set status [expr {[string first /application/service/ [dict get $request target]] < 0 ? 200 : 404}]
    return [dict create status $status headers {Content-Type application/json} body {{"fullPath":"/P"}}]
}

proc ::adaptor_test::the_inputs_of_an_iapp_give_a_warning {} {
    set adaptor [::bigip::Adaptor open [dict create east-a [exchange_driver ::adaptor_test::iapp_reply]]]
    try {
        set device [$adaptor device east-a]
        set service [$device key sys/application/service /P/shop.app/shop]
        set tx [$device transaction]
        $tx set $service review {{"path":"/P/web","generation":5}}
        $tx secret $service parameters [::bigip::SecretToken new inputs {version v1}]
        $tx load
        set preview [$tx preview]
        # No lab record permits an iApp service, so the preview is not ready.
        same [dict get $preview ready] 0 "ready of the iApp preview"
        same [llength [dict get $preview blockers]] 1 "blockers of the iApp preview"
        set warnings [dict get $preview warnings]
        same [llength $warnings] 1 "warnings"
        same [dict get [lindex $warnings 0] target] "sys application service /P/shop.app/shop" "warning target"
        if {[string first "a double quote or a backslash" [dict get [lindex $warnings 0] reason]] < 0} {
            error "the warning does not say what to check"
        }
    } finally {
        $adaptor destroy
    }
}

proc ::adaptor_test::an_exchange_in_tcl_carries_a_secret {} {
    variable calls
    set plain [fixture]
    set lab [$plain verified]
    $lab add_monitor /P/probe 5
    set calls 0
    set adaptor [::bigip::Adaptor open \
        [dict create east-a [exchange_driver [list ::adaptor_test::send $lab] -verify_tls 1]] \
        -providers [dict create secrets ::adaptor_test::resolve]]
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
        # The library calls the exchange and the resolver on its own thread for a wait with a
        # limit. They run on the thread of this interpreter, in the wait.
        set outcome [$tx commit -timeout 10000]
        same [$outcome committed] 1 "secret committed"
        same [$lab has_password /P/probe] 1 "the fixture has the password"
        if {$calls == 0} {error "the exchange in Tcl got no request"}

        set options [refused {BIGIP} {$outcome revert}]
        same [lindex [dict get $options -errorcode] 2] bigip.revert.irreversible "revert code"
        $outcome accept_irreversible
        $outcome forbid_irreversible
        if {[string first dummy $options] >= 0} {error "the error has the secret"}

        # The library refuses a second call while it waits for the exchange.
        proc ::adaptor_test::reenter {device request} {
            $device load -kind ltm/pool
        }
        set nested [::bigip::Adaptor open [dict create east-a \
            [exchange_driver [list ::adaptor_test::reenter $device]]]]
        try {
            set options [refused {BIGIP} {[$nested device east-a] load -kind ltm/pool}]
            same [dict get [lindex [dict get $options -errorcode] 3] delivery] maybe-delivered \
                "delivery of an exchange without an answer"
        } finally {
            $nested destroy
        }
    } finally {
        $adaptor destroy
        $lab destroy
        $plain destroy
    }
}

# An exchange that holds the first write for `hold` ms. The write comes after the admission of the run.
proc ::adaptor_test::hold {lab hold request} {
    variable held
    if {[dict get $request method] ne "GET" && [incr held] == 1} {after $hold}
    $lab answer $request
}

# The limit passes while the exchange holds the write, so it always ends the wait.
proc ::adaptor_test::a_limit_ends_a_held_wait_and_not_the_run {} {
    variable pool
    variable web1
    variable held 0
    set lab [fixture]
    set adaptor [::bigip::Adaptor open [dict create east-a [exchange_driver [list ::adaptor_test::hold $lab 600]]]]
    try {
        set device [$adaptor device east-a]
        set tx [$device transaction -request-id held-1]
        $tx set [$device key ltm/pool $pool] [list members $web1 ratio] 6
        $tx load
        set before [clock milliseconds]
        set options [refused {BIGIP CANCELLED bigip.wait.timeout} {$tx commit -timeout 300}]
        if {$held == 0} {error "the exchange held no write"}
        set run [$tx run]
        if {$run eq {}} {error "the limit left no run"}
        same [dict get [lindex [dict get $options -errorcode] 3] run] [$run id] "run of the limit"

        # The run continues. The event loop runs its callbacks after the wait.
        set deadline [expr {$before + 20000}]
        while {[$lab commits] == 0 && [clock milliseconds] < $deadline} {
            after 10 {set ::adaptor_test::tick 1}
            vwait ::adaptor_test::tick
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

# An exchange that cancels its interpreter on the first write, as `interp cancel` from another
# thread does while the exchange runs. Tcl then cancels the exchange too.
proc ::adaptor_test::cancel {lab request} {
    variable cancelled
    if {[dict get $request method] ne "GET" && !$cancelled} {
        set cancelled 1
        interp cancel
        vwait ::adaptor_test::never
    }
    $lab answer $request
}

proc ::adaptor_test::an_interp_cancel_ends_a_wait {} {
    variable pool
    variable web1
    variable cancelled 0
    set lab [fixture]
    set adaptor [::bigip::Adaptor open [dict create east-a [exchange_driver [list ::adaptor_test::cancel $lab]]]]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]
        set tx [$device transaction -request-id cancelled-1]
        $tx set $key [list members $web1 ratio] 9
        refused {TCL CANCEL} {$tx commit}
        same $cancelled 1 "the exchange cancelled"
        if {[$tx run] eq {}} {error "the cancel left no run"}
        # The cancel ended: the interpreter goes on.
        same [dict get [$device load -keys [list $key]] authority] east-a "a load after the cancel"
    } finally {
        $adaptor destroy
        $lab destroy
    }
}
