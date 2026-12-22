# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# One object of an application of the Declarative API. The properties are a dictionary or
# a Configuration with typed values: the `name` of the object, without a path, and its
# other REST properties. A field for a secret, such as `password`, contains a token such as
# {"secret": "name"} and not a value.
oo::class create ::bigip::DeclaredResource {
    superclass ::bigip::Configuration
    variable kind fields

    # The settings are a dictionary of typed values, for fromData and serviceDiscovery.
    constructor {restKind properties {settings {}}} {
        foreach field {kind properties} {
            if {[dict exists $settings $field]} {
                error "$field is not a setting"
            }
        }
        set kind $restKind
        set fields $properties
        if {[info object isa typeof $properties ::bigip::Configuration]} {
            set fields [$properties to_dict]
        }
        next [dict merge $settings [dict create kind [::bigip::value text $kind] \
            properties [::bigip::value dict $fields]]]
    }
    method kind {} {return $kind}
    method properties {} {return $fields}
}

# All the objects of one application, for example /Common/shop. The settings are a
# dictionary of typed values, for the other fields that the Declarative API accepts.
oo::class create ::bigip::Declaration {
    superclass ::bigip::Configuration
    variable path members

    constructor {application resources {settings {}}} {
        set parts [::bigip::_path_parts $application 2]
        if {[llength $parts] != 2} {
            error "expected an application path such as /Common/shop: $application"
        }
        foreach field {name partition resources} {
            if {[dict exists $settings $field]} {
                error "$field is not a setting"
            }
        }
        set path $application
        set members $resources
        lassign $parts partition name
        next [dict merge $settings [dict create name [::bigip::value text $name] \
            partition [::bigip::value text $partition] resources [::bigip::value list $resources]]]
    }
    method application {} {return $path}
    method resources {} {return $members}
}

proc ::bigip::_declarations {pair} {
    return [dict map {side declaration} $pair {
        expr {$declaration eq {} ? [::bigip::value null] : $declaration}
    }]
}

oo::define ::bigip::DeclaredPlan {
    method declarations {} {
        return [::bigip::_declarations [dict create previous [my previous] desired [my desired]]]
    }
}

# True if the read confirmed all the declaration, and the device listed no other object. If the
# comparison is `incomplete`, the device could not list the objects, and others can exist.
oo::define ::bigip::DeclaredComparison method confirmed {} {
    return [expr {![my incomplete] && [my missing] eq {} && [my unexpected] eq {} && [my unconfirmed] eq {}}]
}

# Reads the path of each application of the Declarative API. If the device changes during the read,
# the read fails.
oo::define ::bigip::RestDriver method declared_applications {args} {
    return [my own ::bigip::DeclaredApplications [my Invoke declared_applications declared_list {} $args]]
}

# Reads an application as it is now.
oo::define ::bigip::RestDriver method declared_application {application args} {
    return [my own ::bigip::DeclaredApplicationRead \
        [my Invoke declared_application declared_read [dict create application $application] $args]]
}

# Finds what prevents a plan of `::bigip::Application plan_declared` on this device. It changes
# nothing.
oo::define ::bigip::RestDriver method check_declared {plan args} {
    return [my own ::bigip::DeclaredCheck [my Invoke declared_check declared_change [$plan declarations] $args]]
}
