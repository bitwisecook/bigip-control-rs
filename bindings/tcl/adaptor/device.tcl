# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The device of an authority: keys, loads, statistics, transactions and ownership claims.

# A device of an adaptor.
oo::class create ::bigip::adaptor::Device {
    superclass ::bigip::adaptor::Handle

    method authority {} {return [my Native authority]}

    # The key of an object of a catalogue kind: the list {kind name}. No I/O.
    method key {kind path} {return [my Native key $kind $path]}

    # Loads objects into a view, which is a dictionary:
    #
    #   authority    The authority.
    #   objects      A dictionary from each key to its observation.
    #   differences  Each field that two drivers give with different values: a dictionary with
    #                the key, the field, the source of the kept value, the kept value if there
    #                is one, and others, a dictionary from each other driver to its value.
    #   native       The view of the library, for statistics and adopt -expected.
    #
    # An observation is a dictionary with the key, the source, the presence (present, absent or
    # unknown), the revision if the source gives one, the fields, the sources, the differences
    # and the parts. Each field is a dictionary with its state (known, null, unset, unread or
    # opaque), and the type and the value of a known field. The sources are a dictionary from
    # each field that another driver gave to that driver. The differences are a dictionary from
    # each field that another driver gives with a different value to a dictionary from that
    # driver to its value; the field keeps the value of the first driver. The parts, such as the
    # members of a pool, are a dictionary from a name to an observation.
    method load {args} {
        set options [::bigip::_options $args {-kind {} -keys {} -follow {} -whole 0 -timeout 0}]
        if {![string is boolean -strict [dict get $options -whole]]} {::bigip::_invalid "-whole takes a Boolean"}
        return [my Native load [dict get $options -kind] [dict get $options -keys] \
            [dict get $options -follow] [dict get $options -whole] [dict get $options -timeout]]
    }

    # Joins device statistics to a view from load. Returns a dictionary with samples and diagnostics.
    method statistics {view kind args} {
        set options [::bigip::_options $args {-timeout 0}]
        if {![dict exists $view native]} {::bigip::_invalid "statistics takes a view of a load"}
        package require json
        return [::json::json2dict [my Native statistics [dict get $view native] $kind [dict get $options -timeout]]]
    }

    # A transaction on the device. No I/O. With -owner, it changes objects for that owner, and a
    # claim of another owner is a blocker. Without it, it changes only objects that have no claim.
    method transaction {args} {
        set options [::bigip::_options $args {-request-id {} -owner {}}]
        set handle [my Native transaction [dict get $options -request-id]]
        set owner [dict get $options -owner]
        if {$owner ne {} && [catch {::bigip::_adaptor set_owner $handle $owner} message failure]} {
            ::bigip::_adaptor free $handle
            return -options $failure $message
        }
        return [my own ::bigip::adaptor::Transaction $handle]
    }

    # Drafts a Declarative API workload from JSON. No I/O.
    method declared_workload {document owner args} {
        set options [::bigip::_options $args {-request-id {}}]
        set handle [my Native declared_workload $document $owner [dict get $options -request-id]]
        return [my own ::bigip::adaptor::Transaction $handle]
    }

    # A transaction from the stored form of a preview. Qualify reads again.
    method restore {stored} {
        return [my own ::bigip::adaptor::Transaction [my Native restore $stored]]
    }

    # Records an ownership claim of each object in the journal, with no change to its fields, and
    # returns the list of claims. All claims are written, or none. With -expected, each object
    # must be as that view read it. -managed lists the managed fields: none is the full object.
    #
    # A claim is a dictionary with the authority, the key, the owner, the managed fields, the
    # revision if the source gave one, the digest, the actor, the approval, and at, the seconds
    # since 1970 of the adoption.
    method adopt {keys args} {
        set options [::bigip::_options $args \
            {-owner {} -managed {} -actor {} -approval {} -expected {} -timeout 0}]
        set expected {}
        set view [dict get $options -expected]
        if {[dict size $view]} {
            if {![dict exists $view native]} {::bigip::_invalid "-expected takes a view of a load"}
            set expected [dict get $view native]
        }
        return [my Native adopt $keys [dict get $options -owner] [dict get $options -managed] \
            [dict get $options -actor] [dict get $options -approval] $expected [dict get $options -timeout]]
    }

    # The claim of each key, or an empty value for a key without one. Reads the journal only.
    method claims {keys} {return [my Native claims $keys]}

    # Ends the claims of an owner, and leaves the objects in place. Returns the claims that ended.
    method relinquish {keys args} {
        set options [::bigip::_options $args {-owner {} -actor {} -approval {} -timeout 0}]
        return [my Native relinquish $keys [dict get $options -owner] [dict get $options -actor] \
            [dict get $options -approval] [dict get $options -timeout]]
    }
}
