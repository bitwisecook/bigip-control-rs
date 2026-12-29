# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Send one read-only request to a route of the catalogue, and show the response of the device.
#
# Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD. The program changes nothing.
#
#   tclsh inspect_rest.tcl GET /mgmt/tm/ltm/pool/{resource-id} /Common/web -- expandSubcollections=true

source [file join [file dirname [info script]] .. connect.tcl]

# The names of the objects come first. The query comes after "--".
set keys [lassign $argv verb template]
if {$template eq {} || $verb ni {GET HEAD OPTIONS}} {
    error "usage: inspect_rest.tcl GET|HEAD|OPTIONS TEMPLATE ?KEY ...? ?-- NAME=VALUE ...?"
}
set query {}
set separator [lsearch -exact $keys --]
if {$separator >= 0} {
    foreach argument [lrange $keys $separator+1 end] {
        if {![regexp {^([^=]+)=(.*)$} $argument -> name value] || [dict exists $query $name]} {
            error "supply each query argument once as NAME=VALUE"
        }
        dict set query $name $value
    }
    set keys [lrange $keys 0 $separator-1]
}

# Open the driver, and select the route by its template.
set driver [connect::rest]
try {
    set route [$driver route $template -providers $connect::providers]
    # Send the request. The library makes the path and the query from the parts.
    set reply [$route [string tolower $verb] $keys $query]
    # Write the body as bytes, because it can be a file and not a text.
    fconfigure stdout -translation binary
    puts "HTTP [$reply status]"
    foreach header [$reply headers] {puts [encoding convertto utf-8 [join $header {: }]]}
    puts {}
    puts -nonewline [$reply bytes]
} finally {
    $driver destroy
}
