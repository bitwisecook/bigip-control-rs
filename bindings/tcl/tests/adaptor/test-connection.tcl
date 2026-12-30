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
        set key [$device ref ltm/pool $pool]

        # The first driver answers, and gives each field that it reads.
        set view [$device load -keys [list $key]]
        set observed [dict get [$view to_dict] objects $key]
        same [dict get $observed source] tmsh source
        set name [lindex [dict keys [dict get $observed fields]] 0]
        same [::bigip::source_of $observed $name] tmsh "source of $name"
        same [dict get $observed sources] {} sources
        same [dict get $observed parts $web1 source] tmsh "source of a part"
        foreach difference [dict get [$view to_dict] differences] {
            same [dict get $difference source] tmsh "source of the kept value"
            if {[dict size [dict get $difference others]] == 0} {error "a difference has no other driver"}
            same [dict exists [dict get [$view to_dict] objects [dict get $difference key] differences] \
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
        # REST only read the version and the base MAC, to prove that both reach one device.
        same $calls 2 "requests of the REST driver"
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
        foreach options {
            {-ca_pem {no certificate}} {-ca_pem {}} {-ca_file missing.pem}
            {-ca_file missing.pem -ca_pem {no certificate}} {-ca_pem {no certificate} -verify_tls 0}
        } {
            refused {BIGIP INVALID bigip.connection.ca} {
                ::bigip::Connection https bigip.example admin {*}$options
            }
        }
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Connection exchange ::adaptor_test::send}
        refused {BIGIP INVALID bigip.tcl.argument} {::bigip::Connection https 127.0.0.1:1 ops -verify_tls maybe}
        if {![catch {::bigip::Connection new handle}]} {error "a connection has a public constructor"}
    } finally {
        foreach object [list $rest $archive $tmui $bytes $https $lab] {$object destroy}
    }
}

