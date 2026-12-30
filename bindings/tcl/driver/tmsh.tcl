# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# tmsh, the command line of BIG-IP. A query reads any component, and a command changes the
# device. Each one is a dictionary.
#
# The fields of a query are:
#
#   action            `list` reads configuration, and all properties if there are no
#                     arguments. `show` reads the state or the statistics, with exact
#                     numbers. `help` reads the manual page. If you omit it, it is `list`.
#   component         For example {ltm pool}, a module such as ltm, or / for all modules.
#   folder            Only the objects in this folder and in the folders below it.
#   name              Only this object. The library refuses a pattern here.
#   pattern           Only the objects with a name that agrees, such as /Common/web*.
#   arguments         For example the names of properties. See below.
#   without_defaults  A boolean. If true, the output does not have each setting with its
#                     default value, as a saved configuration does.
#
# Without a name and a pattern, a query reads the objects in all folders.
#
# The fields of a command are:
#
#   verb       cp, create, delete, generate, install, load, modify, mv, publish,
#              reset-stats, restart, revoke, run, save, send-mail, start, stop, uninstall,
#              reboot, shutdown or save-to-file. The device decides if a component accepts
#              it. The last three have no component.
#   component  As in a query.
#   name       Only this object. The library refuses a name that can select more than one.
#   pattern    Each object of one folder with a name that agrees, such as /Common/web*.
#   arguments  What follows the name. See below.
#   query      For save-to-file, the query. It writes its output to a new file in /shared.
#   file       For save-to-file, the name of the file, without a folder.
#
# The arguments are a list of kinds and values. Thus text from another program cannot
# become a block:
#
#   word text        One name, option or value. The library adds the necessary quotes.
#   words list       More than one word.
#   block arguments  A list or a group of settings, which tmsh has in braces.
#   secret token     The place for a SecretToken, after an option such as password. Only SSH
#                    permits it.
#
# For example, this adds a member to a pool:
#
#   words {members add} block {word 192.0.2.1:80 block {words {description {web server 1}}}}
namespace eval ::bigip {
    dict set shapes tmsh_query {action text component text folder text name text pattern text \
        arguments tmsh_arguments without_defaults bool}
    dict set shapes tmsh_command {verb text component text name text pattern text \
        arguments tmsh_arguments query tmsh_query file text}
    dict set shapes tmsh_change {action text command tmsh_command commands {list tmsh_command} \
        configuration text mode text}
    dict set shapes tmsh_secret {token json value text}
    dict set shapes tcp_identity {member text version text build text}
    dict set shapes tcp_endpoint {ip text route_domain uint port uint}
    dict set shapes tcp_owner {group text local text members {list text}}
    dict set shapes tcp_scope {kind text owner tcp_owner virtual_server text virtual_address text}
    dict set shapes tcp_request {expected tcp_identity client tcp_endpoint listener tcp_endpoint scope tcp_scope}
    dict set shapes tls_listener_target {endpoint text verificationName text sni text vantage text \
        scopeRevision text timeoutMs uint}
    dict set shapes tls_listener_handshake_review {target tls_listener_target trustRootsSHA256 text \
        leafSHA256 text notBeforeUnixNs text notAfterUnixNs text}
    dict set shapes tls_listener_binding {virtualServer text virtualAddress text owner tcp_owner}
    dict set shapes tls_listener_review {expected tcp_identity routeDomain uint listener tls_listener_binding \
        handshake tls_listener_handshake_review}
    dict set shapes tls_listener_request {review tls_listener_review caPem text}
    dict set shapes tmsh_read_request {query tmsh_query}
    dict set shapes tmsh_change_request {change tmsh_change limit_seconds number \
        secrets {list tmsh_secret}}
}

proc ::bigip::_tmsh_arguments {arguments} {
    if {[llength $arguments] % 2} {error "tmsh arguments need a kind and a value"}
    set nodes {}
    foreach {kind value} $arguments {
        switch -- $kind {
            word {lappend nodes [list 1 $value]}
            words {lappend nodes {*}[lmap word $value {list 1 $word}]}
            block {lappend nodes [_tmsh_arguments $value]}
            secret {
                _check_token $value
                lappend nodes [_typed json $value]
            }
            default {error "a tmsh argument is a word, words, a block or a secret, and not: $kind"}
        }
    }
    return [list 5 $nodes]
}

# Returns the SecretToken objects in the arguments, with the text of each as its key.
proc ::bigip::_tmsh_tokens {arguments} {
    set tokens {}
    foreach {kind value} $arguments {
        switch -- $kind {
            block {set tokens [dict merge $tokens [_tmsh_tokens $value]]}
            secret {dict set tokens [list [$value secret] [$value source] [$value version]] $value}
        }
    }
    return $tokens
}

