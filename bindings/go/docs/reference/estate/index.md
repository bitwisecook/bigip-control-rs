# Go estate API

[Go manual](../../index.md) · [Deployment guide](../../estate-deployment.md)

![The wide IP advertises the LTM listener through its DNS pool and server virtual.](../../../../../docs/guides/estate-topology.svg)

- [estate.PreviewEstate](preview.md)
- [estate.PreviewEstateWithDrivers](preview-with-drivers.md)
- [estate.RehearseEstate](rehearse.md)
- [Check and deploy](../../estate-deployment.md#deploy-a-fixture)

Use `step.ID.Path()` for a step of a plan, or `receipt.Object.Path()` for a
write of a deployment. The result gives the folder and the partition. It is
empty if the name from the authority is not a full path. `model.ObjectID.Name` always
contains the name from the authority.
