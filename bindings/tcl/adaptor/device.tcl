# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# The device of an authority: refs, loads, statistics, transactions and ownership claims.

# A device of an adaptor.
oo::class create ::bigip::adaptor::Device {
    superclass ::bigip::adaptor::Handle

    method authority {} {return [my Native authority]}

    # The ref of an object of a class or a kind: the list {kind name}. No I/O.
    method ref {class {name {}}} {return [my Native key [::bigip::model::kind $class] $name]}

    # Loads fresh observations into a ::bigip::adaptor::View. The device owns the view.
    #
    #   -kinds    Every object of each of these classes or kinds, such as ltm::Virtual.
    #   -keys     Single objects, by ref.
    #   -follow   Links to follow, such as profiles.cert_key_chain.cert. The view then also has the
    #             objects at the end of each link on the path.
    #   -partial  1 keeps the load if the device refuses a kind. See the method refused of the view.
    #   -whole    1 says that the account sees every partition, so a missing object is absent.
    #   -timeout  The limit of the wait in milliseconds.
    method load {args} {
        my Load load {} $args
    }

    # Loads observations and permits a cache answer within the caller's age limit in milliseconds.
    # The driver's limit also applies. Use load for fresh evidence. Transactions read fresh.
    method load_kept {max_age_ms args} {
        my Load load_kept [list $max_age_ms] $args
    }

    method Load {operation extra args_list} {
        set options [::bigip::_options $args_list \
            {-kinds {} -keys {} -follow {} -partial 0 -whole 0 -timeout 0}]
        foreach option {-partial -whole} {
            if {![string is boolean -strict [dict get $options $option]]} {::bigip::_invalid "$option takes a Boolean"}
        }
        return [my own ::bigip::adaptor::View [my Native $operation \
            [lmap name [dict get $options -kinds] {::bigip::model::kind $name}] \
            [my Refs [dict get $options -keys]] [string map {_ -} [dict get $options -follow]] \
            [dict get $options -whole] [dict get $options -partial] [dict get $options -timeout] {*}$extra]]
    }

    # The refs of every object of a class or a kind, without their settings. The device answers.
    # -timeout is the limit of the wait in milliseconds.
    method names {class args} {
        my Names $class 0 $args
    }

    # As names, and permits a cache answer by the rule of load_kept.
    method names_kept {class max_age_ms args} {
        my Names $class $max_age_ms $args
    }

    method Names {class max_age_ms args_list} {
        set options [::bigip::_options $args_list {-timeout 0}]
        return [my Native names [::bigip::model::kind $class] [dict get $options -timeout] $max_age_ms]
    }

    # Reads the copy that traffic uses in the place of a WAF policy or an access profile, after a change
    # through a copy: a dictionary with the key, which is a ref, and the version, which changes with each
    # change of the copy. It is empty if traffic uses the object itself, or neither.
    method present_copy {original args} {
        set options [::bigip::_options $args {-timeout 0}]
        return [my Native present_copy [::bigip::model::_ref $original] [dict get $options -timeout]]
    }

    # The status of each cache in the driver, an inner cache before the outer one: a list of
    # dictionaries with entries, bytes, hits, misses and writes, the writes that run or are in doubt.
    method caches {} {return [my Native caches]}

    # Empties each cache of the device, for example after a change in the Configuration utility.
    method clear_caches {} {
        my Native clear_caches
        return
    }

    method Refs {objects} {
        return [lmap object $objects {::bigip::model::_ref $object}]
    }

    # Copies one verified original RRD image. The provider and its snapshot are command prefixes.
    method rrd_archive {origin dataset max_bytes provider args} {
        set options [::bigip::_options $args {-timeout 0}]
        return [my Native rrd_archive $origin $dataset $max_bytes $provider [dict get $options -timeout]]
    }

    # Streams a verified encrypted UCS into a private binary channel.
    method download_encrypted_ucs {request channel max_bytes args} {
        return [my Native download_encrypted_ucs $request $channel $max_bytes [my Timeout $args]]
    }

    # Joins device statistics to a view from load. Returns a dictionary with samples and diagnostics.
    method statistics {view class args} {
        set options [::bigip::_options $args {-timeout 0}]
        package require json
        return [::json::json2dict [my Native statistics [my View $view] [::bigip::model::kind $class] \
            [dict get $options -timeout]]]
    }

    # Counts scoped persistence records through a protected tmsh driver.
    # Returns a dictionary with device identity, query, host read time and count.
    method persistence_count {query args} {
        set options [::bigip::_options $args {-timeout 0}]
        if {![dict exists $query by] || ![dict exists $query address ip]} {
            ::bigip::_invalid "give a persistence selector and an IP address"
        }
        set by [dict get $query by]
        if {$by ni {client node pool_member}} {
            ::bigip::_invalid "unknown persistence scope"
        }
        set fields {by address}
        if {$by eq "pool_member"} {lappend fields pool port}
        foreach field [dict keys $query] {
            if {$field ni $fields} {::bigip::_invalid "unknown persistence selector field: $field"}
        }
        set address [dict get $query address]
        foreach field [dict keys $address] {
            if {$field ni {ip route_domain}} {::bigip::_invalid "unknown persistence address field: $field"}
        }
        package require json
        package require json::write
        set endpoint [list ip [::json::write string [dict get $address ip]]]
        if {[dict exists $address route_domain]} {
            set domain [dict get $address route_domain]
            if {![regexp {^(0|[1-9][0-9]*)$} $domain] || $domain > 4294967295} {
                ::bigip::_invalid "route_domain must be an unsigned 32-bit integer"
            }
            lappend endpoint route_domain $domain
        }
        set wire [list by [::json::write string $by] address [::json::write object {*}$endpoint]]
        if {$by eq "pool_member"} {
            if {![dict exists $query pool] || [dict get $query pool] eq {} ||
                ![dict exists $query port]} {
                ::bigip::_invalid "a persistence member query needs a pool path and a nonzero port"
            }
            set port [dict get $query port]
            if {![regexp {^[1-9][0-9]*$} $port] || $port > 65535} {
                ::bigip::_invalid "a persistence member port must be an integer from 1 to 65535"
            }
            lappend wire pool [::json::write string [dict get $query pool]] port $port
        }
        set count [::json::json2dict [my Native persistence_count [::json::write object {*}$wire] \
            [dict get $options -timeout]]]
        if {[dict exists $count query address route_domain] &&
            [dict get $count query address route_domain] eq "null"} {
            dict unset count query address route_domain
        }
        return $count
    }

    method View {view} {
        if {![info object isa object $view] || ![info object isa typeof $view ::bigip::adaptor::View]} {
            ::bigip::_invalid "expected a view of a load, not $view"
        }
        return [$view handle]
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
    # returns the list of claims. A key is an object or a ref. All claims are written, or none. With -expected, each object
    # must be as that view read it. -managed lists the managed fields: none is the full object.
    #
    # A claim is a dictionary with the authority, the key, the owner, the managed fields, the
    # revision if the source gave one, the digest, the actor, the approval, and at, the seconds
    # since 1970 of the adoption.
    method adopt {keys args} {
        set options [::bigip::_options $args \
            {-owner {} -managed {} -actor {} -approval {} -expected {} -timeout 0}]
        set expected [dict get $options -expected]
        if {$expected ne {}} {set expected [my View $expected]}
        return [my Native adopt [my Refs $keys] [dict get $options -owner] [dict get $options -managed] \
            [dict get $options -actor] [dict get $options -approval] $expected [dict get $options -timeout]]
    }

    # The claim of each key, or an empty value for a key without one. Reads the journal only.
    method claims {keys} {return [my Native claims [my Refs $keys]]}

    # Ends the claims of an owner, and leaves the objects in place. Returns the claims that ended.
    method relinquish {keys args} {
        set options [::bigip::_options $args {-owner {} -actor {} -approval {} -timeout 0}]
        return [my Native relinquish [my Refs $keys] [dict get $options -owner] [dict get $options -actor] \
            [dict get $options -approval] [dict get $options -timeout]]
    }
}
