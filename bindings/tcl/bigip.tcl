# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

package require Tcl 8.6 9.0

namespace eval ::bigip {
    variable shapes {
        object_id {authority text partition text kind text name text}
        authority {kind text writer text members {list text}}
        object {id object_id desired json requires {list object_id} borrowed bool}
        site {name text listener object_id dns_member object_id}
        manifest {application text revision text authorities {map authority} sites {list site} publication object_id objects {list object}}
        observation {state text revision text owner text value json restorable bool}
        observed {id object_id observation observation}
        estate {manifest manifest observed {list observed}}
        rehearsal {manifest manifest observed {list observed} reject object_id fail_verification object_id rollback_after_apply bool block_drain bool agents {map secret_map}}
        driver {kind text path text format text passphrase text host text port uint username text password text verify_tls bool timeout_seconds number tmsh bool known_hosts text}
        connected_estate {manifest manifest drivers {map driver}}
        rest_binding {route text parameters {list text} query {map text}}
        inspection {driver driver method text route text parameters {list text} query {map text}}
        projection {driver driver id object_id fields {list text} writer text}
        ingress {listener object_id blue object_id green object_id}
        rollout {strategy text stages {list {map uint}}}
        release {topology manifest blue_revision text green_revision text ingress {map ingress} rollout rollout}
        timing {rule text document text}
        timing_sample {driver driver rule text}
        connection_sample {driver driver listener_port uint}
        declared_plan {previous json desired json}
        declared_compare {declaration json response json}
        declared_rehearse {previous json desired json current json fault text}
        estate_secrets {manifest manifest}
        secret_lookup {map secret_map application text tokens {list json}}
        secret_field {component text object text field text}
        secret_write {driver driver target secret_field token json value text}
        declared_list {driver driver}
        declared_read {driver driver application text}
        declared_change {driver driver previous json desired json}
        declared_apply {driver driver previous json desired json only_writer bool}
        replay {virtual_path text rule text event text records text newest_first bool}
        record {code_hex text source_hex text command_count uint literal_hex {list text} command_map_hex text command_map_offsets {list uint}}
    }
}

