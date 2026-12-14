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
package require json::write

set address [::bigip::IPAddress new 192.0.2.10 0]
set network [::bigip::IPNetwork new 192.0.2.0/24]
try {
    if {![$network contains $address]} {
        error "virtual destination is outside the site's network"
    }
    set desired [::json::write object \
        destination [::json::write string [$address endpoint 443 /Common/App]] \
        pool [::json::write string /Common/App/checkout-backend]]
} finally {
    $network destroy
    $address destroy
}
```
