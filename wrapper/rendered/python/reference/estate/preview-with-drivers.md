# estate.preview_with_drivers

[Python estate](index.md) · [Drivers](../adaptor/index.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../layers/estate-topology.svg)

```python
preview_with_drivers(manifest, *, connections) -> ConnectedPreview
```

Supply a mapping of manifest authority IDs to driver configurations.
The result dictionary contains `steps` and `diagnostics`. Missing
drivers and failed observations leave affected changes blocked.

<!-- example: source wrapper/examples/python_estate.py -->

```sh
python3 wrapper/examples/python_estate.py preview docs/design/f5/examples/checkout-rehearsal.json --scf docs/design/f5/examples/checkout.scf
```