# Returns a node {kind value}. The kinds are null, text, number, false, true, list, dict
# and JSON text, from 0 to 7. They must match the constants in native/src/lib.rs.
proc ::bigip::_typed {shape value} {
    variable shapes
    switch -- [lindex $shape 0] {
        text {return [list 1 $value]}
        tmsh_arguments {return [_tmsh_arguments $value]}
        secret_map {return [list 1 [$value text]]}
        uint - number {
            set pattern {^(0|[1-9][0-9]*)$}
            if {$shape eq "number"} {
                set pattern {^(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$}
            }
            if {![regexp $pattern $value]} {
                return -code error "expected an unsigned decimal $shape"
            }
            return [list 2 $value]
        }
        bool {
            if {![string is boolean -strict $value]} {
                return -code error "expected a boolean"
            }
            return [list [expr {$value ? 4 : 3}] {}]
        }
        json {
            if {[info object isa typeof $value ::bigip::Configuration]} {
                return [_typed json [$value encoded]]
            }
            if {[info object isa typeof $value ::bigip::Endpoint]} {
                return [list 1 [$value text]]
            }
            if {[string match {@bigip/value *} $value]} {
                return [lindex $value 1]
            }
            return [list 7 $value]
        }
        list {
            set encoded [lmap item $value {_typed [lindex $shape 1] $item}]
            return [list 5 $encoded]
        }
        map {
            set encoded [dict map {key item} $value {_typed [lindex $shape 1] $item}]
            return [list 6 $encoded]
        }
        default {
            if {[info object isa typeof $value ::bigip::Record]} {
                set value [$value to_dict]
            }
            if {[string match {@bigip/value *} $value]} {
                return [lindex $value 1]
            }
            set fields [dict get $shapes $shape]
            set encoded [dict map {key item} $value {
                if {![dict exists $fields $key]} {
                    return -code error "unknown $shape field: $key"
                }
                _typed [dict get $fields $key] $item
            }]
            return [list 6 $encoded]
        }
    }
}

proc ::bigip::value {type {data {}}} {
    switch -- $type {
        null {set node {0 {}}}
        text {set node [list 1 $data]}
        number {
            if {![regexp {^-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$} $data]} {
                return -code error "expected a decimal number"
            }
            set node [list 2 $data]
        }
        bool {set node [_typed bool $data]}
        list {set node [_typed {list json} $data]}
        dict {set node [_typed {map json} $data]}
        json {set node [list 7 $data]}
        default {return -code error "unknown BIG-IP value type: $type"}
    }
    return [list @bigip/value $node]
}

proc ::bigip::_pack {node buffer {depth 0}} {
    upvar 1 $buffer tokens
    if {$depth > 128} {
        return -code error -errorcode {BIGIP invalid_request} "typed values are limited to 128 levels"
    }
    lassign $node kind value
    switch -- $kind {
        5 {
            lappend tokens [list $kind [llength $value]]
            foreach child $value {
                _pack $child tokens [expr {$depth + 1}]
            }
        }
        6 {
            lappend tokens [list $kind [dict size $value]]
            dict for {key child} $value {
                lappend tokens [list 1 $key]
                _pack $child tokens [expr {$depth + 1}]
            }
        }
        default {lappend tokens $node}
    }
}

proc ::bigip::_json {node} {
    lassign $node kind value
    switch -- $kind {
        0 {return null}
        1 {return [::json::write string $value]}
        2 - 7 {return $value}
        3 {return false}
        4 {return true}
        5 {return [::json::write array {*}[lmap child $value {_json $child}]]}
        6 {
            set fields {}
            dict for {key child} $value {
                lappend fields $key [_json $child]
            }
            return [::json::write object {*}$fields]
        }
    }
}

oo::class create ::bigip::Bridge {
    variable executable

    constructor {{command {}}} {
        set executable $command
    }

    method invoke {request} {
        if {$executable ne {}} {
            return [exec -ignorestderr -- $executable binding << $request]
        }
        package require bigip::native 1.0
        tailcall ::bigip::_native_json $request
    }

    # With a command, the operation uses a driver that you write, and not one in the input.
    #
    # The `driver` of the input, or each of its `drivers`, is a Driver object. Only this method
    # reads its settings, which hold its password. Tcl would put them in the trace and the
    # error stack of an error, so an error from here keeps only its message and its code.
    method call {operation shape input {command {}} {verifies 0}} {
        try {
            my Run $operation $shape $input $command $verifies
        } on error {message options} {
            ::bigip::_settings_error $options $message
        }
    }

    method Run {operation shape input command verifies} {
        if {[dict exists $input driver]} {
            dict set input driver [::bigip::_settings [dict get $input driver]]
        }
        if {[dict exists $input drivers]} {
            dict set input drivers [dict map {authority driver} [dict get $input drivers] {
                ::bigip::_settings $driver
            }]
        }
        set node [::bigip::_typed $shape $input]
        if {$executable eq {}} {
            package require bigip::native 1.0
            set tokens {}
            ::bigip::_pack $node tokens
            if {$command ne {}} {tailcall ::bigip::_native_call $operation $tokens $command $verifies}
            tailcall ::bigip::_native_call $operation $tokens
        }
        if {$command ne {}} {
            return -code error -errorcode {BIGIP invalid_request} \
                "a driver that you write needs the native package, and not a bridge program"
        }
        package require json
        package require json::write
        set value [::bigip::_json $node]
        # This operation takes its record as JSON text, not as an object.
        if {$operation eq "profile_disassemble"} {
            set value [::json::write string $value]
        }
        set request [::json::write object version 1 operation [::json::write string $operation] input $value]
        set response [::json::json2dict [my invoke $request]]
        if {[dict get $response version] ne "1" ||
            [dict exists $response result] == [dict exists $response error]} {
            return -code error -errorcode {BIGIP INVALID_ENVELOPE} "invalid BIG-IP response envelope"
        }
        if {[dict exists $response error]} {
            set failure [dict get $response error]
            set code [list BIGIP [dict get $failure code]]
            if {[dict exists $failure detail]} {
                lappend code [dict get $failure detail]
            }
            return -code error -errorcode $code [dict get $failure message]
        }
        return [dict get $response result]
    }
}

oo::class create ::bigip::Driver {
    variable settings resolver

    # The options are pairs. `-secrets` is the resolver for the `write_secret` method of an
    # adaptor, which is a command prefix.
    constructor {configuration args} {
        set settings $configuration
        set resolver {}
        if {[llength $args] % 2} {error "driver options require values"}
        foreach {option value} $args {
            if {$option ne "-secrets"} {error "unknown driver option: $option"}
            set resolver $value
        }
    }

    # Returns the settings without the password and the passphrase.
    method configuration {} {
        return [dict remove $settings password passphrase]
    }
    # The full settings. Only ::bigip::_settings calls it, for the input of an operation.
    method Settings {} {
        return $settings
    }
    method secrets {} {
        return $resolver
    }

    # Only a driver that you write has a command.
    method command {} {}
    # True if the command of the driver verifies the certificate of the appliance.
    method verify_tls {} {return 0}
}

# A driver that you write, with your own HTTP client. It is a command prefix. The library
# makes each request, and decodes and checks each answer. The driver adds the credentials.
#
# The command gets one more argument, sends the request one time, and returns the answer
# with any status. It runs at the global level. The request is a dictionary:
#
#   method   The HTTP method.
#   target   The path and the query, without the host.
#   headers  A list of names and values, as for the package http.
#   body     The bytes to send. They can contain the value of a secret, so do not log them.
#
# Give the option `-verify_tls 1` if the command verifies the certificate of the appliance.
# The library sends a secret only through a driver that does, because another host could
# read it.
#
# The answer is a dictionary with the `status`, the `headers` and the `body`. The body is
# bytes, so do not decode it. Without headers or a body, you can omit the two fields.
#
# If the command causes an error, the library reports that the result is not known. The
# text of that error stays out of the message and the error options, because it can repeat
# the request. The method `failure` returns it.
#
# An estate and the method `apply_declared` of an adaptor need a driver of the library.
oo::class create ::bigip::RestDriver {
    superclass ::bigip::Driver
    variable sender failure verifies

    constructor {command args} {
        set verifies 0
        set options {}
        if {[llength $args] % 2} {error "driver options require values"}
        foreach {option value} $args {
            if {$option eq "-verify_tls"} {
                if {![string is boolean -strict $value]} {error "-verify_tls requires a Boolean value"}
                set verifies [expr {$value ? 1 : 0}]
            } else {
                lappend options $option $value
            }
        }
        next {} {*}$options
        set sender $command
        set failure {}
    }

    method verify_tls {} {return $verifies}

    method configuration {} {
        return -code error -errorcode {BIGIP invalid_request} \
            "an estate and apply_declared need a driver of the library"
    }
    method Settings {} {
        my configuration
    }
    method command {} {return [list [self] send]}

    # Returns the message and the error options of the last request, or an empty list if it
    # had an answer. They can contain the value of a secret, so do not log them.
    method failure {} {return $failure}

    # Returns the answer in the form for send_request in native/bigip.c.
    method send {request} {
        set failure {}
        if {![catch {uplevel #0 [list {*}$sender $request]} answer options] &&
            ![catch {::bigip::_answer $answer} answer options]} {
            return $answer
        }
        set failure [list $answer $options]
        error "the command of the driver failed"
    }
}

proc ::bigip::_answer {answer} {
    set answer [dict merge {headers {} body {}} $answer]
    set status [dict get $answer status]
    set headers [dict get $answer headers]
    set body [dict get $answer body]
    if {![regexp {^[1-9][0-9]{2}$} $status]} {error "the status is not an HTTP status"}
    if {[regexp {[^\u0000-\u00ff]} $body]} {error "the body is not bytes"}
    if {[llength $headers] % 2} {error "a header has no value"}
    return [list [list 1 $status] [list 8 $body] {*}[lmap text $headers {list 1 $text}]]
}

oo::class create ::bigip::IControlRest {
    superclass ::bigip::Driver

    constructor {configuration args} {
        next [dict replace $configuration kind rest] {*}$args
    }
}

oo::class create ::bigip::TMSH {
    superclass ::bigip::Driver

    # The options can follow a transport, which is `ssh` by default.
    constructor {configuration args} {
        set transport ssh
        if {[llength $args] % 2} {set args [lassign $args transport]}
        switch -- $transport {
            ssh {next [dict replace $configuration kind ssh] {*}$args}
            rest {next [dict replace $configuration kind rest tmsh true] {*}$args}
            default {error "unknown tmsh carrier: $transport"}
        }
    }
}

oo::class create ::bigip::Archive {
    superclass ::bigip::Driver

    constructor {format path {options {}}} {
        next [dict replace $options kind archive format $format path $path]
    }
}

foreach format {SCF UCS QKView} {
    oo::class create ::bigip::$format {
        superclass ::bigip::Archive
    }
    oo::define ::bigip::$format constructor {path {options {}}} \
        [format {next %s $path $options} [string tolower $format]]
}
unset format

oo::class create ::bigip::Owned {
    variable nextChild

    method own {class args} {
        return [$class create [namespace current]::child[incr nextChild] {*}$args]
    }
    unexport own
}

oo::class create ::bigip::Layer {
    superclass ::bigip::Owned
    variable bridge ownBridge

    constructor {{connection {}}} {
        set ownBridge [expr {$connection eq {}}]
        if {$ownBridge} {
            set bridge [::bigip::Bridge new]
        } else {
            set bridge $connection
        }
    }

    destructor {
        if {$ownBridge} {
            $bridge destroy
        }
    }

    method call {operation shape input args} {
        tailcall $bridge call $operation $shape $input {*}$args
    }
    method connection {} {return $bridge}
    method result {input class data} {
        if {[info object isa typeof $input ::bigip::Record]} {
            return [my own ::bigip::$class $data]
        }
        return $data
    }
    unexport call connection result
}

oo::class create ::bigip::RestCatalogue {
    superclass ::bigip::Layer

    method request_target {route {parameters {}} {query {}}} {
        my call rest_bind rest_binding [dict create route $route parameters $parameters query $query]
    }
}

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
        set class [dict get $::bigip::managed_classes $kind]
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
        set object [my object [$id kind] [$id name]]
        if {[[$object partition] name] ne [$id partition]} {
            return -code error -errorcode {BIGIP invalid_request} "object identity does not match its partition"
        }
        return $object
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

oo::class create ::bigip::Profiler {
    superclass ::bigip::Layer

    method parse_timing {rule document} {
        my own ::bigip::RuleTiming [my call profile_timing_decode timing [dict create rule $rule document $document]]
    }

    method replay {capture} {
        return [my result $capture Replay [my call profile_replay replay $capture]]
    }

    method disassemble {record} {
        return [my result $record Disassembly [my call profile_disassemble record $record]]
    }
}

source [file join [file dirname [info script]] values.tcl]
source [file join [file dirname [info script]] model.tcl]
source [file join [file dirname [info script]] secrets.tcl]
source [file join [file dirname [info script]] tmsh.tcl]

package provide bigip::binding 2.0
