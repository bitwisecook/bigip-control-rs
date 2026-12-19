# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

oo::class create ::bigip::Adaptor {
    superclass ::bigip::Layer
    variable driver authority handles endpoints

    constructor {source args} {
        set driver $source
        set connection {}
        set authority default
        if {[string match -* [lindex $args 0]]} {
            if {[llength $args] % 2} {error "adaptor options require values"}
            foreach {option value} $args {
                switch -- $option {
                    -bridge {set connection $value}
                    -authority {set authority $value}
                    default {error "unknown adaptor option: $option"}
                }
            }
        } else {
            if {[llength $args] > 2} {error "expected a bridge and optional authority"}
            if {[llength $args]} {set connection [lindex $args 0]}
            if {[llength $args] == 2} {set authority [lindex $args 1]}
        }
        set handles {}
        set endpoints {}
        next $connection
    }

    # A caller can destroy a handle, so a cached handle is used only if it still exists.
    method object {kind path} {
        set kind [::bigip::_kind $kind]
        set class ::bigip::ManagedObject
        dict for {family handle} $::bigip::managed_classes {
            if {$kind eq $family || ([string match */ $family] && [string match $family* $kind])} {
                set class $handle
                break
            }
        }
        if {![dict exists $handles $kind $path] ||
            ![info object isa object [dict get $handles $kind $path]]} {
            dict set handles $kind $path [my own $class [self] $authority $kind $path]
        }
        return [dict get $handles $kind $path]
    }

    method resolve {id} {
        if {[$id authority] ne $authority} {
            return -code error -errorcode {BIGIP wrong_authority} \
                "object belongs to [$id authority]; adaptor is bound to $authority"
        }
        return [my object [$id kind] [$id name]]
    }

    method parse_monitor_policy {expression} {
        return [my own ::bigip::MonitorPolicy [my monitor_policy $expression]]
    }

    method endpoint {text} {
        if {![dict exists $endpoints $text] ||
            ![info object isa object [dict get $endpoints $text]]} {
            dict set endpoints $text [my own ::bigip::Endpoint $text [my connection]]
        }
        return [dict get $endpoints $text]
    }

    method route {template} {
        return [my own ::bigip::RestRoute [self] $template]
    }

    method monitor_policy {expression} {
        my call monitor_policy text $expression
    }

    # Runs an operation on the device of the driver.
    method device {operation shape input} {
        set command [$driver command]
        if {$command ne {}} {tailcall my call $operation $shape $input $command [$driver verify_tls]}
        tailcall my call $operation $shape [dict replace $input driver $driver]
    }
    unexport device

    method observe {id fields {writer {}}} {
        if {[info object isa typeof $id ::bigip::ManagedObject]} {
            set id [$id id]
        }
        set input [dict create id $id fields $fields]
        if {$writer ne {}} {
            dict set input writer $writer
        }
        return [my result $id Projection [my device managed_observe projection $input]]
    }

    # Writes a secret to one field of an object that exists, such as the field `password` of
    # /Common/probe, which is an `ltm monitor http`. Only the driver gets the value of the
    # SecretToken, from its `-secrets` option. This then reads the field again, and makes sure
    # that the device encrypted the value. It does not save the configuration.
    #
    # Returns `encrypted`, or `not_shown` if the device accepted the change but does not show
    # the field. REST also ignores a field that the object does not have, so examine the name
    # of the field. If the value is not available or is not on the device, the error code is
    # {BIGIP SECRET reason}.
    method write_secret {component path field token} {
        ::bigip::_deprecated write_secret "a secret field of a transaction: \$tx secret key path token"
        ::bigip::_check_token $token
        if {[$driver command] eq {}} {
            set settings [$driver configuration]
            if {[dict get $settings kind] eq "archive" ||
                ([dict exists $settings tmsh] && [dict get $settings tmsh])} {
                return -code error -errorcode {BIGIP invalid_request} \
                    "an archive and tmsh over REST cannot write a secret"
            }
        }
        set input [dict create token $token \
            target [dict create component $component object $path field $field] \
            value [::bigip::_driver_secret $driver $token]]
        # The error options of Tcl contain the arguments of the calls, and thus the value.
        if {[catch {my device secret_write secret_write $input} answer options]} {
            set code [dict get $options -errorcode]
            if {[dict exists [lindex $code 2] secret reason]} {
                set code [list BIGIP SECRET [dict get [lindex $code 2] secret reason]]
            }
            return -code error -errorcode $code $answer
        }
        return [dict get $answer state]
    }

    method rest_target {route parameters query} {
        my call rest_bind rest_binding [dict create route $route parameters $parameters query $query]
    }

    method rest_inspect {method route {parameters {}} {query {}}} {
        my device rest_inspect inspection [dict create \
            method $method route $route parameters $parameters query $query]
    }

    method sample_connections {listenerPort} {
        my own ::bigip::ConnectionSample [my device connection_sample connection_sample \
            [dict create listener_port $listenerPort]]
    }

    method declared_applications {} {
        my own ::bigip::DeclaredApplications [my device declared_applications declared_list {}]
    }

    method declared_application {application} {
        my own ::bigip::DeclaredApplicationRead [my device declared_application declared_read \
            [dict create application $application]]
    }

    method check_declared {plan} {
        my own ::bigip::DeclaredCheck [my device declared_check declared_change \
            [$plan declarations]]
    }

    # Set only_writer to true only if nothing else changes the application until this
    # method returns. No device is qualified for a write yet. Thus a plan that needs a
    # request always causes the error deployment_blocked, and sends nothing.
    method apply_declared {plan {only_writer false}} {
        my own ::bigip::AppliedDeclaration [my call declared_apply declared_apply \
            [dict create driver $driver {*}[$plan declarations] only_writer $only_writer]]
    }

    method sample_timing {rule} {
        my own ::bigip::TimingSample [my device profile_timing_sample timing_sample \
            [dict create rule $rule]]
    }
}

