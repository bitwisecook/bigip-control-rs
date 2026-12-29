# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Change the description of a pool with tmsh.
#
# The program changes the running configuration of a device. It does not save the configuration. Set
# BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS.
#
#   tclsh tmsh_change.tcl /Common/web "new description"

source [file join [file dirname [info script]] .. connect.tcl]

# Read the pool, and show its description. The library parses the output of tmsh.
proc show {driver pool} {
    set output [$driver read [dict create component {ltm pool} name $pool] -providers $connect::providers]
    foreach entry [dict get $output entries] {
        puts "$pool has description [dict get $entry settings description]"
    }
}

if {$argc != 2} {error "usage: tmsh_change.tcl pool description"}
lassign $argv pool description
# Open a tmsh driver. The commands go through SSH, or through iControl REST if BIGIP_TMSH_TRANSPORT
# is "rest".
set driver [connect::tmsh [connect::setting BIGIP_TMSH_TRANSPORT ssh]]
# A driver only reads. A writer can also change the device.
set writer [$driver writer -providers $connect::providers]
try {
    show $driver $pool
    # Describe the change as a command with separate words. The library adds the quotes.
    set change [dict create verb modify component {ltm pool} name $pool \
        arguments [list word description word $description]]
    # Let the device check the change in a transaction. The device finds the errors, and changes
    # nothing.
    $writer transaction [list $change] validate
    # Make the change, and then read the pool again.
    $writer run $change
    show $driver $pool
} trap BIGIP {message options} {
    # The delivery tells if the device can have the change after an error.
    puts stderr "[dict get [lindex [dict get $options -errorcode] 3] delivery]: $message"
    exit 1
} finally {
    $driver destroy
}
