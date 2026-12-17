# Go archive drivers

[Go adaptor](index.md)

Use `transport.ReadDriver{Kind: transport.ArchiveDriver}`. Set `Format` to `scf`, `ucs`
or `qkview`, and `Path` to the path of the file. For an encrypted UCS, set the
`Passphrase` pointer.

<!-- example: source bindings/go/examples/estate/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate/estate preview ../../../fixtures/estate/checkout-rehearsal.json ../../../fixtures/estate/checkout.scf)
```

An archive is read-only and has no connected writer. If the archive does not
cover the full configuration, an object or field that is not in it can have the
state unknown.
