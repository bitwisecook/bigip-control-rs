# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

proc require {condition message} {
    if {![uplevel 1 [list expr $condition]]} {error $message}
}

proc refuses {code script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $code"}
    if {[lrange [dict get $options -errorcode] 0 2] ne [list BIGIP INTEGRITY $code]} {
        return -options $options $message
    }
}

proc password {authority account} {
    require {$account eq "reader"} "unexpected account"
    return fixture
}

require {$argc == 6 && $::env(PATH) eq {}} "expected six fixture inputs and an empty PATH"
lassign $argv endpoint roots_pem roots_hex leaf_hex authority management_ca
set roots [binary decode hex $roots_hex]
set leaf [binary decode hex $leaf_hex]
set https [::bigip::Connection https $authority reader -ca_file $management_ca]
set connection [::bigip::Connection shell_over_rest $https]
set driver [::bigip::TmshDriver new $connection]
set insecure [::bigip::Connection https $authority reader -verify_tls 0]
set unprotected [::bigip::Connection shell_over_rest $insecure]
set unsafe_driver [::bigip::TmshDriver new $unprotected]
set expected {member baseMac:02:00:00:00:00:01 version 21.1.0.4 build 0.0.3}
set local {kind listener virtual_server /Common/listener virtual_address /Common/addr}
set owner {group /Common/floating local /Common/local members {/Common/local /Common/peer}}
set floating [dict merge $local [dict create owner $owner]]
set now [expr {[clock microseconds] * 1000}]
set options [list -providers {credentials password} -ca_pem $roots_pem -route_domain 7 \
    -vantage fixture-agent -scope_revision listener-v1 -trust_roots_sha256 $roots -leaf_sha256 $leaf \
    -not_before_ns [expr {$now - 1000000000}] -not_after_ns [expr {$now + 30000000000}]]
try {
    set named [$driver observe_tls_listener $expected $local $endpoint localhost {*}$options]
    set default [$driver observe_tls_listener $expected $floating $endpoint localhost -sni omit {*}$options]
    refuses bigip.connection.evidence {$driver observe_tls_listener $expected $local $endpoint localhost {*}$options}
    set wrong [dict replace $options -leaf_sha256 [binary format x32]]
    refuses bigip.tls.probe-evidence {$driver observe_tls_listener $expected $local $endpoint localhost {*}$wrong}
    set wrong [dict replace $options -trust_roots_sha256 [binary format x32]]
    refuses bigip.tls.probe-evidence {$driver observe_tls_listener $expected $local $endpoint localhost {*}$wrong}
    set expired [dict replace $options -not_before_ns [expr {$now - 4000000000}] -not_after_ns [expr {$now - 2000000000}]]
    refuses bigip.tls.probe-evidence {$driver observe_tls_listener $expected $local $endpoint localhost {*}$expired}
    refuses bigip.connection.carrier {$unsafe_driver observe_tls_listener $expected $local $endpoint localhost {*}$options}
} finally {
    foreach object [list $unsafe_driver $unprotected $insecure $driver $connection $https] {$object destroy}
}

require {[dict get $named handshake sni] eq "named" && [dict get $named listener] eq $local} "wrong named path"
require {[dict get $default handshake sni] eq "omit" && [dict get $default listener] eq $floating} "wrong default path"
foreach observed [list $named $default] {
    set sample [dict get $observed sample]
    require {[dict get $observed peer] eq $endpoint} "wrong peer"
    require {[dict get $observed vantage] eq "fixture-agent" && [dict get $observed scope_revision] eq "listener-v1"} "wrong review"
    require {[dict get $observed handshake trust_roots_sha256] eq $roots} "wrong trust roots"
    require {[string length [dict get $observed handshake leaf_der]] > 0} "missing leaf DER"
    require {[dict get $sample result match] eq "unique" && [dict get $sample result count] == 1} "missing unique sample"
    require {[dict get $sample device member] eq [dict get $expected member]} "wrong physical member"
    set started [dict get $observed handshake started_at]
    require {[dict get $sample observed_at_unix_ns] >= [dict get $started seconds] * 1000000000 + [dict get $started nanoseconds]} "bad time bracket"
    foreach {socket key} {local client peer listener} {
        lassign [split [dict get $observed $socket] :] ip port
        require {[dict get $sample query $key] eq "${ip}%7:$port"} "wrong socket tuple"
    }
    set row [dict get $sample result connection]
    require {![dict exists $row translated_source] && [dict get $row origin] eq "198.51.100.20:8443"} "wrong row"
}
puts "TLS listener attribution verified"
