# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Sends the requests of bindings/tests/test_tmsh_change.py, in their order.

package require bigip::binding 2.0

proc same {actual expected} {
    if {$actual ne $expected} {error "expected $expected, got $actual"}
}
proc refused {code text script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $code from $script"}
    set found [dict get $options -errorcode]
    if {[lrange $found 0 [llength $code]-1] ne $code || [string first $text $message] < 0} {
        error "expected $code with $text, got $found $message"
    }
    if {[string first hunter2 "$message $options $::errorInfo"] >= 0} {error "the error has the secret"}
}
# A change that failed, with how far it came.
proc failed {delivery text script} {
    uplevel 1 [list refused BIGIP $text $script]
    same [dict get [lindex $::errorCode 3] delivery] $delivery
}
proc check_pool {output} {
    same [dict get $output warnings] {{ltm/pool is deprecated}}
    same [dict get $output options] all-properties
    set entry [lindex [dict get $output entries] 0]
    same [dict get $entry header] "ltm pool web"
    same [dict get $entry name] /Common/web
    same [dict get $entry settings] {load-balancing-mode round-robin members none}
}
proc append_text {addition text} {return $text$addition}
proc secret {lookup} {return sentinel-hunter2}
proc password {authority account} {return fixture}

set providers {credentials password}
set https [::bigip::Connection https 127.0.0.1:$::env(BIGIP_REST_PORT) reader -verify_tls 0]
set driver [::bigip::TmshDriver new [::bigip::Connection shell_over_rest $https]]
set writer [$driver writer -providers $providers]
proc query {query} {return [$::driver read $query -providers $::providers]}

set pool {component {ltm pool} name /Common/web}
check_pool [query $pool]
query {action show component {ltm pool} pattern /Common/w* arguments {word members}}
query {component {ltm pool} folder /Common without_defaults true}
set help [query {action help component {ltm pool}}]
same [dict get $help text] done
same [dict exists $help entries] 0
refused BIGIP 01020036:3 {query {component {sys nothing} name a}}
check_pool [query $pool]

foreach verb {cp create delete generate install load modify mv publish reset-stats restart revoke run save send-mail
    start stop uninstall} {
    same [$writer run [dict create verb $verb component {ltm pool} name a]] done
}
$writer run {verb reboot}
$writer run {verb shutdown}
$writer run {verb save-to-file query {action show component {sys connection}} file connections}
$writer run {verb delete component {ltm pool} pattern /Common/w*}
set members {verb modify component {ltm pool} name /Common/web arguments
    {words {members add} block {word 192.0.2.1:80 block {words {description {two words}}}}}}
[$driver writer -providers $providers -limit 90] run $members
$writer transaction [list $members] validate
$writer transaction [list $members] apply
set stanza "ltm data-group internal /Common/a {\n    type string\n}\n"
$writer merge $stanza apply
$writer merge $stanza validate
same [$writer edit {ltm pool} /Common/web apply {append_text {}}] 0
same [$writer edit {ltm pool} /Common/web apply [list append_text "# edited\n"]] 1

failed answered 01020036:3 {$writer run {verb save component {sys config}}}
failed maybe-delivered "not known" {$writer run {verb run component {util ping}}}
failed not-sent "more than one object" {$writer run {verb delete component {ltm pool} name all}}
failed not-sent "no commands" {$writer transaction {} apply}
failed not-sent "only create, modify and delete" {$writer transaction {{verb reboot}} apply}
refused NONE "unknown tmsh_command field" {$writer run {verb reboot slot 1}}
refused NONE "a tmsh argument is" {$writer run {verb reboot arguments {slot 1}}}

set change [dict create verb modify component {ltm monitor http} name p \
    arguments [list word password secret [::bigip::SecretToken new probe]]]
refused {BIGIP SECRET no_resolver} "needs providers" {$writer run $change}
set secrets [$driver writer -providers [dict replace $providers secrets secret]]
failed not-sent "Use SSH" {$secrets run $change}

# A driver that you write gets the same request. This one is offline after the first change.
proc device {request} {
    switch -- [dict get $request target] {
        /mgmt/tm/sys/version {set body {{"entries":{"version":{"nestedStats":{"entries":{
            "Version":{"description":"21.1.0.4"},"Build":{"description":"0.0.3"}}}}}}}}
        /mgmt/tm/cm/device {set body {{"items":[{"selfDevice":true,"machineId":"lab"}]}}}
        default {
            if {[incr ::changes] > 1} {error "offline"}
            set body {{"kind":"tm:util:bash:runstate","command":"run",
                "commandResult":"done\n__bigip_shell_status=0\n"}}
        }
    }
    return [dict create status 200 headers {Content-Type application/json} body $body]
}
set own [[::bigip::TmshDriver new [::bigip::Connection shell_over_rest \
    [::bigip::Connection exchange [::bigip::Exchange new device]]]] writer]
same [$own run {verb save component {sys config}}] done
failed maybe-delivered "not known" {$own run {verb reboot}}
puts "tmsh: ok"
