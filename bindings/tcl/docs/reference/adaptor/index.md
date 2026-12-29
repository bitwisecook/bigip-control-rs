# Tcl adaptor and drivers

[Tcl API reference](../index.md)

- [Front door: adaptor, device, view and transaction](adaptor.md)
- [REST routes: `$driver route`](rest-inspect.md)
- [Secret fields in a transaction](../../index.md#use-secrets)
- [iControl REST driver](rest.md)
- [tmsh driver over SSH or iControl REST](ssh.md)
- [Archive driver for an SCF, a UCS or a QKView](archive.md)
- [Kinds of objects and their fields](../../../../../reference/tcl/objects/index.html)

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