# A cache needs an explicit age on each load that can use a previous observation.
proc ::adaptor_test::a_composed_cache_answers_only_kept_loads {} {
    variable pool
    variable web1
    variable calls
    set lab [fixture]
    set calls 0
    set rest [exchange_driver [list ::adaptor_test::send $lab]]
    refused {BIGIP INVALID bigip.tcl.argument} {::bigip::ListDriver new {}}
    refused {BIGIP INVALID bigip.tcl.argument} {::bigip::ListDriver new [list $rest] -rule unknown}
    refused {BIGIP INVALID bigip.tcl.argument} {::bigip::CachedDriver new $rest -1}
    refused {BIGIP INVALID bigip.tcl.argument} {::bigip::CachedDriver new $rest -9223372036854775809}
    set list [::bigip::ListDriver new [list $rest]]
    $rest destroy
    set cache [::bigip::CachedDriver new $list 300000 -max-bytes 1048576]
    $list destroy
    set adaptor [::bigip::Adaptor open [dict create east-a $cache]]
    $cache destroy
    try {
        set device [$adaptor device east-a]
        set key [$device ref ltm/pool $pool]
        set view [$device load_kept 60000 -keys [list $key] -timeout 5000]
        same [dict get [$view to_dict] objects $key parts $web1 fields ratio value] 2 "initial ratio"
        set initial $calls
        if {$initial == 0} {error "the first kept load did not contact the fixture"}

        set view [$device load_kept 60000 -keys [list $key]]
        same [dict get [$view to_dict] objects $key parts $web1 fields ratio value] 2 "kept ratio"
        same $calls $initial "kept load sends no request"

        $device load -keys [list $key]
        set fresh $calls
        if {$fresh <= $initial} {error "the ordinary load used an earlier observation"}
        $device load_kept 0 -keys [list $key]
        if {$calls <= $fresh} {error "a zero age used an earlier observation"}
        refused {BIGIP INVALID bigip.tcl.argument} {$device load_kept -1 -keys [list $key]}
        refused {BIGIP INVALID bigip.tcl.argument} {
            $device load_kept -18446744073709551615 -keys [list $key]
        }

        set tx [$device transaction -request-id cached-write-1]
        $tx set $key [list members $web1 ratio] 5
        $tx load
        set outcome [$tx commit]
        same [$outcome committed] 1 "cached driver commit"
        set view [$device load_kept 60000 -keys [list $key]]
        same [dict get [$view to_dict] objects $key parts $web1 fields ratio value] 5 "ratio after commit"
    } finally {
        $adaptor destroy
        $lab destroy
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

# The routed node holds its carriers and refuses ambiguous bindings before I/O.
proc ::adaptor_test::a_routed_driver_keeps_its_bare_primary_and_bound_carriers {} {
    set https [::bigip::Connection https 127.0.0.1:1 ops]
    set independent [::bigip::Connection https 127.0.0.1:1 ops]
    set anotherAccount [$https with_account auditor]
    set shell [::bigip::Connection shell_over_rest $https]
    set otherShell [::bigip::Connection shell_over_rest $independent]
    set asm [::bigip::Connection asm_shell $shell]
    set tmui [::bigip::TmuiDriver new $https]
    set otherTmui [::bigip::TmuiDriver new $independent]
    set anotherAccountTmui [::bigip::TmuiDriver new $anotherAccount]
    set tmsh [::bigip::TmshDriver new $shell]
    set rest [::bigip::RestDriver new $https]
    set legacy [::bigip::TmshDriver new $shell -tmui $tmui]
    try {
        foreach command {
            {::bigip::RoutedDriver new $rest -asm-shell $asm}
            {::bigip::RoutedDriver new $tmsh -tmui $otherTmui}
            {::bigip::RoutedDriver new $tmsh -tmui $anotherAccountTmui}
            {::bigip::RoutedDriver new $tmsh -asm-shell $otherShell}
            {::bigip::RoutedDriver new $tmsh -zonerunner-shell $otherShell}
            {::bigip::RoutedDriver new $legacy -tmui $tmui}
            {::bigip::RoutedDriver new $tmsh}
        } {
            refused {BIGIP INVALID bigip.adaptor.drivers} $command
        }
        refused {BIGIP INVALID bigip.tcl.argument} {
            ::bigip::RoutedDriver new $tmsh -tmui $rest
        }
        refused {BIGIP INVALID bigip.tcl.argument} {
            ::bigip::RoutedDriver new $tmsh -tmui $tmui -tmui $tmui
        }
        set routedRest [::bigip::RoutedDriver new $rest -tmui $tmui]
        set routedTmsh [::bigip::RoutedDriver new $tmsh -tmui $tmui \
            -asm-shell $asm -zonerunner-shell $shell]
        # Routing does not set options on the bare driver.
        set second [::bigip::RoutedDriver new $tmsh -zonerunner-shell $shell]
        $second destroy
    } finally {
        foreach object [list $legacy $rest $tmsh $anotherAccountTmui $otherTmui $tmui \
            $asm $otherShell $shell $anotherAccount $independent $https] {
            $object destroy
        }
    }
    set ordered [::bigip::ListDriver new [list $routedTmsh $routedRest]]
    $routedTmsh destroy
    $routedRest destroy
    set cached [::bigip::CachedDriver new $ordered 3000]
    $ordered destroy
    set adaptor [::bigip::Adaptor open [dict create east-a $cached]]
    $cached destroy
    try {
        same [[$adaptor device east-a] authority] east-a "retained routed driver"
    } finally {
        $adaptor destroy
    }
}

# Bash discovery and tmsh over Bash are distinct handles over native SSH.
proc ::adaptor_test::bash_routes_keep_the_native_ssh_binding {root} {
    set knownHosts [file join $root fixtures no-bash-fixture-known-hosts]
    set ssh [::bigip::Connection ssh 127.0.0.1:1 ops $knownHosts]
    set https [::bigip::Connection https 127.0.0.1:1 ops]
    try {
        refused {BIGIP UNSUPPORTED bigip.connection.carrier} {
            ::bigip::Connection tmsh_over_bash $https
        }
        refused {BIGIP UNSUPPORTED bigip.connection.carrier} {
            ::bigip::BashDriver new $https
        }
        set bash [::bigip::BashDriver new $ssh]
        set carrier [::bigip::Connection tmsh_over_bash $ssh]
        set tmsh [::bigip::TmshDriver new $carrier]
    } finally {
        $ssh destroy
        $https destroy
    }
    try {
        refused {BIGIP INVALID bigip.tcl.argument} {
            ::bigip::Adaptor open [dict create east-a $bash]
        }
        refused {BIGIP INVALID bigip.tcl.argument} {
            ::bigip::TmshDriver new $bash
        }
        refused {BIGIP INVALID bigip.tcl.argument} {
            $bash capabilities -timeout -1
        }
        set adaptor [::bigip::Adaptor open [dict create east-a $tmsh]]
        $tmsh destroy
        try {
            same [[$adaptor device east-a] authority] east-a "retained tmsh-over-Bash driver"
        } finally {
            $adaptor destroy
        }
    } finally {
        $carrier destroy
        $bash destroy
        if {[info object isa object $tmsh]} {$tmsh destroy}
    }
    same [file exists $knownHosts] 0 "construction did not write known_hosts"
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
            set options [refused {BIGIP} {[$adaptor device east-a] load -kinds ltm/pool -timeout 10000}]
            if {[lindex [dict get $options -errorcode] 2] in {bigip.credentials.failed bigip.credentials.none}} {
                error "the login has the password, not [dict get $options -errorcode]"
            }
            if {[string first dummy-password $options] >= 0} {error "the error has the password"}
            refused {BIGIP UNAUTHENTICATED bigip.credentials.failed} {
                [$adaptor device west-a] load -kinds ltm/pool -timeout 10000
            }
        } finally {
            $adaptor destroy
        }
        if {[list 127.0.0.1 ops] ni $asked && [list 127.0.0.1:1 ops] ni $asked} {
            error "the credentials command did not get ops: $asked"
        }
        if {[lsearch -index 1 $asked nobody] < 0} {error "the credentials command did not get nobody: $asked"}

        # The earlier adaptor filled the shared slot of $https. Use a fresh
        # connection to check the behavior of a connection without a provider.
        set fresh [::bigip::Connection https 127.0.0.1:1 ops -verify_tls 0]
        set freshDriver [::bigip::RestDriver new $fresh]
        try {
            set adaptor [::bigip::Adaptor open [dict create east-a $freshDriver]]
            try {
                refused {BIGIP INVALID bigip.credentials.none} {
                    [$adaptor device east-a] load -kinds ltm/pool -timeout 10000
                }
            } finally {
                $adaptor destroy
            }
        } finally {
            $freshDriver destroy
            $fresh destroy
        }
        refused {BIGIP INVALID bigip.tcl.argument} {
            ::bigip::Adaptor open [dict create east-a $ops] -providers {password nothing}
        }
    } finally {
        foreach object [list $ops $none $nobody $https] {$object destroy}
    }
}

