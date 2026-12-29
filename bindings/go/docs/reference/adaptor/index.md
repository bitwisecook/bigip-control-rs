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
