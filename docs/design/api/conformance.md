# Replaceable parts and conformance

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[Public API](README.md) · [Device equivalence](adapter.md#equivalence-cases) · [Execution conformance](../execution-contracts.md#conformance-suite) · [Audit scaling](audit.md#independent-scaling)

You can replace the parts of the design with your own providers. This page gives examples of programs that use the public API. It also gives the behaviour that stays the same when you replace a part.

## Reference consumers

Each consumer in this table is a separate program that uses only public imports. It depends only on the parts that it uses. It does not contain a concrete transport, a vendor SDK or an application planner that it does not use.

| Consumer | Public calls in order | Dependencies |
|---|---|---|
| Offline inventory report | `from_reader → scan → load → compare` | Archive reader and pack semantics. No network client or journal. |
| Script on one authority | `open → load → draft → edit → prepare`, then optional `check → submit → status` | No estate or release planner. Only the path that writes must have an executor. |
| External application renderer | `assemble → render → expand`, or supply `ServiceGraph` directly | Ordinary values in and out. A watcher or a store is not necessary. |
| Estate-only automation | `requirements → place → compile → validate → explain` | Explicit single stage with no application compiler, DNS or queue. |
| Distributed service | `put → approve → submit → decide → commit`, then direct, push or polling delivery | The coordinator has no appliance sessions. The worker has no application compiler. |
| External controller | `accept → plan → submit → reconcile → status → changes_since` for material changes | No controller SDK in library packages. See the [controller lifecycle](../reconciliation.md#external-controller-integration). |
| Independent auditor | `resolve → partition → collect → compare → merge → record` | The detector can run separately with supplied evidence and no device driver. It also operates when the repair system is stopped. |

### One subject through three sources

In this example, a checkout application has these parts:

- a managed pool ratio
- a virtual server
- a borrowed profile
- a member that an operator disabled.

The same logical input can come from an inline document, from a revision in a repository or from a graph that a controller rendered. The owner, the environment and the pack semantics stay the same. A draft through the appliance API is a fourth route.

- All four routes give the same canonical changed path, dependency requirements, operational exclusions and expected effect.
- The plan digests are equal only when the canonical approval inputs are identical. A difference in provenance, policy or placement can correctly change a digest. A difference only in delivery mode or local trace IDs cannot.
- You can replace a reader, comparator, renderer, inventory provider or store independently. An incompatible semantics version, an incompatible direction or a missing capability is visible before any work is issued.

Each of these inputs has a separate outcome. None of them transfers ownership implicitly:

- an old event or a duplicate event
- an incomplete snapshot of endpoints
- a proved empty set
- a deletion
- a new subject with the same name.

### One release through three delivery mechanisms

In this example, a release runs a canary on two sites. It can use one of these delivery mechanisms:

- a direct dispatcher
- a job in the style of Resque that carries only a work reference
- an agent that polls a scoped feed, with no publisher.

A result can return directly, through a reply channel, or through a durable outbox that the host polls.

1. The release prepares the green T2 paths and the two independent T1 peers. The static T3 is not in any write set. GTM holds while the readiness is incomplete.
2. East starts at 500 basis points. West stays on blue. Peer A completes its change. The acknowledgement of peer B is lost after submission. The coordinator restarts, and the offer arrives again.
3. The worker inspects the original attempt of peer B. If there is proof of the commit, the release continues only after verification. If there is proof of refusal, and a late commit is excluded, the release restores peer A. If the outcome is unknown, the release keeps the affected dependencies and reports that it is blocked.
4. An audit can run during the transition and after settlement. An audit cannot promote traffic or issue the work of peer B again. It cannot repair a correct canary to the final target.
5. If a later stage is interrupted, the revision checks use its predecessor. The two members keep the previous split.

With the same input snapshots, clock, worker evidence and IDs, these items are the same for every combination of delivery mechanisms:

- final states
- consumed permits
- retained claims
- gate decisions
- recovery evidence.

The number of deliveries and the number of observations can differ.

### Enterprise fault cases

| Fault | Guaranteed behaviour |
|---|---|
| A supplied session expires while a program polls | New reads use a session that was verified again. An uncertain submission is inspected by its existing identity. |
| A configured secret rotates between approval and execution | The pinned version is used, or there is a blocker. There is no implicit substitution. |
| User input, a native failure, an error of a secret provider or trace baggage contains a secret literal | The literal does not occur in ordinary events, public status, spans, labels, invitations or diagnostic text. |
| A telemetry exporter is slow, and the acknowledgement of a remote history is lost | The device result persists. The lost optional telemetry is counted. The same durable decision is offered again under its original ID. |
| IPAM succeeds before the local process crashes | The existing reservation is inspected before any new request. |
| Another deployment attaches during retirement | The consumer is protected, or the attachment is rejected. An attachment to a retired target never succeeds. |
| An agent reconnects with an obsolete expected projection | The history accepts scoped evidence. A repair first refreshes the current ownership, deployment and device identity. |
| Many audits occur at the same time as a failover | Shared pressure limits reserve capacity for inspection and recovery. Unfinished coverage stays visible. |

## Checks for your own provider

If you supply your own provider, do these checks:

1. For a reader or a driver, run the [equivalence cases](adapter.md#equivalence-cases).
2. For an executor, a worker, a queue or a store, run the [execution conformance suite](../execution-contracts.md#conformance-suite).
3. Do the examples on this page with your provider. Use the same inputs, clock and IDs each time, and compare the results.
4. Cause each fault in the table of enterprise fault cases. To find a secret in the output, use a literal that you can recognise.
5. Record each combination that your provider does not support.

## Scale

These rules keep the cost of an operation in proportion to its scope:

- An installation for a single HA pair runs without a broker, an external database or a telemetry SDK.
- A release that waits for approval must not monopolise an authority.
- A scoped edit must not load the full estate. For example, an estate has 5,000 devices with 2,000 objects each. An edit of one member must not load all ten million objects.
- A result must not cause a rewrite of the full graph.
- The number of collectors and comparators is independent of the number of deployment workers.
- The owner defines the latency and cost budgets for each deployment profile. If an operation misses a budget, the limiting provider must be identified.
- A performance optimisation cannot weaken coverage, authorisation or recovery.
