# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0

proc require {condition message} {
    if {![uplevel 1 [list expr $condition]]} {error $message}
}

proc expect {class code script} {
    if {![catch {uplevel 1 $script} message options]} {error "expected $code"}
    if {[lrange [dict get $options -errorcode] 0 2] ne [list BIGIP $class $code]} {
        return -options $options $message
    }
}

require {$argc == 2 && $::env(PATH) eq {}} "expected endpoint and PEM root with an empty PATH"
lassign $argv endpoint roots
set options [list -resource /health?view=short -http_host service.test -ca_pem $roots -timeout 3000]
set before [clock seconds]
set observe [list ::bigip::http_probe observe $endpoint localhost fixture scope-v1]
set evidence [{*}$observe {*}$options]
require {[dict get $evidence vantage] eq "fixture" && [dict get $evidence scope_revision] eq "scope-v1"} "unexpected scope"
require {[dict get $evidence endpoint] eq $endpoint && [dict get $evidence peer] eq $endpoint &&
         [dict get $evidence local] ne {}} "unexpected endpoint"
require {[dict get $evidence authority] eq "localhost" && [dict get $evidence http_host] eq "service.test" &&
         [dict get $evidence resource] eq "/health?view=short"} "incorrect request projection"
require {[dict get $evidence started_at seconds] >= $before &&
         [dict get $evidence started_at nanoseconds] < 1000000000} "unexpected observation time"
require {[dict get $evidence headers_elapsed seconds] > 0 ||
         [dict get $evidence headers_elapsed nanoseconds] > 0} "missing duration"
require {[dict get $evidence requested_protocol] eq "http11" &&
         [dict get $evidence observed_protocol] eq "http11" &&
         [dict get $evidence method] eq "head" && [dict get $evidence status] == 302} "unexpected response"

set headers [dict get $evidence headers]
require {[list server-timing {backend;dur=2}] in $headers} "server-timing header did not survive"
foreach header $headers {
    require {[lindex $header 0] ni {location set-cookie}} "unsafe header"
}
set leaf [dict get $evidence leaf_sha256]
set rootset [dict get $evidence roots_sha256]
require {[dict get $evidence trust] eq "tls" && [dict get $evidence verified_name] eq "localhost" &&
         [string length $leaf] == 32 && [string length $rootset] == 32} "bad certificate fingerprint"
set changed $evidence
dict set changed leaf_sha256 replaced
require {[dict get $evidence leaf_sha256] eq $leaf} "another result changed the retained evidence"

binary scan $leaf cu first
set wrong [binary format ca* [expr {$first ^ 1}] [string range $leaf 1 end]]
expect INTEGRITY bigip.http.probe-leaf {{*}$observe {*}$options -leaf_sha256 $wrong}
expect INTEGRITY bigip.http.probe-tls {
    ::bigip::http_probe observe $endpoint other.test fixture scope-v1 {*}$options
}
expect INVALID bigip.http.probe-argument {
    ::bigip::http_probe observe $endpoint localhost fixture scope-v1 -resource //other.test -ca_pem $roots
}
expect INVALID bigip.tcl.argument {{*}$observe -leaf_sha256 short}
expect INVALID bigip.tcl.argument {{*}$observe -protocol http}
expect INVALID bigip.tcl.argument {{*}$observe -timeout 0}

fconfigure stdout -translation binary
puts -nonewline stdout $leaf
puts -nonewline stdout $rootset
