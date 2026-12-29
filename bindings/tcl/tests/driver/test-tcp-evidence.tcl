# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

proc require {condition message} {
    if {![uplevel 1 [list expr $condition]]} {error $message}
}

proc expect {class script {code {}}} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $class failure"}
    set taxonomy [dict get $options -errorcode]
    if {[lrange $taxonomy 0 1] ne [list BIGIP $class] || ($code ne {} && [lindex $taxonomy 2] ne $code)} {
        return -options $options $message
    }
}

proc password {authority account} {
    require {$account eq "reader"} "unexpected account"
    return fixture
}

require {$argc == 2 && $::env(PATH) eq {}} "expected an authority and CA path with an empty PATH"
lassign $argv authority ca
set https [::bigip::Connection https $authority reader -ca_file $ca]
set connection [::bigip::Connection shell_over_rest $https]
set driver [::bigip::TmshDriver new $connection]
set providers {credentials password journal /dev/null/unused-read-journal}
set identity {member baseMac:02:00:00:00:00:01 version 21.1.0.4 build 0.0.3}
set client [::bigip::Endpoint new 192.0.2.1%0:51000]
set listener [::bigip::Endpoint new 192.0.2.2%0:443]
set implicit [::bigip::Endpoint new 192.0.2.2:443]
set owner {group /Common/floating local /Common/local members {/Common/local /Common/peer}}
set local {kind listener virtual_server /Common/listener virtual_address /Common/192.0.2.2}
set floating [dict merge $local [dict create owner $owner]]
set options [list -providers $providers -timeout 5000]

try {
    set exact [$driver tcp_connection $identity $client $listener {*}$options]
    require {[dict get $exact result match] eq "absent" && [dict get $exact result count] == 0} "expected absence"
    set owned [$driver tcp_connection $identity $client $listener -scope [dict create kind owner owner $owner] {*}$options]
    require {[dict get $owned result match] eq "ambiguous" && [dict get $owned result count] == 2} "expected ambiguity"
    set sample [$driver tcp_connection $identity $client $listener -scope $local {*}$options]
    set selected [$driver tcp_connection $identity $client $listener -scope $floating {*}$options]
    require {[dict get $selected result connection translated_source] eq "198.51.100.10%0:62000"} "unexpected translated endpoint"
    expect STALE {$driver tcp_connection $identity $client $listener -scope $local {*}$options} bigip.preview.incomplete-baseline
    set duplicates [dict merge $owner {members {/Common/local /Common/local}}]
    expect INVALID {
        $driver tcp_connection $identity $client $listener -scope [dict create kind owner owner $duplicates] {*}$options
    }
    expect INVALID {$driver tcp_connection $identity $client $implicit {*}$options} bigip.tcl.argument

    foreach field {member version build} {
        require {[dict get $sample device $field] eq [dict get $identity $field]} "unexpected identity"
    }
    require {[dict get $sample query client] eq [$client text] && [dict get $sample query listener] eq [$listener text]} \
        "unexpected query"
    set observed [dict get $sample observed_at_unix_ns]
    require {[string is entier -strict $observed] && $observed > 0} "expected exact timestamp"
    require {[dict get $sample result match] eq "unique" && [dict get $sample result count] == 1} "expected a unique row"
    set row [dict get $sample result connection]
    require {[dict get $row client_side client] eq "192.0.2.1:51000"} "unexpected client-side row"
    require {![dict exists $row translated_source] && [dict get $row origin] eq "198.51.100.20:8443"} \
        "unexpected server-side endpoints"
} finally {
    foreach object [list $client $listener $implicit $driver $connection $https] {$object destroy}
}
puts "TCP evidence verified"
