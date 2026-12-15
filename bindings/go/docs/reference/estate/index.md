# Go estate API

[Go manual](../../index.md) · [Deployment guide](../../estate-deployment.md)

![The Wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

- [Client.PreviewEstate](preview.md)
- [Client.PreviewEstateWithDrivers](preview-with-drivers.md)
- [Client.RehearseEstate](rehearse.md)
- [Check and deploy](../../estate-deployment.md#deploy-a-fixture)

Use `step.ID.Path()` on plan steps or `receipt.Object.Path()` on
deployment receipts to access the folder and partition. The path is empty
when the authority supplies an unqualified name. Read `ObjectID.Name`
for the original name.
