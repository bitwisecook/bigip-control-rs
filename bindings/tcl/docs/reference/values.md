# Tcl IP addresses and networks

[Tcl API reference](index.md)

`::bigip::IPAddress new host ?routeDomain?` accepts IPv4 and IPv6.
The host can have its route domain, as in `192.0.2.10%5`, and it can be `any` or `any6`.
`text` returns the text that you gave. `address` returns the normalised host, `family` returns the integer 4 or 6, and
`route_domain` returns the optional route domain ID.

`$address endpoint ?port? ?folder?` renders an IP endpoint for a pool member
or a virtual server destination. The folder must be absolute, for example
`/Common/App`. If the port is empty, the endpoint has no port. An explicit `0`,
`*`, `any` or `all` becomes the wildcard port `0`. An explicit route domain ID
of zero stays in the endpoint.

An IPv6 endpoint with a port has brackets, as in `[2001:db8::10]:443`. BIG-IP
writes `2001:db8::10.443`. The readers accept the two forms.

`::bigip::IPNetwork new text` accepts an IPv4 or IPv6 network. `text` returns the text that
you gave: BIG-IP keeps `192.0.2.5` and `192.0.2.5/32` as different entries of a list. `address`,
`prefix`, `route_domain`, `cidr` and `family` describe the network. One address has the prefix of
its full length, and `any` has the prefix 0. `$network contains $address` compares only the IP
address. It ignores the route domain. The `ip` package from Tcllib normalises
addresses and calculates prefixes.

`::bigip::ProbeTarget new text` reads the destination of a monitor, such as `*:80` or
`192.0.2.5:*`. `address` is empty for the address of the member or the node that uses the
monitor, and `port` is empty for the port of the member. `bare` is true if the text has no
port, as for a monitor of the type `icmp`.

```tcl
package require bigip::binding

# Parse the address of the virtual server and the network of the site.
set address [::bigip::IPAddress new 192.0.2.10 0]
set network [::bigip::IPNetwork new 192.0.2.0/24]
try {
    # Make sure that the address is in the network of the site.
    if {![$network contains $address]} {
        error "virtual destination is outside the site's network"
    }

    # Describe the virtual server for the manifest of an estate.
    set desired [::bigip::value dict [dict create \
        destination [::bigip::value text [$address endpoint 443 /Common/App]] \
        pool [::bigip::value text /Common/App/checkout-backend]]]
} finally {
    $network destroy
    $address destroy
}
```

## Kind-specific properties

The `desired` field of an object and the `value` field of an observation of an estate
have a different schema for each kind. For these fields, use
`::bigip::value type ?value?`. The types are `text`, `number`, `bool`, `null`,
`list` and `dict`.

Tcl values have no JSON type. Thus you must wrap each member of a list or dict,
so that empty strings, lists and dicts keep their types. These fields also
accept a JSON fragment. Each other input has a declared type and accepts an
ordinary Tcl value directly.
