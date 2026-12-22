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
