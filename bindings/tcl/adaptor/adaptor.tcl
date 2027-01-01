# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# An open adaptor.
oo::class create ::bigip::adaptor::Adaptor {
    superclass ::bigip::adaptor::Handle
    variable devices
    variable estate

    # Opens an adaptor. The drivers dictionary maps each authority to one driver or composition.
    # A legacy list keeps its ordering. A live list can contain REST and tmsh drivers with tmctl
    # for statistics. The adaptor retains the registered driver.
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

    # A connected estate scoped to the registered device authorities. No I/O.
    method estate {} {
        if {![info exists estate] || ![info object isa object $estate]} {
            set estate [my own ::bigip::adaptor::ConnectedEstate [my Native connected_estate]]
        }
        return $estate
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
# Give one driver or composition for each authority. Existing driver lists remain valid.
# ::bigip::Adaptor verify_tls_rollout request inventory handshakes now
# Reconcile approved paths with configuration and independent handshakes without I/O.
proc ::bigip::adaptor::verify_tls_rollout {request inventory handshakes now} {
    package require bigip::native 1.0
    return [::bigip::_adaptor verify_tls_rollout $request $inventory $handshakes $now]
}

# Collect an owned proof using the approved path and a command prefix for independent readback.
proc ::bigip::adaptor::observe_tls_serving {request path endpoint attribute args} {
    set options [::bigip::_options $args {-ca_pem {} -timeout 3000}]
    package require bigip::native 1.0
    return [::bigip::_adaptor observe_tls_serving $request $path $endpoint $attribute \
        [dict get $options -ca_pem] [dict get $options -timeout]]
}

# Fingerprint the PEM roots to pin in the reviewed rollout.
proc ::bigip::adaptor::tls_serving_trust_revision {ca_pem} {
    package require bigip::native 1.0
    return [::bigip::_adaptor tls_serving_trust_revision $ca_pem]
}

namespace eval ::bigip::Adaptor {
    namespace ensemble create -map {
        open {::bigip::adaptor::Adaptor open}
        verify_tls_rollout ::bigip::adaptor::verify_tls_rollout
        observe_tls_serving ::bigip::adaptor::observe_tls_serving
        tls_serving_trust_revision ::bigip::adaptor::tls_serving_trust_revision
    }
}
