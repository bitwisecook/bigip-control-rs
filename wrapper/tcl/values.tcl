# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

proc ::bigip::_address {host} {
    package require ip
    set family [::ip::version $host]
    if {[string first / $host] >= 0 || $family ni {4 6} ||
        ($family == 4 && ![regexp {^(0|[1-9][0-9]{0,2})(\.(0|[1-9][0-9]{0,2})){3}$} $host]) ||
        [catch {::ip::normalize $host} address]} {
        error "expected an IPv4 or IPv6 address: $host"
    }
    return [list $family $address]
}

proc ::bigip::_unsigned {value maximum} {
    expr {[regexp {^(0|[1-9][0-9]*)$} $value] && $value <= $maximum}
}

oo::class create ::bigip::IPAddress {
    variable address family domain

    constructor {host {routeDomain {}}} {
        lassign [::bigip::_address $host] family address
        if {$routeDomain ne {} && ![::bigip::_unsigned $routeDomain 4294967295]} {
            error "invalid route domain: $routeDomain"
        }
        set domain $routeDomain
    }

    method address {} {return $address}
    method family {} {return $family}
    method route_domain {} {return $domain}

    method endpoint {{port {}} {folder {}}} {
        if {$port in {* any all}} {
            set port 0
        }
        if {$port ne {} && ![::bigip::_unsigned $port 65535]} {
            error "invalid port: $port"
        }
        if {$folder ne {} &&
            (![string match /* $folder] || {} in [lrange [split $folder /] 1 end] ||
            "." in [split $folder /] || ".." in [split $folder /])} {
            error "expected an absolute partition or folder: $folder"
        }
        set scoped $address
        if {$domain ne {}} {
            append scoped % $domain
        }
        if {$port ne {}} {
            if {$family == 6} {
                set scoped [format {[%s]} $scoped]
            }
            append scoped : $port
        }
        if {$folder ne {}} {
            return $folder/$scoped
        }
        return $scoped
    }
    method as_endpoint {{port {}} {folder {}}} {
        return [::bigip::Endpoint new [my endpoint $port $folder]]
    }

}

oo::class create ::bigip::IPNetwork {
    variable family prefix length

    constructor {cidr} {
        if {![regexp {^([^/]+)/([^/]+)$} $cidr -> host bits]} {
            error "expected an IPv4 or IPv6 CIDR network: $cidr"
        }
        lassign [::bigip::_address $host] family address
        set limit [expr {$family == 4 ? 32 : 128}]
        if {![::bigip::_unsigned $bits $limit]} {
            error "invalid prefix length: $bits"
        }
        set length $bits
        set prefix [::ip::prefix $address/$length]
    }

    method family {} {return $family}
    method cidr {} {return $prefix/$length}

    method contains {ip} {
        if {[$ip family] != $family} {
            return 0
        }
        expr {[::ip::prefix [$ip address]/$length] eq $prefix}
    }
}
