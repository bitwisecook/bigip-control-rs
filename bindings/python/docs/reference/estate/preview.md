# Python offline estate preview

[Python estate](index.md) · [Estate preview protocol](../../../../protocol/docs/estate-preview.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

Call `estate.preview` with an estate manifest and the optional observations. The preview
opens no connection.

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py plan fixtures/estate/checkout-rehearsal.json
```

The result is a list of steps in dependency order. Each step has an object ID, its
prerequisites, the action, the activation flag and an optional reason. If an
observation is absent, the preview blocks the changes that depend on it.
