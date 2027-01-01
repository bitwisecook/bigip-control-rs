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
    variable raw address family domain

    # The host can have its route domain, such as 192.0.2.10%5, and can be `any` or `any6`.
    constructor {host {routeDomain {}}} {
        set raw $host[expr {$routeDomain eq {} ? {} : "%$routeDomain"}]
        if {$routeDomain eq {}} {
            regexp {^([^%]+)%(.*)$} $host -> host routeDomain
        }
        switch -- $host {
            any {set host 0.0.0.0}
            any6 {set host ::}
        }
        lassign [::bigip::_address $host] family address
        if {$routeDomain ne {} && ![::bigip::_unsigned $routeDomain 4294967295]} {
            error "invalid route domain: $routeDomain"
        }
        set domain $routeDomain
    }

    # The text as it was read or given.
    method text {} {return $raw}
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

# Where a monitor sends its probes, such as *:80 or 192.0.2.5:*.
oo::class create ::bigip::ProbeTarget {
    variable raw host port bare

    constructor {target} {
        set raw $target
        set leaf [lindex [split $target /] end]
        set six [expr {[string match {\*.*} $leaf] || [regexp -all : $leaf] > 1}]
        set split [string last [expr {$six ? "." : ":"}] $leaf]
        set bare [expr {$split < 0}]
        set host [expr {$bare ? $leaf : [string range $leaf 0 $split-1]}]
        set port [expr {$bare ? {} : [string range $leaf $split+1 end]}]
        if {$host eq "*"} {
            set host {}
        } else {
            [::bigip::IPAddress new $host] destroy
        }
        if {$port eq "*"} {
            set port {}
        } elseif {!$bare && ![::bigip::_unsigned $port 65535]} {
            error "invalid port: $port"
        }
    }

    # The text as it was read or given.
    method text {} {return $raw}
    # The text of the address, for ::bigip::IPAddress. It is empty for the address of the member or the
    # node that uses the monitor.
    method address {} {return $host}
    # The number of the port. It is empty for the port of the member.
    method port {} {return $port}
    # True if the text has no port, such as * for a monitor of the type icmp.
    method bare {} {return $bare}
}

# An IPv4 or IPv6 network in the forms of BIG-IP. A text without a prefix length is one address, and
# `any` and `any6` are every address.
oo::class create ::bigip::IPNetwork {
    variable raw address family domain length prefix

    constructor {network} {
        set raw $network
        set text [string map {any6 ::/0 any 0.0.0.0/0} $network]
        if {![regexp {^([^/%]+)(?:%([0-9]+))?(?:/([0-9]+))?$} $text -> host domain length]} {
            error "expected an IPv4 or IPv6 network: $network"
        }
        lassign [::bigip::_address $host] family address
        if {$domain ne {} && ![::bigip::_unsigned $domain 4294967295]} {
            error "invalid route domain: $domain"
        }
        set limit [expr {$family == 4 ? 32 : 128}]
        if {$length eq {}} {set length $limit}
        if {![::bigip::_unsigned $length $limit]} {
            error "invalid prefix length: $length"
        }
        set prefix [::ip::prefix $address/$length]
    }

    # The text as it was read or given. For BIG-IP, 192.0.2.5 and 192.0.2.5/32 are different entries of
    # a list, so write this text back.
    method text {} {return $raw}
    # The address, with the bits of a host.
    method address {} {return $address}
    method family {} {return $family}
    method route_domain {} {return $domain}
    # The number of fixed bits.
    method prefix {} {return $length}
    # The network in its standard form, without the bits of a host.
    method cidr {} {return $prefix/$length}

    # True if an address is in the network. It does not compare the route domains.
    method contains {ip} {
        if {[$ip family] != $family} {
            return 0
        }
        expr {[::ip::prefix [$ip address]/$length] eq $prefix}
    }
}
