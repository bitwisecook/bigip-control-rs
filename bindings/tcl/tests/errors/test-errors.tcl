# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads the shared error fixtures from bindings/tests/test_errors.py, one case a line: the name, a
# tab and the record. Each record goes through ::bigip::raise, and a try with trap matches its
# -errorcode. Prints what the Tcl binding gives for each case, as one JSON line, for the checker
# to compare with the table.

if {[info exists ::env(BIGIP_TCL_PACKAGE_DIR)] && $::env(BIGIP_TCL_PACKAGE_DIR) ni $auto_path} {
    lappend auto_path $::env(BIGIP_TCL_PACKAGE_DIR)
}
package require bigip::binding 2.0

namespace eval ::errors_test {
    # Each prefix of -errorcode and its type. A longer prefix comes first, because trap takes the
    # first match.
    variable types {
        {BIGIP IN-DOUBT} InDoubtError
        {BIGIP PARTIAL} PartialError
        {BIGIP INVALID bigip.view.not-loaded} NotLoadedError
        {BIGIP INVALID} InvalidError
        {BIGIP UNSUPPORTED} UnsupportedError
        {BIGIP MISSING-INPUT} MissingInputError
        {BIGIP UNAUTHENTICATED} UnauthenticatedError
        {BIGIP DENIED} DeniedError
        {BIGIP NOT-FOUND} NotFoundError
        {BIGIP CONFLICT} ConflictError
        {BIGIP STALE} StaleError
        {BIGIP REFUSED} RefusedError
        {BIGIP UNAVAILABLE} UnavailableError
        {BIGIP EXHAUSTED} ExhaustedError
        {BIGIP DEADLINE} DeadlineError
        {BIGIP CANCELLED} CancelledError
        {BIGIP INTEGRITY} IntegrityError
        {BIGIP INTERNAL} InternalError
    }
    variable failures 0
}

# A JSON string, or null for an empty list.
proc ::errors_test::text {value} {
    set out \"
    foreach char [split $value {}] {
        scan $char %c code
        if {$char in {\" \\}} {
            append out \\ $char
        } elseif {$code < 0x20} {
            append out [format \\u%04x $code]
        } else {
            append out $char
        }
    }
    return $out\"
}

# A field of a dictionary as JSON, or null.
proc ::errors_test::field {fields key {kind text}} {
    if {![dict exists $fields $key]} {return null}
    set value [dict get $fields $key]
    switch -- $kind {
        text {return [text $value]}
        number {return $value}
        boolean {return [expr {$value ? "true" : "false"}]}
    }
}

# Evaluates the expression in the scope of the caller.
proc ::errors_test::check {condition name what} {
    variable failures
    if {![uplevel 1 [list expr $condition]]} {
        puts stderr "tcl: $name: $what"
        incr failures
    }
}

proc ::errors_test::run {name record} {
    variable types
    set handlers {}
    foreach {prefix type} $types {
        lappend handlers trap $prefix {message options} [list set type $type]
    }
    set type none
    try [list ::bigip::raise $record] {*}$handlers on ok {} {
        check 0 $name "::bigip::raise gave no error"
        return
    } on error {message options} {
        check 0 $name "the error is not of the library: [dict get $options -errorcode]"
        return
    }

    lassign [dict get $options -errorcode] bigip upper code fields
    if {$type eq "ConflictError" && [dict get $fields kind] eq "lost-race"} {
        set type LostRaceError
    }
    check {$code eq [dict get $fields code]} $name "the code of -errorcode is not the code of the fields"
    check {[dict get $fields class] ne ""} $name "the fields have no class"
    if {$upper ni {IN-DOUBT PARTIAL}} {
        check {$upper eq [string toupper [dict get $fields class]]} $name "the type is not the class"
    }
    set in_doubt [dict get $fields in_doubt]
    check {$in_doubt == ($upper eq "IN-DOUBT")} $name "in_doubt does not agree with the type"
    if {[dict get $fields class] eq "refused"} {
        check {[dict exists $fields step]} $name "a refused error has no step"
    }
    set cause null
    if {[dict exists $fields cause]} {
        set cause [text [dict get $fields cause code]]
        check {[dict exists $fields cause message]} $name "the cause has no message"
    }

    set outcomes {}
    if {[dict exists $fields outcomes]} {
        foreach {item failure} [dict get $fields outcomes] {
            lappend outcomes "\[[text $item],[field $failure code],[expr {
                [dict exists $failure retryable] && [dict get $failure retryable] ? "true" : "false"}]\]"
        }
    }

    set out [list \
        "\"name\":[text $name]" \
        "\"type\":[text $type]" \
        "\"code\":[text $code]" \
        "\"class\":[field $fields class]" \
        "\"retry\":[field $fields retry]" \
        "\"retry_after\":[field $fields retry_after number]" \
        "\"delivery\":[field $fields delivery]" \
        "\"retryable\":[expr {[::bigip::retryable $options] ? "true" : "false"}]" \
        "\"in_doubt\":[field $fields in_doubt boolean]" \
        "\"device\":[field $fields device]" \
        "\"source\":[field $fields source]" \
        "\"operation\":[field $fields operation]" \
        "\"attempts\":[field $fields attempts number]" \
        "\"cause\":$cause" \
        "\"outcomes\":\[[join $outcomes ,]\]"]
    # An error in doubt and a partial error have no errno: they are never a network failure.
    if {$in_doubt || [dict get $fields kind] eq "partial"} {
        check {![dict exists $fields errno]} $name "an error in doubt or a partial error has an errno"
    } else {
        lappend out "\"errno\":[field $fields errno]"
    }
    puts "{[join $out ,]}"
}

fconfigure stdin -encoding utf-8 -translation lf
fconfigure stdout -encoding utf-8 -translation lf
while {[gets stdin line] >= 0} {
    set tab [string first \t $line]
    if {$tab < 0} {exit 2}
    ::errors_test::run [string range $line 0 $tab-1] [string range $line $tab+1 end]
}
exit [expr {$::errors_test::failures == 0 ? 0 : 1}]
