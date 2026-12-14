# Go archive drivers

[Go adaptor](index.md)

Use `bigip.ReadDriver{Kind: bigip.ArchiveDriver}` with `Format` set to
`scf`, `ucs` or `qkview` and a filesystem `Path`. Supply a
`Passphrase` pointer for an encrypted UCS when needed.

<!-- example: source wrapper/examples/go/estate/main.go -->

```sh
(cd wrapper/examples/go && go run ./estate preview ../../../docs/design/f5/examples/checkout-rehearsal.json ../../../docs/design/f5/examples/checkout.scf)
```

Archive results are read-only and have no connected writer. An omitted object
or field may be unknown when snapshot coverage is incomplete.
