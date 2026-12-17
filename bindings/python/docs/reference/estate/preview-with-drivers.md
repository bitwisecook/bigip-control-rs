# estate.preview_with_drivers

[Python estate](index.md) · [Drivers](../adaptor/index.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

```python
preview_with_drivers(manifest, *, connections) -> ConnectedPreview
```

`connections` maps each authority ID in the manifest to the options of its driver. The
result is a dictionary with `steps` and `diagnostics`. If an authority has no driver, if
its driver cannot connect, or if an observation fails, the preview blocks the changes
that depend on it.

No driver reports an owner or proves that an object does not exist. Thus an object that
differs, or that is not there, gives `blocked` and not `update` or `create`.

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py preview fixtures/estate/checkout-rehearsal.json --scf fixtures/estate/checkout.scf
```
