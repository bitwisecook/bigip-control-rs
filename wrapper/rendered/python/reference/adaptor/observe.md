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

<!-- example: source wrapper/examples/python_observe.py -->

```sh
python3 wrapper/examples/python_observe.py /Common/checkout --scf wrapper/examples/checkout.scf
```

An `Endpoint` uses Python's `ipaddress` types for IP values and preserves
the route domain and port when present.
