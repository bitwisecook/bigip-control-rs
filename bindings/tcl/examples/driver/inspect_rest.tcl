# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Sends one read-only request to a route of the catalogue, and prints the native response.

source [file join [file dirname [info script]] .. connect.tcl]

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

set driver [connect::rest]
try {
    set route [$driver route $template -providers $connect::providers]
    set reply [$route [string tolower $verb] $keys $query]
    fconfigure stdout -translation binary
    puts "HTTP [$reply status]"
    foreach header [$reply headers] {puts [encoding convertto utf-8 [join $header {: }]]}
    puts {}
    puts -nonewline [$reply bytes]
} finally {
    $driver destroy
}
