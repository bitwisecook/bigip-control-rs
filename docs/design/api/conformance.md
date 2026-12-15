# Proving that the parts can be replaced

[Public API](README.md) · [Device equivalence](adapter.md#equivalence-cases) · [Execution conformance](../execution-contracts.md#conformance-suite) · [Audit cases](audit.md#independent-scaling-and-acceptance)

This is the proposed acceptance plan. The examples below are scenarios for future tests. No throughput or coverage figure on this page is a measured result.

## Reference consumers

Build these as separate downstream consumers using public imports only. Give each a list of permitted dependencies. Fail the build if a concrete transport, vendor SDK or application planner appears where it is unnecessary.

| Consumer | Public calls in order | Dependency check |
|---|---|---|
| Offline inventory report | `from_reader → scan → load → compare` | Archive reader and pack semantics. No network client or journal. |
| Script on one authority | `open → observe → edit → compare → prepare`, then optional `check → submit → status` | No estate or release planner. Only the mutation path needs an executor. |
| External application renderer | `assemble → render → expand` or supply `ServiceGraph` directly | Ordinary values in and out. No watcher or store required. |
| Estate-only automation | `requirements → place → compile → validate → explain` | Explicit single stage with no application compiler, DNS or queue. |
| Distributed service | `put → approve → submit → decide → commit`, then direct, push or polling delivery | Coordinator has no appliance sessions. Worker has no application compiler. |
| External controller | `accept → plan → submit → reconcile → status → changes_since` for material changes | No controller SDK in library packages. See [controller lifecycle](../reconciliation.md#external-controller-integration). |
| Independent auditor | `resolve → partition → collect → compare → merge → record` | Run detector separately with supplied evidence and no device driver. Stop the repair system entirely. |

### One subject through three sources

Use a checkout application with a managed pool ratio, a virtual, a borrowed profile and an operationally disabled member. Prepare the same logical input as an inline document, a revision fetched from a repository and a controller-rendered graph. Preserve the same owner, environment and pack semantics. Also submit an object edit through the appliance API.

- Compare the canonical changed path, dependency requirements, operational exclusions and expected effect across all four routes.
- Compare exact plan digests only for identical canonical approval inputs. Different provenance, policy or placement can legitimately change a digest. Delivery mode and local trace IDs alone cannot.
- Supply old and duplicate events, an incomplete endpoint snapshot, a proved empty set, a deletion and a new subject with the same name. Require separate outcomes and no implicit transfer of ownership.
- Swap a reader, comparator, renderer, inventory provider and store independently. An incompatible semantics version, direction or missing capability must be visible before issuing work.

### One release through three delivery mechanisms

Run a two-site canary first with a direct dispatcher, then a Resque-style job carrying only a work reference, then an agent polling a scoped feed with no publisher. Return results directly, by reply channel and by polling a durable outbox. Use the same input snapshots, clock, worker evidence and deterministic IDs.

1. Prepare green T2 paths and both independent T1 peers. Keep static T3 out of all write sets. Hold GTM while readiness is incomplete.
2. Start east at 500 basis points. Leave west on blue. Finish peer A and lose peer B's acknowledgement after submission. Restart the coordinator and deliver the offer again.
3. Inspect B's original attempt. With proven commit advance only after verification. With proven refusal and late commit excluded restore A. With unknown outcome retain the affected dependencies and report blocked.
4. Trigger an audit during the transition and again after settlement. No audit may promote traffic, reissue B's work or repair a legitimate canary to the final target.
5. Interrupt a later stage. Verify predecessor-based revision checks and the previous split on both members. Compare final states, consumed permits, retained claims, gate decisions and recovery evidence across delivery combinations. Delivery and observation counts may differ.

### Enterprise fault cases

| Inject | Required assertion |
|---|---|
| Supplied session expires during polling | New reads use a reverified session. An uncertain submission is inspected by its existing identity. |
| Configured secret rotates between approval and execution | Pinned version or blocker. No implicit substitution. |
| Literal sentinel in user input, native failure, secret provider error or trace baggage | No sentinel in ordinary events, public status, spans, labels, invitations or diagnostic text. |
| Slow telemetry exporter and lost remote history acknowledgement | Device result persists. Optional telemetry drops are counted. The same durable decision is reoffered under its original ID. |
| IPAM succeeds before the local process crashes | Inspect the existing reservation before any new request. |
| Another deployment attaches during retirement | Either the consumer is protected or the attachment is rejected. No successful attach to a retired target. |
| Agent reconnects with an obsolete expected projection | History accepts scoped evidence. Remediation refreshes current ownership, deployment and device identity first. |
| Audit storm coincides with a failover | Shared pressure limits reserve inspection and recovery capacity. Unfinished coverage stays visible. |

## Scale experiments

These are proposed workload sizes for finding bottlenecks. Run with bounded fixture authorities and a fake clock before any live qualification. Record hardware, workload distribution, page size, deadlines and limits with results.

| Workload | What to measure or assert |
|---|---|
| A single HA pair | Dependency count, startup cost, round trips and memory with no broker, external database or telemetry SDK. |
| 500 mixed devices, 100 simultaneous releases | Fairness across projects, lock waits, lease renewal latency and queued work age. A waiting approval must not monopolise an authority. |
| 5,000 devices with 2,000 objects each | Compare cold inventory, steady-state incremental scans and one member edit. Count objects fetched, bytes, full scans, index updates and peak memory. A scoped edit must not require loading all ten million objects. |
| 2,000 T2 targets and 100,000 plan steps | Compare paged scheduling, barrier invalidations, duplicate results and restart. Track writes per result, hot record conflicts and time to resume. No full graph rewrite per result. |
| Six months of idle configuration with periodic audits | Compliance freshness, jitter, backlog, retention growth and gaps after outage. Vary collector and comparator counts independently of deployment workers. |

Use owner-defined latency and cost budgets per deployment profile. Report percentiles and maxima, including time spent waiting for evidence. A missed budget must identify the limiting provider. A performance optimisation cannot weaken coverage, authorisation or recovery.

## Before freezing an interface

Publish the public Rust signatures, generated record schemas, canonical digest vectors and valid and invalid request examples for the selected version. Include a compatibility matrix for old records and outstanding attempts. Compile examples against public packages, repeat the scenarios with a third-party provider and document any unsupported combinations. Keep these design sketches separate from the current released binding protocol.