# Returns an output as a dictionary that a person can read:
#
#   text      The text as tmsh wrote it, without the warnings.
#   warnings  A list, for example that a component is deprecated.
#   options   The options that the library added and the component accepted. Without `raw`,
#             tmsh can round a number.
#   entries   A list with a dictionary for each object. If the text is a table or other text,
#             there is no such key.
#
# An entry has the `header`, such as {ltm pool web}, the `name` with its folder if the object
# has one, the `body`, and the `settings`. These are names and values in their order. For an
# iRule, the body is its source, and it has no settings.
proc ::bigip::_tmsh_output {output} {
    if {[dict get $output entries] eq "null"} {return [dict remove $output entries]}
    dict set output entries [lmap entry [dict get $output entries] {
        # An object can have the name null.
        if {[dict get $entry name] eq "null" && ![string match {*null} [dict get $entry header]]} {
            dict unset entry name
        }
        dict set entry settings [concat {*}[dict get $entry settings]]
    }]
    return $output
}

# Reads any component. The options are those of a raw method.
oo::define ::bigip::TmshDriver method read {query args} {
    return [::bigip::_tmsh_output [my Invoke tmsh_read tmsh_read_request \
        [dict create query [dict merge {action list} $query]] $args]]
}

# Encodes an exact endpoint without resolving a hostname or inferring its route domain.
proc ::bigip::_tcp_endpoint {endpoint} {
    if {![info object isa typeof $endpoint ::bigip::Endpoint]} {
        ::bigip::_invalid "TCP evidence requires a ::bigip::Endpoint"
    }
    set port [$endpoint port]
    set domain [$endpoint route_domain]
    set ip [$endpoint ip]
    if {$ip eq {} || [$endpoint folder] ne {} || $domain eq {} || $port eq {} || $port == 0} {
        ::bigip::_invalid "a TCP endpoint requires a literal unqualified IP address, port and explicit route domain"
    }
    return [dict create ip $ip route_domain $domain port $port]
}

# Reads an exact client-side tuple with physical member verification and optional ownership
# or listener checks. The request keeps the raw method timeout and credential semantics.
oo::define ::bigip::TmshDriver method tcp_connection {expected client listener args} {
    set options [::bigip::_options $args {-scope {kind exact} -providers {} -timeout 0}]
    set query [dict create expected $expected client [::bigip::_tcp_endpoint $client] \
        listener [::bigip::_tcp_endpoint $listener] scope [dict get $options -scope]]
    return [::bigip::_tcp_sample [my Invoke tmsh_tcp_connection tcp_request $query [dict remove $options -scope]]]
}

proc ::bigip::_tcp_sample {sample} {
    if {[dict get $sample result match] eq "unique"} {
        foreach field {translated_source origin} {
            if {[dict get $sample result connection $field] eq "null"} {
                dict unset sample result connection $field
            }
        }
    }
    return $sample
}

# Keeps the verified TLS socket open through the exact native listener read.
# The review supplies identity, explicit trust and a start window in Unix nanoseconds.
oo::define ::bigip::TmshDriver method observe_tls_listener {expected scope endpoint verification_name args} {
    set options [::bigip::_options $args {-sni named -ca_pem {} -timeout 3000 -providers {} \
        -vantage {} -scope_revision {} -route_domain {} -trust_roots_sha256 {} -leaf_sha256 {} \
        -not_before_ns {} -not_after_ns {}}]
    switch -exact -- [dict get $options -sni] {
        named {set sni send}
        omit {set sni omit}
        default {::bigip::_invalid "TLS SNI mode must be named or omit"}
    }
    foreach key [dict keys $scope] {
        if {$key ni {kind virtual_server virtual_address owner}} {
            ::bigip::_invalid "unknown TLS listener scope field $key"
        }
    }
    if {[dict exists $scope kind] && [dict get $scope kind] ne "listener"} {
        ::bigip::_invalid "TLS attribution requires a listener scope"
    }
    set target [dict create endpoint $endpoint verificationName $verification_name sni $sni \
        vantage [dict get $options -vantage] scopeRevision [dict get $options -scope_revision] \
        timeoutMs [dict get $options -timeout]]
    set handshake [dict create target $target \
        trustRootsSHA256 [binary encode hex [dict get $options -trust_roots_sha256]] \
        notBeforeUnixNs [dict get $options -not_before_ns] notAfterUnixNs [dict get $options -not_after_ns]]
    if {[dict get $options -leaf_sha256] ne {}} {
        dict set handshake leafSHA256 [binary encode hex [dict get $options -leaf_sha256]]
    }
    set listener [dict create virtualServer [dict get $scope virtual_server] \
        virtualAddress [dict get $scope virtual_address]]
    if {[dict exists $scope owner]} {dict set listener owner [dict get $scope owner]}
    set review [dict create expected $expected listener $listener handshake $handshake \
        routeDomain [dict get $options -route_domain]]
    set request [dict create review $review caPem [dict get $options -ca_pem]]
    set receipt [my Invoke tmsh_tls_listener_receipt tls_listener_request $request \
        [dict create -providers [dict get $options -providers] -timeout 0]]
    set observed [dict get $receipt handshake]
    set started [dict get $observed startedAtUnixNs]
    set handshake [dict create endpoint $endpoint verification_name $verification_name \
        sni [dict get $options -sni] started_at [dict create seconds [expr {$started / 1000000000}] \
            nanoseconds [expr {$started % 1000000000}]] \
        trust_roots_sha256 [binary decode hex [dict get $observed trustRootsSHA256]] \
        leaf_der [binary decode hex [dict get $observed leafDER]]]
    return [dict create handshake $handshake local [dict get $observed local] peer [dict get $observed peer] \
        listener $scope route_domain [dict get $receipt routeDomain] vantage [dict get $target vantage] \
        scope_revision [dict get $target scopeRevision] sample [::bigip::_tcp_sample [dict get $receipt sample]]]
}

