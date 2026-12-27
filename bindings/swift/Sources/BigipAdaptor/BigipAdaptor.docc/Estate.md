# Estates in Swift

An estate describes the devices, networks, HA groups and DNS authorities used
to place and operate a workload.

In Swift, use ``Adaptor`` to select a ``Device`` for a named authority.
Read the device and use ``Transaction`` for a checked change on that device.
The current Swift package has no grouped estate executor. Independent
transactions do not coordinate failover, HA peer convergence or DNS publication.

Use the [estate definition](https://bitwisecook.github.io/bigip-control-rs/docs/design/estate-definition.html)
to map devices and networks. Follow the [checkout deployment rehearsal](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate-deployment.html)
to see the LTM writer, HA peer and separate DNS authority in execution order.
Use a binding with grouped execution to run that rehearsal.

See <doc:Workloads> to choose what the estate deploys and <doc:Onboarding>
to establish readiness before placement.
