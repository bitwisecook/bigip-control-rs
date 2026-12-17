# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

oo::class create ::bigip::Application {
    superclass ::bigip::Layer

    method plan {release} {
        return [my result $release ReleasePlan [my call application_plan release $release]]
    }

    # An empty `previous` plans a creation, and an empty `desired` plans a deletion. If the
    # declarations do not make a plan, the third element of the error code is a dictionary
    # with the `reason` and its fields.
    method plan_declared {previous desired} {
        set declarations [dict create previous $previous desired $desired]
        set data [my call declared_plan declared_plan [::bigip::_declarations $declarations]]
        return [my own ::bigip::DeclaredPlan [dict merge $data $declarations]]
    }

    # Compares a declaration with the JSON text of a response that you saved. It does not
    # connect to a device.
    method compare_declared {declaration response} {
        my own ::bigip::ComparedApplication [my call declared_compare declared_compare \
            [dict create declaration $declaration response $response]]
    }

    # Runs a plan on a device in memory, with the requests and checks of a real one. The
    # device accepts every declaration, so this does not prove that a BIG-IP device does the
    # same. The options are `current`, the declaration on the device if it is not the
    # previous one, and `fault`. The fault `refuse` makes the device refuse the change, and
    # `lose_response` makes the change and loses its response. If the change fails, the third
    # element of the error code is a dictionary with the `outcome`, the `delivery`, the
    # `application`, and the `blockers` or the `observed` application.
    method rehearse_declared {plan {options {}}} {
        foreach option [dict keys $options] {
            if {$option ni {current fault}} {
                error "unknown rehearsal option: $option"
            }
        }
        my own ::bigip::AppliedDeclaration [my call declared_rehearse declared_rehearse \
            [dict merge [$plan declarations] $options]]
    }
}
