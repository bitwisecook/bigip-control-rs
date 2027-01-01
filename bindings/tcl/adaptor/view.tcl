# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The objects of one load. A view does no I/O. It owns its objects, so destroy it to free them all.
oo::class create ::bigip::adaptor::View {
    superclass ::bigip::adaptor::Handle
    variable objects

    constructor {name} {
        set objects {}
        next $name
    }

    method handle {} {return [my Handle]}

    method authority {} {return [my Native view_authority]}

    # The time of the oldest answer in the view, in milliseconds since 1970, or an empty string for an
    # archive. Without a kept answer, it is the time of the load.
    method read_at {} {return [my Native view_read_at]}

    # The object of a class and a full path. Leave out the name for the only object of its class. It is
    # an error if the device does not have the object.
    method get {class {name {}}} {
        set object [my find $class $name]
        if {$object eq {}} {
            return -code error -errorcode [list BIGIP NOT-FOUND bigip.view.not-found [dict create \
                class not-found kind error code bigip.view.not-found retry never delivery not-sent retryable 0]] \
                "[my authority] has no [::bigip::model::kind $class] $name"
        }
        return $object
    }

    # The same as get, but an empty string if the device does not have the object. It is an error if the
    # load did not read the kind, because the view then cannot tell.
    method find {class {name {}}} {
        set ref [my Native view_find [::bigip::model::kind $class] $name]
        return [expr {$ref eq {} ? {} : [my object $ref]}]
    }

    # The list of the objects of a class, in the order of their names. It is an error if the load did not
    # read the kind.
    method all {class} {
        return [lmap ref [my Native view_all [::bigip::model::kind $class]] {my object $ref}]
    }

    # The list of the objects of every class.
    method objects {} {
        return [lmap ref [my Native view_all {}] {my object $ref}]
    }

    # The object of a ref.
    method object {ref} {
        if {![dict exists $objects $ref] || ![info object isa object [dict get $objects $ref]]} {
            dict set objects $ref [my own [::bigip::model::class [lindex $ref 0]] [self] [my Handle] $ref]
        }
        return [dict get $objects $ref]
    }

    # The kinds that the device refused in a load with -partial: a dictionary from each kind to the
    # errorcode and the message.
    method refused {} {return [my Native view_refused]}

    # Configured certificate file expiry from the loaded view. No I/O.
    method certificate_findings {} {return [my Native view_certificate_findings]}
    method ssl_profile_findings {} {return [my Native view_ssl_profile_findings]}
    method certificate_expiry_inventory {} {return [my Native view_certificate_expiry]}

    # Each field that two drivers give with different values: a list of dictionaries with the key, the
    # field, the source of the kept value, the kept value if there is one, and others, a dictionary from
    # each other driver to its value.
    method differences {} {return [dict get [my to_dict] differences]}

    # The whole view as a dictionary: the authority, the objects by key, and the differences. An object
    # has the form of the to_dict of an object.
    method to_dict {} {return [my Native view_dict]}
}
