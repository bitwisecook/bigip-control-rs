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
    dict set shapes tmsh_read_request {driver driver query tmsh_query}
    dict set shapes tmsh_change_request {driver driver change tmsh_change limit_seconds number \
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
