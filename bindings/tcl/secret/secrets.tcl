# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Causes an error in the caller of the calling procedure. Tcl would otherwise put the
# arguments of that procedure in the error stack, and a command prefix can contain a value.
proc ::bigip::_secret_error {reason message} {
    return -level 2 -code error -errorcode [list BIGIP SECRET $reason] -errorstack {} $message
}

# Causes an error in the caller of the calling procedure, with the message and the code of an
# error. Its error stack and its trace are not kept, because they can show the arguments of
# each procedure that the error passed through, such as the settings of a driver.
proc ::bigip::_settings_error {options message} {
    return -level 2 -code error -errorcode [dict get $options -errorcode] -errorstack {} \
        -errorinfo $message $message
}

# The settings of a Driver object, for the input of an operation. Settings that are already a
# dictionary stay as they are.
proc ::bigip::_settings {driver} {
    if {[info object isa typeof $driver ::bigip::Driver]} {
        return [[info object namespace $driver]::my Settings]
    }
    return $driver
}

proc ::bigip::_check_token {token} {
    if {![info object isa typeof $token ::bigip::SecretToken]} {
        return -level 2 -code error "expected a SecretToken object"
    }
}

# Says which secret a field uses. Use it as a typed value in a plan, in place of the
# secret. Without a `source` option, the text is a name that the resolver or the map of the
# agent knows. With one, the text is a location in that source, such as
# kv/shop/probe#password. The other option is `version`.
oo::class create ::bigip::SecretToken {
    superclass ::bigip::Configuration
    variable token

    constructor {secret {options {}}} {
        foreach name [dict keys $options] {
            if {$name ni {source version}} {
                error "unknown option of a secret token: $name"
            }
        }
        set token [dict merge $options [dict create secret $secret]]
        next [dict map {name text} $token {::bigip::value text $text}]
    }
    method secret {} {return [dict get $token secret]}
    method source {} {return [expr {[dict exists $token source] ? [dict get $token source] : {}}]}
    method version {} {return [expr {[dict exists $token version] ? [dict get $token version] : {}}]}
    method text {} {
        set text [my secret]
        if {[dict exists $token source]} {append text " in [my source]"}
        if {[dict exists $token version]} {append text " version [my version]"}
        return $text
    }
}

# Where an agent gets each secret, and which application can use it. The constructor reads
# TOML text. You maintain the map on the agent, and it has no secret value.
oo::class create ::bigip::SecretMap {
    superclass ::bigip::Layer
    variable text fields

    constructor {toml {connection {}}} {
        next $connection
        set text $toml
        set fields [my call secret_map text $text]
    }
    method text {} {return $text}

    # A dictionary from the name of each source to its kind.
    method sources {} {
        return [dict map {name source} [dict get $fields sources] {dict get $source kind}]
    }

    # The names that a token can use without a source.
    method names {} {return [dict keys [dict get $fields secrets]]}

    # Returns the lookup that a resolver gets for a token. This does not connect to the
    # source. A refusal has the error code {BIGIP SECRET reason}.
    method lookup {application token} {
        ::bigip::_check_token $token
        set answer [lindex [my call secret_lookup secret_lookup \
            [dict create map [self] application $application tokens [list $token]]] 0]
        if {[dict exists $answer refusal]} {
            set refusal [dict get $answer refusal]
            ::bigip::_secret_error [dict get $refusal reason] [dict get $refusal message]
        }
        set lookup [dict get $answer lookup]
        if {[dict get $lookup version] eq "null"} {dict set lookup version {}}
        return $lookup
    }
}

