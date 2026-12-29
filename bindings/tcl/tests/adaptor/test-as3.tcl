# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of AS3 tenants and of applications of FAST. test-adaptor.tcl runs them.

proc ::adaptor_test::read_text {path} {
    set file [open $path r]
    try {
        fconfigure $file -encoding utf-8
        return [read $file]
    } finally {
        close $file
    }
}

# Answers from the lines of replies.tsv: the method, the path, the status and the body.
proc ::adaptor_test::as3_reply {replies request} {
    set path [lindex [split [dict get $request target] ?] 0]
    lassign [dict get $replies [list [dict get $request method] $path]] status body
    return [dict create status $status headers {Content-Type application/json} body $body]
}

# A driver that answers from a file of replies.
proc ::adaptor_test::replies_driver {path} {
    set replies [dict create]
    foreach line [split [string trim [read_text $path]] \n] {
        lassign [split $line \t] method path status body
        dict set replies [list $method $path] [list $status $body]
    }
    return [exchange_driver [list ::adaptor_test::as3_reply $replies]]
}

proc ::adaptor_test::an_as3_comparison_shows_the_objects {root} {
    set folder [file join $root fixtures as3-deployment]
    set adaptor [::bigip::Adaptor open \
        [dict create east-a [replies_driver [file join $folder replies.tsv]]]]
    try {
        set device [$adaptor device east-a]
        set declaration [read_text [file join $folder declaration.json]]
        set application [$device fast_render [read_text [file join $folder render.json]]]
        same [list [$application template] [$application tenant] [$application name]] {own/pool Shop A1} application
        same [string match {*"web"*} [$application declaration]] 1 "declaration of the application"
        foreach {operation change} [list \
            deploy@3.56.0-10 [$device as3_workload $declaration Shop payments] \
            deploy-application@3.56.0-10 [$device fast_workload $application payments]] {
            same [$change tenant_reviews] {} "reviews before the comparison"
            $change compare
            same [$change tenant_reviews] [list [dict create tenant Shop version 3.56.0-10 changes [list \
                [dict create effect create key {ltm/pool /Shop/A1/web} properties {} only_secrets 0]] drift {}]] reviews
            set options [refused {BIGIP UNSUPPORTED bigip.qualify.capability} {$change qualify}]
            same [string match "*$operation*" [dict get $options -errorinfo]] 1 "operation of the refusal"
        }

        set options [refused {BIGIP INVALID bigip.c.argument} {$device as3_workload "{\"a\": hidden}" Shop payments}]
        same [string match "*hidden*" [lindex [split [dict get $options -errorinfo] \n] 0]] 0 "document in the error"
        refused {BIGIP INVALID bigip.preview.path} {$device as3_retirement Common payments}
        refused {BIGIP INVALID bigip.preview.path} {$device fast_retirement Shop a/b payments}
        refused {BIGIP INVALID bigip.fast.invalid} {$device fast_render {{"name": "own"}}}
        refused {BIGIP INVALID bigip.tcl.argument} {$device fast_workload $device payments}
        same [[$device as3_retirement Shop payments -request-id retire] request_id] retire "request ID"
    } finally {
        $adaptor destroy
    }
}
