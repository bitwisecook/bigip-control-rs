# Python offline estate preview

[Python estate](index.md) · [Estate preview protocol](../../../../protocol/docs/estate-preview.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

Use the versioned binding with an estate manifest and optional observed
identities and values.

<!-- example: source bindings/python/examples/estate.py -->

```sh
python3 bindings/python/examples/estate.py plan fixtures/estate/checkout-rehearsal.json
```

The result envelope carries dependency-ordered steps. Each has an object ID,
prerequisites, proposed action, activation flag and optional reason.
Missing observations block dependent changes.
