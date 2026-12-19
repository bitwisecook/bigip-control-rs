# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The front door: open an adaptor, get the device of an authority, load objects into a view, and
# change them through a transaction, which gives a durable run and its outcome. Each handle with
# state is a TclOO object, and each result without state is a typed dictionary or list.
#
#   set adaptor [::bigip::Adaptor open [dict create east-a [list rest $command]]]
#   set device [$adaptor device east-a]
#   set pool [$device key ltm/pool /Common/checkout]
#   set view [$device load -keys [list $pool]]
#   set tx [$device transaction -request-id change-1]
#   $tx set $pool {members /Common/web1:80 ratio} 5
#   set outcome [$tx commit]
#
# An object owns the objects that it gives: an adaptor its devices and runs, a device its
# transactions, a transaction its runs, prepared transactions and outcomes. Destroy an object to free its handle and the
# objects that it owns.
#
# An error has -errorcode {BIGIP TYPE code fields}. TYPE is the class in capitals, such as INVALID
# or STALE, or IN-DOUBT or PARTIAL. code is the stable code, such as bigip.preview.pending. fields
# is a dictionary with the class, the kind, the retry advice, the delivery, retryable, in_doubt and
# attempts, the number of failed tries. It also has these fields where they apply: the run, the
# attempt, the winner, the operation, the device, the source, the step that the device refused,
# retry_after in seconds, the HTTP status, and errno, the POSIX name of the class, such as
# ECONNREFUSED. An error in doubt and a partial error have no errno. cause is the fields and the
# message of the error of the layer below.
#
# A wait takes -timeout ms, and 0 has no limit. The limit ends the wait, never the run: the error
# then has the code bigip.wait.timeout, the type CANCELLED, and the run in its fields. interp
# cancel also ends a wait, with the error of the cancel. A Tcl driver or resolver runs only on the
# thread of its interpreter: during the wait of its command, or later in the event loop or in the
# next wait of that thread.

namespace eval ::bigip::adaptor {}

# Gives an error of the binding, in the form of an error of the library.
proc ::bigip::_invalid {message {code bigip.tcl.argument}} {
    return -level 2 -code error -errorcode [list BIGIP INVALID $code [dict create class invalid \
        kind error code $code retry never delivery not-sent retryable 0]] $message
}

# Writes one warning for each deprecated name.
proc ::bigip::_deprecated {name replacement} {
    variable deprecated
    if {![info exists deprecated($name)]} {
        set deprecated($name) 1
        puts stderr "bigip: $name is deprecated: use $replacement"
    }
}

# Reads the options of a method. `allowed` is a dictionary from each option to its default.
proc ::bigip::_options {arguments allowed} {
    if {[llength $arguments] % 2} {
        ::bigip::_invalid "each option needs a value: $arguments"
    }
    set options $allowed
    foreach {option value} $arguments {
        if {![dict exists $allowed $option]} {
            ::bigip::_invalid "unknown option $option: use [join [dict keys $allowed] {, }]"
        }
        dict set options $option $value
    }
    return $options
}

# A value that another resource gives later, for converge and add. Qualify refuses the
# transaction until a later edit gives the value.
proc ::bigip::pending {source} {
    return [list @bigip/pending $source]
}

# The answer of the retry rule for the options of a caught error: true if the same call can run
# again.
proc ::bigip::retryable {options} {
    set code [expr {[dict exists $options -errorcode] ? [dict get $options -errorcode] : {}}]
    if {[lindex $code 0] ne "BIGIP" || [llength $code] < 4} {return 0}
    set fields [lindex $code 3]
    if {[catch {dict exists $fields retryable} found] || !$found} {return 0}
    return [dict get $fields retryable]
}

# The driver that gave a field of an observation: the source of the observation, or the driver
# of its sources.
proc ::bigip::source_of {observation name} {
    if {[dict exists $observation sources $name]} {
        return [dict get $observation sources $name]
    }
    return [dict get $observation source]
}

