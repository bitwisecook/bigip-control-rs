# SPDX-License-Identifier: MIT

# Connect to a device with an HTTP client of your own.
#
# The program sends each request with curl. It counts the members of a pool, and writes the password
# of a monitor. It changes the running configuration. Set BIGIP_HOST, BIGIP_USERNAME and
# BIGIP_PASSWORD.
#
#   tclsh driver.tcl /Common/web /Common/checkout checkout-probe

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

    # Start curl, and send its settings to its input.
    set pipe [open {|curl --disable --silent --show-error --include --max-time 30 --config -} r+b]
    try {
        puts -nonewline $pipe [join $lines \n]
        close $pipe write
        set answer [read $pipe]
    } finally {
        close $pipe
    }
    # Divide the response into the status, the headers and the body.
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

# Tell the library that curl checks the certificate of the device before it sends a request.
set exchange [::bigip::Exchange new [list curl https://$host:$port $settings] -verify_tls 1]
set exchangeConnection [::bigip::Connection exchange $exchange]
set connection [$exchangeConnection with_account $::env(BIGIP_USERNAME)]
$exchangeConnection destroy
# Open a driver over the exchange. The steps after this one are the same for each connection.
set driver [::bigip::RestDriver new $connection]
set adaptor [::bigip::Adaptor open [dict create $host $driver] \
    -providers [dict create secrets [::bigip::EnvSecretResolver SHOP_]]]
try {
    set device [$adaptor device $host]
    # Load the pool, and show the number of its members.
    set view [$device load -keys [list [$device ref ltm::Pool $pool]]]
    puts "$pool has [dict size [[$view get ltm::Pool $pool] members]] members"
    # Write the password in a transaction. The token has the name of the secret, and not the secret.
    set tx [$device transaction]
    set token [::bigip::SecretToken new $secret]
    try {
        $tx secret [$device ref ltm/monitor/http $monitor] password $token
        # BIG-IP does not give the old password, so the library cannot put it back after an error.
        $tx accept_irreversible
        # Commit the transaction. The library finds the secret and sends it in this step.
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
