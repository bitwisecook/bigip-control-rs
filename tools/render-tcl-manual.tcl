# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

package require doctools

proc render {source target text} {
    set renderer [::doctools::new %AUTO% -format html -file $source]
    try {
        set html [$renderer format $text]
        set output [open $target w]
        try {
            fconfigure $output -encoding utf-8
            puts $output $html
        } finally {
            close $output
        }
    } finally {
        $renderer destroy
    }
}

proc arguments {class method} {
    if {![catch {info class definition $class $method} definition]} {
        return [lindex $definition 0]
    }
    foreach base [info class superclasses $class] {
        if {$method in [info class methods $base -all]} {
            return [arguments $base $method]
        }
    }
    return {}
}

proc signature {arguments} {
    set signature {}
    foreach argument $arguments {
        if {[llength $argument] == 2} {
            append signature " " [format {[opt [arg %s]]} [lindex $argument 0]]
        } else {
            append signature " " [format {[arg %s]} $argument]
        }
    }
    return $signature
}

lassign $argv source destination
set input [open $source r]
try {
    set content [read $input]
} finally {
    close $input
}
set examples [file join [file dirname $source] examples]
set substitutions {}
foreach {marker script} [regexp -all -inline {\[comment \{example ([a-z0-9_]+/[a-z0-9_]+\.tcl)\}\]} $content] {
    set input [open [file join $examples $script] r]
    try {
        lappend substitutions $marker [format {[example {%s}]} [read $input]]
    } finally {
        close $input
    }
}
set content [string map $substitutions $content]
source [file join [file dirname $source] bigip.tcl]

set reference {[section {Class reference}]
[list_begin itemized]
}
# `::bigip::Adaptor open` gives the objects of the namespace adaptor.
set classes [concat [info commands ::bigip::*] [info commands ::bigip::adaptor::*]]
foreach class [lsort -command {apply {{a b} {string compare [namespace tail $a] [namespace tail $b]}}} $classes] {
    if {![info object isa class $class]} {continue}
    set name [namespace tail $class]
    if {$name in {Owned Layer Handle DriverHandle}} {continue}
    set class_command [string map {::adaptor:: ::} $class]
    append reference [format {[item] [uri %s.html %s]} $name $name] \n
    set page [format {[manpage_begin %s n 2.0]
[moddesc {BIG-IP TclOO reference}]
[titledesc {%s}]
[description]
[uri index.html {TclOO manual and examples}]
[section Methods]
[list_begin definitions]
} $name $class]
    foreach method [lsort [info class methods $class -all]] {
        if {$method eq "destroy"} {continue}
        set synopsis [format {[method %s]%s} $method [signature [arguments $class $method]]]
        append page [format {[call %s]} $synopsis] \n
    }
    foreach method [lsort [info object methods $class]] {
        lassign [info object definition $class $method] args
        set synopsis [format {[cmd %s] [method %s]%s} $class_command $method [signature $args]]
        append page [format {[call %s]} $synopsis] \n
    }
    append page {[list_end]
[manpage_end]
}
    render $source [file join $destination $name.html] $page
}
append reference {[list_end]
[manpage_end]
}
render $source [file join $destination index.html] [string map [list {[manpage_end]} $reference] $content]
