# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# An open adaptor.
oo::class create ::bigip::adaptor::Adaptor {
    superclass ::bigip::adaptor::Handle
    variable devices

    # Opens an adaptor. `drivers` is a dictionary from an authority to its driver, or to a list of
    # drivers in order: a ::bigip::RestDriver, a ::bigip::TmshDriver or a ::bigip::ArchiveDriver, or a
    # ::bigip::CachedDriver or a ::bigip::DriverList of them.
    # A read uses the next driver only when the one before it did not send. A write goes through
    # the first driver that carries the whole change. When no driver does, it runs as ordered
    # groups, which need accept_ordered. More than one driver for an authority must all be REST
    # or tmsh drivers: another driver gives the error bigip.adaptor.drivers. The adaptor takes a
    # copy of each driver.
    #
    # -providers is a dictionary: `journal` is a folder for a durable journal, which is in memory
    # without it; `secrets` is a resolver, as in secret/secrets.tcl; `credentials` is a command
    # prefix that gets the authority and the account at each login, and returns the password or a
    # ::bigip::SecretValue. An error of the command means that it has no password.
    self method open {drivers args} {
        package require bigip::native 1.0
        try {
            set options [::bigip::_options $args {-providers {}}]
            return [my new [::bigip::_adaptor open [::bigip::_driver_handles $drivers] \
                [::bigip::_providers [dict get $options -providers]]]]
        } on error {message failure} {
            # A wrong provider can have the value of a secret.
            ::bigip::_plain_error $failure $message
        }
    }

    constructor {name} {
        set devices {}
        next $name
    }

    # The device of an authority. No I/O.
    method device {authority} {
        if {![dict exists $devices $authority] || ![info object isa object [dict get $devices $authority]]} {
            dict set devices $authority [my own ::bigip::adaptor::Device [my Native device $authority]]
        }
        return [dict get $devices $authority]
    }

    # Finds a run by its ID, from this or another process.
    method run {id} {
        return [my own ::bigip::adaptor::Run [my Native adaptor_run $id]]
    }

    # Continues each run of the journal that has no final outcome. Returns a list of statuses.
    method recover {} {
        return [my Native recover]
    }
}

# The front door: `::bigip::Adaptor open drivers ?-providers dict?`.
namespace eval ::bigip::Adaptor {
    namespace ensemble create -map {open {::bigip::adaptor::Adaptor open}}
}
