# Public API design

**Proposal.** These pages specify behaviour at package boundaries for the [target workspace](../workspace.md). Examples are interface sketches. They do not describe a released SDK or enable native writes. The existing offline protocol remains version 1 until replaced. Package names, host bindings, work messages, checkpoints and domain record schemas have independent versions.

## Start with the smallest interface

| I want to | Entry point | What I supply |
|---|---|---|
| Inspect one object or compare two configurations | [Appliance](adapter.md) | Open reader or connection profile, authority, pack |
| Implement another device dialect | [Driver binding](adapter.md#binding-a-driver) | Typed driver, mapping and equivalence cases |
| Add resource semantics | [Resource semantics](adapter.md#one-meaning-for-each-field) | Pack and pure rules |
| Render my own intent | [Intent sources and renderers](intent.md) | Customer records, components or a service graph |
| Manage reservations or approve a plan outside the runtime | [Allocation and admission](intent.md#allocations-outside-the-journal) | Allocator, plan references and review evidence |
| Choose placement or manage a fleet directly | [Estate planner](../planning.md#interchange-between-planners) | Graph, inventory snapshot and policy |
| Drive a release | [Host operations](../reconciliation.md#public-operations) | Plan, deployment identity and evidence |
| Audit existing devices or supplied observations | [Audit and repair](audit.md) | Expected projection, evidence and comparison rules |
| Supply credentials, structured logging, OpenTelemetry or operational policies | [Host providers](operations.md) | Scoped provider instances and optional sinks |
| Host an external runtime or agent | [Direct, push and pull execution](runtime.md) | Execution ports, local providers and result path |

An operation takes values. A host decides whether to supply them directly, look them up, invoke an extension or decode a message. The same domain records can be passed by value, by immutable reference or by borrowed view for the duration of a call. A reference always resolves to exactly the approved value. An opaque provider cursor, SDK object, database connection, broker receipt or mutable branch name cannot stand in for that value.

See [reference consumers and conformance](conformance.md) for worked integrations, failure cases and proposed scaling experiments.

## Signature conventions

Each table row defines one operation unless it lists variants explicitly. `A → B` is a pure function returning `Result<B, Problem>`. Calls to providers that perform I/O also accept `&Call` and return `Io<'a, B>`. Multiple arguments form one named request record at a process boundary. In Rust the asynchronous form for a native registration is equivalent to the following.

```rust
type Io<'a, T> = Pin<Box<dyn Future<Output = Result<T, Problem>> + Send + 'a>>;

trait ObservationSource: Send + Sync {
    fn observe<'a>(&'a self, call: &'a Call, request: Read) -> Io<'a, Observation>;
    fn scan<'a>(&'a self, call: &'a Call, request: Scan) -> Io<'a, Page<Observation>>;
}
```

- A host can store providers behind `Arc<dyn Trait>`. Requests and results own their data, with shared immutable buffers allowed. Futures may borrow the provider and call until completion. A local browser executor can use a separate non-`Send` binding to the same records. The blocking facade drives a bounded executor outside an existing runtime. No global runtime, singleton registry or environment lookup in pure logic.
- `Call` supplies a caller identity established by the host, tenant and allowed scope, correlation and optional trace context, remaining time, cancellation and item/byte limits. Cap child calls by the parent budget. Do not serialise process-local clocks or tokens. Across a hop send an expiry and remaining budget, clamp to local limits and account for transit and permitted clock skew. Reject expired work. The store's clock controls leases.
- Cancellation stops new work. Dropping a future cannot revoke a submitted effect. After a possible effect, return uncertainty or recover the recorded attempt on restart. A failed operation with no result must still have a recoverable identity before dispatch.
- Values from providers are inputs to pure functions. No clock reads, random IDs, implicit I/O or callbacks during comparison, planning or `decide`. Supply time, generated IDs and materialised extension results explicitly. A coordinator can request missing inputs and resume on a new snapshot.

## Common records

| Record | Required semantics |
|---|---|
| `Key` | [Canonical native key](../naming.md#identity) scoped by administrative domain. The authority is stable across changes of writer. |
| `Scope` | Tenant, administrative domain, explicit authority set or bounded selector and any narrower folders, kinds and fields. Intersect with caller permissions before reading. Report narrowed coverage. |
| `Revision` | Source ID, object or stream identity, source incarnation and opaque version. Equality is scoped to the source contract. Ordering requires its explicit comparator. |
| `Ref<T>` | Type ID, schema major/minor, immutable digest, length and optional opaque locator. Verify type, access, size and digest on resolution. A locator is never a credential. |
| `Page<T>` | Snapshot ID, items, coverage, optional continuation and expiry. Bind continuation to query, projection, caller scope, ordering and snapshot. An empty page can have a continuation. A stale cursor requires a restart or an explicit delta from a known complete revision. |
| `Coverage` | Requested and proved scopes, observed facets, gaps with reasons, start/end time, consistency level and expiry. A complete page proves only its range. A complete scan requires every range and a valid final snapshot. |
| `Problem` | Stable namespaced code, class, redacted message, source path, scoped target and operation IDs, optional evidence reference, delivery certainty and retry advice. Text is never a decision key. |

`Problem.class` is one of invalid, denied, unsupported, missing input, stale, conflict, unavailable, exhausted, cancelled, deadline, integrity or internal. Retry advice is never, refresh, after a delay, inspect attempt or operator action. Preserve transport certainty independently. `Unknown` is an observation with a reason when the request succeeded without proof. A failed call carries a problem. Neither permits inferring absence. Per-item failures in a batch retain their keys. Unknown effect outcomes require inspection even if a transport recommends retrying.

## Interchange and evolution

Use typed IDs even where the wire representation is a string. A record carries a namespaced type ID and schema version in its container or envelope. A consumer advertises supported majors, minor ranges and required features. Select a mutually supported version before admitting work. Pin it for that run. Preserve unknown observed data, reject unknown executable semantics and allow ignorable optional diagnostics only. A replacement provider must still read pinned inputs and recover outstanding attempts before it can take over.

For portable digest inputs, serialise the validated domain value as UTF-8 JSON with no insignificant whitespace, sorted object keys by UTF-8 bytes and ordered arrays. Sort declared sets by canonical element bytes and reject duplicates. Use shortest decimal integers, decimal strings for large counters, exact scaled numbers for fractions and explicit units. Escape quote and backslash, encode control characters as lowercase `\u00xx` and preserve other code points. Reject duplicate keys, invalid Unicode and non-finite numbers. Normalise only as specified by the field schema. Expand defaults and distinguish absence, null and unknown before encoding. Hash the type ID, schema version and bytes with length-prefixed components and the digest domain from the [plan contract](../reconciliation.md#identity-and-revision). Publish shared input, canonical bytes and digest vectors before freezing a version. A different transfer encoding must decode to that same value.

Calls, records and implementation packages evolve independently. Extending an optional capability cannot add a mandatory method to an existing provider. Introduce a companion capability, supply an explicit compatibility adapter or negotiate a new major. Track deprecated record readers until all active runs, retained rollback targets and referenced artefacts have expired or migrated.
