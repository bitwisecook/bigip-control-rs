# Adaptor.observe

[Python adaptor](index.md)

```python
Adaptor.observe(object_id: ObjectId, *, fields: Iterable[str]) -> Observation
```

Construct `Adaptor(driver=...)` with connection or archive options. An
`ObjectId` contains an authority, partition, `ObjectKind` and qualified name.
Pass the managed properties you need in `fields`. Unsupported projections
return an unknown observation. `DriverError` carries a diagnostic and may
include REST classification and delivery information.

```python
from f5orchestrator import adaptor, drivers

client = adaptor.Adaptor(driver=drivers.SCF("checkout.scf"))
virtual = adaptor.ObjectId("east", "Common", adaptor.ObjectKind.VIRTUAL, "/Common/checkout")
result = client.observe(virtual, fields=("destination", "pool"))
if result.destination:
    print(result.destination.address)
```

An `Endpoint` uses Python's `ipaddress` types for IP values and preserves
the route domain and port when present.
