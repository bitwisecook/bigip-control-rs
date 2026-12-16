# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

proc ::bigip::_path_parts {path minimum} {
    set parts [lrange [split $path /] 1 end]
    if {![string match /* $path] || [llength $parts] < $minimum ||
        {} in $parts || "." in $parts || ".." in $parts} {
        error "expected a qualified BIG-IP path: $path"
    }
    return $parts
}

oo::class create ::bigip::RouteDomain {
    variable id

    constructor {number} {
        if {![::bigip::_unsigned $number 4294967295]} {
            error "invalid route domain: $number"
        }
        set id $number
    }
    method id {} {return $id}
    method text {} {return %$id}
}

oo::class create ::bigip::Partition {
    variable name
    constructor {partition} {
        lassign [::bigip::_path_parts /$partition 1] name
        if {$name ne $partition} {
            error "expected a partition name: $partition"
        }
    }
    method name {} {return $name}
    method path {} {return /$name}
}

oo::class create ::bigip::Folder {
    superclass ::bigip::Owned
    variable path names partition parent

    constructor {qualifiedPath} {
        set path $qualifiedPath
        set names [::bigip::_path_parts $path 1]
    }
    method path {} {return $path}
    method name {} {return [lindex $names end]}
    method segments {} {return [lrange $names 1 end]}
    method partition {} {
        if {![info exists partition] || ![info object isa object $partition]} {
            set partition [my own ::bigip::Partition [lindex $names 0]]
        }
        return $partition
    }
    method parent {} {
        if {[llength $names] == 1} {return {}}
        if {![info exists parent] || ![info object isa object $parent]} {
            set parent [my own ::bigip::Folder /[join [lrange $names 0 end-1] /]]
        }
        return $parent
    }
}

oo::class create ::bigip::ObjectPath {
    superclass ::bigip::Owned
    variable path names folder

    constructor {qualifiedPath} {
        set path $qualifiedPath
        set names [::bigip::_path_parts $path 2]
    }
    method text {} {return $path}
    method name {} {return [lindex $names end]}
    method folder {} {
        if {![info exists folder] || ![info object isa object $folder]} {
            set folder [my own ::bigip::Folder /[join [lrange $names 0 end-1] /]]
        }
        return $folder
    }
    method partition {} {return [[my folder] partition]}
}

oo::class create ::bigip::Endpoint {
    superclass ::bigip::Owned
    variable raw values folder domain

    constructor {text {connection {}}} {
        set raw $text
        if {$connection eq {}} {
            set bridge [::bigip::Bridge new]
            try {
                set values [$bridge call endpoint_parse text $raw]
            } finally {
                $bridge destroy
            }
        } else {
            set values [$connection call endpoint_parse text $raw]
        }
    }
    method text {} {return $raw}
    method address {} {return [dict get $values address]}
    method family {} {return [my optional family]}
    method ip {} {
        if {[my family] eq {}} {return {}}
        return [my address]
    }
    method route_domain {} {return [my optional route_domain]}
    method route_domain_object {} {
        set id [my route_domain]
        if {$id eq {}} {return {}}
        if {![info exists domain] || ![info object isa object $domain]} {
            set domain [my own ::bigip::RouteDomain $id]
        }
        return $domain
    }
    method port {} {return [my optional port]}
    method port_spelling {} {return [my optional port_spelling]}
    method folder {} {
        set path [my optional folder]
        if {$path eq {}} {return {}}
        if {![info exists folder] || ![info object isa object $folder]} {
            set folder [my own ::bigip::Folder $path]
        }
        return $folder
    }
    method partition {} {
        set folder [my folder]
        if {$folder eq {}} {return {}}
        return [$folder partition]
    }
    method optional {field} {
        set value [dict get $values $field]
        return [expr {$value eq "null" ? {} : $value}]
    }
    unexport optional
}

oo::class create ::bigip::Configuration {
    variable properties

    constructor {fields} {set properties $fields}
    method to_dict {} {return $properties}
    method encoded {} {return [::bigip::value dict $properties]}
}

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

# A Tcl value has no JSON type, so the caller must name the type. Type `json` holds JSON text,
# such as a saved manifest.
oo::class create ::bigip::Value {}
foreach type {null text number bool list dict json} {
    oo::objdefine ::bigip::Value method $type {{value {}}} \
        [format {::bigip::value %s $value} $type]
}
unset type

oo::class create ::bigip::Record {
    superclass ::bigip::Owned
    variable values cache

    constructor {configuration} {
        set values $configuration
        set cache {}
    }
    method to_dict {} {return $values}
    method read {name shape} {
        if {![dict exists $values $name]} {return {}}
        set value [dict get $values $name]
        if {$shape eq "-"} {return $value}
        if {$shape eq "?"} {return [expr {$value eq "null" ? {} : $value}]}
        if {$value in {{} null}} {return {}}
        if {$shape eq "counter"} {return [expr {$value + 0}]}
        if {![dict exists $cache $name]} {
            dict set cache $name [my wrap $shape $value]
        }
        return [dict get $cache $name]
    }
    method wrap {shape value} {
        lassign $shape type class
        switch -- $type {
            list {return [lmap item $value {my wrap $class $item}]}
            map {return [dict map {key item} $value {my wrap $class $item}]}
            default {
                if {[info object isa typeof $value ::bigip::$type]} {return $value}
                return [my own ::bigip::$type $value]
            }
        }
    }
    unexport read wrap
}

# Each record has pairs of field and shape. `-` gives the value, `?` changes null to
# an empty value, and `counter` also gives an integer. Other shapes give TclOO records.
foreach {name fields} {
    VirtualReadback {revision - destination - pool - rules -}
    ObjectId {authority - partition - kind - name -}
    Authority {kind - writer - members -}
    ServingPath {name - listener ObjectId dns_member ObjectId}
    DesiredObject {id ObjectId desired - requires {list ObjectId} borrowed -}
    Manifest {application - revision - authorities {map Authority} sites {list ServingPath}
              publication ObjectId objects {list DesiredObject}}
    Observation {state - revision - owner ? value - restorable -}
    ObservedObject {id ObjectId observation Observation}
    Projection {writer ? observation Observation}
    MonitorPolicy {mode - minimum - monitors -}
    MonitorTiming {revision - interval - timeout -}
    EstatePreview {steps {list PlannedChange} diagnostics {list ReadFailure}}
    PlannedChange {id ObjectId requires {list ObjectId} activation - action - reason ?}
    ReadFailure {id ObjectId message - class ? delivery ?}
    DeploymentBlocker {id ObjectId reason -}
    DeploymentCheck {ready - blockers {list DeploymentBlocker}}
    FixtureWrite {object ObjectId restoring - applied -}
    DeploymentOutcome {mode - failure ? pending {list ObjectId} writes {list FixtureWrite}
                       observed {list ObservedObject}}
    Rehearsal {manifest Manifest observed {list ObservedObject} reject ObjectId
               fail_verification ObjectId rollback_after_apply - block_drain - agents -}
    Ingress {listener ObjectId blue ObjectId green ObjectId}
    Rollout {strategy - stages -}
    Release {topology Manifest blue_revision - green_revision - ingress {map Ingress} rollout Rollout}
    ReleasePlan {application - blue_revision - green_revision - stages {list ReleaseStage}}
    ReleaseStage {stage - promotion - estate_revision - allocations {map TrafficAllocation} steps {list PlannedChange}}
    TrafficAllocation {ingress ObjectId before {list WeightedTarget} after {list WeightedTarget}}
    WeightedTarget {target ObjectId basis_points -}
    DeviceIdentity {member - version - build -}
    ConnectionSample {device DeviceIdentity table ConnectionTable}
    ConnectionTable {query ConnectionQuery connections {list Connection} warning ?}
    ConnectionQuery {listener_port -}
    Connection {client ConnectionEndpoint listener ConnectionEndpoint appliance ConnectionEndpoint
                origin ConnectionEndpoint client_leg LegCounters origin_leg LegCounters
                ip_protocol counter idle_seconds counter slot ? tmm counter}
    ConnectionEndpoint {ip - route_domain counter port counter}
    LegCounters {bytes_received counter bytes_sent counter packets_received counter packets_sent counter}
    DeclaredPlan {application - action - changes {list DeclaredChange} previous - desired -}
    DeclaredChange {kind - name - action - properties -}
    DeclaredApplications {device DeviceIdentity applications -}
    DeclaredApplicationRead {device DeviceIdentity application ObservedApplication}
    ObservedApplication {application - resources {list ObservedResource} settings - incomplete -}
    ObservedResource {kind - path - properties -}
    DeclaredCheck {device DeviceIdentity ready - blockers {list DeclaredBlocker} comparison DeclaredComparison}
    DeclaredBlocker {reason - message - partition - resource DeclaredMember}
    DeclaredMember {kind - name -}
    DeclaredComparison {missing {list DeclaredMember} unexpected {list DeclaredMember}
                        unconfirmed {list DeclaredUnconfirmed} incomplete -}
    DeclaredUnconfirmed {kind - name - property - doubt -}
    AppliedDeclaration {device DeviceIdentity application - action - comparison DeclaredComparison}
    ComparedApplication {application ObservedApplication comparison DeclaredComparison}
    TimingSample {device DeviceIdentity timing RuleTiming}
    RuleTiming {path - generation counter events {list EventTiming} warning ?}
    EventTiming {event - priority counter executions counter failures counter aborts counter
                 min_cycles counter avg_cycles counter max_cycles counter}
    Capture {virtual_path - rule - event - records - newest_first -}
    BytecodeRecord {code_hex - source_hex - command_count - literal_hex ? command_map_hex - command_map_offsets -}
    Replay {frames {list Frame} instructions {list OpcodeOccurrence} command_stacks {list StackCount}
            opcode_stacks {list StackCount} malformed_lines - incomplete_events - unattributed_records - capture_notices -}
    Frame {frame - subject - parent ? first_line - last_line ? first_raw_time - last_raw_time ? flow - tmm -}
    OpcodeOccurrence {opcode - parent ? line -}
    StackCount {stack - count -}
    Disassembly {build - handler_source - handler_source_sha256 - literal_hex ?
                 instructions {list Instruction} control_flow ControlFlow}
    Instruction {pc - opcode - mnemonic - operand_hex - operands {list Operand} literal_index ?
                 target_pc ? fallthrough_pc ? source SourceRange executions ?}
    Operand {kind - value -}
    SourceRange {start_byte - end_byte - start_line - end_line -}
    ControlFlow {blocks {list BasicBlock} edges {list FlowEdge}}
    BasicBlock {start_pc - end_pc -}
    FlowEdge {from_pc - to_pc - kind - lane -}
    RestResponse {status - headers - encoding - body -}
} {
    oo::class create ::bigip::$name {superclass ::bigip::Record}
    foreach {field shape} $fields {
        oo::define ::bigip::$name method $field {} [list my read $field $shape]
    }
}
unset name fields field shape

oo::objdefine ::bigip::ObjectId method from_path {authority kind path} {
    set parts [::bigip::_path_parts $path 2]
    my new [dict create authority $authority partition [lindex $parts 0] kind $kind name $path]
}

oo::define ::bigip::ObjectId {
    variable qualifiedPath

    method path {} {
        if {![info exists qualifiedPath] || ![info object isa object $qualifiedPath]} {
            set name [my name]
            if {[catch {::bigip::_path_parts $name 2} parts] || [lindex $parts 0] ne [my partition]} {
                return {}
            }
            set qualifiedPath [my own ::bigip::ObjectPath $name]
        }
        return $qualifiedPath
    }
}

oo::define ::bigip::ConnectionEndpoint {
    variable address

    method address_object {} {
        if {![info exists address] || ![info object isa object $address]} {
            set address [my own ::bigip::IPAddress [my ip] [my route_domain]]
        }
        return $address
    }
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

oo::define ::bigip::RestResponse method bytes {} {
    set raw [my read body_base64 -]
    if {$raw ne {}} {return [binary decode base64 $raw]}
    switch -- [my encoding] {
        base64 {return [binary decode base64 [my body]]}
        text {return [encoding convertto utf-8 [my body]]}
        json {error "the binding did not supply the original JSON bytes"}
        default {error "unknown BIG-IP response encoding"}
    }
}

oo::class create ::bigip::RestRoute {
    superclass ::bigip::Owned
    variable adaptor template

    constructor {connection path} {
        set adaptor $connection
        set template $path
    }
    method template {} {return $template}
    method request_target {{parameters {}} {query {}}} {
        $adaptor rest_target $template $parameters $query
    }
    foreach {method verb} {get GET head HEAD options OPTIONS} {
        method $method {{parameters {}} {query {}}} [format {
            return [my own ::bigip::RestResponse [$adaptor rest_inspect %s $template $parameters $query]]
        } $verb]
    }
}

oo::class create ::bigip::ManagedObject {
    superclass ::bigip::Owned
    variable adaptor path id folder

    constructor {connection authority kind qualifiedPath} {
        set adaptor $connection
        set path $qualifiedPath
        set parts [::bigip::_path_parts $path 2]
        set id [my own ::bigip::ObjectId [dict create authority $authority partition [lindex $parts 0] kind $kind name $path]]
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
    method pool {} {return [my link pool [my property pool]]}
    method pool_link {} {
        set pool [my pool]
        if {$pool eq {}} {return {}}
        return [my own ::bigip::ObjectLink [self] pool $pool]
    }
    method rules {} {return [lmap path [my property rule_paths] {my link rule $path}]}
    method read_configuration {} {
        lassign [my read_fields {virtual configuration} {destination pool rule_paths}] revision value
        return [my own ::bigip::VirtualReadback [dict create revision $revision \
            destination [[my adaptor] endpoint [dict get $value destination]] \
            pool [my link pool [dict get $value pool]] \
            rules [lmap path [dict get $value rule_paths] {my link rule $path}]]]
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
            return [lmap path [$policy monitors] {my link monitor $path}]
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
    method pools {} {return [lmap path [my property pools] {my link dns_pool $path}]}
}

namespace eval ::bigip {
    variable managed_classes {}
    foreach {kind constructor class} {
        virtual virtual_server VirtualServer
        pool pool Pool
        rule rule Rule
        monitor monitor Monitor
        dns_pool dns_pool DnsPool
        wide_ip wide_ip WideIp
        dns_server_virtual dns_server_virtual DnsServerVirtual
        profile profile Profile
        firewall_policy firewall_policy FirewallPolicy
        waf_policy waf_policy WafPolicy
    } {
        if {![info object isa class ::bigip::$class]} {
            oo::class create ::bigip::$class {superclass ::bigip::ManagedObject}
        }
        dict set managed_classes $kind ::bigip::$class
        oo::define ::bigip::Adaptor method $constructor {path} [format {my object %s $path} $kind]
    }
    unset kind constructor class
}
