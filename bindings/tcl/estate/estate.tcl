# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

oo::class create ::bigip::FixtureBackend {
    variable baseline faults

    constructor {observed {options {}}} {
        set baseline $observed
        set faults $options
    }

    method deployment_input {manifest} {
        return [dict replace $faults manifest $manifest observed $baseline]
    }
}

oo::class create ::bigip::Estate {
    superclass ::bigip::Layer

    method preview {manifest {observed {}}} {
        set steps [my call estate_preview estate [dict create manifest $manifest observed $observed]]
        if {[info object isa typeof $manifest ::bigip::Manifest]} {
            return [my own ::bigip::EstatePreview [dict create steps $steps]]
        }
        return $steps
    }

    # Reads each authority through its driver, and compares the result with the manifest. `drivers`
    # is a dictionary from an authority to a REST, tmsh or archive driver. If a driver cannot connect
    # or a read fails, the steps that depend on it are blocked. No driver reports an owner or proves
    # absence, so an object that differs or is not there is also blocked. The options are those of
    # a raw method of a driver.
    method preview_with_drivers {manifest drivers args} {
        package require bigip::native 1.0
        set data [::bigip::_invoke [list invoke_drivers [::bigip::_driver_handles $drivers]] \
            estate_preview_drivers connected_estate \
            [dict create manifest $manifest drivers [::bigip::value dict]] $args]
        return [my result $manifest EstatePreview $data]
    }

    # Returns a dictionary from each authority to a list of SecretToken objects, which its
    # agent must supply. Opens no connection.
    method secrets {manifest} {
        set found [my call estate_secrets estate_secrets [dict create manifest $manifest]]
        return [dict map {authority tokens} $found {
            lmap token $tokens {
                my own ::bigip::SecretToken [dict get $token secret] [dict remove $token secret]
            }
        }]
    }

    # Checks and deploys a manifest on a FixtureBackend, for a test.
    method check_deployment {manifest backend} {
        return [my result $manifest DeploymentCheck \
            [my call estate_check_fixture rehearsal [my Fixture $manifest $backend]]]
    }

    method deploy {manifest backend} {
        return [my result $manifest DeploymentOutcome \
            [my call estate_deploy_fixture rehearsal [my Fixture $manifest $backend]]]
    }

    method Fixture {manifest backend} {
        if {![info object isa typeof $backend ::bigip::FixtureBackend]} {
            ::bigip::_invalid "expected a FixtureBackend, not $backend"
        }
        return [$backend deployment_input $manifest]
    }

    method rehearse {fixture} {
        return [my result $fixture DeploymentOutcome [my call estate_rehearse rehearsal $fixture]]
    }
}
