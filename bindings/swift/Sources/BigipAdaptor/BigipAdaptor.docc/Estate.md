# Estates in Swift

An estate describes the devices, networks, HA groups and DNS authorities used
to place and operate a workload.

Use [BigipApplication](https://bitwisecook.github.io/bigip-control-rs/swift-api/documentation/bigipapplication/)
to make an offline release plan. Use
[BigipEstate](https://bitwisecook.github.io/bigip-control-rs/swift-api/documentation/bigipestate/)
to preview the manifest against its drivers. Each preview carries the steps
and failed-read diagnostics.

Use ``Adaptor`` to select a ``Device`` for a named authority.
Read the device and use ``Transaction`` for a checked change on that device.
For grouped execution, use an estate executor to coordinate failover, HA peer
convergence and DNS publication.

Use the [estate definition](https://bitwisecook.github.io/bigip-control-rs/docs/design/estate-definition.html)
to map devices and networks. Follow the [checkout deployment rehearsal](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate-deployment.html)
to see the LTM writer, HA peer and separate DNS authority in execution order.
Use a binding with grouped execution to run that rehearsal.

See <doc:Workloads> to choose what the estate deploys and <doc:Onboarding>
to establish readiness before placement.
