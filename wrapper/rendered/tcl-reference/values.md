# Tcl IP addresses and networks

[Tcl API reference](index.md)

`::bigip::IPAddress new host ?routeDomain?` accepts IPv4 and IPv6.
Methods `address`, `family` and `route_domain` return the normalised host,
the integer 4 or 6, and the optional route-domain ID.

`$address endpoint ?port? ?folder?` renders an IP endpoint for a pool member
or virtual destination. Use an absolute folder such as `/Common/App`.
An empty port omits it. Explicit `0`, `*`, `any` and `all` render as the
wildcard port `0`. IPv6 endpoints with a port use brackets. An explicit
route-domain ID of zero is preserved.

`::bigip::IPNetwork new cidr` accepts an IPv4 or IPv6 prefix. Methods
`cidr` and `family` describe the network. `$network contains $address`
checks IP membership independently of the address's route domain.
Tcllib's `ip` package handles address normalisation and prefix arithmetic.

```tcl
package require bigip::binding

set address [::bigip::IPAddress new 192.0.2.10 0]
set network [::bigip::IPNetwork new 192.0.2.0/24]
try {
    if {![$network contains $address]} {
        error "virtual destination is outside the site's network"
    }
    set desired [::bigip::value dict [dict create \
        destination [::bigip::value text [$address endpoint 443 /Common/App]] \
        pool [::bigip::value text /Common/App/checkout-backend]]]
} finally {
    $network destroy
    $address destroy
}
```

## Kind-specific properties

Use `::bigip::value type ?value?` where a managed object has free-form
`desired` or observation `value` fields. The types are `text`, `number`,
`bool`, `null`, `list` and `dict`. Wrap each member of a list or dict so empty
strings, lists and dicts retain their intended types. Existing JSON
fragments can also be supplied to these fields. Other inputs have declared
types and take ordinary Tcl values directly.
