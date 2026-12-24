# SPDX-License-Identifier: MIT

# Write a secret into a field of an object on a device.
#
# The program changes the running configuration with iControl REST. It never shows the secret. Set
# BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and SECRETS_DIRECTORY.
#
#   tclsh write_secret.tcl ltm/monitor/http /Common/checkout password checkout-probe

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

# Write the secret in a transaction. The transaction gets the name of the secret. The library finds
# the secret when it sends the request.
proc commit_secret_field {device kind path field token} {
    set tx [$device transaction]
    try {
        $tx secret [$device ref $kind $path] $field $token
        # BIG-IP does not give the old secret, so the library cannot put it back after an error.
        # The program must accept this before it can commit.
        $tx accept_irreversible
        set outcome [$tx commit]
        return [$outcome committed]
    } finally {
        $tx destroy
    }
}

# Give the password of the management account when the library asks for it.
proc management_password {authority account} {
    return $::env(BIGIP_PASSWORD)
}

proc write_secret_main {kind path field name} {
    set host $::env(BIGIP_HOST)
    set port [expr {[info exists ::env(BIGIP_REST_PORT)] ? $::env(BIGIP_REST_PORT) : 443}]
    # The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
    set secrets [::bigip::ChainSecretResolver \
        [::bigip::EnvSecretResolver SHOP_] [list directory_secret $::env(SECRETS_DIRECTORY)]]
    # Open the driver and the adaptor. The library uses the resolvers in their order.
    set connection [::bigip::Connection https $host:$port $::env(BIGIP_USERNAME)]
    set driver [::bigip::RestDriver new $connection]
    set token [::bigip::SecretToken new $name]
    try {
        set adaptor [::bigip::Adaptor open [dict create $host $driver] \
            -providers [dict create secrets $secrets credentials management_password]]
        try {
            # Make the change, and show if the device has it.
            set committed [commit_secret_field [$adaptor device $host] $kind $path $field $token]
            puts "$field of $kind $path: [expr {$committed ? {committed} : {unchanged}}]"
        } finally {
            $adaptor destroy
        }
    } finally {
        $token destroy
        $driver destroy
        $connection destroy
    }
}

if {[file normalize [info script]] eq [file normalize $::argv0]} {
    if {$::argc != 4} {error "usage: write_secret.tcl kind object field secret"}
    try {
        write_secret_main {*}$::argv
    } trap BIGIP {message details} {
        # Show the code of the error. The message never has the secret.
        puts stderr "[lindex [dict get $details -errorcode] 2]: $message"
        exit 1
    }
}
