# Go adaptor and drivers

[Go manual](../../index.md)

- [Front door: adaptor, device, view and transaction](native.md)
- [Objects: types for each kind](objects.md)
- [iControl REST driver](rest.md)
- [RestDriver.Inspect](rest.md#inspect-a-catalogued-route)
- [tmsh over SSH](ssh.md)
- [TmshDriver.Read and TmshWriter](../../index.md#use-any-tmsh-component)
- [Checked secret updates](../../index.md#use-secrets)
- [SCF, UCS and QKView](archive.md)
- [Managed object reference](../../../../../reference/go/objects/index.html)

## Inspect configured TLS findings

Load `sys/file/ssl-cert`, both SSL profile kinds and any custom cipher groups
and rules the profiles depend on. These calls use the loaded view without
device requests. A certificate file can contain multiple entries. An SCF
can name a file while leaving its certificate details unread.

Call `view.CertificateFindings()` and `view.SSLProfileFindings()` on the loaded
view. Each report owns its data. A nil `PostQuantumGroups` slice is unknown. A
non-nil empty slice means no post-quantum group.

## Read configured certificate expiry

Load the certificate file kind, then project its expiry inventory from the view.

```go
// Load the certificate files. A file that the library cannot read stays in the list.
view, err := device.Load(ctx, native.LoadOptions{
    Kinds: []string{"sys/file/ssl-cert"}, Whole: true, Partial: true,
})
if err != nil {
    return err
}
defer view.Close()
// Get the time at which each file expires, or the reason that there is no time.
inventory, err := view.CertificateExpiryInventory()
if err != nil {
    return err
}
```

The projection makes no device request. The returned report owns its keys,
timestamps, and diagnostic values and can outlive the view. Check completeness
before interpreting an empty report as absence. For each file, use its expiry
timestamp or the typed unavailable reason. The expiry describes the configured
file and uses signed Unix seconds with a nanosecond offset.

## Read an exact TCP connection

Use `native.TmshDriver` with a native tmsh connection and a
`profile.DeviceIdentity` containing the enrolled physical member, TMOS
version and build. Give both client-side endpoints as `model.Destination`
values with explicit route domains, including zero.

```go
query := native.TCPTuple{
    Client:   model.NewDestination(netip.MustParseAddr("192.0.2.1"), 51000).In(0),
    Listener: model.NewDestination(netip.MustParseAddr("192.0.2.2"), 443).In(0),
}
sample, err := driver.ListenerTCPConnection(ctx, providers, enrolled, query, native.TCPListenerScope{
    VirtualServer:  "/Common/checkout",
    VirtualAddress: "/Common/192.0.2.2",
})
if err != nil {
    return err
}
if sample.Match == native.TCPUnique {
    // Connection owns the client side and any reported server-side endpoints.
    useConnection(sample.Connection)
}
```

`ExactTCPConnection` verifies the physical member. `OwnedTCPConnection`
also checks a reviewed floating group. `ListenerTCPConnection` verifies the
named virtual server and virtual address around the exact read. Leave
`TCPListenerScope.Owner` nil for a local-only address. Set it to the full
floating group path, local CM name and complete peer set for a floating
address. Ownership modes require protected management replies.

A successful sample distinguishes `TCPAbsent`, `TCPUnique` and
`TCPAmbiguous`. The unique row carries two independent optional server-side
endpoints. Returned endpoints preserve route domains as reported. Use the
context for a deadline or cancellation. The sample owns its values after
the native handle and management connection close.

[Native Go test](../../../adaptor/native/tcp_test.go) ·
[Listener binding contract](../../../../../docs/design/agent-sdk-acceptance.md#verify-the-exact-listener-binding)

## Verify a fleet TLS rollout

Use `native.VerifyTLSRollout(request, inventory, proofs, now)` with the
approved generation, scoped configuration and independently collected
TLS handshakes. Use physical member identities, qualified listener paths,
hexadecimal SHA-256 digests and whole Unix seconds. For a default-profile
connection, leave `ServerName` empty and supply the expected
`VerificationName` in the approved selection.

```go
report, err := native.VerifyTLSRollout(request, inventory, proofs, nowUnixSeconds)
if err != nil {
    return err
}
if report.Complete {
    // All approved paths have matching configuration and handshake evidence.
}
```

A held rollout returns a report with `Complete` false. Read
`ScopeHolds` and `Selections` for the reasons. Invalid input returns a
typed SDK error. The report owns its data and the call performs no I/O.

[Fleet evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#reconcile-the-fleet-tls-rollout)

## Probe an application over HTTP

Use `native.ProbeHTTP` to collect evidence from a literal `netip.AddrPort` on
the caller's network. The application authority supplies the TLS verification
name. HTTP/1.x also permits a separate Host override.

```go
// Send one request to this address, and make sure that the certificate has this name.
result, err := native.ProbeHTTP(native.HTTPProbeRequest{
    Vantage: "support-eu1", ScopeRevision: "checkout-v2",
    Endpoint: netip.MustParseAddrPort("192.0.2.10:443"),
    Authority: "checkout.example", Resource: "/health",
    Protocol: native.HTTPProbe3, Timeout: 2 * time.Second,
})
if err != nil {
    return err
}
// Show the status, the address that answered, and the time to the headers.
fmt.Println(result.Status, result.Peer, result.HeadersElapsed)
```

TLS uses public Web PKI roots by default. Supply `HTTPProbeTrust.CAPEM` for an
exclusive root bundle and `LeafSHA256` for an exact leaf check. The result
owns its headers and records the observed protocol, peer and status. Inspect
transport and verification failures with `errors.Is`. The duration covers the
connection and complete headers. HTTP/3 failure never opens a TCP connection.

## Attribute a live TLS socket to a native listener

Use the protected native tmsh driver, expected member and exact listener
scope. Set `TLSListenerProbe` with the literal `netip.AddrPort`, the reviewed
route domain and `TLSHandshakeOptions`. Optional `LeafSHA256` pins the served
leaf, and `Owner` on the listener selects floating ownership.

```go
// Name the virtual server that must answer.
listener := native.TCPListenerScope{
    VirtualServer: "/Common/checkout",
    VirtualAddress: "/Common/192.0.2.2",
}
// Do a TLS handshake, and find the same connection on the device while it is open.
evidence, err := driver.ObserveTLSListener(ctx, providers, member, listener, probe)
if err != nil {
    return err
}
fmt.Println(evidence.Handshake.VerifiedName, evidence.Sample.Connection)
```

The handshake and management reads share the probe timeout and any earlier
context deadline. Cancellation is checked before the probe and during the
management reads. A successful result owns the actual socket addresses and
unique TCP row.

## Probe a serving TLS listener

Use `native.ProbeTLSHandshake` with a literal `netip.AddrPort` and an explicit
DNS verification name, PEM roots and deadline.

```go
// Do a TLS handshake without a server name. The device then gives its default certificate.
evidence, err := native.ProbeTLSHandshake(endpoint, native.TLSHandshakeOptions{
    VerificationName: "checkout.example",
    SNI:              native.TLSSNIOmit,
    CAPEM:            caPEM,
    Timeout:          3 * time.Second,
})
if err != nil {
    return err
}
```

Choose `native.TLSSNISend` for a named path or `native.TLSSNIOmit` for a
default-profile path. Both verify the DNS name. The result owns the leaf DER,
the trust-root fingerprint and its connection start time. Establish the
physical serving member separately before submitting the rollout proof.

The probe uses the in-process native library and sends no application data.
A failure returns the ordinary Go SDK error, including `bigip.ErrIntegrity`
for a refused certificate and `bigip.ErrDeadline` when the handshake times out.

[Serving evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Collect a fleet TLS receipt

Use `native.TLSServingTrustRevision` to record the approved PEM CA roots.
Pass the reviewed rollout, path and enrolled `netip.AddrPort` to
`native.ObserveTLSServing`. The callback receives the verified
`*native.TLSConnection` and returns a `native.TLSAttribution` with the
independently observed member and selector digest. Empty fields remain unknown.
Use the remaining connection budget for the appliance reads, and join any
socket work before the callback returns.

The returned `native.TLSHandshakeProof` owns its data. Pass it and an
independent configuration inventory to `native.VerifyTLSRollout`. Callback
errors are returned unchanged, and the SDK closes the socket on exit.

[Installed Go fixture](../../../adaptor/native/tls_serving_test.go) ·
[Serving evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)

## Inspect a verified TLS connection

Use `native.InspectTLSHandshake` when you need the exact socket used to
observe the served certificate. The callback receives owned handshake
evidence and the socket's actual local and peer `netip.AddrPort` values.

```go
evidence, err := native.InspectTLSHandshake(endpoint, options, func(conn *native.TLSConnection) error {
    budget, err := conn.Remaining()
    if err != nil {
        return err
    }
    ctx, cancel := context.WithTimeout(ctx, budget)
    defer cancel()

    // routeDomain is the independently verified BIG-IP route domain.
    query := native.TCPTuple{
        Client:   model.NewDestination(conn.Local.Addr().WithZone(""), conn.Local.Port()).In(routeDomain),
        Listener: model.NewDestination(conn.Peer.Addr().WithZone(""), conn.Peer.Port()).In(routeDomain),
    }
    sample, err := driver.ExactTCPConnection(ctx, providers, member, query)
    if err != nil {
        return err
    }
    if sample.Match != native.TCPUnique {
        return fmt.Errorf("expected a unique connection, got %v", sample.Match)
    }
    return nil
})
```

The example requires independently established physical member identity and a
direct path whose client-side tuple agrees with the device's view. IPv6
zones on the socket identify an interface. Supply the route domain from
the device's configuration.

The callback can use `io.Reader`, `io.Writer`, and `Flush` for explicitly
approved application data on the same connection. Bound external lookups
with `Remaining` and finish those lookups before returning. The SDK closes
the connection on return, and later I/O returns `io.ErrClosedPipe`. Callback
errors propagate unchanged. Panic or `runtime.Goexit` yields a typed SDK
error. A trust refusal skips the callback and a late success yields no
handshake observation.

[Serving evidence contract](../../../../../docs/design/agent-sdk-acceptance.md#collect-native-serving-evidence)
