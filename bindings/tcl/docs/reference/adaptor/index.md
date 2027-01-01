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

## Attribute a live TLS socket to a native listener

Use a protected tmsh driver with the enrolled physical identity and exact
listener scope. Pass the binary root-set fingerprint, the approved start
window in Unix nanoseconds, and the exact route domain. Add the reviewed
owner dictionary for a floating address.

```tcl
set scope {kind listener virtual_server /Common/web virtual_address /Common/192.0.2.2}
set evidence [$tmsh observe_tls_listener $identity $scope $endpoint checkout.example \
    -route_domain 0 -ca_pem $roots -trust_roots_sha256 $reviewed_roots \
    -not_before_ns $approved_start -not_after_ns $approved_end \
    -vantage edge-east -scope_revision $revision -providers $providers -timeout 3000]
dict get $evidence sample result connection
```

The timeout is in milliseconds. Use `-sni omit` to exercise the default
profile, and `-leaf_sha256` for an optional binary leaf pin. A successful
result owns the handshake, actual socket addresses and unique TCP row. The
collector keeps the verified socket open during the protected management
reads and withholds evidence for an absent or ambiguous match.

## Probe a serving TLS listener

Use a literal socket address and the DNS name the served certificate must cover.
Supply the trusted CA roots as PEM. Choose `-sni omit` to exercise the listener's
default selection while still verifying the name.

```tcl
# Read the certificate of your authority.
set ca [open site-ca.pem r]
try {
    set roots [read $ca]
} finally {
    close $ca
}
# Do a TLS handshake with a server name, and make sure that the certificate has this name.
set tls [::bigip::tls probe_handshake 192.0.2.42:443 shop.example \
    -sni named -ca_pem $roots -timeout 3000]
set servingCertificate [dict get $tls leaf_der]
```

The native extension makes a fresh verified handshake and sends no application
data. The result gives the verified name, connection start time and byte arrays
for the served leaf DER and trust-root-set fingerprint. Establish physical member
attribution separately before supplying an observation from a shared address to
the fleet rollout verifier.

## Probe an application over HTTP

`::bigip::http_probe observe` uses a literal socket address from this process's
network. Pass the authority, vantage and reviewed scope revision with the request.

```tcl
# Read the certificate of your authority.
set ca [open site-ca.pem r]
try {
    set roots [read $ca]
} finally {
    close $ca
}
# Send one request to this address, and show the status of the reply.
set response [::bigip::http_probe observe 192.0.2.42:443 shop.example edge-west shop-v3 \
    -resource /health -ca_pem $roots -timeout 3000]
puts [dict get $response status]
```

The defaults are `-protocol http11`, `-method head`, `-trust tls` and a
5000-millisecond deadline through complete response headers. Select `http10`,
`http11`, `http2` or `http3`, and `head` or `get`. The authority is also the
TLS verification name. Use `-http_host` to override the HTTP/1.x Host value.
Explicit PEM roots replace the public roots. `-leaf_sha256` accepts a
32-byte array. For cleartext HTTP/1.x or prior-knowledge HTTP/2, use `-trust plain`.

The result dictionary owns its peer, local socket if available, start and elapsed
times, observed protocol, status, ordered header pairs and TLS fingerprints.
The SDK makes one attempt through the response headers. It does not collect the
body, follow redirects or switch protocols. Shared SDK errors carry
`-errorcode` details. Collect physical-member and selector attribution
separately when a listener is shared.

[HTTP evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#probe-an-exact-application-http-protocol)

## Inspect a verified TLS connection

Use `::bigip::tls inspect_handshake` to capture an actual socket tuple or
exchange reviewed application data on the live, verified TLS session.
Pass a Tcl command prefix. The SDK appends the borrowed socket command
and a dictionary containing `local`, `peer` and `observation`.

```tcl
proc servingTuple {socket evidence} {
    # Use [$socket remaining] to bound any independent device readback.
    return [list [dict get $evidence local] [dict get $evidence peer]]
}
set verified [::bigip::tls inspect_handshake 192.0.2.42:443 shop.example \
    servingTuple -ca_pem $roots -sni named -timeout 3000]
set tuple [dict get $verified value]
set servingCertificate [dict get $verified observation leaf_der]
```

Each address contains `ip`, `port` and `scope_id`. The latter records an
IPv6 interface scope and is zero for IPv4. Use `$socket read maxBytes`,
`$socket write bytes` and `$socket flush` during the callback only. Reads
and writes take 1 through 65536 bytes. Reads return a byte array, with
an empty result at end of stream. Handle short writes using the returned
count. Bound external work using the remaining milliseconds. The
interpreter thread runs the handshake and the synchronous inspection.
The connection closes before Tcl returns the result or propagates a
callback error. A late successful callback returns a deadline error.
Keep the returned evidence for comparison with independent, member-checked
connection data when attributing a shared listener.
