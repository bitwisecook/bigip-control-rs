# SPDX-License-Identifier: MIT

# Writes a secret to one field of an object, and makes sure that the device encrypted it.

package require bigip::binding 2.0

# A resolver for secrets that another program, such as Vault Agent, writes to files.
proc directory_secret {directory lookup} {
    set path [file join $directory [dict get $lookup location]]
    if {![file isfile $path]} {throw {BIGIP SECRET not_found} "there is no such file"}
    set file [open $path r]
    try {
        fconfigure $file -encoding utf-8
        return [regsub {\n$} [read $file] {}]
    } finally {
        close $file
    }
}

if {$argc != 4} {error "usage: write_secret.tcl component object field secret"}
lassign $argv component path field secret
set host $::env(BIGIP_HOST)
set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
set verify [expr {$host ne "127.0.0.1" || ![info exists ::env(BIGIP_REST_TEST_INSECURE)] ||
    $::env(BIGIP_REST_TEST_INSECURE) ne "1"}]

# The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
set secrets [::bigip::ChainSecretResolver \
    [::bigip::EnvSecretResolver SHOP_] [list directory_secret $::env(SECRETS_DIRECTORY)]]
set driver [::bigip::IControlRest new [dict create host $host port $port verify_tls $verify \
    username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)] -secrets $secrets]
set adaptor [::bigip::Adaptor new $driver]
try {
    set state [$adaptor write_secret $component $path $field [::bigip::SecretToken new $secret]]
    puts "$field of $component $path: $state"
} trap {BIGIP SECRET} {message details} {
    puts stderr "[lindex [dict get $details -errorcode] 2]: $message"
    exit 1
} finally {
    $adaptor destroy
    $driver destroy
}
