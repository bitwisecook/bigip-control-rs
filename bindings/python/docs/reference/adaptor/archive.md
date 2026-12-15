# Python SCF, UCS and QKView drivers

[Python adaptor](index.md)

```python
drivers.SCF(path)
drivers.UCS(path, passphrase=None)
drivers.QKView(path)
```

Pass a string or path object. The driver opens the configuration snapshot
for read-only observations, without a live device identity. A missing object
or property can remain unknown when the archive has incomplete coverage.

<!-- example: source bindings/python/examples/observe.py -->

```sh
python3 bindings/python/examples/observe.py /Common/checkout --scf fixtures/checkout.scf
```

Use [Adaptor.observe](observe.md) for a managed projection, or
[Graph](../../index.md#graph) to navigate typed links in an archive.
