# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of Declarative Onboarding. test-adaptor.tcl runs them.

proc ::adaptor_test::the_reads_of_onboarding {root} {
    set folder [file join $root fixtures onboarding]
    set document [read_text [file join $folder document.json]]
    set adaptor [::bigip::Adaptor open [dict create east-a [replies_driver [file join $folder replies.tsv]]]]
    try {
        set device [$adaptor device east-a]
        same [lsort -stride 2 [$device onboarding_extension]] \
            {schema_current 1.49.0 schema_minimum 1.0.0 version 1.49.0} extension

        set preview [$device onboarding_preview $document -timeout 10000]
        same [lindex [dict get $preview requested] 0] {class VLAN name internal properties {mtu tag}} requested
        same [dict get $preview previous state] empty previous
        same [dict get $preview possible_restores] {} restores
        same [dict get $preview observed entries] {{class VLAN name spare properties tag}} observed
        same [dict get $preview side_effects_known] 1 "known side effects"
        set effect [lindex [dict get $preview side_effects] 0]
        same [list [dict get $effect kind] [dict get $effect class] [dict get $effect name]] {remove VLAN spare} effect

        set changes [$device onboarding_changes $document]
        set mtu {}
        foreach change [dict get $changes fields] {
            if {[dict get $change field] eq "mtu"} {set mtu $change}
        }
        same [dict get $mtu key] {net/vlan /Common/internal} "key of the change"
        same [list [dict get $mtu effect] [dict get $mtu now value] [dict get $mtu after value]] {change 1500 9000} mtu
        same [dict get $mtu paths] /Common/internal/mtu paths
        same [expr {{class License path /Common/license/regKey} in [dict get $changes unmapped]}] 1 unmapped
        same [string match *fixture-document-value* "$preview $changes"] 0 "secret in a report"

        set id d7b29a78-374f-4d15-ae25-90e23bfc312c
        set task [$device onboarding_task $id]
        same [lsort -stride 2 $task] [list id $id result_code 200 rolled_back 0 state succeeded] task

        set token [::bigip::SecretToken new document {version v1}]
        same [[$device onboarding $document $token -request-id reviewed] request_id] reviewed "request ID"
        $token destroy
        refused {BIGIP INVALID bigip.tcl.argument} {$device onboarding $document document}
        refused {BIGIP INVALID bigip.key.invalid} {$device onboarding_task ../info}
        set options [refused {BIGIP INVALID bigip.c.argument} {$device onboarding_preview "{\"a\": hidden}"}]
        same [string match "*hidden*" [lindex [split [dict get $options -errorinfo] \n] 0]] 0 "document in the error"
    } finally {
        $adaptor destroy
    }
}
