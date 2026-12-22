# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# An exchange that you write, with your own HTTP client. It is a command prefix. The library
# makes each request, and decodes and checks each answer. The exchange adds the credentials.
# Give it to `::bigip::Connection exchange`, and give the connection to a `::bigip::RestDriver`.
#
# The command gets one more argument, sends the request one time, and returns the answer
# with any status. It runs at the global level. The request is a dictionary:
#
#   method   The HTTP method.
#   target   The path and the query, without the host.
#   headers  A list of names and values, as for the package http.
#   body     The bytes to send. They can contain the value of a secret, so do not log them.
#
# Give the option `-verify_tls 1` if the command verifies the certificate of the appliance.
# The library sends a secret only through an exchange that does, because another host could
# read it.
#
# The answer is a dictionary with the `status`, the `headers` and the `body`. The body is
# bytes, so do not decode it. Without headers or a body, you can omit the two fields.
#
# If the command causes an error, the library reports that the result is not known. The
# text of that error stays out of the message and the error options, because it can repeat
# the request. The method `failure` returns it.
oo::class create ::bigip::Exchange {
    variable sender failure verifies

    constructor {command args} {
        set verifies [dict get [::bigip::_options $args {-verify_tls 0}] -verify_tls]
        if {![string is boolean -strict $verifies]} {::bigip::_invalid "-verify_tls takes a Boolean"}
        set verifies [expr {$verifies ? 1 : 0}]
        set sender $command
        set failure {}
    }

    method verify_tls {} {return $verifies}

    # Returns the message and the error options of the last request, or an empty list if it
    # had an answer. They can contain the value of a secret, so do not log them.
    method failure {} {return $failure}

    # Returns the answer as a dictionary, for a connection of the native package, which checks
    # it. An error goes up with its options, so a cancel of the interpreter stays a cancel.
    method Reply {request} {
        set failure {}
        try {
            return [uplevel #0 [list {*}$sender $request]]
        } on error {message options} {
            set failure [list $message $options]
            return -options $options $message
        }
    }
}
