# Adaptor.observe

[Python adaptor](index.md)

```python
Adaptor.observe(object_id: ObjectId, *, fields: Iterable[str]) -> Observation
```

Build `Adaptor(driver=...)` with the options of a connection or an archive. An
`ObjectId` contains an authority, a kind in catalogue form, such as `ltm/pool`, and a
qualified name.
Pass the names of the managed properties in `fields`.

If the driver does not support the projection, the state of the observation is unknown.
If the read fails, the call raises `DriverError`. The error has a diagnostic and a code.
It also has the REST classification and delivery, if they are available. If the
`ObjectId` is from another authority, the call raises `ValueError`.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

```sh
python3 bindings/python/examples/adaptor/observe.py /Common/checkout --scf fixtures/checkout.scf
```

An `Endpoint` uses the `ipaddress` types of Python for IP values. It keeps the route
domain and the port, if they are present.