oo::class create ::bigip::ManagedObject {
    superclass ::bigip::Owned
    variable adaptor path id folder

    constructor {connection authority kind qualifiedPath} {
        set adaptor $connection
        set path $qualifiedPath
        ::bigip::_path_parts $path 2
        set id [my own ::bigip::ObjectId [dict create authority $authority kind $kind name $path]]
    }
    method id {} {return $id}
    method path {} {return $path}
    method name {} {return [lindex [split $path /] end]}
    method folder {} {
        if {![info exists folder] || ![info object isa object $folder]} {
            set folder [my own ::bigip::Folder [string range $path 0 [expr {[string last / $path] - 1}]]]
        }
        return $folder
    }
    method partition {} {return [[my folder] partition]}
    method adaptor {} {return $adaptor}
    unexport adaptor
    method observe {fields {writer {}}} {
        return [$adaptor observe $id $fields $writer]
    }
    method property {field} {
        set result [$adaptor observe [$id to_dict] [list $field]]
        set observation [dict get $result observation]
        set state [dict get $observation state]
        if {$state ne "present" || ![dict exists $observation value $field]} {
            return -code error -errorcode [list BIGIP projection_unavailable $state] \
                "$path: cannot establish $field ($state)"
        }
        return [dict get $observation value $field]
    }
    method link {kind target} {
        if {$target in {{} null}} {return {}}
        if {![string match /* $target]} {
            set target [[my folder] path]/$target
        }
        return [$adaptor object $kind $target]
    }
    method read_fields {name fields} {
        set projection [my observe $fields]
        try {
            set observation [$projection observation]
            set state [$observation state]
            set revision [$observation revision]
            set value [$observation value]
            if {$state eq "present" && $revision ne {}} {
                foreach field $fields {
                    if {![dict exists $value $field]} {
                        return -code error -errorcode [list BIGIP projection_unavailable $state] \
                            "[my path]: cannot establish $name ($state)"
                    }
                }
                return [list $revision $value]
            }
            return -code error -errorcode [list BIGIP projection_unavailable $state] \
                "[my path]: cannot establish $name ($state)"
        } finally {
            $projection destroy
        }
    }
    unexport property link read_fields
}

oo::class create ::bigip::ObjectLink {
    variable parent field target

    constructor {source property destination} {
        set parent $source
        set field $property
        set target $destination
    }
    method parent {} {return $parent}
    method parent_prop {} {return $field}
    method target {} {return $target}
}

oo::class create ::bigip::VirtualServer {
    superclass ::bigip::ManagedObject
    method destination {} {return [[my adaptor] endpoint [my property destination]]}
    method pool {} {return [my link ltm/pool [my property pool]]}
    method pool_link {} {
        set pool [my pool]
        if {$pool eq {}} {return {}}
        return [my own ::bigip::ObjectLink [self] pool $pool]
    }
    method rules {} {return [lmap path [my property rule_paths] {my link ltm/rule $path}]}
    method read_configuration {} {
        lassign [my read_fields {virtual configuration} {destination pool rule_paths}] revision value
        return [my own ::bigip::VirtualReadback [dict create revision $revision \
            destination [[my adaptor] endpoint [dict get $value destination]] \
            pool [my link ltm/pool [dict get $value pool]] \
            rules [lmap path [dict get $value rule_paths] {my link ltm/rule $path}]]]
    }
}

oo::class create ::bigip::PoolMember {
    superclass ::bigip::Owned
    variable parent adaptor name address destination
    constructor {pool connection label endpoint} {
        set parent $pool
        set adaptor $connection
        set name $label
        set address $endpoint
    }
    method name {} {return $name}
    method parent {} {return $parent}
    method parent_prop {} {return members}
    method endpoint {} {
        if {$address in {{} null}} {return {}}
        if {![info exists destination] || ![info object isa object $destination]} {
            set destination [$adaptor endpoint $address]
        }
        return $destination
    }
}

oo::class create ::bigip::PoolReadback {
    superclass ::bigip::Owned
    variable stamp memberObjects policy

    constructor {revision members monitorPolicy} {
        set stamp $revision
        set memberObjects $members
        set policy [my own ::bigip::MonitorPolicy $monitorPolicy]
    }

    method revision {} {return $stamp}
    method members {} {return $memberObjects}
    method monitor_policy {} {return $policy}
}

oo::class create ::bigip::Pool {
    superclass ::bigip::ManagedObject
    variable members
    constructor {args} {set members {}; next {*}$args}
    method read_configuration {} {
        lassign [my read_fields {pool configuration} {member_endpoints monitor_policy}] revision value
        return [my own ::bigip::PoolReadback $revision \
            [my member_objects [dict get $value member_endpoints]] [dict get $value monitor_policy]]
    }
    method members {} {return [my member_objects [my property member_endpoints]]}
    method member_objects {rows} {
        set result {}
        foreach row $rows {
            set name [dict get $row name]
            if {![dict exists $members $row] || ![info object isa object [dict get $members $row]]} {
                dict set members $row [my own ::bigip::PoolMember [self] [my adaptor] $name [dict get $row endpoint]]
            }
            lappend result [dict get $members $row]
        }
        return $result
    }
    unexport member_objects
    method configured_endpoints {} {
        return [lmap source [my property members] {[my adaptor] endpoint $source}]
    }
    method monitor_policy {} {return [my own ::bigip::MonitorPolicy [my property monitor_policy]]}
    method destinations {} {
        return [lmap member [my members] {
            set endpoint [$member endpoint]
            if {$endpoint eq {}} {continue}
            set endpoint
        }]
    }
    method monitors {} {
        set policy [my monitor_policy]
        try {
            return [lmap path [$policy monitors] {my link ltm/monitor/tcp $path}]
        } finally {
            $policy destroy
        }
    }
}

oo::class create ::bigip::Rule {
    superclass ::bigip::ManagedObject
    method source {} {return [my property source]}
    method sample_timing {} {return [[my adaptor] sample_timing [my path]]}
}

oo::class create ::bigip::Monitor {
    superclass ::bigip::ManagedObject
    method type {} {return [my property type]}
    method interval {} {return [my property interval]}
    method timeout {} {return [my property timeout]}
    method read_timing {} {
        lassign [my read_fields {monitor timing} {interval timeout}] revision value
        return [my own ::bigip::MonitorTiming [dict set value revision $revision]]
    }
}

oo::class create ::bigip::DnsPool {
    superclass ::bigip::ManagedObject
    method record_type {} {return [my property record_type]}
    method member_names {} {return [my property members]}
}

oo::class create ::bigip::WideIp {
    superclass ::bigip::ManagedObject
    method record_type {} {return [my property record_type]}
    method pools {} {return [lmap path [my property pools] {my link gtm/pool/* $path}]}
}

namespace eval ::bigip {
    # Each class with its kind, or with its family of kinds when the text ends in "/", and
    # the kind that its constructor gives.
    variable managed_classes {}
    foreach {family kind constructor class} {
        ltm/virtual ltm/virtual virtual_server VirtualServer
        ltm/pool ltm/pool pool Pool
        ltm/rule ltm/rule rule Rule
        ltm/monitor/ ltm/monitor/tcp monitor Monitor
        gtm/pool/ gtm/pool/* dns_pool DnsPool
        gtm/wideip/ gtm/wideip/* wide_ip WideIp
    } {
        if {![info object isa class ::bigip::$class]} {
            oo::class create ::bigip::$class {superclass ::bigip::ManagedObject}
        }
        dict set managed_classes $family ::bigip::$class
        oo::define ::bigip::Adaptor method $constructor {path} [format {my object %s $path} $kind]
    }
    unset family kind constructor class

    # Constructors for kinds that no driver reads. They go in the next minor version: use
    # `object` with the kind in catalogue form.
    foreach {constructor kind} {
        dns_server_virtual gtm/server/virtual-servers
        profile ltm/profile/http
        firewall_policy security/firewall/policy
        waf_policy asm/policy
    } {
        oo::define ::bigip::Adaptor method $constructor {path} [format {
            puts stderr "bigip: %s is deprecated: use object %s"
            my object %s $path
        } $constructor $kind $kind]
    }
    unset constructor kind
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
        return [my new [::bigip::_adaptor open $native $providers]]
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
