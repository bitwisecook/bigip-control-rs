# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Deployment of AS3 tenants, and of applications that FAST renders.

# An application that FAST rendered. The method fast_render of a device gives it.
oo::class create ::bigip::adaptor::FastApplication {
    superclass ::bigip::adaptor::Handle

    # The name of the template, such as examples/simple_tcp.
    method template {} {return [dict get [my Native fast_application] template]}
    # The tenant, which is also the partition.
    method tenant {} {return [dict get [my Native fast_application] tenant]}
    # The name of the application in the tenant.
    method name {} {return [dict get [my Native fast_application] name]}
    # The AS3 declaration with only this application, as JSON with a token for each secret.
    method declaration {} {return [dict get [my Native fast_application] declaration]}
    # The handle, for a device.
    method handle {} {return [my Handle]}
}

oo::define ::bigip::adaptor::Device {
    # Plans the deployment of one tenant of an AS3 declaration in JSON. AS3 owns the full partition
    # of the tenant, and deletes each object that is there and not in the declaration. A declaration
    # has a token in place of each secret, such as {"secret": "probe", "version": "1"}. Call the
    # method compare of the transaction before the preview or the commit. No I/O.
    method as3_workload {declaration tenant owner args} {
        set options [::bigip::_options $args {-request-id {}}]
        return [my own ::bigip::adaptor::Transaction \
            [my Native as3_workload $declaration $tenant $owner [dict get $options -request-id]]]
    }

    # Plans the removal of an AS3 tenant with each object in its partition. No I/O.
    method as3_retirement {tenant owner args} {
        set options [::bigip::_options $args {-request-id {}}]
        return [my own ::bigip::adaptor::Transaction \
            [my Native as3_retirement $tenant $owner [dict get $options -request-id]]]
    }

    # Renders a template of FAST on the device, and returns a ::bigip::adaptor::FastApplication. The
    # request is JSON with name and parameters. FAST makes no application, and gets a marker in place
    # of each secret.
    method fast_render {request args} {
        return [my own ::bigip::adaptor::FastApplication [my Native fast_render $request [my Timeout $args]]]
    }

    # Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
    # applications of the tenant, as the device has them. No I/O.
    method fast_workload {application owner args} {
        set options [::bigip::_options $args {-request-id {}}]
        if {![info object isa object $application]
                || ![info object isa typeof $application ::bigip::adaptor::FastApplication]} {
            ::bigip::_invalid "expected an application of fast_render, not $application"
        }
        return [my own ::bigip::adaptor::Transaction \
            [my Native fast_workload [$application handle] $owner [dict get $options -request-id]]]
    }

    # Plans the removal of one application of FAST. The others of the tenant stay. The last one goes
    # with as3_retirement. No I/O.
    method fast_retirement {tenant application owner args} {
        set options [::bigip::_options $args {-request-id {}}]
        return [my own ::bigip::adaptor::Transaction \
            [my Native fast_retirement $tenant $application $owner [dict get $options -request-id]]]
    }
}

oo::define ::bigip::adaptor::Transaction {
    # Compares each AS3 tenant with the device, and reads the baselines as load does. AS3 makes and
    # removes objects of its own for a comparison, and a protected input goes to the device. So the
    # account needs permission to change it.
    method compare {args} {my Native compare [my Timeout $args]}

    # What the last compare found for each AS3 tenant: a list of dictionaries with the tenant, the
    # version of AS3, the lock_key of the stored declaration if there is one, the changes of the
    # request, and the drift: how the device differs from the last declaration. Each change is a
    # dictionary with the effect (create, change or delete), the key, which is a ref such as
    # {ltm/pool /Shop/A1/web}, the names of the properties, and only_secrets. That is 1 when only
    # secrets differ: AS3 encrypts a secret again for each request, so the secret can be the same one.
    # No I/O.
    method tenant_reviews {} {return [my Native tenant_reviews]}
}

oo::define ::bigip::adaptor::Run {
    # The temporary files that the AS3 deployment made: a list of dictionaries with the path, the
    # state (removed or left) and, for a file that stays, the reason: was-there-before, other-request,
    # no-tenant-in-name, in-doubt, no-access or failed. Empty while the run has no result. It reads
    # only the journal.
    method temporary_files {} {return [my Native temporary_files]}
}
