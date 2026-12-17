# Python SCF, UCS and QKView drivers

[Python adaptor](index.md)

```python
transport.SCF(path)
transport.UCS(path, passphrase=None)
transport.QKView(path)
```

Pass a string or a path object. The driver reads the configuration snapshot. It has no
identity of a live device. If the coverage of the archive is not complete, the state of
an absent object or property is unknown.

<!-- example: source bindings/python/examples/adaptor/observe.py -->

```sh
python3 bindings/python/examples/adaptor/observe.py /Common/checkout --scf fixtures/checkout.scf
```

[Adaptor.observe](observe.md) reads a managed projection.
[Graph](../../index.md#graph) gives the typed links in an archive.
