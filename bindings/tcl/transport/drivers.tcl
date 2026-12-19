# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

oo::class create ::bigip::Driver {
    variable settings resolver

    # The options are pairs. `-secrets` is the resolver for the `write_secret` method of an
    # adaptor, which is a command prefix.
    constructor {configuration args} {
        set settings $configuration
        set resolver {}
        if {[llength $args] % 2} {error "driver options require values"}
        foreach {option value} $args {
            if {$option ne "-secrets"} {error "unknown driver option: $option"}
            set resolver $value
        }
    }

    # Returns the settings without the password and the passphrase.
    method configuration {} {
        return [dict remove $settings password passphrase]
    }
    # The full settings. Only ::bigip::_settings calls it, for the input of an operation.
    method Settings {} {
        return $settings
    }
    method secrets {} {
        return $resolver
    }

    # Only a driver that you write has a command.
    method command {} {}
    # True if the command of the driver verifies the certificate of the appliance.
    method verify_tls {} {return 0}
}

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
#
# An estate and the method `apply_declared` of an adaptor need a driver of the library.
oo::class create ::bigip::Exchange {
    superclass ::bigip::Driver
    variable sender failure verifies

    constructor {command args} {
        set verifies 0
        set options {}
        if {[llength $args] % 2} {error "exchange options require values"}
        foreach {option value} $args {
            if {$option eq "-verify_tls"} {
                if {![string is boolean -strict $value]} {error "-verify_tls requires a Boolean value"}
                set verifies [expr {$value ? 1 : 0}]
            } else {
                lappend options $option $value
            }
        }
        next {} {*}$options
        set sender $command
        set failure {}
    }

    method verify_tls {} {return $verifies}

    method configuration {} {
        return -code error -errorcode {BIGIP invalid_request} \
            "an estate and apply_declared need a driver of the library"
    }
    method Settings {} {
        my configuration
    }
    method command {} {return [list [self] send]}

    # Returns the message and the error options of the last request, or an empty list if it
    # had an answer. They can contain the value of a secret, so do not log them.
    method failure {} {return $failure}

    # Returns the answer in the form for send_request in native/bigip.c.
    method send {request} {
        set failure {}
        if {![catch {uplevel #0 [list {*}$sender $request]} answer options] &&
            ![catch {::bigip::_answer $answer} answer options]} {
            return $answer
        }
        set failure [list $answer $options]
        error "the command of the exchange failed"
    }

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

proc ::bigip::_answer {answer} {
    set answer [dict merge {headers {} body {}} $answer]
    set status [dict get $answer status]
    set headers [dict get $answer headers]
    set body [dict get $answer body]
    if {![regexp {^[1-9][0-9]{2}$} $status]} {error "the status is not an HTTP status"}
    if {[regexp {[^\u0000-\u00ff]} $body]} {error "the body is not bytes"}
    if {[llength $headers] % 2} {error "a header has no value"}
    return [list [list 1 $status] [list 8 $body] {*}[lmap text $headers {list 1 $text}]]
}

oo::class create ::bigip::IControlRest {
    superclass ::bigip::Driver

    constructor {configuration args} {
        next [dict replace $configuration kind rest] {*}$args
    }
}

oo::class create ::bigip::TMSH {
    superclass ::bigip::Driver

    # The options can follow a transport, which is `ssh` by default.
    constructor {configuration args} {
        set transport ssh
        if {[llength $args] % 2} {set args [lassign $args transport]}
        switch -- $transport {
            ssh {next [dict replace $configuration kind ssh] {*}$args}
            rest {next [dict replace $configuration kind rest tmsh true] {*}$args}
            default {error "unknown tmsh carrier: $transport"}
        }
    }
}

oo::class create ::bigip::Archive {
    superclass ::bigip::Driver

    constructor {format path {options {}}} {
        next [dict replace $options kind archive format $format path $path]
    }
}

foreach format {SCF UCS QKView} {
    oo::class create ::bigip::$format {
        superclass ::bigip::Archive
    }
    oo::define ::bigip::$format constructor {path {options {}}} \
        [format {next %s $path $options} [string tolower $format]]
}
unset format
