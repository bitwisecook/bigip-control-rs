# SPDX-License-Identifier: MIT

lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
package require bigip::binding 2.0
fconfigure stdin -encoding utf-8

set catalogue [::bigip::RestCatalogue new]
try {
    while {[gets stdin line] >= 0} {
        set parameters [lassign [split $line \t] template]
        puts [$catalogue request_target $template $parameters]
    }
} finally {
    $catalogue destroy
}
