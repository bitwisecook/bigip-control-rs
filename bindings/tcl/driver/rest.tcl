# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

oo::class create ::bigip::RestCatalogue {
    superclass ::bigip::Layer

    method request_target {route {parameters {}} {query {}}} {
        my call rest_bind rest_binding [dict create route $route parameters $parameters query $query]
    }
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

# Reads a bounded field projection from one running partition. The result is for discovery.
oo::define ::bigip::RestDriver method inventory {authority kind partition args} {
    set options [::bigip::_options $args {-fields {} -page_size 100 -max_rows 1000 -providers {} -timeout 0}]
    set page_size [dict get $options -page_size]
    set max_rows [dict get $options -max_rows]
    if {![regexp {^[1-9][0-9]*$} $page_size] || $page_size > 500} {
        ::bigip::_invalid "page_size must be an integer from 1 through 500"
    }
    if {![regexp {^[1-9][0-9]*$} $max_rows]} {
        ::bigip::_invalid "max_rows must be a positive integer"
    }
    set input [dict create authority $authority kind $kind partition $partition \
        fields [dict get $options -fields] page_size $page_size max_rows $max_rows]
    set wait [dict remove $options -fields -page_size -max_rows]
    return [my own ::bigip::RestInventory [my Invoke rest_inventory rest_inventory $input $wait]]
}

# One route of the catalogue on a device, for example /mgmt/tm/ltm/pool. It only reads. An HTTP error
# status is a response, and not an error. The options are those of a raw method.
#
#   set route [$driver route {/mgmt/tm/ltm/pool/{resource-id}} -providers $providers]
#   set pool [[$route get {/Common/web}] body]
oo::define ::bigip::RestDriver method route {template args} {
    return [my own ::bigip::RestRoute [self] $template $args]
}

oo::class create ::bigip::RestRoute {
    superclass ::bigip::Owned
    variable driver template options

    constructor {source path arguments} {
        ::bigip::_options $arguments {-providers {} -timeout 0}
        set driver [info object namespace $source]::my
        set template $path
        set options $arguments
    }
    method template {} {return $template}
    foreach {method verb} {get GET head HEAD options OPTIONS} {
        method $method {{parameters {}} {query {}}} [format {
            return [my own ::bigip::RestResponse [$driver Invoke rest_inspect inspection [dict create \
                method %s route $template parameters $parameters query $query] $options]]
        } $verb]
    }
}

# One bounded projection for inventory_snapshot.
proc ::bigip::inventory_request {authority kind partition args} {
    set options [::bigip::_options $args {-fields {} -page_size 100 -max_rows 1000}]
    return [list $authority $kind $partition [dict get $options -fields] \
        [dict get $options -page_size] [dict get $options -max_rows]]
}

# Pin related projections from the same verified member in one wait.
oo::define ::bigip::RestDriver method inventory_snapshot {projections args} {
    set options [::bigip::_options $args {-providers {} -timeout 0}]
    set providers [dict remove [::bigip::_providers [dict get $options -providers]] journal]
    set handle [my Native inventory_snapshot $providers $projections [dict get $options -timeout]]
    return [::bigip::InventorySnapshot new $handle]
}

# Capture a fixed plan and retain its native REST connection.
oo::define ::bigip::RestDriver method inventory_set {projections args} {
    set options [::bigip::_options $args {-providers {} -timeout 0}]
    set providers [dict remove [::bigip::_providers [dict get $options -providers]] journal]
    return [::bigip::InventorySet new [my Native inventory_set $providers $projections [dict get $options -timeout]]]
}

oo::class create ::bigip::InventorySet {
    superclass ::bigip::adaptor::Handle

    # A scope is a list of the catalogue kind and the exact partition.
    method refresh {scopes args} {
        set options [::bigip::_options $args {-timeout 0}]
        my Native inventory_refresh_set $scopes [dict get $options -timeout]
    }

    method snapshot {args} {
        set options [::bigip::_options $args {-timeout 0}]
        return [::bigip::InventorySnapshot new [my Native inventory_snapshot_set [dict get $options -timeout]]]
    }

    method projection {scope} {my Native inventory_projection_set $scope}
}

# Typed criteria for local inventory search.
proc ::bigip::inventory_name {text args} {
    set options [::bigip::_options $args {-max_edits 0}]
    return [list name $text [dict get $options -max_edits]]
}

proc ::bigip::inventory_field {field comparison args} {
    set comparisons {equals text-contains opaque-contains null unset}
    if {$comparison ni $comparisons || [llength $args] != ($comparison ni {null unset})} {
        ::bigip::_invalid "invalid inventory field comparison"
    }
    return [list $comparison $field {*}$args]
}

proc ::bigip::inventory_address {ip args} {
    set options [::bigip::_options $args {-field {} -route_domain any}]
    return [list address $ip [dict get $options -field] [dict get $options -route_domain]]
}

# A value for an exact comparison. Lists contain other typed inventory values.
proc ::bigip::inventory_value {type value} {
    if {$type ni {text integer flag address endpoint list}} {
        ::bigip::_invalid "invalid inventory comparison value type"
    }
    if {$type eq "integer"} {
        if {![string is entier -strict $value] || $value < -9223372036854775808 || $value > 9223372036854775807} {
            ::bigip::_invalid "expected a signed 64-bit inventory integer"
        }
        set value [expr {0 + $value}]
    }
    return [list $type $value]
}

oo::class create ::bigip::InventorySnapshot {
    superclass ::bigip::adaptor::Handle

    method identity {} {my Native inventory_identity}
    method observation {key} {my Native inventory_observation $key}
    method link {key field} {my Native inventory_link $key $field}

    # Omit -fields for all observed fields. An empty list projects identity and provenance only.
    method scan {kind args} {
        set options [::bigip::_options $args {-partition {} -fields {} -timeout 0}]
        set handle [my Native inventory_scan $kind [dict get $options -partition] [dict exists $args -fields] \
            [dict get $options -fields] [dict get $options -timeout]]
        return [::bigip::InventoryScan new $handle]
    }

    # All criteria must match. The result uses the current revision and makes no device request.
    method search {criteria args} {
        set options [::bigip::_options $args {-kind {} -partition {} -fields {} -timeout 0}]
        set handle [my Native inventory_search $criteria [dict get $options -kind] \
            [dict get $options -partition] [dict exists $args -fields] \
            [dict get $options -fields] [dict get $options -timeout]]
        return [::bigip::InventoryScan new $handle]
    }
}

# Destruction releases each handle independently of the snapshot and page.
oo::class create ::bigip::InventoryCursor {
    superclass ::bigip::adaptor::Handle
}

oo::class create ::bigip::InventoryScan {
    superclass ::bigip::adaptor::Handle

    method coverage {} {my Native inventory_coverage}
    method shares_revision {other} {
        my Native inventory_revision [::bigip::_handle_of $other ::bigip::InventoryScan scan]
    }

    # Returns a dictionary with owned rows and an optional cursor command.
    method page {limit args} {
        set options [::bigip::_options $args {-after {} -timeout 0}]
        set cursor [dict get $options -after]
        if {$cursor ne {}} {
            set cursor [::bigip::_handle_of $cursor ::bigip::InventoryCursor cursor]
        }
        set page [my Native inventory_page $limit $cursor [dict get $options -timeout]]
        set next [dict get $page next]
        if {$next ne {}} {
            dict set page next [::bigip::InventoryCursor new $next]
        }
        return $page
    }
}