# Returns a TmshWriter for the device of the driver. It opens no connection. -limit is the longest
# time for a change on the device, in seconds. Over iControl REST, a request also has the limit of
# its connection.
oo::define ::bigip::TmshDriver method writer {args} {
    set options [::bigip::_options $args {-providers {} -limit 30}]
    return [my own ::bigip::TmshWriter [self] [dict get $options -providers] [dict get $options -limit]]
}

# Changes the device. It sends each change one time. It does not read the objects before or after,
# and it does not save the configuration. To save it, run {verb save component {sys config}}.
#
# The mode `validate` finds the errors and changes nothing. The mode `apply` makes all the changes
# or none. Each method takes -timeout, the limit of the wait in milliseconds.
#
# In an error, the field `delivery` of the -errorcode says how far the change came: `not-sent`,
# `answered` if the device refused it, or `maybe-delivered` if the result is not known. Then read
# the objects before you send another change. The value of each secret comes from the `secrets` of
# the providers. If one is not available, the error code is {BIGIP SECRET reason}, and the device
# did not get the change.
oo::class create ::bigip::TmshWriter {
    superclass ::bigip::Owned
    variable driver providers limit

    constructor {source resources seconds} {
        set driver $source
        set providers $resources
        set limit $seconds
    }

    # Runs one command, and returns the text that tmsh wrote.
    method run {command args} {
        return [my Change [dict create action run command $command] [list $command] $args]
    }

    # Runs a list of commands in one transaction. Each one must create, modify or delete one
    # object.
    method transaction {commands mode args} {
        my Change [dict create action transaction commands $commands mode $mode] $commands $args
        return
    }

    # Merges configuration text, such as the stanzas of an SCF. This is the way to send an iRule.
    # Do not send a secret over iControl REST: the process list of the device shows the text for a
    # short time.
    method merge {configuration mode args} {
        my Change [dict create action merge configuration $configuration mode $mode] {} $args
        return
    }

    # Changes the text of one object, as the `edit` command of tmsh does. The command prefix gets
    # the text without the default values, and returns the new text. It runs at the global level.
    # If the text is the same, this sends nothing and returns 0. A merge does not remove a member
    # of a list. Another user can change the object between the read and the merge.
    method edit {component name mode command args} {
        set query [dict create component $component name $name without_defaults true]
        set current [dict get [$driver read $query -providers $providers {*}$args] text]
        set text [uplevel #0 [list {*}$command $current]]
        if {$text eq $current} {return 0}
        my merge $text $mode {*}$args
        return 1
    }

    method Change {change commands arguments} {
        set timeout [dict get [::bigip::_options $arguments {-timeout 0}] -timeout]
        ::bigip::_typed tmsh_change $change
        set tokens {}
        foreach command $commands {
            if {[dict exists $command arguments]} {
                set tokens [dict merge $tokens [::bigip::_tmsh_tokens [dict get $command arguments]]]
            }
        }
        set input [dict create change $change limit_seconds $limit]
        dict for {key token} $tokens {
            dict lappend input secrets [dict create token $token \
                value [::bigip::_provider_secret $providers $token]]
        }
        try {
            set answer [[info object namespace $driver]::my Invoke tmsh_change tmsh_change_request $input \
                [list -providers $providers -timeout $timeout]]
        } on error {message options} {
            ::bigip::_plain_error $options $message
        }
        return [dict get $answer output]
    }
}