proc ::adaptor_test::statistics_reply {request} {
    variable statistics_shell_calls
    switch -- [dict get $request target] {
        /mgmt/tm/ltm/virtual/~P~service?expandSubcollections=true {
            same [dict get $request method] GET "configuration method"
            set body {{"fullPath":"/P/service","generation":9}}
        }
        /mgmt/tm/auth/user/stat-reader {
            same [dict get $request method] GET "role lookup method"
            set body {{"partitionAccess":[{"name":"all-partitions","role":"admin"}]}}
        }
        /mgmt/tm/util/bash {
            same [dict get $request method] POST "shell method"
            incr statistics_shell_calls
            set body {{"kind":"tm:util:bash:runstate","commandResult":"name,clientside.pkts_in,clientside.pkts_out\n/P/service,9007199254740993,bad\n/P/unseen,1,2\n__bigip_shell_status=0\n"}}
        }
        default {error "unexpected route [dict get $request target]"}
    }
    return [dict create status 200 headers {Content-Type application/json} body $body]
}

proc ::adaptor_test::statistics_use_a_view_and_the_configured_tmctl_driver {} {
    variable statistics_shell_calls
    set statistics_shell_calls 0
    set exchange [::bigip::Exchange new ::adaptor_test::statistics_reply]
    set connection [::bigip::Connection exchange $exchange]
    set login [$connection with_account stat-reader]
    set shell [::bigip::Connection shell_over_rest $login]
    set rest [::bigip::RestDriver new $login]
    set tmctl [::bigip::TmctlDriver new $shell]
    set adaptor [::bigip::Adaptor open [dict create east-a [list $tmctl $rest] east-b $rest]]
    try {
        set device [$adaptor device east-a]
        set view [$device load -keys [list [$device ref ltm/virtual /P/service]]]
        refused {BIGIP INVALID bigip.tcl.argument} {$device statistics {} ltm/virtual}
        refused {BIGIP INVALID bigip.key.invalid} {[$adaptor device east-b] statistics $view ltm/virtual}
        same $statistics_shell_calls 0 "shell waits for a view of the same authority"

        set stats [$device statistics $view ltm/virtual -timeout 10000]
        set sample [lindex [dict get $stats samples] 0]
        same [dict get $stats authority] east-a authority
        same [dict get $sample source] tmctl source
        same [dict get $sample values ltm/virtual#clientside.pkts-in] 9007199254740993 "exact counter"
        same [dict get $sample time_unix_ns] null time
        same [dict get $sample epoch] null epoch
        same [llength [dict get $stats unjoined]] 1 "unjoined row"
        same [dict get [lindex [dict get $stats refused] 0] text] bad "rejected value"
        same $statistics_shell_calls 1 "tmctl shell calls"
    } finally {
        foreach object [list $adaptor $tmctl $rest $shell $login $connection $exchange] {$object destroy}
    }
}

proc ::adaptor_test::persistence_reply {request} {
    variable persistence_reads
    variable persistence_scope
    variable persistence_incomplete
    variable persistence_moving
    same [dict get $request target] /mgmt/tm/util/bash "persistence shell target"
    same [dict get $request method] POST "persistence shell method"
    set command [dict get [::json::json2dict [dict get $request body]] utilCmdArgs]
    if {[string first "show sys version" $command] >= 0} {
        set reply "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n"
    } elseif {[string first "list /cm device recursive self-device base-mac" $command] >= 0} {
        set ending [format %02d [expr {$persistence_moving && $persistence_reads == 5 ? 2 : 1}]]
        set reply "cm device /Common/a {\n self-device true\n base-mac 02:00:00:00:00:$ending\n}\n"
    } else {
        same [expr {[string first "show ltm persistence persist-records $persistence_scope" $command] >= 0}] 1 scope
        incr persistence_reads
        set row [expr {$persistence_reads == 2 ? "opaque fixture row\n" : ""}]
        set records [expr {$persistence_incomplete || $row ne {} ? 1 : 0}]
        set reply "Sys::Persistent Connections\n${row}Total records returned: $records\n"
    }
    append reply "\n__bigip_shell_status=0\n"
    return [dict create status 200 headers {Content-Type application/json} body [::json::write object \
        kind [::json::write string tm:util:bash:runstate] commandResult [::json::write string $reply]]]
}

proc ::adaptor_test::scoped_persistence_counts_use_the_protected_driver {} {
    variable persistence_reads 0
    variable persistence_scope {}
    variable persistence_incomplete 0
    variable persistence_moving 0
    set exchange [::bigip::Exchange new ::adaptor_test::persistence_reply -verify_tls 1]
    set connection [::bigip::Connection exchange $exchange]
    set shell [::bigip::Connection shell_over_rest $connection]
    set driver [::bigip::TmshDriver new $shell]
    set adaptor [::bigip::Adaptor open [dict create east-a $driver]]
    try {
        set device [$adaptor device east-a]
        set client {by client address {ip 192.0.2.10 route_domain 0}}
        set node {by node address {ip 2001:db8::1}}
        set member {by pool_member address {ip 2001:db8::1 route_domain 12} pool /Tenant/App/web port 8443}
        foreach {query selector records} [list $client {client-addr 192.0.2.10%0} 0 \
            $node {node-addr 2001:db8::1} 1 $member {pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443} 0] {
            set persistence_scope $selector
            set started [clock seconds]
            set count [$device persistence_count $query -timeout 5000]
            same [dict get $count records] $records records
            same [dict get $count device member] baseMac:02:00:00:00:00:01 member
            same [dict get $count device version] 21.1.0.4 version
            same [dict get $count device build] 0.0.3 build
            same [dict get $count query by] [dict get $query by] scope
            same [dict get $count query address ip] [dict get $query address ip] address
            set actualAddress [dict get $count query address]
            set expectedAddress [dict get $query address]
            if {[dict exists $expectedAddress route_domain]} {
                same [dict get $actualAddress route_domain] [dict get $expectedAddress route_domain] domain
            } else {
                same [dict exists $actualAddress route_domain] 0 "domain omitted"
            }
            set observed [dict get $count read_started_at secs_since_epoch]
            same [expr {$observed >= $started && $observed <= [clock seconds]}] 1 "read-start time"
        }
        set persistence_scope {client-addr 192.0.2.10%0}
        set persistence_incomplete 1
        refused {BIGIP INTEGRITY bigip.persistence.reply} {$device persistence_count $client}
        set persistence_incomplete 0
        set persistence_moving 1
        refused {BIGIP INTEGRITY bigip.device.identity-changed} {$device persistence_count $client}
        refused {BIGIP INVALID bigip.tcl.argument} {$device persistence_count [dict replace $member port 0]}
        refused {BIGIP INVALID bigip.tcl.argument} {$device persistence_count [dict replace $client port 443]}
        same $persistence_reads 5 "read count"
    } finally {
        foreach object [list $adaptor $driver $shell $connection $exchange] {$object destroy}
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
            set view [[$adaptor device east] load -kinds ltm/pool -timeout 10000]
            set pools [lsearch -all -inline -index 0 [dict keys [dict get [$view to_dict] objects]] ltm/pool]
            if {[llength $pools] == 0} {error "the archive has no pool"}
            same [dict get [$view to_dict] objects [lindex $pools 0] source] archive "source of an archive object"
        } finally {
            $adaptor destroy
        }
    }
}