# A resolver is a command prefix. The driver adds a lookup, calls the command at the global
# level, and uses its result as the value. The lookup is a dictionary:
#
#   location     Where the secret is, such as its path in a store or its name.
#   source       The name of the source in the token or in the map.
#   version      The version to get. If it is empty, the store selects it.
#   kind         The kind of the source in the map, such as vault.
#   settings     A dictionary with the other fields of the source, such as its address.
#   application  The application that uses the secret.
#
# Without a SecretMap, the location is the text of the token, and the last three are empty.
# If the store does not have the secret, the command must throw {BIGIP SECRET not_found},
# because an empty string is a value. Any other error says that the store cannot answer.
#
# Returns the value for a token. Other errors of the resolver stay out of the message and
# the error options, because they can contain a value.
proc ::bigip::_resolve {resolver lookup token} {
    set status [catch {uplevel #0 [list {*}$resolver $lookup]} value options]
    if {$status} {
        set code [expr {$status == 1 ? [dict get $options -errorcode] : {}}]
        lassign $code library kind reason
        if {$library ne "BIGIP" || $kind ne "SECRET"} {
            _secret_error resolver_failed "the secret resolver failed for [$token text]"
        }
        if {$reason eq "not_found"} {
            _secret_error not_found "the secret resolver does not have [$token text]"
        }
        # An agent is also a resolver, and its error already has a reason.
        _secret_error $reason $value
    }
    if {$value eq {} || [string match {$M$*} $value]} {
        _secret_error invalid_value "the value for [$token text] is empty or starts with \$M\$"
    }
    return $value
}

# Returns the value for a token with the resolver of a driver.
proc ::bigip::_driver_secret {driver token} {
    set resolver [$driver secrets]
    if {$resolver eq {}} {
        _secret_error no_resolver "[$token text] needs a driver with a secret resolver"
    }
    return [_resolve $resolver [dict create location [$token secret] source [$token source] \
        version [$token version] kind {} settings {} application {}] $token]
}

# To ignore the version would write a different value without a message.
proc ::bigip::_refuse_version {lookup} {
    if {[dict get $lookup version] ne {}} {error "this resolver has no versions"}
}

proc ::bigip::_not_found {} {
    _secret_error not_found "the resolver does not have the secret"
}

proc ::bigip::_variable_name {prefix location} {
    return $prefix[string toupper [regsub -all {[^A-Za-z0-9]} $location _]]
}

# Returns a resolver for the environment variables of the program. The secret
# checkout-probe is in CHECKOUT_PROBE, and kv/shop/api#key is in KV_SHOP_API_KEY. The
# prefix, such as BIGIP_, goes in front of each name. Use one if a person that you do not
# trust can write the tokens.
#
# Tcl reads the environment with the encoding of the system. If a value has characters that
# are not ASCII, the program must have a UTF-8 locale.
proc ::bigip::EnvSecretResolver {{prefix {}}} {
    return [list ::bigip::_env_secret $prefix]
}

proc ::bigip::_env_secret {prefix lookup} {
    _refuse_version $lookup
    set name [_variable_name $prefix [dict get $lookup location]]
    if {![info exists ::env($name)]} _not_found
    return $::env($name)
}

# Returns a resolver for a .env file. The names are the same as for EnvSecretResolver. It
# reads the file for each secret. Make sure that only your account can read it.
#
# A line is NAME=value, also after `export`. A # starts a comment at the start of a line or
# after a space. Text in ' is used as it is. Text in " can have \n, \r, \t, \", \\ and \$. A
# $ has no special meaning, and a value is always on one line. The last line with a name
# wins.
proc ::bigip::DotEnvSecretResolver {{path .env} {prefix {}}} {
    return [list ::bigip::_dotenv_secret $path $prefix]
}

proc ::bigip::_dotenv_secret {path prefix lookup} {
    _refuse_version $lookup
    return [_file_secret $path [_variable_name $prefix [dict get $lookup location]] _dotenv_pair]
}

# Returns a resolver for a file with one name=value on each line. The name is the exact text
# of the token, such as checkout-probe or kv/shop/api#key. The value is all the text after
# the first =, without the spaces at its start and end. Quotes have no special meaning. An
# empty line and a line that starts with # have no effect. The last line with a name wins.
#
# It reads the file for each secret. Make sure that only your account can read it.
proc ::bigip::KeyValueSecretResolver {path} {
    return [list ::bigip::_key_value_secret $path]
}

proc ::bigip::_key_value_secret {path lookup} {
    _refuse_version $lookup
    return [_file_secret $path [dict get $lookup location] _key_value_pair]
}

# Returns a resolver for the arguments of the program. They stay in a global or namespace
# variable, which is ::argv by default, so that the resolver does not show them.
#
# The argument is --secret NAME=VALUE or --secret=NAME=VALUE. The name is the exact text of
# the token. The last argument with a name wins, and -- ends the arguments that this reads.
# An argument that is not correct causes an error.
#
# Other users of the computer can see the arguments of a program, and a shell can keep them
# in its history. Use this for a test, and a file or a store for other work.
proc ::bigip::ArgumentSecretResolver {{variable ::argv}} {
    _argument_secrets $variable
    return [list ::bigip::_argument_secret $variable]
}

proc ::bigip::_argument_secret {variable lookup} {
    _refuse_version $lookup
    set secrets [_argument_secrets $variable]
    set location [dict get $lookup location]
    if {![dict exists $secrets $location]} _not_found
    return [dict get $secrets $location]
}

proc ::bigip::_argument_secrets {variable} {
    upvar #0 $variable arguments
    set secrets {}
    for {set index 0} {$index < [llength $arguments]} {incr index} {
        set argument [lindex $arguments $index]
        switch -glob -- $argument {
            -- {break}
            --secret {set argument [lindex $arguments [incr index]]}
            --secret=* {set argument [string range $argument 9 end]}
            default {continue}
        }
        if {![regexp {^([^=]+)=(.*)$} $argument -> name value]} {
            error "an argument after --secret must have the form NAME=VALUE"
        }
        dict set secrets $name $value
    }
    return $secrets
}

# Returns a resolver that asks other resolvers in order, and gives the first value. It asks
# the next one only if a resolver does not have the secret. A resolver that fails stops the
# search, because the next one can have an old value.
proc ::bigip::ChainSecretResolver {args} {
    return [list ::bigip::_chain_secret $args]
}

proc ::bigip::_chain_secret {resolvers lookup} {
    foreach resolver $resolvers {
        try {
            return [uplevel #0 [list {*}$resolver $lookup]]
        } trap {BIGIP SECRET not_found} {} {}
    }
    _not_found
}

# Returns the last value for a name in a file. The command gets a line, and returns a list
# of the name and the value. Each line must be correct.
proc ::bigip::_file_secret {path wanted command} {
    set file [open $path rb]
    try {
        set bytes [read $file]
    } finally {
        close $file
    }
    set text [encoding convertfrom utf-8 $bytes]
    if {[encoding convertto utf-8 $text] ne $bytes} {error "the file is not UTF-8 text"}
    foreach line [split $text \n] {
        incr number
        set line [string trim $line]
        if {$line eq {} || [string match #* $line]} {continue}
        set pair [$command $line]
        if {[lindex $pair 0] eq {}} {error "line $number is not a name, = and a value"}
        if {[lindex $pair 0] eq $wanted} {set found [lindex $pair 1]}
    }
    if {![info exists found]} _not_found
    return $found
}

proc ::bigip::_key_value_pair {line} {
    if {![regexp {^([^=]*)=(.*)$} $line -> name value]} {return {}}
    return [list [string trimright $name] [string trim $value]]
}

proc ::bigip::_dotenv_pair {line} {
    lassign [_key_value_pair [regsub {^export } $line {}]] name text
    switch -glob -- $text {
        '* {
            if {![regexp {^'([^']*)'\s*(?:#.*)?$} $text -> value]} {return {}}
        }
        \"* {
            if {![regexp {^"((?:[^"\\]|\\.)*)"\s*(?:#.*)?$} $text -> value]} {return {}}
            set value [string map {\\n \n \\r \r \\t \t \\\" \" \\\\ \\ \\$ $} $value]
        }
        default {set value [string trimright [regsub {(?:^|\s)#.*} $text {}]]}
    }
    return [list $name $value]
}

# The value of one secret. Destroy the object after the write. Tcl cannot overwrite the
# memory, so the value stays there until Tcl uses the memory again.
oo::class create ::bigip::SecretValue {
    variable value

    constructor {secret} {set value $secret}
    method reveal {} {return $value}
    method length {} {return [string length $value]}
}

# A SecretMap with a resolver for each kind of source, in a dictionary. Use it in an agent
# that serves the plans of more than one application. The map gives a name to each secret,
# and says which application can use it. Then give the driver the resolver for one
# application:
#
#   set agent [::bigip::SecretAgent new $map [dict create vault [list vault_secret $tokenFile]]]
#   $agent check shop $token
#   set driver [::bigip::IControlRest new $options -secrets [$agent for_application shop]]
#
# A failure has the error code {BIGIP SECRET reason}.
oo::class create ::bigip::SecretAgent {
    superclass ::bigip::Owned
    variable secrets resolvers

    constructor {map commands} {
        set secrets $map
        set resolvers $commands
    }
    method map {} {return $secrets}

    # Returns the resolver for the driver that writes for one application. It is correct
    # until you destroy the agent. If the resolver of the source does not have the secret, a
    # chain asks the next resolver. Each other error stops the chain.
    method for_application {application} {
        return [list [namespace which my] supply $application]
    }

    # Makes sure that the agent can supply a secret now. This gets the value and discards
    # it, because only a read shows that the source gives the secret.
    method check {application token} {
        my resolve $application $token
        return
    }

    # Returns a SecretValue. A driver with a resolver from `for_application` gets the value
    # itself.
    method get {application token} {
        return [my own ::bigip::SecretValue [my resolve $application $token]]
    }

    # Runs a script with a SecretValue in a variable, and destroys the value at the end.
    method with {application token variable script} {
        upvar 1 $variable value
        set value [my get $application $token]
        set object $value
        try {
            uplevel 1 $script
        } finally {
            $object destroy
            unset -nocomplain value
        }
    }

    method resolve {application token} {
        set lookup [$secrets lookup $application $token]
        set kind [dict get $lookup kind]
        if {![dict exists $resolvers $kind]} {
            ::bigip::_secret_error no_resolver "[$token text] needs a secret resolver for the kind $kind"
        }
        return [::bigip::_resolve [dict get $resolvers $kind] $lookup $token]
    }

    method supply {application lookup} {
        set options [dict filter $lookup script {name value} {
            expr {$name in {source version} && $value ne {}}
        }]
        set token [::bigip::SecretToken new [dict get $lookup location] $options]
        try {
            return [my resolve $application $token]
        } finally {
            $token destroy
        }
    }
    unexport resolve supply
}
