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

    method preview_with_drivers {manifest drivers} {
        set data [my call estate_preview_drivers connected_estate [dict create manifest $manifest drivers $drivers]]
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

    method check_deployment {manifest target} {
        if {[info object isa typeof $target ::bigip::FixtureBackend]} {
            set data [my call estate_check_fixture rehearsal [$target deployment_input $manifest]]
        } else {
            set data [my call estate_check_deployment connected_estate [dict create manifest $manifest drivers $target]]
        }
        return [my result $manifest DeploymentCheck $data]
    }

    method deploy {manifest target} {
        if {[info object isa typeof $target ::bigip::FixtureBackend]} {
            set data [my call estate_deploy_fixture rehearsal [$target deployment_input $manifest]]
        } else {
            set data [my call estate_deploy connected_estate [dict create manifest $manifest drivers $target]]
        }
        return [my result $manifest DeploymentOutcome $data]
    }

    method rehearse {fixture} {
        return [my result $fixture DeploymentOutcome [my call estate_rehearse rehearsal $fixture]]
    }
}
