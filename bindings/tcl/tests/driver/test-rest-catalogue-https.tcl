# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0
fconfigure stdin -encoding utf-8

set connection [::bigip::Connection https 127.0.0.1:$::env(BIGIP_REST_FIXTURE_PORT) reader -verify_tls 0]
set driver [::bigip::RestDriver new $connection]
set providers {credentials password}
proc password {authority account} {return fixture}
try {
    while {[gets stdin line] >= 0} {
        set fields [split $line \t]
        lassign $fields probe method template
        set route [$driver route $template -providers $providers]
        try {
            set response [$route [string tolower $method] [lrange $fields 3 end] \
                [dict create {$select} fullPath,generation name {a & b} probe $probe]]
            set head [expr {$method eq "HEAD"}]
            set headers {}
            foreach header [$response headers] {
                lassign $header name value
                if {$name eq "x-fixture"} {lappend headers $value}
            }
            if {[$response status] != ($head ? 403 : 200) || $headers ne {first second} ||
                [binary encode hex [$response bytes]] ne ($head ? {} : "2000ff0a")} {
                error "$method $template: unexpected response"
            }
            puts $probe
        } finally {
            $route destroy
        }
    }
} finally {
    $driver destroy
}
