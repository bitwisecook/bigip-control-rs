# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

proc require {condition message} {
    if {![uplevel 1 [list expr $condition]]} {error $message}
}

proc expect {prefix script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $prefix"}
    set code [dict get $options -errorcode]
    if {[lrange $code 0 [expr {[llength $prefix] - 1}]] ne $prefix} {
        return -options $options $message
    }
    return $message
}

proc password {authority account} {
    require {$account eq "reader"} "unexpected account"
    return fixture
}

proc nested {outer expected_leaf child evidence} {
    lappend ::retired $child
    expect {BIGIP INVALID} {$outer remaining}
    require {[dict get $evidence observation leaf_der] eq $expected_leaf} "unexpected nested leaf"
    return [dict get $evidence local port]
}

proc inspect {driver identity providers endpoint roots socket evidence} {
    lappend ::retired $socket
    set local [dict get $evidence local]
    set peer [dict get $evidence peer]
    set leaf [dict get $evidence observation leaf_der]
    require {[string length $leaf] > 0 && [dict get $local port] > 0} "missing TLS evidence"
    require {"[dict get $peer ip]:[dict get $peer port]" eq $endpoint} "unexpected peer"
    set inner [::bigip::tls inspect_handshake $endpoint localhost [list nested $socket $leaf] \
        -sni omit -ca_pem $roots -timeout 4000]
    require {[dict get $inner value] == [dict get $inner local port]
        && [dict get $inner value] != [dict get $local port]} "expected a separate nested socket"
    require {[info commands [lindex $::retired end]] eq {}} "nested socket command has not retired"

    expect {BIGIP INVALID} {$socket read 0}
    expect {BIGIP INVALID} {$socket read -1}
    expect {BIGIP INVALID} {$socket read 65537}
    expect {BIGIP INVALID} {$socket write {}}
    expect {BIGIP INVALID} {$socket write [string repeat x 65537]}
    expect {BIGIP INVALID} {$socket write "\u0100"}

    set request "HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n"
    while {$request ne {}} {
        set count [$socket write $request]
        require {$count > 0} "the socket did not accept the request"
        set request [string range $request $count end]
    }
    $socket flush
    set reply {}
    while {[string first "\r\n\r\n" $reply] == -1} {
        set chunk [$socket read [expr {4096 - [string length $reply]}]]
        require {$chunk ne {}} "the socket closed before completing the response"
        append reply $chunk
    }
    require {[string match "HTTP/1.1 204 *" $reply]} "unexpected response"

    set client [::bigip::Endpoint new "[dict get $local ip]%0:[dict get $local port]"]
    set listener [::bigip::Endpoint new "[dict get $peer ip]%0:[dict get $peer port]"]
    try {
        set sample [$driver tcp_connection $identity $client $listener \
            -providers $providers -timeout [$socket remaining]]
        dict for {field expected} $identity {
            require {[dict get $sample device $field] eq $expected} "unexpected $field"
        }
        require {[dict get $sample query client] eq [$client text]
            && [dict get $sample query listener] eq [$listener text]} "unexpected tuple"
        require {[dict get $sample result match] eq "unique"} "expected one exact connection"
    } finally {
        $listener destroy
        $client destroy
    }
    return $sample
}

proc refuse_inspection {socket evidence} {
    rename $socket ::renamedInspection
    lappend ::retired ::renamedInspection
    return -code error -errorcode {DEMO INDEPENDENT REFUSAL} "application refused the connection"
}

proc late {socket evidence} {
    lappend ::retired $socket
    after 650
    return late
}

proc unexpected {args} {error "inspector must not run"}

require {$argc == 5 && $::env(PATH) eq {}} "expected fixture inputs and an empty PATH"
lassign $argv endpoint roots unrelated authority ca
set https [::bigip::Connection https $authority reader -ca_file $ca]
set connection [::bigip::Connection shell_over_rest $https]
set driver [::bigip::TmshDriver new $connection]
set providers {credentials password journal /dev/null/unused-read-journal}
set identity {member baseMac:02:00:00:00:00:01 version 21.1.0.4 build 0.0.3}
set retired {}
try {
    expect {BIGIP INVALID} {::bigip::tls inspect_handshake $endpoint localhost {} -ca_pem $roots}
    set result [::bigip::tls inspect_handshake $endpoint localhost \
        [list inspect $driver $identity $providers $endpoint $roots] -ca_pem $roots -timeout 4000]
    require {[dict get $result value result match] eq "unique"
        && [dict get $result observation verification_name] eq "localhost"} "missing returned evidence"

    expect {BIGIP INTEGRITY bigip.transport.certificate} {
        ::bigip::tls inspect_handshake $endpoint wrong.example unexpected -ca_pem $roots
    }
    expect {BIGIP INTEGRITY bigip.transport.certificate} {
        ::bigip::tls inspect_handshake $endpoint localhost unexpected -ca_pem $unrelated -sni omit
    }
    set message [expect {DEMO INDEPENDENT REFUSAL} {
        ::bigip::tls inspect_handshake $endpoint localhost refuse_inspection -ca_pem $roots -sni omit
    }]
    require {$message eq "application refused the connection"} "the original message was lost"
    expect {BIGIP DEADLINE bigip.tls.inspection-deadline} {
        ::bigip::tls inspect_handshake $endpoint localhost late -ca_pem $roots -timeout 500
    }
    require {[llength $retired] == 4} "unexpected callback count"
    foreach socket $retired {
        require {[info commands $socket] eq {}} "socket command survived inspection"
        expect {TCL LOOKUP COMMAND} {$socket remaining}
    }
} finally {
    foreach object [list $driver $connection $https] {$object destroy}
}
puts "TLS inspection verified"
