# Python offline estate preview

[Python estate](index.md) · [Estate preview protocol](../../../../protocol/docs/estate-preview.md)
[`preview`](../../../../../python-api/api/bigip_control.estate.preview.html#bigip_control.estate.preview) · [`PreviewStep`](../../../../../python-api/api/bigip_control.estate.PreviewStep.html#bigip_control.estate.PreviewStep) · [`ObservedObject`](../../../../../python-api/api/bigip_control.estate.ObservedObject.html#bigip_control.estate.ObservedObject) · [Estate definition](../../../../../docs/design/estate-definition.md)

## Plan from supplied evidence

Use the [preview](../../../../../docs/glossary.rst#term-Preview) when an inventory, test fixture, or earlier read already supplies the starting observations. The estate planner compares those observations with the desired objects in the [manifest](../../../../../docs/glossary.rst#term-Manifest).

<a id="preview-diagram"></a>

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

Call `estate.preview` with an estate manifest and the optional observations. The preview
opens no connection.

## Preview the checkout estate

<!-- example: source bindings/python/examples/estate/estate.py -->

```sh
python3 bindings/python/examples/estate/estate.py plan fixtures/estate/checkout-rehearsal.json
```

The result is a list of steps in dependency order. Each step has an object ID, its
prerequisites, the action, the activation flag and an optional reason. A missing
observation blocks changes that depend on it. A definite absence with a
revision can support a proposed create.
