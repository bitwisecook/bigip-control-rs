# Tcl adaptor and drivers

[Tcl API reference](../index.md)

- [Front door: adaptor, device, view and transaction](adaptor.md)
- [REST routes: `$driver route`](rest-inspect.md)
- [Secret fields in a transaction](../../index.md#use-secrets)
- [iControl REST driver](rest.md)
- [tmsh driver over SSH or iControl REST](ssh.md)
- [Archive driver for an SCF, a UCS or a QKView](archive.md)
- [Kinds of objects and their fields](../../../../../reference/tcl/objects/index.html)

## Read an exact TCP connection

Call `$tmsh tcp_connection $identity $client $listener` with the reviewed
`member`, `version` and `build` dictionary and literal `::bigip::Endpoint`
objects with explicit route domains and ports. Use `-providers` for
credentials and `-timeout` in milliseconds.

```tcl
set client [::bigip::Endpoint new 192.0.2.1%0:51000]
set listener [::bigip::Endpoint new 192.0.2.2%0:443]
set scope {kind listener virtual_server /Common/web virtual_address /Common/192.0.2.2}
set sample [$tmsh tcp_connection $identity $client $listener \
    -scope $scope -providers $providers -timeout 5000]
dict get $sample result match
```

The default exact scope checks physical identity and software. Use the
`owner` scope with the approved `group`, `local` and complete `members` list.
The `listener` scope can also take that owner dictionary for a floating
listener. Without it, the listener must be local-only. A failed scope check
raises a typed Tcl error. A complete sample preserves absent, unique and
ambiguous results, with independent optional server-side legs and exact
Unix nanoseconds. Verify the serving TLS selector separately when sharing
a listener endpoint.

## Probe a serving TLS listener

Use a literal socket address and the DNS name the served certificate must cover.
Supply the trusted CA roots as PEM. Choose `-sni omit` to exercise the listener's
default selection while still verifying the name.

```tcl
set ca [open site-ca.pem r]
try {
    set roots [read $ca]
} finally {
    close $ca
}
set tls [::bigip::tls probe_handshake 192.0.2.42:443 shop.example \
    -sni named -ca_pem $roots -timeout 3000]
set servingCertificate [dict get $tls leaf_der]
```

The native extension makes a fresh verified handshake and sends no application
data. The result gives the verified name, connection start time and byte arrays
for the served leaf DER and trust-root-set fingerprint. Establish physical member
attribution separately before supplying an observation from a shared address to
the fleet rollout verifier.
