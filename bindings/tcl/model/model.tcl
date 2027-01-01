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

# Runs a text operation through the supplied native client, or creates one.
proc ::bigip::_offline {client operation text} {
    if {$client ne {}} {return [$client call $operation text $text]}
    set client [::bigip::Client new]
    try {
        return [$client call $operation text $text]
    } finally {
        $client destroy
    }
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
        set values [::bigip::_offline $connection endpoint_parse $raw]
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
    # One value for all endpoints that are equal, for the key of a dictionary: the folder, the
    # address, the route domain and the port number, where an empty item is absent.
    method id {} {
        return [list [my optional folder] [my address] [my route_domain] [my port]]
    }
    method equals {other} {return [expr {[my id] eq [$other id]}]}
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
    ObjectId {authority - kind - name -}
    Authority {kind - writer - members -}
    ServingPath {name - listener ObjectId dns_member ObjectId}
    DesiredObject {id ObjectId desired - requires {list ObjectId} borrowed -}
    Manifest {application - revision - authorities {map Authority} sites {list ServingPath}
              publication ObjectId objects {list DesiredObject}}
    Observation {state - revision - owner ? value - restorable -}
    ObservedObject {id ObjectId observation Observation}
    MonitorPolicy {mode - minimum - monitors -}
    EstatePreview {steps {list PlannedChange} diagnostics {list ReadDiagnostic}}
    PlannedChange {id ObjectId requires {list ObjectId} activation - action - reason ?}
    ReadDiagnostic {id ObjectId code - message - class - delivery -}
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
    RrdSample {device DeviceIdentity read_started_at_ms counter history RrdHistory}
    RrdHistory {query RrdQuery columns - observed_step_seconds counter rows {list RrdRow}}
    RrdQuery {dataset - start counter end counter resolution counter}
    RrdRow {unix_seconds counter values -}
    ConnectionTable {query ConnectionQuery connections {list SampledConnection} warning ?}
    ConnectionQuery {listener_port -}
    ConnectionLookupSample {device DeviceIdentity query ConnectionLookup read_started_at ConnectionReadTime
                            connections {list SampledConnection} warning ?}
    ConnectionLookup {endpoints {map ConnectionFilter} max_rows counter}
    ConnectionFilter {type - ip ? route_domain counter port counter}
    ConnectionReadTime {secs_since_epoch counter nanos_since_epoch counter}
    SampledConnection {client ConnectionEndpoint listener ConnectionEndpoint appliance ConnectionEndpoint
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
    RestInventory {authority - member - version - build - read_at_ms counter observations {list InventoryObservation}}
    InventoryObservation {key InventoryKey source - presence - revision counter fields {map InventoryField}}
    InventoryKey {kind - name -}
    InventoryField {state - value InventoryValue raw ?}
    InventoryValue {type - value -}
} {
    oo::class create ::bigip::$name {superclass ::bigip::Record}
    foreach {field shape} $fields {
        oo::define ::bigip::$name method $field {} [list my read $field $shape]
    }
}
unset name fields field shape

# A key from a full path. The kind is in catalogue form, such as ltm/pool.
oo::objdefine ::bigip::ObjectId method from_path {authority kind path} {
    ::bigip::_path_parts $path 2
    my new [dict create authority $authority kind $kind name $path]
}

# Parses the `monitor` field of a pool, such as {min 1 of { /Common/tcp /Common/http }}. No I/O.
oo::objdefine ::bigip::MonitorPolicy method parse {expression {client {}}} {
    my new [::bigip::_offline $client monitor_policy $expression]
}

# The endpoint of a pool member, from its observation in a view, or empty if it has no address. No
# I/O.
oo::objdefine ::bigip::Endpoint method of_member {member} {
    package require bigip::native 1.0
    set address {}
    if {[dict exists $member fields address value]} {set address [dict get $member fields address value]}
    set found [::bigip::_adaptor member_endpoint [lindex [dict get $member key] 1] $address]
    if {$found eq {}} {return {}}
    set text [dict get $found address]
    if {[dict exists $found route_domain]} {append text % [dict get $found route_domain]}
    if {[dict exists $found port]} {
        if {[dict get $found family] == 6} {set text \[$text\]}
        append text : [dict get $found port]
    }
    return [my new $text]
}

oo::define ::bigip::ObjectId {
    variable qualifiedPath

    # The full path, or empty if the name is not a full path.
    method path {} {
        if {![info exists qualifiedPath] || ![info object isa object $qualifiedPath]} {
            set name [my name]
            if {[catch {::bigip::_path_parts $name 2}]} {
                return {}
            }
            set qualifiedPath [my own ::bigip::ObjectPath $name]
        }
        return $qualifiedPath
    }

    # The first folder of the name, or empty if the name is not a full path.
    method partition {} {
        set path [my path]
        if {$path eq {}} {return {}}
        return [[$path partition] name]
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
