# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The tests of connections, of the drivers over them, of a list of drivers and of the credentials
# of the providers. test-adaptor.tcl runs them.

# A list of drivers: tmsh of the fixture first, then iControl REST through an exchange in Tcl.
proc ::adaptor_test::a_list_of_drivers_reads_and_writes_through_its_first_driver {} {
    variable pool
    variable web1
    variable calls
    set lab [fixture]
    set calls 0
    set connection [::bigip::Connection fixture $lab]
    set tmsh [::bigip::TmshDriver new $connection]
    $connection destroy
    set rest [exchange_driver [list ::adaptor_test::send $lab]]
    set adaptor [::bigip::Adaptor open [dict create east-a [list $tmsh $rest]]]
    # The adaptor has a copy of each driver.
    $tmsh destroy
    $rest destroy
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
    set rest [fixture_driver $lab]
    set archive [::bigip::ArchiveDriver new [set bytes [::bigip::Connection bytes a.scf {}]]]
    set tmui [::bigip::TmuiDriver new [set https [::bigip::Connection https 127.0.0.1:1 ops]]]
    try {
        refused {BIGIP INVALID bigip.adaptor.drivers} {
            ::bigip::Adaptor open [dict create east-a [list $rest $archive]]
        }
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a {}]}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a nothing]}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a $tmui]}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Adaptor open [dict create east-a $https]}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::RestDriver new $https -tmui $rest}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::RestDriver new $rest}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Connection fixture nothing}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Connection exchange ::adaptor_test::send}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Connection https 127.0.0.1:1 ops -verify_tls maybe}
        if {![catch {::bigip::Connection new handle}]} {error "a connection has a public constructor"}
    } finally {
        foreach object [list $rest $archive $tmui $bytes $https $lab] {$object destroy}
    }
}

# Each option of a driver takes the connection or the driver that it names, with no I/O.
proc ::adaptor_test::a_driver_takes_its_options {} {
    set https [::bigip::Connection https 127.0.0.1:1 ops -verify_tls 0]
    set shell [::bigip::Connection shell_over_rest $https]
    set asm [::bigip::Connection asm_shell $shell]
    set tmui [::bigip::TmuiDriver new $https]
    set other [$https with_account auditor]
    try {
        same [info object class $other] ::bigip::Connection "class of another account"
        set tmsh [::bigip::TmshDriver new $shell -tmui $tmui -asm $asm -shell $shell]
        set rest [::bigip::RestDriver new $other -tmui $tmui]
        $tmsh destroy
        $rest destroy
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::TmshDriver new $shell -asm $tmui}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::RestDriver new $https -asm $asm}
    } finally {
        foreach object [list $other $tmui $asm $shell $https] {$object destroy}
    }
}

# The credentials command gets the authority and the account at each login. Nothing listens on
# port 1, so the login with a password then fails to connect.
proc ::adaptor_test::password {authority account} {
    variable asked
    lappend asked [list $authority $account]
    if {$account eq "nobody"} {error "no password for $account"}
    return [::bigip::SecretValue new dummy-password]
}

proc ::adaptor_test::a_connection_takes_the_credentials_of_the_providers {} {
    variable asked {}
    set https [::bigip::Connection https 127.0.0.1:1 ops -verify_tls 0]
    set nobody [$https with_account nobody]
    set ops [::bigip::RestDriver new $https]
    set none [::bigip::RestDriver new $nobody]
    try {
        set providers [dict create credentials ::adaptor_test::password]
        set adaptor [::bigip::Adaptor open [dict create east-a $ops west-a $none] -providers $providers]
        try {
            set options [refused {BIGIP} {[$adaptor device east-a] load -kind ltm/pool -timeout 10000}]
            if {[lindex [dict get $options -errorcode] 2] in {bigip.credentials.failed bigip.credentials.none}} {
                error "the login has the password, not [dict get $options -errorcode]"
            }
            if {[string first dummy-password $options] >= 0} {error "the error has the password"}
            refused {BIGIP UNAUTHENTICATED bigip.credentials.failed} {
                [$adaptor device west-a] load -kind ltm/pool -timeout 10000
            }
        } finally {
            $adaptor destroy
        }
        if {[list 127.0.0.1 ops] ni $asked && [list 127.0.0.1:1 ops] ni $asked} {
            error "the credentials command did not get ops: $asked"
        }
        if {[lsearch -index 1 $asked nobody] < 0} {error "the credentials command did not get nobody: $asked"}

        set adaptor [::bigip::Adaptor open [dict create east-a $ops]]
        try {
            refused {BIGIP INVALID bigip.credentials.none} {
                [$adaptor device east-a] load -kind ltm/pool -timeout 10000
            }
        } finally {
            $adaptor destroy
        }
        refused {BIGIP INVALID bigip.tcl.argument} {
            ::bigip::Adaptor open [dict create east-a $ops] -providers {password nothing}
        }
    } finally {
        foreach object [list $ops $none $nobody $https] {$object destroy}
    }
}

proc ::adaptor_test::an_archive_is_a_driver {root} {
    set path [file join $root fixtures estate checkout.scf]
    set file [open $path rb]
    try {
        set content [read $file]
    } finally {
        close $file
    }
    foreach connection [list [::bigip::Connection bytes checkout.scf $content] [::bigip::Connection file $path]] {
        set driver [::bigip::ArchiveDriver new $connection]
        $connection destroy
        set adaptor [::bigip::Adaptor open [dict create east $driver]]
        $driver destroy
        try {
            set view [[$adaptor device east] load -kind ltm/pool -timeout 10000]
            set pools [lsearch -all -inline -index 0 [dict keys [dict get $view objects]] ltm/pool]
            if {[llength $pools] == 0} {error "the archive has no pool"}
            same [dict get $view objects [lindex $pools 0] source] archive "source of an archive object"
        } finally {
            $adaptor destroy
        }
    }
}
