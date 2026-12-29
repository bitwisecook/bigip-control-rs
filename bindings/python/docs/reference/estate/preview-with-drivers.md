# estate.preview_with_drivers

[Python estate](index.md) · [Drivers](../adaptor/index.md)
[`preview_with_drivers`](../../../../../python-api/api/bigip_control.estate.preview_with_drivers.html#bigip_control.estate.preview_with_drivers) · [`ConnectedPreview`](../../../../../python-api/api/bigip_control.estate.ConnectedPreview.html#bigip_control.estate.ConnectedPreview) · [`EstateTransaction`](../../../../../python-api/api/bigip_control.EstateTransaction.html#bigip_control.EstateTransaction) · [Estate definition](../../../../../docs/design/estate-definition.md)

## Read authorities before planning

The [driver](../../../../../docs/glossary.rst#term-Driver) for each authority gives the estate planner its starting evidence. An archive can stand in for the live source. This helper reads and previews. A connected [run](../../../../../docs/glossary.rst#term-Run) begins through a checked estate transaction.

<a id="preview-with-drivers-diagram"></a>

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

The helper treats connected reads as evidence of what it found. This path does
not establish ownership or a versioned absence. It returns `blocked` when an
update or create needs that evidence.

## Preview the estate from an SCF

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py preview fixtures/estate/checkout-rehearsal.json --scf fixtures/estate/checkout.scf
```
