# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# A transaction and a prepared transaction.

# A transaction: a draft bound to a device and its journal. A path names a field, such as
# {members /Common/web1:80 ratio}. A value is text, or an integer if its text is a decimal
# integer. A value from ::bigip::value keeps its type, such as [::bigip::value text 80]. A key is an
# object of a view or a ref. The method edit gives the fields with their types.
oo::class create ::bigip::adaptor::Transaction {
    superclass ::bigip::adaptor::Handle
    variable runObject

    method request_id {} {return [my Native request_id]}

    # The typed edit of an object, as in model/edit.tcl.
    method edit {object} {
        return [my own ::bigip::model::Edit [self] [::bigip::model::_ref $object]]
    }

    # Creates an object of a class, such as `create ltm::Pool /Common/web -description checkout`, and
    # returns its edit.
    method create {class name args} {
        set ref [list [::bigip::model::kind $class] $name]
        set edit [my own ::bigip::model::Edit [self] $ref]
        set fields [$edit Encoded $args secrets]
        my add $ref $fields
        dict for {id token} $secrets {my secret $ref $id $token}
        return $edit
    }

    method set {key path value} {my Native set [::bigip::model::_ref $key] $path $value}
    # Gives a field back its default.
    method clear {key path} {my Native clear [::bigip::model::_ref $key] $path}
    # A value that another resource gives later.
    method pending {key path source} {my Native pending [::bigip::model::_ref $key] $path $source}
    # Creates an object. `fields` is a dictionary from a field to its value.
    method add {key fields} {my Native add [::bigip::model::_ref $key] $fields}
    method delete {key} {my Native delete [::bigip::model::_ref $key]}

    # Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes
    # into effect: copy or in-place. With in-place the store and the apply run before the switch,
    # and the in_place of the preview lists the owner. No I/O.
    method activation {key mode} {my Native activation [::bigip::model::_ref $key] $mode}

    # Lets an edit of an original change the copy that a switch put in its place. Without it, such a
    # change is the blocker bigip.copy.superseded. The load gives the edits the names of the copy, and
    # the preview has the warning bigip.copy.followed. No I/O.
    method follow_copies {} {my Native follow_copies}

    # Makes each managed field have its desired value. A managed field without a desired value is
    # cleared, and a field that is not managed does not change. Without -managed, the fields of
    # `desired` are the managed fields. A value can be [::bigip::value null] or
    # [::bigip::pending source].
    method converge {key desired args} {
        set options [::bigip::_options $args {-managed {}}]
        my Native converge [::bigip::model::_ref $key] $desired [dict get $options -managed] [dict exists $args -managed]
    }

    # Sets a field for a secret to a token, a ::bigip::SecretToken or the name of a secret. Only
    # the driver gets the value, from the resolver of the providers, just before the send.
    method secret {key path token} {
        if {[info object isa typeof $token ::bigip::SecretToken]} {
            my Native secret [::bigip::model::_ref $key] $path [$token secret] [$token source] [$token version]
        } else {
            my Native secret [::bigip::model::_ref $key] $path $token {} {}
        }
    }

    # The stored form of the preview, as JSON text without a secret.
    method stored {} {return [my Native stored]}

    # Reads the baseline of each object that the edits name.
    method load {args} {my Native tx_load [my Timeout $args]}
    # AS3 can record comparison state. Requires write permission.
    method compare {args} {my Native tx_compare [my Timeout $args]}

    # The preview, which is a dictionary: digest, ready, changes, blockers, irreversible, in_place,
    # warnings, groups and json. Each change has the key, the path, the classification, the operation, and the value
    # before and after where there is one. Each blocker has the fields of an error and its message.
    # Each step of irreversible has no inverse: a dictionary with its code, target and reason. Each
    # owner of in_place changes in place, before the switch: a dictionary with its target and
    # reason. Each of warnings says what the plan cannot check, and blocks nothing: a dictionary with
    # its code, target and reason. Each ordered group is a dictionary with its driver and its keys; the list is empty
    # when one driver carries the whole change as one switch. No I/O.
    method preview {} {return [my Native preview]}

    # Every reason why the end result of the edits is not valid, as a list of errors. No I/O.
    method check {} {return [my Native check]}

    # Accepts the steps that have no inverse, which the preview lists. Without this, submit and
    # commit refuse them with bigip.qualify.irreversible.
    method accept_irreversible {} {my Native accept_irreversible}

    # Refuses each step that has no inverse, also after an accept, with bigip.call.irreversible.
    method forbid_irreversible {} {my Native forbid_irreversible}

    # Accepts an ordered plan: a change that no single driver carries runs as the groups of the
    # preview, each in its own native transaction. Without this, submit, commit and prepare
    # refuse it with bigip.plan.ordered.
    method accept_ordered {} {my Native accept_ordered}

    # Reads the footprint again and checks it. Returns the preview.
    method qualify {args} {return [my Native qualify [my Timeout $args]]}

    # Qualifies, admits with the request ID, and returns the run without a wait.
    method submit {args} {return [my Run [my Native submit [my Timeout $args]]]}

    # Submits, then waits for the outcome.
    method commit {args} {
        return [my own ::bigip::adaptor::Outcome [my Native commit [my Timeout $args]]]
    }

    # Locks, runs each step before the switch, and stops before it. Returns a prepared
    # transaction, which renews the locks until its commit, its stop, its destructor or the hold
    # limit.
    method prepare {args} {
        return [my own ::bigip::adaptor::Prepared [my Native prepare [my Timeout $args]]]
    }

    # Sets how long a prepared transaction waits for the program before it aborts, in seconds.
    method set_hold_limit {seconds} {my Native hold_limit $seconds}

    # The run, from admission, or an empty string before it.
    method run {} {
        if {![info exists runObject] || ![info object isa object $runObject]} {
            set handle [my Native tx_run]
            if {$handle eq {}} {return {}}
            set runObject [my own ::bigip::adaptor::Run $handle]
        }
        return $runObject
    }

    method Run {handle} {
        if {[info exists runObject] && [info object isa object $runObject]} {
            ::bigip::_adaptor free $handle
        } else {
            set runObject [my own ::bigip::adaptor::Run $handle]
        }
        return $runObject
    }
}

# A transaction that ran each step before its switch and holds its locks. A commit or a stop
# uses it up: a second use gives the error bigip.prepare.done. Without a commit or a stop, the
# destructor lets the locks expire, and the hold limit aborts the run.
oo::class create ::bigip::adaptor::Prepared {
    superclass ::bigip::adaptor::Handle
    variable runObject

    # The run. Its status is prepared until the commit or the stop.
    method run {} {
        if {![info exists runObject] || ![info object isa object $runObject]} {
            set runObject [my own ::bigip::adaptor::Run [my Native prepared_run]]
        }
        return $runObject
    }
    # The qualified preview that the run prepared, as the preview of a transaction. No I/O.
    method preview {} {return [my Native prepared_preview]}
    # Sends the switch, then waits for the outcome.
    method commit {args} {
        return [my own ::bigip::adaptor::Outcome [my Native prepared_commit [my Timeout $args]]]
    }
    # Aborts before the switch and gives up the locks. Returns the status.
    method stop {} {return [my Native prepared_stop]}
}
