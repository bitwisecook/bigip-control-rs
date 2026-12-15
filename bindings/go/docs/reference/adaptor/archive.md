# Go archive drivers

[Go adaptor](index.md)

Use `bigip.ReadDriver{Kind: bigip.ArchiveDriver}` with `Format` set to
`scf`, `ucs` or `qkview` and a filesystem `Path`. Supply a
`Passphrase` pointer for an encrypted UCS when needed.

<!-- example: source bindings/go/examples/estate/main.go -->

```sh
(cd bindings/go/examples && go run ./estate preview ../../../fixtures/estate/checkout-rehearsal.json ../../../fixtures/estate/checkout.scf)
```

Archive results are read-only and have no connected writer. An omitted object
or field may be unknown when snapshot coverage is incomplete.
