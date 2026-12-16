# Python SCF, UCS and QKView drivers

[Python adaptor](index.md)

```python
drivers.SCF(path)
drivers.UCS(path, passphrase=None)
drivers.QKView(path)
```

Pass a string or a path object. The driver reads the configuration snapshot. It has no
identity of a live device. If the coverage of the archive is not complete, the state of
an absent object or property is unknown.

<!-- example: source bindings/python/examples/observe.py -->

```sh
python3 bindings/python/examples/observe.py /Common/checkout --scf fixtures/checkout.scf
```

[Adaptor.observe](observe.md) reads a managed projection.
[Graph](../../index.md#graph) gives the typed links in an archive.
