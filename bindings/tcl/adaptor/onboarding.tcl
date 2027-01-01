# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The reads and the deployment of Declarative Onboarding (DO). A document is JSON text. A key of a
# dictionary is there only if it has a value.

namespace eval ::bigip::onboarding {}

# The report without the keys whose value is a null of JSON.
proc ::bigip::onboarding::given {report args} {
    foreach name $args {
        if {[dict exists $report $name] && [dict get $report $name] eq "null"} {dict unset report $name}
    }
    return $report
}

# Only the entry of the tenant has no name.
proc ::bigip::onboarding::entries {entries} {
    return [lmap entry $entries {
        if {[dict get $entry class] eq "Tenant"} {set entry [given $entry name]}
        set entry
    }]
}

proc ::bigip::onboarding::extension {report} {return $report}

proc ::bigip::onboarding::task {report} {
    dict set report rolled_back [expr {bool([dict get $report rolled_back])}]
    return [given $report result_code message_id]
}

proc ::bigip::onboarding::preview {report} {
    set report [given $report possible_restores]
    foreach name {requested possible_restores} {
        if {[dict exists $report $name]} {dict set report $name [entries [dict get $report $name]]}
    }
    foreach name {previous observed} {
        if {[dict exists $report $name entries]} {
            dict set report $name entries [entries [dict get $report $name entries]]
        }
    }
    dict set report side_effects_known [expr {bool([dict get $report side_effects_known])}]
    return $report
}

# The ref of a key: {kind name}, and for a part also the ref of its owner.
proc ::bigip::onboarding::ref {key} {
    set parent [dict get $key parent]
    return [list [dict get $key kind] [dict get [given $key name] name] {*}[expr {
        $parent eq "null" ? {} : [list [ref $parent]]
    }]]
}

proc ::bigip::onboarding::changes {report} {
    dict set report fields [lmap change [dict get $report fields] {
        set change [given $change key reason now after]
        if {[dict exists $change key]} {dict set change key [ref [dict get $change key]]}
        set change
    }]
    return $report
}

oo::define ::bigip::adaptor::Device {
    # Reads the DO extension: a dictionary with the version, schema_current and schema_minimum. A
    # device without DO gives an error with the code BIGIP NOT-FOUND.
    method onboarding_extension {args} {return [my Onboarding extension {} $args]}

    # Reads the scope of a deployment. It changes nothing. DO also changes objects that the document
    # does not name, and the preview can miss some. The dictionary has names and no values:
    #
    #   requested           The entries of the document. Each has a class, the names of the properties,
    #                       and a name. The tenant itself has no name.
    #   previous            The last deployment: a state (applied, empty or unknown) and the entries.
    #   observed            What DO reads from the device: the state inspected with the entries, or
    #                       refused with a code and the reasons.
    #   known_classes       The classes of the document and of the last one.
    #   possible_restores   The entries that only the last document has. The key is not there if they are
    #                       not known.
    #   side_effects        The changes outside the document. Each has a kind and a sentence in text.
    #                       remove, may-remove and create also have a class and a name;
    #                       remove-communities and create-communities a count; other-communities the
    #                       numbers of device and document; and module has module, from and to.
    #   side_effects_known  0 if side_effects has only the classes that the document names.
    #   unknown_variables   Database variables that the device does not have. A deployment refuses them.
    #   wrong_variables     A dictionary from a database variable, whose value the device does not permit,
    #                       to the reason. A deployment refuses them.
    method onboarding_preview {document args} {return [my Onboarding preview $document $args]}

    # Reads the objects that a DO document names, and gives a dictionary with:
    #
    #   fields    Each native field that the document sets: the paths of the properties, which are JSON
    #             pointers; the key, which is a ref; the field; the effect (same, change, create, extra,
    #             secret or unclear); the reason of unclear; and now and after, with a state and a value.
    #   unmapped  The class and the path of each property that the library knows no native field for.
    #
    # extra is an entry that only the device has. A secret has no now and no after. It changes nothing.
    method onboarding_changes {document args} {return [my Onboarding changes $document $args]}

    # Reads one task from its UUID: a dictionary with the id, the state (running, succeeded, failed or
    # unknown), rolled_back, and the result_code and the message_id if there are any. A rollback can be
    # incomplete. It starts no task.
    method onboarding_task {id args} {return [my Onboarding task $id $args]}

    # Plans a DO deployment. The document is a ::bigip::SecretToken with a version, which names the
    # exact document to send. No I/O.
    method onboarding {reviewed document args} {
        set options [::bigip::_options $args {-request-id {}}]
        if {![info object isa object $document] || ![info object isa typeof $document ::bigip::SecretToken]} {
            ::bigip::_invalid "expected a ::bigip::SecretToken, not $document"
        }
        return [my own ::bigip::adaptor::Transaction [my Native onboarding $reviewed [$document secret] \
            [$document source] [$document version] [dict get $options -request-id]]]
    }

    method Onboarding {report input options} {
        package require json
        return [::bigip::onboarding::$report \
            [::json::json2dict [my Native onboarding_read $report $input [my Timeout $options]]]]
    }
}
