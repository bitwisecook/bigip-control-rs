# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The drivers over a connection. Give one driver, or a list of them in order, for each authority
# to `::bigip::Adaptor open`. A driver keeps its own copy of each connection and driver that it
# gets, so you can destroy them after. The adaptor takes a copy of each driver.
#
#   set https [::bigip::Connection https bigip.example:443 admin]
#   set rest [::bigip::RestDriver new $https -tmui [::bigip::TmuiDriver new $https]]
#   set adaptor [::bigip::Adaptor open [dict create bigip.example $rest] \
#       -providers [dict create credentials password_of]]
#
# -name gives a REST, tmsh, tmctl or archive driver another name, for the source of a field, errors and
# the journal. Without it, the name is the type of the driver, such as rest. Two drivers of a device
# cannot have the same name. A recovery needs the name that the run had. cache.tcl has the caches and
# the lists of drivers.
#
# A REST and a tmsh driver also have raw methods, which run one operation without an adaptor: no
# view, preview, journal or outcome. Each one takes these options:
#
#   -providers  As for `::bigip::Adaptor open`: `credentials` gives the password. A raw method does
#               not use the journal.
#   -timeout    The limit of the wait in milliseconds. 0 has no limit. After it, the operation starts
#               no other exchange, but a change that was sent can still occur.

# The handle of a driver of the native extension.
oo::class create ::bigip::adaptor::DriverHandle {
    superclass ::bigip::adaptor::Handle

    constructor {kind connection args} {
        package require bigip::native 1.0
        set carrier [::bigip::_handle_of $connection ::bigip::Connection connection]
        if {$kind eq "archive"} {
            next [::bigip::_adaptor driver_archive $carrier {*}$args]
        } else {
            next [::bigip::_adaptor driver $kind $carrier]
        }
    }
    method Invoke {operation shape input arguments} {
        tailcall ::bigip::_invoke [list invoke [my Handle]] $operation $shape $input $arguments
    }
    # Gives the driver the tmui driver of the same device, for the items that only the
    # Configuration utility writes.
    method Tmui {tmui} {
        my Native driver_tmui [::bigip::_handle_of $tmui ::bigip::TmuiDriver "tmui driver"]
    }
    method Name {name} {
        if {$name ne {}} {my Native driver_name $name}
    }
}

# The providers of the native extension, from the option -providers.
proc ::bigip::_providers {providers} {
    foreach key [dict keys $providers] {
        if {$key ni {journal secrets credentials}} {
            ::bigip::_invalid "unknown provider $key: use journal, secrets or credentials"
        }
    }
    if {[dict exists $providers credentials]} {
        dict set providers credentials [list ::bigip::_credentials [dict get $providers credentials]]
    }
    return $providers
}

# The password of an account from the credentials command of the program, as text.
proc ::bigip::_credentials {command authority account} {
    set password [uplevel #0 [list {*}$command $authority $account]]
    if {[info object isa typeof $password ::bigip::SecretValue]} {
        return [$password reveal]
    }
    return $password
}

# The native handles of a dictionary from an authority to its driver, or to its drivers in order.
proc ::bigip::_driver_handles {drivers} {
    return [dict map {authority value} $drivers {
        if {[llength $value] == 0} {::bigip::_invalid "$authority has no driver"}
        lmap driver $value {::bigip::_driver_handle $driver "a driver of $authority"}
    }]
}

# The native handle of a driver that an adaptor, a cache or a list can use.
proc ::bigip::_driver_handle {driver what} {
    foreach class {RestDriver TmshDriver TmctlDriver ArchiveDriver CachedDriver DriverList} {
        if {[info object isa typeof $driver ::bigip::$class]} {
            return [[info object namespace $driver]::my Handle]
        }
    }
    ::bigip::_invalid "$what is a RestDriver, TmshDriver, TmctlDriver, ArchiveDriver, CachedDriver or DriverList"
}

# Runs one raw operation. `target` is the native command and its driver or drivers. An input can
# have the value of a secret, and so can a wrong provider. Thus an error keeps only its message and its code.
proc ::bigip::_invoke {target operation shape input arguments} {
    try {
        set options [::bigip::_options $arguments {-providers {} -timeout 0}]
        set providers [dict remove [::bigip::_providers [dict get $options -providers]] journal]
        set tokens {}
        ::bigip::_pack [::bigip::_typed $shape $input] tokens
        return [::bigip::_native_reply [::bigip::_adaptor {*}$target $providers \
            [::bigip::_native_request $operation $tokens] [dict get $options -timeout]]]
    } on error {message failure} {
        ::bigip::_plain_error $failure $message
    }
}

# The iControl REST driver, for reads and writes. -tmui is a ::bigip::TmuiDriver.
oo::class create ::bigip::RestDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection args} {
        set options [::bigip::_options $args {-tmui {} -name {}}]
        next rest $connection
        my Name [dict get $options -name]
        if {[dict get $options -tmui] ne {}} {my Tmui [dict get $options -tmui]}
    }
}

# The tmsh driver, for reads and writes. -tmui is a ::bigip::TmuiDriver. -asm is a connection that
# carries the `/mgmt/tm/asm` routes, such as `::bigip::Connection asm_shell`. -shell is a shell
# connection of the same device, for ZoneRunner.
oo::class create ::bigip::TmshDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection args} {
        set options [::bigip::_options $args {-tmui {} -asm {} -shell {} -name {}}]
        next tmsh $connection
        my Name [dict get $options -name]
        if {[dict get $options -tmui] ne {}} {my Tmui [dict get $options -tmui]}
        foreach option {asm shell} {
            set carrier [dict get $options -$option]
            if {$carrier ne {}} {
                my Native driver_$option [::bigip::_handle_of $carrier ::bigip::Connection connection]
            }
        }
    }
}

# The tmctl statistics driver over a shell connection. Use with a REST or tmsh configuration driver.
oo::class create ::bigip::TmctlDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection args} {
        set options [::bigip::_options $args {-name {}}]
        next tmctl $connection
        my Name [dict get $options -name]
    }
}

# The archive driver (UCS, SCF or QKView) over a file or bytes: read-only. -format is scf, ucs or
# qkview, and without it the driver infers the format. -passphrase is the token of an encrypted
# UCS, a ::bigip::SecretToken or the name of a secret. The resolver of the providers gives its value
# for each read that needs it.
oo::class create ::bigip::ArchiveDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection args} {
        set options [::bigip::_options $args {-format {} -passphrase {} -name {}}]
        set token [dict get $options -passphrase]
        if {[info object isa object $token] && [info object isa typeof $token ::bigip::SecretToken]} {
            set token [list [$token secret] [$token source] [$token version]]
        } else {
            set token [list $token {} {}]
        }
        next archive $connection [dict get $options -format] {*}$token
        my Name [dict get $options -name]
    }
}

# The tmui driver over an HTTPS connection. It is only the -tmui option of a REST or tmsh driver.
oo::class create ::bigip::TmuiDriver {
    superclass ::bigip::adaptor::DriverHandle

    constructor {connection} {
        next tmui $connection
    }
}
