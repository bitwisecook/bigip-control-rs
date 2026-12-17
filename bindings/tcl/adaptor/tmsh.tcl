# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Reads any component through tmsh. The driver can use SSH or iControl REST, or it can be one
# that you write, but it cannot be an archive.
oo::define ::bigip::Adaptor method tmsh {query} {
    return [::bigip::_tmsh_output [my device tmsh_read tmsh_read_request \
        [dict create query [dict merge {action list} $query]]]]
}

# These methods change the device. They send each change one time. They do not read the
# objects before or after, and they do not save the configuration. To save it, run {verb save
# component {sys config}}.
#
# The mode `validate` finds the errors and changes nothing. The mode `apply` makes all the
# changes or none. The limit is the longest time for the change, in seconds. Over iControl
# REST, a request also has the limit of its connection.
#
# If the device does not confirm a change, the error code is {BIGIP TMSH delivery}. The
# delivery is `NotSent`, `Answered` if the device refused the change, or `MaybeDelivered` if
# the result is not known. Then read the objects before you send another change. If a secret
# is not available, the error code is {BIGIP SECRET reason}, and the device did not get the
# change.

# Runs one command, and returns the text that tmsh wrote.
oo::define ::bigip::Adaptor method tmsh_run {command {limit 30}} {
    my tmsh_change [dict create action run command $command] [list $command] $limit
}

# Runs a list of commands in one transaction. Each one must create, modify or delete one
# object.
oo::define ::bigip::Adaptor method tmsh_transaction {commands mode {limit 30}} {
    my tmsh_change [dict create action transaction commands $commands mode $mode] $commands $limit
    return
}

# Merges configuration text, such as the stanzas of an SCF. This is the way to send an iRule.
# Do not send a secret over iControl REST: the process list of the device shows the text for a
# short time.
oo::define ::bigip::Adaptor method tmsh_merge {configuration mode {limit 30}} {
    my tmsh_change [dict create action merge configuration $configuration mode $mode] {} $limit
    return
}

# Changes the text of one object, as the `edit` command of tmsh does. The command prefix gets
# the text without the default values, and returns the new text. It runs at the global level.
# If the text is the same, this sends nothing and returns 0. A merge does not remove a member
# of a list. Another user can change the object between the read and the merge.
oo::define ::bigip::Adaptor method tmsh_edit {component name mode command {limit 30}} {
    try {
        set output [my tmsh [dict create component $component name $name without_defaults true]]
    } on error {message} {
        return -code error -errorcode {BIGIP TMSH NotSent} $message
    }
    set current [dict get $output text]
    set text [uplevel #0 [list {*}$command $current]]
    if {$text eq $current} {return 0}
    my tmsh_merge $text $mode $limit
    return 1
}

oo::define ::bigip::Adaptor method tmsh_change {change commands limit} {
    ::bigip::_typed tmsh_change $change
    set tokens {}
    foreach command $commands {
        if {[dict exists $command arguments]} {
            set tokens [dict merge $tokens [::bigip::_tmsh_tokens [dict get $command arguments]]]
        }
    }
    set input [dict create change $change limit_seconds $limit]
    dict for {key token} $tokens {
        dict lappend input secrets [dict create token $token value [my driver_secret $token]]
    }
    # The error options of Tcl contain the arguments of the calls, and thus a value.
    if {[catch {my device tmsh_change tmsh_change_request $input} answer options]} {
        set code [dict get $options -errorcode]
        if {[lindex $code 0] eq "BIGIP"} {
            set delivery NotSent
            if {[dict exists [lindex $code 2] tmsh delivery]} {
                set delivery [dict get [lindex $code 2] tmsh delivery]
            }
        } else {
            set delivery [expr {[lrange $code 0 1] eq {POSIX ENOENT} ? "NotSent" : "MaybeDelivered"}]
        }
        return -code error -errorcode [list BIGIP TMSH $delivery] $answer
    }
    return [dict get $answer output]
}
oo::define ::bigip::Adaptor method driver_secret {token} {
    my variable driver
    return [::bigip::_driver_secret $driver $token]
}
oo::define ::bigip::Adaptor unexport tmsh_change driver_secret
