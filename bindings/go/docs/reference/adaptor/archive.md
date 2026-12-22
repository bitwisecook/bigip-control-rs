# Go archive drivers

[Go adaptor](index.md)

Make a connection with `native.File` or `native.Bytes`, and put it in a
`native.ArchiveDriver`. The library finds the format of an SCF, a UCS or a QKView. For
an encrypted UCS, or to select the format, use `ArchiveDriver.WithOptions` with
`ArchiveOptions`.

<!-- example: source bindings/go/examples/estate/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate/estate preview ../../../fixtures/estate/checkout-rehearsal.json ../../../fixtures/estate/checkout.scf)
```

An archive is read-only and has no connected writer. If the archive does not
cover the full configuration, an object or field that is not in it can have the
state unknown.
