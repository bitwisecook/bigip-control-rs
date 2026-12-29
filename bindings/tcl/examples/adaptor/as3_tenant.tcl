# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Show what AS3 changes for one tenant, and deploy the tenant.
#
# The program needs a BIG-IP with AS3, and the account of an administrator. Without --apply, it
# changes no object of the tenant. With --apply, it changes the device.
#
#   tclsh as3_tenant.tcl declaration.json Shop --apply

source [file join [file dirname [info script]] .. connect.tcl]

set apply [expr {$argc == 3 && [lindex $argv 2] eq "--apply"}]
if {$argc != 2 && !$apply} {
    error "usage: as3_tenant.tcl DECLARATION TENANT ?--apply?"
}
lassign $argv path tenant

# Read the declaration from the file. A secret must be a token, for example
# {"secret": "probe", "version": "1"}.
set file [open $path r]
fconfigure $file -encoding utf-8
set declaration [read $file]
close $file

set driver [connect::rest]
try {
    # Make a transaction for one tenant. AS3 owns the full partition of the tenant.
    # The owner is the name of your application. No other owner can change the partition after this.
    set device [connect::device $driver]
    set change [$device as3_workload $declaration $tenant example-shop]

    # Compare the declaration with the device. AS3 changes no object of the tenant.
    # AS3 keeps a record of the comparison, so the account must have permission to change the device.
    $change compare

    # Show each object that AS3 makes, changes or deletes.
    # AS3 deletes an object that is in the partition and not in the declaration.
    foreach review [$change tenant_reviews] {
        puts "AS3 [dict get $review version]"
        foreach item [dict get $review changes] {
            # AS3 encrypts each secret again, so no comparison shows if a secret is another one.
            set effect [dict get $item effect]
            if {[dict get $item only_secrets]} { set effect "can't compare the secret of" }
            puts "$effect [dict get $item key]"
        }
    }

    # Show the reasons that stop the change, and the steps without an undo.
    # A device that the laboratory did not test gives the code bigip.qualify.capability.
    set preview [$change preview]
    foreach problem [dict get $preview blockers] {
        puts "stopped: [dict get $problem code]: [dict get $problem message]"
    }
    foreach step [dict get $preview irreversible] {puts "no undo: [dict get $step reason]"}

    # Deploy the tenant. The library compares the stored declaration again before the request.
    # A change of a different program after the preview gives an error, and the device stays the same.
    if {$apply} {puts "committed: [[$change commit] committed]"}
} finally {
    $driver destroy
}
