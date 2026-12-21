# estate.preview_with_drivers

[Python estate](index.md) · [Drivers](../adaptor/index.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```python
preview_with_drivers(manifest, *, connections, providers=None) -> ConnectedPreview
```

`connections` maps authority IDs to `RestDriver`, `TmshDriver`, or `ArchiveDriver`
instances. Set `providers` for login credentials or archive passphrases. The result is a dictionary with `steps` and `diagnostics`. If an authority has no driver, if
its driver cannot connect, or if an observation fails, the preview blocks the changes
that depend on it.

Each read diagnostic carries the stable `code`, `message`, `class`, and
`delivery` from the shared error taxonomy. The typed `Estate.preview()` exposes
these as `ReadDiagnostic` records.

No driver reports an owner or proves that an object does not exist. Thus an object that
differs, or that is not there, gives `blocked` and not `update` or `create`.

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py preview fixtures/estate/checkout-rehearsal.json --scf fixtures/estate/checkout.scf
```
