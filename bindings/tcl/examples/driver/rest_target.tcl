# SPDX-License-Identifier: MIT

# Make the path of an iControl REST request from its parts.
#
# The library encodes the names of the objects. The program does not connect to a device.
#
#   tclsh rest_target.tcl /Common/app/pool

package require bigip::binding 2.0

# Open the catalogue of routes. It is part of the library.
set catalogue [::bigip::RestCatalogue new]
try {
    set pool [expr {[llength $argv] ? [lindex $argv 0] : "/Common/app/pool"}]
    # Give the template of the route, and one name for each parameter in braces. The library changes
    # each "/" of a name into "~", as BIG-IP requires.
    set template {/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}}
    set parameters [list $pool /Common/2001:db8::1%7.443]
    # Give the query as a dictionary. The library encodes the special characters.
    set query [dict create name {a & b} {$select} fullPath,generation]
    puts [$catalogue request_target $template $parameters $query]
} finally {
    $catalogue destroy
}
