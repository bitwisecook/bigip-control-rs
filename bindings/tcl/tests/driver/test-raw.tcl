# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The raw methods of the drivers, over an exchange in Tcl that is also the device.

package require bigip::binding 2.0

namespace eval raw_test {
    variable value sentinel-hunter2
    variable identity [dict create \
        /mgmt/tm/sys/version {{"entries":{"version":{"nestedStats":{"entries":{"Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}} \
        /mgmt/tm/cm/device {{"items":[{"selfDevice":true,"machineId":"lab"}]}}]
    variable projected /mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition&%24filter=partition%20eq%20Common&%24top=2&%24skip=0
    variable before {}
    variable generation 9007199254740993
    variable paths {}
}

proc raw_test::same {found expected} {
    if {$found ne $expected} {error "expected $expected, not $found"}
}

# Runs a script that must fail with an -errorcode that starts with `code`. Returns its fields. The
# error must not have the secret, also in its trace and its stack.
proc raw_test::refused {code script} {
    if {![catch {uplevel 1 $script} message options] ||
        [lrange [dict get $options -errorcode] 0 [llength $code]-1] ne $code} {
        error "expected $code: $message $options"
    }
    if {[string first sentinel [list $message $options $::errorInfo [info errorstack]]] >= 0} {
        error "the error has the secret: $script"
    }
    return [lindex [dict get $options -errorcode] 3]
}

proc raw_test::send {name request} {
    variable identity
    variable before
    variable paths
    if {[namespace current] ne "::raw_test" || $name ne "two words"} {error "unexpected call"}
    if {[lsort [dict keys $request]] ne {body headers method target}} {error "unexpected request"}
    set path [lindex [split [dict get $request target] ?] 0]
    lappend paths $path
    eval $before
    set headers [list Set-Cookie a=1 Set-Cookie b=\u00e9]
    variable projected
    variable generation
    if {[dict get $request target] eq $projected} {
        same [dict get $request method] GET
        return [list status 200 body [format {{"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":2,"items":[
            {"name":"probe","fullPath":"/Common/probe","partition":"Common","generation":%s,"interval":5},
            {"name":"probe-b","partition":"Common","fullPath":"/Common/probe-b","generation":3,"interval":7}
        ]}} $generation]]
    }
    if {[dict get $request target] eq "/mgmt/tm/ltm/pool?%24select=fullPath%2Cgeneration%2Cname%2Cpartition&%24filter=partition%20eq%20Common&%24top=2&%24skip=0"} {
        return {status 200 body {{"kind":"tm:ltm:pool:poolcollectionstate","totalItems":1,"items":[
            {"name":"back","fullPath":"/Common/back","partition":"Common","generation":42}
        ]}}}
    }
    if {$path eq "/mgmt/tm/security/log/profile"} {
        same [dict get $request method] GET
        return {status 200 body {{"kind":"tm:security:log:profile:profilecollectionstate","totalItems":3,"items":[
            {"name":"system","partition":"Common","fullPath":"/Common/system","generation":9007199254740993,"builtIn":"enabled"},
            {"name":"unknown","partition":"Common","fullPath":"/Common/unknown"},
            {"name":"user","partition":"Common","fullPath":"/Common/user","generation":14,"builtIn":"disabled"}
        ]}}}
    }
    if {$path eq "/mgmt/tm/util/bash"} {
        same [dict get $request method] POST
        same [string match {*rrdtool fetch /var/rrd/memory AVERAGE --resolution 30 --start 1700000000 --end 1700000110*} \
            [dict get $request body]] 1
        return {status 200 body {{"kind":"tm:util:bash:runstate","commandResult":"Rtmmused Rtmmmemory\n1700000040: NaN 0\n1700000100: 25.25 90\n\n__bigip_shell_status=0\n"}}}
    }
    if {[dict exists $identity $path]} {
        return [dict create status 200 headers $headers body [dict get $identity $path]]
    }
    return {status 404 body {{"code":404,"message":"The requested object was not found."}}}
}

proc raw_test::send_lookup {request} {
    variable paths
    variable origin_port
    set target [dict get $request target]
    set expected /mgmt/tm/sys/connection?options=cs-client-addr,2001:db8::80%257,cs-client-port,4321,ss-server-port,8443,all-properties
    if {$target ne $expected} {return [send {two words} $request]}
    lappend paths $target
    same [dict get $request method] GET
    set body [format {{"kind":"tm:sys:connection:connectionstats","selfLink":"https://localhost%s&ver=21.1.0.1",
        "entries":{"row":{"nestedStats":{"entries":{
            "csClientAddr":{"description":"2001:db8::80%%7"},"csClientPort":{"value":4321},
            "csServerAddr":{"description":"192.0.2.9"},"csServerPort":{"value":443},
            "ssClientAddr":{"description":"192.0.2.10"},"ssClientPort":{"value":3210},
            "ssServerAddr":{"description":"198.51.100.10"},"ssServerPort":{"value":%d},
            "csBytesIn":{"value":18446744073709551615},"protocol":{"value":6},"slot":{"description":"1"}
        }}}}}} $target $origin_port]
    return [dict create status 200 headers {X-F5-API-Status sampled} body $body]
}

proc raw_test::a_scoped_lookup_preserves_both_legs {} {
    variable origin_port 8443
    variable paths {}
    set exchange [::bigip::Exchange new ::raw_test::send_lookup -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set driver [::bigip::RestDriver new $connection]
    try {
        set query {client {ip 2001:db8::80 route_domain 7 port 4321} origin {port 8443}}
        refused {BIGIP INVALID bigip.tcl.argument} {$driver lookup_connections {} 10}
        refused {BIGIP INVALID bigip.tcl.argument} {$driver lookup_connections $query 0}
        refused {BIGIP INVALID bigip.tcl.argument} {$driver lookup_connections {peer {port 8443}} 10}
        refused {BIGIP INVALID bigip.tcl.argument} {$driver lookup_connections {client {port 0}} 10}
        refused {BIGIP INVALID bigip.tcl.argument} {$driver lookup_connections {client {port 443 route_domain 0}} 10}
        same $paths {}
        set sample [$driver lookup_connections $query 10]
        same [[$sample device] member] machineId:lab
        same [[$sample query] max_rows] 10
        same [$sample warning] sampled
        set time [$sample read_started_at]
        same [expr {abs([$time secs_since_epoch] - [clock seconds]) < 3 && [$time nanos_since_epoch] < 1000000000}] 1
        set selectors [[$sample query] endpoints]
        set client [dict get $selectors client]
        set origin [dict get $selectors origin]
        same [list [$client type] [$client ip] [$client route_domain] [$client port]] {socket 2001:db8::80 7 4321}
        same [list [$origin type] [$origin ip] [$origin route_domain] [$origin port]] {port {} {} 8443}
        same [llength [$sample connections]] 1
        set row [lindex [$sample connections] 0]
        same [list [[$row client] route_domain] [[$row origin] port] [[$row client_leg] bytes_received]             [[$row origin_leg] bytes_received] [$row ip_protocol] [$row slot]] {7 8443 18446744073709551615 {} 6 1}
        same [llength [lsearch -all $paths /mgmt/tm/sys/connection?*]] 1
        set origin_port 8444
        set failure [refused {BIGIP INTEGRITY bigip.rest.reply} {$driver lookup_connections $query 10}]
        same [dict get $failure delivery] answered
        same [llength [lsearch -all $paths /mgmt/tm/sys/connection?*]] 2
    } finally {
        foreach object [list $driver $connection $exchange] {$object destroy}
    }
}

proc raw_test::version {} {return [$::raw_test::route get]}

proc raw_test::an_exchange_carries_a_route {} {
    variable value
    variable before
    variable route
    set exchange [::bigip::Exchange new {::raw_test::send {two words}} -verify_tls 1]
    set driver [::bigip::RestDriver new [::bigip::Connection exchange $exchange]]
    set route [$driver route /mgmt/tm/sys/version]
    set reply [version]
    same [$reply status] 200
    same [$reply headers] [list {set-cookie a=1} [list set-cookie b=\u00e9]]
    same [dict exists [$reply body] entries version] 1
    same [$exchange failure] {}
    same [[[$driver route /mgmt/tm/ltm/pool] get] status] 404
    refused {BIGIP INVALID bigip.protocol.invalid-request} {[$driver route /mgmt/tm/no/such/route] get}
    refused {BIGIP INVALID bigip.tcl.argument} {$driver route /mgmt/tm/ltm/pool -limit 3}
    refused {BIGIP INVALID bigip.tcl.argument} {
        [$driver route /mgmt/tm/ltm/pool -providers [list password $value]] get
    }

    # The text of an error in the command is only in the method `failure`.
    foreach {before failed} [list \
        {throw {SHOP LOST} $::raw_test::value} {{SHOP LOST} sentinel} \
        {return {status 200 body}} {} {return {headers {}}} {} {return {status 2000}} {} \
        {return {status 20x}} {} {return {status 200 headers a}} {} \
        [list return [dict create status 200 body \u20ac]] {} \
        [list return [dict create status 200 headers {{not a name} text}]] {} \
        [list return [dict create status 200 headers [list X-Text two\nlines]]] {} \
        [list return [dict create status 200 headers [list X-Text \u20ac]]] {} \
        [list return [dict create status 200 headers [list X-Text a\u0000b]]] {} \
    ] {
        set fields [refused BIGIP version]
        same [dict get $fields delivery] maybe-delivered
        if {$failed ne {}} {
            lassign [$exchange failure] text details
            same [dict get $details -errorcode] [lindex $failed 0]
            same [string match [lindex $failed 1]* $text] 1
        }
    }
    set before {}
    $driver destroy
    same [info object isa object $route] 0
    $exchange destroy
}

# A raw method takes a limit, and interp cancel ends its wait.
proc raw_test::a_wait_ends {} {
    variable route
    set server [socket -server {apply {{channel args} {lappend ::raw_test::held $channel}}} -myaddr 127.0.0.1 0]
    set port [lindex [fconfigure $server -sockname] 2]
    set driver [::bigip::RestDriver new [::bigip::Connection https 127.0.0.1:$port ops]]
    try {
        refused {BIGIP CANCELLED bigip.wait.timeout} {
            [$driver route /mgmt/tm/sys/version -timeout 200 -providers {credentials ::raw_test::account}] get
        }
    } finally {
        close $server
        $driver destroy
    }
}
proc raw_test::account {authority account} {return $::raw_test::value}

proc raw_test::a_password_stays_out_of_an_error {} {
    set providers {credentials ::raw_test::account}
    set https [::bigip::Connection https 127.0.0.1:9 u]
    set rest [::bigip::RestDriver new $https]
    set tmsh [::bigip::TmshDriver new [::bigip::Connection shell_over_rest $https]]
    foreach script {
        {[$rest route /mgmt/tm/sys/version -providers $providers] get}
        {$rest sample_timing /Common/r -providers $providers}
        {$rest sample_connections 443 -providers $providers}
        {$rest declared_applications -providers $providers}
        {$tmsh read {component {ltm pool}} -providers $providers}
        {[$tmsh writer -providers $providers] run {verb reboot}}
    } {
        same [dict get [refused BIGIP $script] delivery] not-sent
    }
    refused {BIGIP INVALID bigip.tcl.argument} {
        ::bigip::Adaptor open [dict create lab [list $rest]] -providers [list password $::raw_test::value]
    }
    foreach object [list $rest $tmsh $https] {$object destroy}
}

# An estate reads each authority through its own driver.
proc raw_test::an_estate_takes_drivers {} {
    set estate [::bigip::Estate new]
    refused {BIGIP INVALID bigip.tcl.argument} {$estate preview_with_drivers {} {east nothing}}
    refused {BIGIP INVALID bigip.tcl.argument} {$estate preview_with_drivers {} {east {}}}
    $estate destroy
}

# The device can have made the change of a reply that is not readable. A reply has no size limit.
proc raw_test::a_reply_is_read_or_in_doubt {} {
    foreach reply {{} {not JSON} \{} {
        same [dict get [refused BIGIP [list ::bigip::_native_reply $reply]] delivery] maybe-delivered
    }
    set text [string repeat x [expr {17 << 20}]]
    same [string length [::bigip::_native_reply "{\"result\":\"$text\"}"]] [string length $text]
}

proc raw_test::a_driver_projects_running_fields {} {
    set exchange [::bigip::Exchange new {::raw_test::send {two words}} -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set driver [::bigip::RestDriver new $connection]
    try {
        set snapshot [$driver inventory site ltm/monitor/http Common -fields {interval} -page_size 2 -max_rows 2]
        same [list [$snapshot authority] [$snapshot member] [$snapshot version] [$snapshot build]] \
            {site machineId:lab 21.1.0.1 0.0.26}
        same [expr {[$snapshot read_at_ms] > 0}] 1
        same [llength [$snapshot observations]] 2
        set row [lindex [$snapshot observations] 0]
        same [[$row key] name] /Common/probe
        same [$row revision] 9007199254740993
        set field [dict get [$row fields] interval]
        same [$field state] known
        same [[$field value] type] integer
        same [[$field value] value] 5
    } finally {
        $driver destroy
        $connection destroy
        $exchange destroy
    }
}

proc raw_test::a_driver_reads_rrd_history {} {
    variable identity
    variable before
    variable paths
    set original $identity
    set exchange [::bigip::Exchange new {::raw_test::send {two words}} -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set driver [::bigip::RestDriver new $connection]
    try {
        set paths {}
        set sample [$driver rrd_history memory 1700000000 1700000110 30]
        set member [$sample device]
        same [list [$member member] [$member version] [$member build]] {machineId:lab 21.1.0.1 0.0.26}
        same [expr {[$sample read_started_at_ms] > 0}] 1
        set history [$sample history]
        same [$history columns] {Rtmmmemory Rtmmused}
        same [$history observed_step_seconds] 60
        lassign [$history rows] first second
        same [list [$first unix_seconds] [$second unix_seconds]] {1700000040 1700000100}
        lassign [$first values] zero unknown
        same [list [expr {$zero == 0.0}] $unknown] {1 {}}
        lassign [$second values] capacity used
        same [expr {$capacity == 90.0 && $used == 25.25}] 1
        same [llength [lsearch -all -exact $paths /mgmt/tm/util/bash]] 1
        set paths {}
        refused {BIGIP INVALID bigip.protocol.invalid-request} {$driver rrd_history arbitrary 1700000000 1700000110 30}
        same $paths {}
        set before {
            if {$path eq "/mgmt/tm/util/bash"} {
                dict set identity /mgmt/tm/cm/device {{"items":[{"selfDevice":true,"machineId":"other"}]}}
            }
        }
        refused {BIGIP INTEGRITY bigip.device.identity-changed} {$driver rrd_history memory 1700000000 1700000110 30}
        same [llength [lsearch -all -exact $paths /mgmt/tm/util/bash]] 1
    } finally {
        set before {}
        set identity $original
        $driver destroy
        $connection destroy
        $exchange destroy
    }
}

raw_test::a_driver_reads_rrd_history
proc raw_test::a_driver_pins_and_pages_inventory {} {
    variable paths
    set exchange [::bigip::Exchange new {::raw_test::send {two words}} -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set driver [::bigip::RestDriver new $connection]
    set projection [::bigip::inventory_request site ltm/monitor/http Common -fields {interval} -page_size 2 -max_rows 2]
    set pool [::bigip::inventory_request site ltm/pool Common -page_size 2 -max_rows 2]
    set pinned [$driver inventory_snapshot [list $pool $projection]]
    set before [llength $paths]
    try {
        set identity [$pinned identity]
        same [dict get $identity member] machineId:lab
        same [dict get $identity authority] site
        same [dict get [$pinned observation {ltm/monitor/http /Common/probe}] revision] 9007199254740993
        same [dict get [$pinned observation {ltm/pool /Common/back}] revision] 42
        set scan [$pinned scan ltm/monitor/http -fields {}]
        set other [$pinned scan ltm/monitor/http]
        refused {BIGIP INVALID bigip.tcl.argument} {
            $pinned search [list [list equals interval [list integer 18446744073709551621]]]
        }
        set search [$pinned search [list [::bigip::inventory_name prbe -max_edits 1] \
            [::bigip::inventory_field interval equals [::bigip::inventory_value integer 5]]] \
            -kind ltm/monitor/http -partition Common -fields {}]
        same [$search shares_revision $scan] 1
        same [$search coverage] 0
        $pinned destroy
        set matches [$search page 2]
        same [llength [dict get $matches rows]] 1
        set hit [lindex [dict get $matches rows] 0]
        same [lindex [dict get $hit key] 1] /Common/probe
        same [dict get $hit fields] {}
        same [dict get $matches next] {}
        same [$scan shares_revision $other] 1
        same [$scan coverage] 0
        set first [$scan page 1]
        set row [lindex [dict get $first rows] 0]
        same [lindex [dict get $row key] 1] /Common/probe
        same [dict get $row revision] 9007199254740993
        same [dict get $row fields] {}
        set cursor [dict get $first next]
        refused {BIGIP STALE bigip.inventory.continuation} {$other page 1 -after $cursor}
        set second [$scan page 1 -after $cursor]
        same [lindex [dict get [lindex [dict get $second rows] 0] key] 1] /Common/probe-b
        same [dict get $second next] {}
        same [dict get [lindex [dict get [$other page 2] rows] 0] fields interval value] 5
        same [llength $paths] $before
        refused {BIGIP INTEGRITY bigip.inventory.duplicate} {$driver inventory_snapshot [list $projection $projection]}
    } finally {
        foreach variable {cursor other scan search pinned driver connection exchange} {
            if {[info exists $variable] && [llength [info commands [set $variable]]]} {
                [set $variable] destroy
            }
        }
    }
}

proc raw_test::a_driver_refreshes_inventory_scopes {} {
    variable paths
    variable before
    variable generation
    set exchange [::bigip::Exchange new {::raw_test::send {two words}} -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set driver [::bigip::RestDriver new $connection]
    set projection [::bigip::inventory_request site ltm/monitor/http Common -fields {interval} -page_size 2 -max_rows 2]
    set pool [::bigip::inventory_request site ltm/pool Common -page_size 2 -max_rows 2]
    set set_handle [$driver inventory_set [list $pool $projection]]
    set monitor_scope {ltm/monitor/http Common}
    try {
        $driver destroy
        $connection destroy
        set initial [$set_handle snapshot]
        set old_scan [$initial scan ltm/monitor/http]
        set retained [$set_handle projection $monitor_scope]
        same [dict get $retained member] machineId:lab
        same [dict get $retained read_at_ms] [dict get [$initial identity] read_at_ms]
        same [dict get [lindex [dict get $retained observations] 0] revision] 9007199254740993
        set prior_calls [llength $paths]
        $set_handle refresh {}
        same [llength $paths] $prior_calls
        incr generation
        set before {if {$path eq "/mgmt/tm/ltm/pool"} {error "pool collection unavailable"}}
        if {![catch {$set_handle refresh [list $monitor_scope {ltm/pool Common}]}]} {
            error "A failed batch published a revision"
        }
        set before {}
        set failed [$set_handle snapshot]
        set failed_scan [$failed scan ltm/monitor/http]
        same [$old_scan shares_revision $failed_scan] 1
        set calls [llength [lsearch -all -exact $paths /mgmt/tm/ltm/monitor/http]]
        $set_handle refresh [list $monitor_scope $monitor_scope]
        same [llength [lsearch -all -exact $paths /mgmt/tm/ltm/monitor/http]] [expr {$calls + 1}]
        set refreshed [$set_handle snapshot]
        set new_scan [$refreshed scan ltm/monitor/http]
        same [$old_scan shares_revision $new_scan] 0
        $set_handle destroy
        same [dict get [lindex [dict get [$old_scan page 2] rows] 0] revision] 9007199254740993
        same [dict get [lindex [dict get [$new_scan page 2] rows] 0] revision] 9007199254740994
    } finally {
        set before {}
        set generation 9007199254740993
        foreach variable {new_scan refreshed failed_scan failed old_scan initial set_handle driver connection exchange} {
            if {[info exists $variable] && [llength [info commands [set $variable]]]} {
                [set $variable] destroy
            }
        }
    }
}

proc raw_test::a_classification_survives_projection_and_view_release {} {
    variable paths
    set kind security/log/profile
    set exchange [::bigip::Exchange new {::raw_test::send {two words}} -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set driver [::bigip::RestDriver new $connection]
    set adaptor [::bigip::Adaptor open [dict create site $driver]]
    try {
        set view [[$adaptor device site] load -kinds [list $kind] -whole 1]
        set full [dict get [$view to_dict] objects]
        set object [$view object [list $kind /Common/system]]
        same [$object classification] [dict get $full [list $kind /Common/system] classification]
        $view destroy
        set request [::bigip::inventory_request site $kind Common -fields {built-in} -page_size 4 -max_rows 4]
        set snapshot [$driver inventory_snapshot [list $request]]
        set before [llength $paths]
        set scan [$snapshot scan $kind -fields {}]
        $snapshot destroy
        set page [$scan page 4]
        $scan destroy
        same [llength $paths] $before
        set expected [dict create \
            /Common/system {field built-in source rest revision 9007199254740993 kind system} \
            /Common/unknown {kind unknown} \
            /Common/user {field built-in source rest revision 14 kind user}]
        same [llength [dict get $page rows]] [dict size $expected]
        set found {}
        foreach row [dict get $page rows] {
            set key [dict get $row key]
            set name [lindex $key 1]
            same [dict get $row fields] {}
            same [dict get $row classification] [dict get $expected $name]
            same [dict get $full $key classification] [dict get $expected $name]
            lappend found $name
        }
        same [lsort $found] [lsort [dict keys $expected]]
    } finally {
        foreach variable {scan snapshot view adaptor driver connection exchange} {
            if {[info exists $variable] && [llength [info commands [set $variable]]]} {
                [set $variable] destroy
            }
        }
    }
}

raw_test::a_driver_projects_running_fields
raw_test::a_driver_pins_and_pages_inventory
raw_test::a_driver_refreshes_inventory_scopes
raw_test::a_classification_survives_projection_and_view_release
raw_test::an_exchange_carries_a_route
raw_test::a_scoped_lookup_preserves_both_legs
raw_test::a_reply_is_read_or_in_doubt
raw_test::a_wait_ends
raw_test::a_password_stays_out_of_an_error
raw_test::an_estate_takes_drivers
puts "Tcl [info patchlevel]: raw driver methods verified"
