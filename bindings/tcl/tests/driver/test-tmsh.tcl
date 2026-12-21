# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Sends the requests of bindings/tests/test_tmsh_change.py, in their order.

package require bigip::binding 2.0

proc same {actual expected} {
    if {$actual ne $expected} {error "expected $expected, got $actual"}
}
proc refused {code text script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $code from $script"}
    if {[dict get $options -errorcode] ne $code || [string first $text $message] < 0} {
        error "expected $code with $text, got [dict get $options -errorcode] $message"
    }
    if {[string first hunter2 "$message $options $::errorInfo"] >= 0} {error "the error has the secret"}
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
proc password {lookup} {return sentinel-hunter2}

set settings [dict create host 127.0.0.1 port $::env(BIGIP_REST_PORT) username reader password fixture \
    verify_tls false]
set driver [::bigip::IControlRest new $settings]
set device [::bigip::Adaptor new $driver]

set pool {component {ltm pool} name /Common/web}
check_pool [$device tmsh $pool]
$device tmsh {action show component {ltm pool} pattern /Common/w* arguments {word members}}
$device tmsh {component {ltm pool} folder /Common without_defaults true}
set help [$device tmsh {action help component {ltm pool}}]
same [dict get $help text] done
same [dict exists $help entries] 0
refused {BIGIP bigip.tmsh.error} 01020036:3 {$device tmsh {component {sys nothing} name a}}
check_pool [$device tmsh $pool]

foreach verb {cp create delete generate install load modify mv publish reset-stats restart revoke run save send-mail
    start stop uninstall} {
    same [$device tmsh_run [dict create verb $verb component {ltm pool} name a]] done
}
$device tmsh_run {verb reboot}
$device tmsh_run {verb shutdown}
$device tmsh_run {verb save-to-file query {action show component {sys connection}} file connections}
$device tmsh_run {verb delete component {ltm pool} pattern /Common/w*}
set members {verb modify component {ltm pool} name /Common/web arguments
    {words {members add} block {word 192.0.2.1:80 block {words {description {two words}}}}}}
$device tmsh_run $members 90
$device tmsh_transaction [list $members] validate
$device tmsh_transaction [list $members] apply
set stanza "ltm data-group internal /Common/a {\n    type string\n}\n"
$device tmsh_merge $stanza apply
$device tmsh_merge $stanza validate
same [$device tmsh_edit {ltm pool} /Common/web apply {append_text {}}] 0
same [$device tmsh_edit {ltm pool} /Common/web apply [list append_text "# edited\n"]] 1

refused {BIGIP TMSH Answered} 01020036:3 {$device tmsh_run {verb save component {sys config}}}
refused {BIGIP TMSH MaybeDelivered} "not known" {$device tmsh_run {verb run component {util ping}}}
refused {BIGIP TMSH NotSent} "more than one object" {$device tmsh_run {verb delete component {ltm pool} name all}}
refused {BIGIP TMSH NotSent} "no commands" {$device tmsh_transaction {} apply}
refused {BIGIP TMSH NotSent} "only create, modify and delete" {$device tmsh_transaction {{verb reboot}} apply}
refused NONE "unknown tmsh_command field" {$device tmsh_run {verb reboot slot 1}}
refused NONE "a tmsh argument is" {$device tmsh_run {verb reboot arguments {slot 1}}}

set change [dict create verb modify component {ltm monitor http} name p \
    arguments [list word password secret [::bigip::SecretToken new probe]]]
refused {BIGIP SECRET no_resolver} "needs a driver" {$device tmsh_run $change}
set writer [::bigip::Adaptor new [::bigip::IControlRest new $settings -secrets password]]
refused {BIGIP TMSH NotSent} "Use SSH" {$writer tmsh_run $change}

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
set own [::bigip::Adaptor new [::bigip::Exchange new device]]
same [$own tmsh_run {verb save component {sys config}}] done
refused {BIGIP TMSH MaybeDelivered} "not known" {$own tmsh_run {verb reboot}}
puts "tmsh: ok"
