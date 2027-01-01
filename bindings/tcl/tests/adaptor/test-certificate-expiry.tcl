# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)]} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::certificate_expiry_test {
    variable kind sys/file/ssl-cert
    variable reads 0
}

proc ::certificate_expiry_test::same {actual expected message} {
    if {$actual ne $expected} {error "$message: expected $expected, found $actual"}
}

proc ::certificate_expiry_test::respond {status body request} {
    variable reads
    same [dict get $request method] GET "HTTP method"
    same [lindex [split [dict get $request target] ?] 0] /mgmt/tm/sys/file/ssl-cert "request target"
    incr reads
    return [dict create status $status headers {Content-Type application/json} body $body]
}

proc ::certificate_expiry_test::inventory {status body} {
    variable kind
    variable reads
    set exchange [::bigip::Exchange new [list ::certificate_expiry_test::respond $status $body]]
    set connection [::bigip::Connection exchange $exchange]
    set driver [::bigip::RestDriver new $connection]
    set adaptor [::bigip::Adaptor open [dict create edge $driver]]
    try {
        set view [[$adaptor device edge] load -kinds [list $kind] -whole 1 -partial 1]
        set before $reads
        set report [$view certificate_expiry_inventory]
        same $reads $before "projection performs no I/O"
        if {$before == 0} {error "expected a fixture read"}
        $view destroy
        return $report
    } finally {
        $adaptor destroy
        $driver destroy
        $connection destroy
        $exchange destroy
    }
}

proc ::certificate_expiry_test::verify {} {
    variable kind
    set report [inventory 200 {{"items":[
        {"name":"a.crt","partition":"Common","fullPath":"/Common/a.crt","expirationDate":-1},
        {"name":"b.crt","partition":"Common","fullPath":"/Common/b.crt","expirationDate":2147483648},
        {"name":"c.crt","partition":"Common","fullPath":"/Common/c.crt","expirationDate":"soon"},
        {"name":"d.crt","partition":"Common","fullPath":"/Common/d.crt"}
    ]}}]
    same [dict get $report authority] edge authority
    same [dict get $report complete] 1 "complete read"
    same [dict get $report refusal] {} refusal
    if {[dict get $report read_at seconds] <= 0} {error "missing read time"}
    same [llength [dict get $report files]] 4 "file count"
    lassign [dict get $report files] first second invalid missing
    same [dict get $first ref] [list $kind /Common/a.crt] "owned file ref"
    same [dict get $first state] expires "expiry state"
    same [dict get $first expires] {seconds -1 nanoseconds 0} "negative expiry"
    same [dict get $second expires seconds] 2147483648 "post-2038 expiry"
    same [dict get $invalid state] invalid "invalid expiry"
    same [dict get $missing state] missing "missing expiry"
    same [dict exists $missing expires] 0 "missing time is not synthesized"

    set empty [inventory 200 {{"items":[]}}]
    same [dict get $empty complete] 1 "complete empty read"
    same [dict get $empty files] {} "empty files"
    set refused [inventory 403 {{"code":403,"message":"Certificate list refused"}}]
    same [dict get $refused complete] 0 "refused read"
    same [dict get $refused files] {} "refused files"
    same [dict get $refused refusal class] denied "refused class"

    set connection [::bigip::Connection bytes saved.scf "sys file ssl-cert /Common/saved.crt {\n    revision 1\n}\n"]
    set driver [::bigip::ArchiveDriver new $connection]
    set adaptor [::bigip::Adaptor open [dict create saved $driver]]
    try {
        set view [[$adaptor device saved] load -kinds [list $kind]]
        set item [lindex [dict get [$view certificate_expiry_inventory] files] 0]
        same [dict get $item ref] [list $kind /Common/saved.crt] "saved file"
        same [dict get $item state] unread "unread archive expiry"
        if {[dict get $item unread_reason] eq {}} {error "missing unread reason"}
    } finally {
        $adaptor destroy
        $driver destroy
        $connection destroy
    }
    puts "Tcl [info patchlevel]: certificate expiry verified"
}

::certificate_expiry_test::verify