# Throws the error of a record, such as the record of an error in another process. The error has
# the same -errorcode as the error of a call.
proc ::bigip::raise {record} {
    package require bigip::native 1.0
    tailcall ::bigip::_front raise $record
}

# A handle of the native extension. The destructor frees it.
oo::class create ::bigip::adaptor::Handle {
    superclass ::bigip::Owned
    variable handle

    constructor {name} {
        set handle $name
    }
    destructor {
        if {[info exists handle]} {
            catch {::bigip::_front free $handle}
        }
    }
    method Handle {} {return $handle}
    method Native {operation args} {
        tailcall ::bigip::_front $operation $handle {*}$args
    }
    method Timeout {arguments} {
        return [dict get [::bigip::_options $arguments {-timeout 0}] -timeout]
    }
}

# An open adaptor.
oo::class create ::bigip::adaptor::Adaptor {
    superclass ::bigip::adaptor::Handle
    variable devices

    # Opens an adaptor. `profiles` is a dictionary from an authority to its profile:
    #
    #   fixture device                    iControl REST of a ::bigip::FixtureDevice, for tests.
    #   tmsh device                       tmsh of a ::bigip::FixtureDevice, for tests.
    #   rest command ?-verify_tls bool?   iControl REST through a driver that you write, as for
    #                                     ::bigip::RestDriver.
    #   ordered profile ?profile ...?     One device through more than one driver, in this order.
    #                                     Each part is a fixture, tmsh or rest profile. A read uses
    #                                     the next driver only when the one before it did not
    #                                     send. A write goes through the first driver that carries
    #                                     the whole change. When no driver does, it runs as
    #                                     ordered groups, which need accept_ordered.
    #   archive name bytes                A UCS or an SCF, which is read-only.
    #
    # -providers is a dictionary: `journal` is a folder for a durable journal, which is in memory
    # without it; `secrets` is a resolver, as for -secrets of a driver.
    self method open {profiles args} {
        package require bigip::native 1.0
        set options [::bigip::_options $args {-providers {}}]
        set providers [dict get $options -providers]
        foreach key [dict keys $providers] {
            if {$key ni {journal secrets}} {::bigip::_invalid "unknown provider $key: use journal or secrets"}
        }
        set native {}
        dict for {authority profile} $profiles {
            if {[lindex $profile 0] eq "archive"} {
                if {[llength $profile] != 3} {::bigip::_invalid "an archive profile is {archive name bytes}"}
            } else {
                set profile [my Profile $profile 0]
            }
            dict set native $authority $profile
        }
        return [my new [::bigip::_front open $native $providers]]
    }

    # The native form of a profile that is not an archive.
    self method Profile {profile depth} {
        set rest [lassign $profile kind]
        switch -- $kind {
            fixture - tmsh {
                if {[llength $rest] != 1 || ![info object isa typeof [lindex $rest 0] ::bigip::FixtureDevice]} {
                    ::bigip::_invalid "a $kind profile is {$kind device}"
                }
                return [list $kind [[info object namespace [lindex $rest 0]]::my Handle]]
            }
            rest {
                set rest [lassign $rest command]
                set verifies [dict get [::bigip::_options $rest {-verify_tls 0}] -verify_tls]
                if {![string is boolean -strict $verifies]} {::bigip::_invalid "-verify_tls takes a Boolean"}
                return [list rest $command [expr {$verifies ? 1 : 0}]]
            }
            ordered {
                if {[llength $rest] == 0} {::bigip::_invalid "an ordered profile is {ordered profile ?profile ...?}"}
                if {$depth > 8} {::bigip::_invalid "an ordered profile is too deep"}
                set parts [list ordered]
                foreach part $rest {
                    if {[lindex $part 0] eq "archive"} {
                        ::bigip::_invalid "an ordered profile holds only rest, fixture and tmsh profiles" \
                            bigip.profile.drivers
                    }
                    lappend parts [my Profile $part [expr {$depth + 1}]]
                }
                return $parts
            }
            default {::bigip::_invalid "unknown profile $kind: use fixture, tmsh, rest, ordered or archive"}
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

    # Finds a run by its ID, from this or another process.
    method run {id} {
        return [my own ::bigip::adaptor::Run [my Native adaptor_run $id]]
    }

    # Continues each run of the journal that has no final outcome. Returns a list of statuses.
    method recover {} {
        return [my Native recover]
    }
}

# Opens the adaptor of the front door. The constructor of ::bigip::Adaptor is deprecated.
oo::objdefine ::bigip::Adaptor method open {profiles args} {
    tailcall ::bigip::adaptor::Adaptor open $profiles {*}$args
}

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
    #   native       The view of the library, for adopt -expected. Its text is only a name.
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

    # A transaction on the device. No I/O. With -owner, it changes objects for that owner, and a
    # claim of another owner is a blocker. Without it, it changes only objects that have no claim.
    method transaction {args} {
        set options [::bigip::_options $args {-request-id {} -owner {}}]
        set handle [my Native transaction [dict get $options -request-id]]
        set owner [dict get $options -owner]
        if {$owner ne {} && [catch {::bigip::_front set_owner $handle $owner} message failure]} {
            ::bigip::_front free $handle
            return -options $failure $message
        }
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

# A transaction: a draft bound to a device and its journal. A path names a field, such as
# {members /Common/web1:80 ratio}. A value is text, or an integer if its text is a decimal
# integer. A value from ::bigip::value keeps its type, such as [::bigip::value text 80].
oo::class create ::bigip::adaptor::Transaction {
    superclass ::bigip::adaptor::Handle
    variable runObject

    method request_id {} {return [my Native request_id]}

    method set {key path value} {my Native set $key $path $value}
    # Gives a field back its default.
    method clear {key path} {my Native clear $key $path}
    # A value that another resource gives later.
    method pending {key path source} {my Native pending $key $path $source}
    # Creates an object. `fields` is a dictionary from a field to its value.
    method add {key fields} {my Native add $key $fields}
    method delete {key} {my Native delete $key}

    # Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes
    # into effect: copy or in-place. With in-place the store and the apply run before the switch,
    # and the in_place of the preview lists the owner. No I/O.
    method activation {key mode} {my Native activation $key $mode}

    # Makes each managed field have its desired value. A managed field without a desired value is
    # cleared, and a field that is not managed does not change. Without -managed, the fields of
    # `desired` are the managed fields. A value can be [::bigip::value null] or
    # [::bigip::pending source].
    method converge {key desired args} {
        set options [::bigip::_options $args {-managed {}}]
        my Native converge $key $desired [dict get $options -managed] [dict exists $args -managed]
    }

    # Sets a field for a secret to a token, a ::bigip::SecretToken or the name of a secret. Only
    # the driver gets the value, from the resolver of the providers, just before the send.
    method secret {key path token} {
        if {[info object isa typeof $token ::bigip::SecretToken]} {
            my Native secret $key $path [$token secret] [$token source] [$token version]
        } else {
            my Native secret $key $path $token {} {}
        }
    }

    # The stored form of the preview, as JSON text without a secret.
    method stored {} {return [my Native stored]}

    # Reads the baseline of each object that the edits name.
    method load {args} {my Native tx_load [my Timeout $args]}

    # The preview, which is a dictionary: digest, ready, changes, blockers, irreversible, in_place,
    # groups and json. Each change has the key, the path, the classification, the operation, and the value
    # before and after where there is one. Each blocker has the fields of an error and its message.
    # Each step of irreversible has no inverse: a dictionary with its code, target and reason. Each
    # owner of in_place changes in place, before the switch: a dictionary with its target and
    # reason. Each ordered group is a dictionary with its driver and its keys; the list is empty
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
            ::bigip::_front free $handle
        } else {
            set runObject [my own ::bigip::adaptor::Run $handle]
        }
        return $runObject
    }
}

# A durable run.
oo::class create ::bigip::adaptor::Run {
    superclass ::bigip::adaptor::Handle

    method id {} {return [my Native run_id]}
    # The status, from the journal: a dictionary with the id, the state and the attempts.
    method status {} {return [my Native run_status]}
    # Continues the run until it has an outcome or is in doubt.
    method outcome {args} {
        return [my own ::bigip::adaptor::Outcome [my Native run_outcome [my Timeout $args]]]
    }
    # Asks the core to stop the run at the next safe point. Returns the status.
    method stop {} {return [my Native run_stop]}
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

# The outcome of a run.
oo::class create ::bigip::adaptor::Outcome {
    superclass ::bigip::adaptor::Handle
    variable runObject

    # True when the run committed. False when the device already had the values.
    method committed {} {return [my Native committed]}
    # The attempt that committed, or an empty string.
    method attempt {} {return [my Native attempt]}
    method run {} {
        if {![info exists runObject] || ![info object isa object $runObject]} {
            set runObject [my own ::bigip::adaptor::Run [my Native outcome_run]]
        }
        return $runObject
    }
    # Accepts the steps of the revert that have no inverse.
    method accept_irreversible {} {my Native outcome_accept_irreversible}
    # Refuses each step of the revert that has no inverse, also after an accept.
    method forbid_irreversible {} {my Native outcome_forbid_irreversible}
    # Accepts a revert that runs as ordered groups.
    method accept_ordered {} {my Native outcome_accept_ordered}
    # A new transaction that restores the values before the run. Returns its outcome.
    method revert {args} {
        return [my own ::bigip::adaptor::Outcome [my Native revert [my Timeout $args]]]
    }
}

# A device in memory with one pool, for tests. `members` is a dictionary from the full name of
# each member to its ratio.
oo::class create ::bigip::FixtureDevice {
    superclass ::bigip::adaptor::Handle

    constructor {pool args} {
        package require bigip::native 1.0
        if {$pool eq "-handle"} {
            next [lindex $args 0]
        } else {
            if {[llength $args] != 1} {::bigip::_invalid "usage: FixtureDevice new pool members"}
            next [::bigip::_front fixture $pool [lindex $args 0]]
        }
    }

    # A copy that verifies its transport, so it carries secrets. It shares the state of the device.
    method verified {} {
        return [my own ::bigip::FixtureDevice -handle [my Native fixture_verified]]
    }
    method add_monitor {name interval} {my Native fixture_monitor $name $interval}
    # Adds an access profile, applied, with a policy of two items: <profile>_ent with the caption
    # Start, and <profile>_end with Allow. A change of an item is an apply cycle, so with another
    # change it makes a switch.
    method add_portal {profile} {my Native fixture_portal $profile}
    # Adds a virtual server that uses the profile, so traffic uses it.
    method serve {virtual profile} {my Native fixture_serve $virtual $profile}
    # The number of profiles of a virtual server.
    method virtual_profiles {virtual} {return [my Native fixture_virtual_profiles $virtual]}
    method ratio {pool member} {return [my Native fixture_ratio $pool $member]}
    # True once a monitor has a password. The fixture never gives it back.
    method has_password {monitor} {return [my Native fixture_password $monitor]}
    method commits {} {return [dict get [my Native fixture_counts] commits]}
    # The number of requests that were not a GET.
    method writes {} {return [dict get [my Native fixture_counts] writes]}
    # The number of lock and token data groups on the device.
    method locks {} {return [dict get [my Native fixture_counts] locks]}

    # Answers one request in the command of a driver, so a driver in Tcl can give each request to
    # the fixture. The fixture writes the answer for the library, and the command result is then
    # not used.
    method answer {request} {my Native fixture_answer $request}
}
