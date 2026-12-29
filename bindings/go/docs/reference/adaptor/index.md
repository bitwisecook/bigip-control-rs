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

## Read configured certificate expiry

Load the certificate file kind, then project its expiry inventory from the view.

```go
view, err := device.Load(ctx, native.LoadOptions{
    Kinds: []string{"sys/file/ssl-cert"}, Whole: true, Partial: true,
})
if err != nil {
    return err
}
defer view.Close()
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

## Probe a serving TLS listener

Use `native.ProbeTLSHandshake` with a literal `netip.AddrPort` and an explicit
DNS verification name, PEM roots and deadline.

```go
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
