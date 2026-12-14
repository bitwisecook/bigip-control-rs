# estate.preview_with_drivers

[Python estate](index.md) · [Drivers](../adaptor/index.md)

```python
preview_with_drivers(manifest, *, connections) -> ConnectedPreview
```

Supply a mapping of manifest authority IDs to driver configurations.
The result dictionary contains `steps` and `diagnostics`. Missing
drivers and failed observations leave affected changes blocked.

```python
from f5orchestrator import drivers, estate

preview = estate.preview_with_drivers(
    manifest,
    connections={"east": drivers.SCF("checkout.scf"), "dns": dns_driver},
)
```
