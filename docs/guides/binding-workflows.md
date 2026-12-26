# BIG-IP workflows across bindings

Choose the [manual for your language](../../bindings/README.md). Use this page
to find the design and the shared scenario behind each language example. The
binding manual gives the supported calls, call style and error types.

| Task | Shared design | Example input |
| --- | --- | --- |
| Read configuration and follow references | [Model links and state](../design/layers.md#links) | [Saved checkout objects](../../fixtures/objects/checkout.conf) |
| Check a proposed change and recover an admitted run | [Checked execution and recovery](../design/execution-timelines.md) | [Error scenarios](../../fixtures/errors/matrix.json) |
| Define an application and place it across an estate | [Checkout application, estate and device objects](../design/checkout-workload.md) | [Checkout rehearsal](../../fixtures/estate/checkout-rehearsal.json) |
| Plan a staged release | [Canary and promotion](../design/checkout-workload.md#extend-the-release-to-west) | [Two-site release](../../fixtures/estate/checkout-two-site-release.json) |
| Set up a device for an estate | [Native configuration and Declarative Onboarding](../design/device-onboarding.md) | Use the prerequisites in the device onboarding guide. |

## Recover after a lost reply

![Application decisions, checked execution, commit and readback](execution-flow.svg)

[Open the execution diagram](execution-flow.svg) or read how
[each layer takes part](../design/execution-timelines.md#admit-and-commit).

The examples make the same change to an in-memory device. The device applies a
pool member change and the exchange drops the reply. Recover the admitted run
with its saved ID. The examples check that recovery confirms the result after
one native commit request.

- [Java](../../bindings/java/docs/errors.md#recover-after-a-lost-commit-reply)
- [Tcl](../../bindings/tcl/docs/errors.md#recover-after-a-lost-commit-reply)
- [Kotlin](../../bindings/kotlin/README.md#handle-errors-and-recover-an-admitted-run)
- [Swift](../../bindings/swift/README.md#recover-after-a-lost-commit-reply)

Use the [glossary](../glossary.rst) to look up an execution term. Use
[wait and cancellation](../design/async-calls.md#run-admission-and-caller-waits)
to check what a timeout means in your binding.
