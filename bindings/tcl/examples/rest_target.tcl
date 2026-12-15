# SPDX-License-Identifier: MIT

package require bigip::binding 2.0

set catalogue [::bigip::RestCatalogue new]
try {
    set pool [expr {[llength $argv] ? [lindex $argv 0] : "/Common/app/pool"}]
    set template {/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}}
    set parameters [list $pool /Common/2001:db8::1%7.443]
    set query [dict create name {a & b} {$select} fullPath,generation]
    puts [$catalogue request_target $template $parameters $query]
} finally {
    $catalogue destroy
}
