# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of an ordered profile and of an archive profile. test-adaptor.tcl runs them.

# An ordered profile: tmsh of the fixture first, then iControl REST through a driver in Tcl.
proc ::adaptor_test::an_ordered_profile_reads_and_writes_through_its_first_driver {} {
    variable pool
    variable web1
    variable calls
    set lab [fixture]
    set calls 0
    set profile [list ordered [list tmsh $lab] [list rest [list ::adaptor_test::send $lab]]]
    set adaptor [::bigip::Adaptor open [dict create east-a $profile]]
    try {
        set device [$adaptor device east-a]
        set key [$device key ltm/pool $pool]

        # The first driver answers, and gives each field that it reads.
        set view [$device load -keys [list $key]]
        set observed [dict get $view objects $key]
        same [dict get $observed source] tmsh source
        set name [lindex [dict keys [dict get $observed fields]] 0]
        same [::bigip::source_of $observed $name] tmsh "source of $name"
        same [dict get $observed sources] {} sources
        same [dict get $observed parts $web1 source] tmsh "source of a part"
        foreach difference [dict get $view differences] {
            same [dict get $difference source] tmsh "source of the kept value"
            if {[dict size [dict get $difference others]] == 0} {error "a difference has no other driver"}
            same [dict exists [dict get $view objects [dict get $difference key] differences] \
                [dict get $difference field]] 1 "difference of the observation"
        }

        # tmsh carries the whole change, so it is one switch and has no groups.
        set tx [$device transaction -request-id ordered-1]
        $tx set $key [list members $web1 ratio] 5
        $tx load
        same [dict get [$tx preview] groups] {} groups
        $tx accept_ordered
        set outcome [$tx commit]
        same [$outcome committed] 1 "ordered commit"
        same [$lab ratio $pool $web1] 5 "web1 after the ordered commit"
        # REST only read the identity, which each driver gives, to compare.
        same $calls 1 "requests of the REST driver"
        $outcome accept_ordered
    } finally {
        $adaptor destroy
    }
    try {
        refused {BIGIP INVALID bigip.profile.drivers} {
            ::bigip::Adaptor open [dict create east-a [list ordered [list fixture $lab] {archive a.scf {}}]]
        }
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a ordered]}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a [list tmsh nothing]]}
    } finally {
        $lab destroy
    }
}

proc ::adaptor_test::an_archive_is_a_profile {root} {
    set file [open [file join $root fixtures estate checkout.scf] rb]
    try {
        set content [read $file]
    } finally {
        close $file
    }
    set adaptor [::bigip::Adaptor open [dict create east [list archive checkout.scf $content]]]
    try {
        set view [[$adaptor device east] load -kind ltm/pool -timeout 10000]
        set pools [lsearch -all -inline -index 0 [dict keys [dict get $view objects]] ltm/pool]
        if {[llength $pools] == 0} {error "the archive has no pool"}
        same [dict get $view objects [lindex $pools 0] source] archive "source of an archive object"
    } finally {
        $adaptor destroy
    }
}