proc ::adaptor_test::archive_passphrase {fixtures lookup} {
    variable archive_lookups
    variable archive_denied
    lappend archive_lookups [dict get $lookup location]
    if {$archive_denied} {error "private resolver message"}
    set file [open [file join $fixtures sample.passphrase] rb]
    try {
        return [read $file]
    } finally {
        close $file
    }
}

proc ::adaptor_test::load_archive_pool {adaptor authority} {
    set device [$adaptor device $authority]
    set key [$device ref ltm/pool /Common/web_pool]
    set view [$device load -keys [list $key] -timeout 60000]
    same [dict get [$view to_dict] objects $key presence] present "$authority presence"
}

proc ::adaptor_test::an_archive_resolves_its_passphrase_only_for_an_encrypted_read {root} {
    variable archive_lookups {}
    variable archive_denied 0
    set fixtures [file join [file dirname $root] bigip-archive-rs fixtures]
    if {[info exists ::env(BIGIP_ARCHIVE_FIXTURES)]} {set fixtures $::env(BIGIP_ARCHIVE_FIXTURES)}
    if {![file isdirectory $fixtures]} {
        puts "archive passphrase: skipped, the pinned archive fixture directory is absent"
        return
    }
    set file [open [file join $fixtures sample-encrypted.ucs] rb]
    set content [read $file]
    close $file
    set plain [::bigip::Connection file [file join $fixtures sample.ucs]]
    set encrypted [::bigip::Connection file [file join $fixtures sample-encrypted.ucs]]
    set bytes [::bigip::Connection bytes snapshot $content]
    set token [::bigip::SecretToken new archive-passphrase]
    set drivers [dict create \
        plain [::bigip::ArchiveDriver new $plain -format ucs -passphrase $token] \
        file [::bigip::ArchiveDriver new $encrypted -format ucs -passphrase $token] \
        bytes [::bigip::ArchiveDriver new $bytes -passphrase archive-passphrase] \
        later [::bigip::ArchiveDriver new $encrypted -passphrase $token] \
        wrong [::bigip::ArchiveDriver new $encrypted -format qkview -passphrase $token]]
    set adaptor [::bigip::Adaptor open $drivers \
        -providers [dict create secrets [list ::adaptor_test::archive_passphrase $fixtures]]]
    try {
        load_archive_pool $adaptor plain
        refused {BIGIP INVALID bigip.archive.format} {load_archive_pool $adaptor wrong}
        same $archive_lookups {} "lookups before an encrypted read"
        foreach authority {file bytes file} {load_archive_pool $adaptor $authority}
        same $archive_lookups [lrepeat 2 archive-passphrase] "lookups of the encrypted reads"
        set archive_denied 1
        if {![catch {load_archive_pool $adaptor later} message options]} {error "the denied read succeeded"}
        same [lindex [dict get $options -errorcode] 2] bigip.archive.decrypt "code of a denied read"
        if {[string match "*private resolver message*" "$message [dict get $options -errorcode]"]} {
            error "the error has the text of the resolver"
        }
        refused {BIGIP INVALID bigip.archive.format} {::bigip::ArchiveDriver new $plain -format zip}
    } finally {
        foreach object [list $adaptor {*}[dict values $drivers] $plain $encrypted $bytes $token] {$object destroy}
    }
}
