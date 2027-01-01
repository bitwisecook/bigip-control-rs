# BIG-IP management stack

[Language manuals](../../bindings/README.md) · [Runnable SDK examples](../../bindings/examples.md) · [Rust API](../../crates/control/docs/index.md) · [Offline protocol](../../bindings/protocol/docs/README.md)

Start at the highest layer that gives the output for your task:

- For a staged traffic change, use application rollout.
- For a plan in dependency order across configuration authorities, use estate.
- For the objects, commands and statistics of one writer, use the managed
  appliance.
- To diagnose an exchange with a device or to write an adaptor, use the REST
  protocol or the transport directly.

<a id="management-stack-diagram"></a>

<!-- diagram: linked management-stack -->

![The host can read through the adaptor, use profiling or start a release. The release selects traffic allocation and an estate plan. The object lifecycle uses the adaptor, which uses native drivers, archive readers and the typed model.](management-stack.svg)

| Layer or integration | Entry points and contents of the guide |
| --- | --- |
| [Transport](transport.md) | Management origins, TLS, credentials, deadlines, delivery and recorded transports |
| [iControl REST protocol](rest-protocol.md) | Native requests, response classification, collections, transactions, range transfers and the [endpoint index](https://clouddocs.f5.com/api/icontrol-rest/) |
| [Managed appliance and drivers](managed-appliance.md) | REST and [tmsh](https://clouddocs.f5.com/cli/tmsh-reference/latest/) reads, normalised properties, connections, typed statistics and job ownership |
| [Model and archives](model-and-archives.md) | Registry, typed values, source references, snapshot coverage and use by queries and reports |
| [Object lifecycle](object-lifecycle.md) | Observations, forward and inverse changes, checked attachment edits, fences and recovery |
| [Estate orchestration](estate.md) | Authorities, plan validation, preflight, the journal, worker routes, compensation and retirement |
| [Traffic and application releases](application.md) | Blue/green and canary stages, checks of the initial state, decisions, telemetry and fixture rollback |
| [Application placement walkthrough](../design/checkout-workload.md) | Input, estate roles, object-to-device mapping, deployment sequence and workload forms |
| [Profiling and diagnostics](profiling.md) | Timing, replay, line and branch attribution, disassembly, connection and packet data |
| [Hosts and execution](hosts-and-execution.md) | CLI, language coverage, editor workflows, worker and persistence boundaries |
| [Upgrade to v4](upgrade-to-v4.md) | What a program for `bigip-control-v3` must change |
| [Upgrade to v5](upgrade-to-v5.md) | What a program for `bigip-control-v4` must change |
| [Upgrade to v6](upgrade-to-v6.md) | What a program for `bigip-control-v5` must change |

## Follow a request through the stack

An adaptor gives an observation for one authority. An estate orders checks and changes across authorities. An application selects the release stages. The execution layer owns checked changes and their journal.

<a id="guide-readme-flow-diagram"></a>

<!-- diagram: linked control-layers -->

![The host chooses a direct read or a checked plan. Both paths use the adaptor and its driver.](control-layers.svg)

[Read a device](managed-appliance.md) · [Plan a rollout](application.md) · [Select a Python API](../../bindings/python/docs/layers.md) · [Diagram source](control-layers.dot)

## Find a diagram by task

| Task | Diagram | Step through the flow |
| --- | --- | --- |
| Identify a layer and its owner | [Management stack blocks](#management-stack-diagram) and [request flow](#guide-readme-flow-diagram) | |
| Connect an application, an estate and the device objects | [Checkout object mapping](../design/checkout-workload.md#object-mapping) and [HA and DNS topology](../design/estate-definition.md#map-dns-publication-to-the-ha-listener) | [Checkout timeline](../design/checkout-workload.md#checkout-timeline) |
| Compose drivers and control cache freshness | [Driver tree](../design/api/adaptor.md#driver-composition-diagram) | |
| Compare the six workload forms | [Workload inputs and ownership](../design/checkout-workload.md#choose-a-workload-form) | [Workload timeline](../design/diagrams/workload-timeline.html) |
| Locate a refusal, a change or an uncertain reply | [Call sequence](../design/execution-timelines.md#checked-execution-sequence) and [run states](../design/execution-timelines.md#checked-execution-state) | [Checked execution timeline](../design/diagrams/execution-timeline.html) |
| Set up a device and hand it to the estate | [Native and DO onboarding flow](../design/device-onboarding.md#follow-onboarding-to-estate-readiness) | [Onboarding timeline](../design/diagrams/onboarding-timeline.html) |

## Which execution paths are available?

| Task | Path |
| --- | --- |
| Inspect an authorised device | Native REST reads and qualified tmsh reads over SSH. The endpoint, the device build, the role and the partition set the available capability. |
| Inspect a saved snapshot | SCF, UCS and supported QKView layouts. Each observation carries its coverage and provenance. |
| Preview changes on more than one device | Native Rust, the CLI or the versioned offline binding API. |
| Rehearse a release and rollback | The Rust coordinator in the same process, with fixture workers, or `Estate.transaction` on `FixtureDevice` in Python. |
| Read or replay profiling data | Native timing and connection reads, offline log replay and bytecode import. |
| Apply changes to a live estate | Live writes are disabled. |

One operation can use more than one layer. For example, a release selects the
ingress and the targets. Estate validates the dependencies, and lifecycle
defines the inverse. The managed layer supplies qualified observations. The
lower layers keep the diagnostics that tell you why a step in a higher layer
was blocked.
