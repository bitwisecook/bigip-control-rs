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

# curl verifies the device certificate before sending a request.
set exchange [::bigip::Exchange new [list curl https://$host:$port $settings] -verify_tls 1]
set exchangeConnection [::bigip::Connection exchange $exchange]
set connection [$exchangeConnection with_account $::env(BIGIP_USERNAME)]
$exchangeConnection destroy
set driver [::bigip::RestDriver new $connection]
set adaptor [::bigip::Adaptor open [dict create $host $driver] \
    -providers [dict create secrets [::bigip::EnvSecretResolver SHOP_]]]
try {
    set device [$adaptor device $host]
    set poolKey [$device key ltm/pool $pool]
    set view [$device load -keys [list $poolKey]]
    set members [dict get $view objects $poolKey parts]
    puts "$pool has [dict size $members] members"
    set tx [$device transaction]
    set token [::bigip::SecretToken new $secret]
    try {
        $tx secret [$device key ltm/monitor/http $monitor] password $token
        $tx accept_irreversible
        set outcome [$tx commit]
        puts "password of ltm/monitor/http $monitor: [expr {[$outcome committed] ? {committed} : {unchanged}}]"
    } finally {
        $token destroy
        $tx destroy
    }
} trap BIGIP {message details} {
    puts stderr "[lindex [dict get $details -errorcode] 2]: $message"
    exit 1
} finally {
    $adaptor destroy
    $driver destroy
    $connection destroy
    $exchange destroy
}
