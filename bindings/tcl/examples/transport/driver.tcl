# SPDX-License-Identifier: MIT

# Reads a pool and writes a secret with an exchange that uses the program curl.

package require bigip::binding 2.0

# The text of an option in the configuration file of curl.
proc quoted {text} {
    return "\"[string map {\\ \\\\ \" \\\" \n \\n \r \\r \t \\t} $text]\""
}

# Sends a request with curl. Other users of the computer can see the arguments of a program,
# so curl reads its settings and the request from its input.
proc curl {origin settings request} {
    set lines [list {*}$settings "url = [quoted $origin[dict get $request target]]" \
        "request = [quoted [dict get $request method]]"]
    foreach {name value} [concat [dict get $request headers] {Expect {}}] {
        lappend lines "header = [quoted "$name: $value"]"
    }
    if {[dict get $request body] ne {}} {
        lappend lines "data-raw = [quoted [dict get $request body]]"
    }

    set pipe [open {|curl --disable --silent --show-error --include --max-time 30 --config -} r+b]
    try {
        puts -nonewline $pipe [join $lines \n]
        close $pipe write
        set answer [read $pipe]
    } finally {
        close $pipe
    }
    set end [string first \r\n\r\n $answer]
    set fields [lassign [split [string map {\r\n \n} [string range $answer 0 $end-1]] \n] first]
    set headers {}
    foreach field $fields {
        regexp {^([^:]+):\s*(.*)$} $field -> name value
        lappend headers $name $value
    }
    return [dict create status [lindex $first 1] headers $headers \
        body [string range $answer $end+4 end]]
}

if {$argc != 3} {error "usage: driver.tcl pool monitor secret"}
lassign $argv pool monitor secret
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set login [encoding convertto utf-8 $::env(BIGIP_USERNAME):$::env(BIGIP_PASSWORD)]
set settings [list {user-agent = shop-release/1} "user = [quoted $login]"]
if {$host eq "127.0.0.1" && [info exists ::env(BIGIP_REST_TEST_INSECURE)] &&
    $::env(BIGIP_REST_TEST_INSECURE) eq "1"} {
    lappend settings insecure
}

# curl verifies the certificate, except for a test fixture on this host.
set exchange [::bigip::Exchange new [list curl https://$host:$port $settings] \
    -secrets [::bigip::EnvSecretResolver SHOP_] -verify_tls 1]
set adaptor [::bigip::Adaptor new $exchange]
try {
    puts "$pool has [llength [[$adaptor pool $pool] members]] members"
    set state [$adaptor write_secret "ltm monitor http" $monitor password \
        [::bigip::SecretToken new $secret]]
    puts "password of ltm monitor http $monitor: $state"
} trap {BIGIP SECRET} {message details} {
    puts stderr "[lindex [dict get $details -errorcode] 2]: $message"
    exit 1
} finally {
    $adaptor destroy
    $exchange destroy
}
