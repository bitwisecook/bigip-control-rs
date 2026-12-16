# SPDX-License-Identifier: MIT

# Reads the description of a pool through tmsh, and changes it.

package require bigip::binding 2.0

proc setting {name default} {
    return [expr {[info exists ::env($name)] ? $::env($name) : $default}]
}

proc open_driver {} {
    set host $::env(BIGIP_HOST)
    set settings [dict create host $host username $::env(BIGIP_USERNAME) password $::env(BIGIP_PASSWORD)]
    if {[setting BIGIP_TMSH_TRANSPORT ssh] eq "rest"} {
        set verify [expr {$host ne "127.0.0.1" || [setting BIGIP_REST_TEST_INSECURE 0] ne "1"}]
        return [::bigip::TMSH new [dict replace $settings \
            port [setting BIGIP_REST_PORT 443] verify_tls $verify] rest]
    }
    return [::bigip::TMSH new [dict replace $settings \
        port [setting BIGIP_SSH_PORT 22] known_hosts $::env(BIGIP_KNOWN_HOSTS)]]
}

proc show {device pool} {
    set output [$device tmsh [dict create component {ltm pool} name $pool]]
    foreach entry [dict get $output entries] {
        puts "$pool has description [dict get $entry settings description]"
    }
}

if {$argc != 2} {error "usage: tmsh_change.tcl pool description"}
lassign $argv pool description
set driver [open_driver]
set device [::bigip::Adaptor new $driver]
try {
    show $device $pool
    set change [dict create verb modify component {ltm pool} name $pool \
        arguments [list word description word $description]]
    $device tmsh_transaction [list $change] validate ;# the device finds the errors, and changes nothing
    $device tmsh_run $change
    show $device $pool
} trap {BIGIP TMSH} {message details} {
    puts stderr "[lindex [dict get $details -errorcode] 2]: $message"
    exit 1
} finally {
    $device destroy
    $driver destroy
}
