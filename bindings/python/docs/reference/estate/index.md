# Python estate API

[Python manual](../../index.md) · [Deployment guide](../../estate-deployment.md)
[`Estate`](../../../../../python-api/api/bigip_control.estate.Estate.html#bigip_control.estate.Estate) · [`Manifest`](../../../../../python-api/api/bigip_control.estate.Manifest.html#bigip_control.estate.Manifest) · [Estate definition](../../../../../docs/design/estate-definition.md)

## Choose an estate workflow

An [estate](../../../../../docs/glossary.rst#term-Estate) brings together more than one authority, such as a DNS publisher and an LTM listener. Use an offline preview for supplied observations, a connected preview to gather observations, or a rehearsal to simulate execution and recovery.

<a id="estate-diagram"></a>

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

- [Offline estate preview](preview.md)
- [estate.preview_with_drivers](preview-with-drivers.md)
- [estate.rehearse](rehearse.md)
- [Extend an estate](extension.md)
- [Check and deploy](../../estate-deployment.md#deploy-a-fixture)
