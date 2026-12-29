# BIG-IP workflows across bindings

Choose the [manual for your language](../../bindings/README.md). Use this page
to find the design and the shared scenario behind each language example. The
binding manual gives the supported calls, call style and error types.

| Task | Shared design | Example input |
| --- | --- | --- |
| Read configuration and follow references | [Model links and state](../design/layers.md#links) | [Saved checkout objects](../../fixtures/objects/checkout.conf) |
| Check a proposed change and recover an admitted run | [Checked execution and recovery](../design/execution-timelines.md) | [Error scenarios](../../fixtures/errors/matrix.json) |
| Define an application and place it across an estate | [Give the estate evidence for the selected workload](#give-the-estate-evidence-for-the-selected-workload) | [Checkout rehearsal](../../fixtures/estate/checkout-rehearsal.json) |
| Plan a staged release | [Canary and promotion](../design/checkout-workload.md#extend-the-release-to-west) | [Two-site release](../../fixtures/estate/checkout-two-site-release.json) |
| Set up a device for an estate | [Native configuration and Declarative Onboarding](../design/device-onboarding.md) | Use the prerequisites in the device onboarding guide. |

## Give the estate evidence for the selected workload

Choose the [workload form](../design/checkout-workload.md#choose-a-workload-form)
before you select a binding call. Check the [operations your binding supports](../../bindings/coverage.md#native-binding-entry-points).
Use native typed resources when you control the object fields and links. For an engine application, review
the input contract and its ownership scope. A [declaration](../glossary.rst#term-Declaration)
parse checks the input. The [preview](../glossary.rst#term-Preview) and
the connected readback can use different evidence.

Use the checkout walkthrough to review the [application input](../design/checkout-workload.md#application-input),
map resources to [estate authorities and roles](../design/checkout-workload.md#estate-placement),
and inspect the [preview and preparation gates](../design/checkout-workload.md#preview-and-prepare).

<a id="workload-to-estate-flow"></a>

<!-- diagram: linked plan-flow -->

![Input and inventory lead to a plan. The adaptor qualifies its operations before checked execution records evidence.](plan-flow.svg)

1. Identify the configuration unit by its reviewed scope. This can be a
   native object key, a classic iApp service and folder, an iApp LX
   block UUID, a built-in Declarative API application folder or an AS3
   tenant. Use the [checkout comparison](../design/checkout-workload.md#choose-a-workload-form)
   to find the native identities and corresponding fixture for each form.
2. Keep the [claim](../glossary.rst#term-Claim) separate from the
   [observation](../glossary.rst#term-Observation) that shows the selected
   target. An accepted iApp LX block gives evidence about that block.
   Inspect its outputs separately when another stage depends on them.
   Check the [capability](../glossary.rst#term-Capability) of the exact
   authority and driver before a connected write.
3. Give the estate the dependencies, participant readback and readiness
   that the stage requires. Verify the [serving path](../glossary.rst#term-Serving-path)
   before the checkout DNS publication. If a reply is uncertain, consult the
   [original run](#recover-after-a-lost-reply) before you advance.

<a id="rehearse-native-checkout-publication-refusal"></a>

From the repository root, use `jq` and the
[Rust offline protocol example](../../bindings/protocol/examples/requests.rs)
to rehearse a refusal of the Wide IP publication. This fixture uses the
explicit native checkout graph.

```sh
jq '. + {reject: .manifest.publication} | {version: 1, operation: "estate_rehearse", input: .}' \
  fixtures/estate/checkout-rehearsal.json |
  cargo run --quiet --locked -p bigip-control-protocol --example requests -- /dev/stdin |
  jq -e '.result | select(.mode == "rolled_back" and .pending == []) | {mode, pending}'
```

The result has `mode: "rolled_back"` and `pending: []`. The rehearsal
restores the five earlier writes. For the engine cases, follow the
individual fixtures in the [workload walkthrough](../design/checkout-workload.md#choose-a-workload-form). Use the
[workload timeline](../design/diagrams/workload-timeline.html#define) to compare
the input, evidence and recovery for each form.

## Recover after a lost reply

<a id="lost-reply-execution-flow"></a>

<!-- diagram: linked execution-flow -->

![Application decisions, checked execution, commit and readback](execution-flow.svg)

[Open the execution diagram](execution-flow.svg) or read how
[each layer takes part](../design/execution-timelines.md#admit-and-commit).

Each example uses an in-memory device. The device applies a pool member
change and the exchange drops the reply. Use the original run ID to check
its result. Each example confirms the change after one simulated commit
request. The browser example keeps its journal in the original adaptor.

| Binding | Runnable guide |
| --- | --- |
| C and C++ | [C](../../bindings/c/docs/errors-and-recovery.md#recover-a-lost-commit-reply) · [C++](../../bindings/cpp/docs/errors-and-recovery.md#recover-a-lost-commit-reply) |
| Go and Rust | [Go](../../bindings/go/docs/errors-and-recovery.md#rehearse-a-lost-commit-reply) · [Rust](../../crates/control/docs/errors-and-recovery.md#replay-a-lost-rest-commit-reply) |
| Java and Kotlin | [Java](../../bindings/java/docs/errors.md#recover-after-a-lost-commit-reply) · [Kotlin](../../bindings/kotlin/docs/errors-and-recovery.md#rehearse-a-lost-reply) |
| Node.js | [JavaScript](../../bindings/js/docs/javascript/checked-execution.md#replay-the-fixture-cases) · [TypeScript](../../bindings/js/docs/typescript/checked-execution.md#run-the-same-fixture-as-javascript) |
| Python and Ruby | [Python](../../bindings/python/docs/errors.md#run-the-checked-error-fixture) · [Ruby](../../bindings/ruby/docs/checked-execution.md#replay-the-fixture-cases) |
| Swift and Tcl | [Swift](../../bindings/swift/docs/errors-and-recovery.md#rehearse-a-lost-reply) · [Tcl](../../bindings/tcl/docs/errors.md#recover-after-a-lost-commit-reply) |
| WebAssembly in a browser | [Browser module](../../bindings/wasm/docs/checked-execution.md#continue-the-run-after-a-lost-reply) |

Use the [glossary](../glossary.rst) to look up an execution term. Use
[wait and cancellation](../design/async-calls.md#run-admission-and-caller-waits)
to check what a timeout means in your binding.
