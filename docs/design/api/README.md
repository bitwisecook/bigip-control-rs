# Public API design

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[Appliance adaptor](adapter.md) · [Intent and planning](intent.md) · [Audit and repair](audit.md) · [Hosts and workers](runtime.md) · [Host providers](operations.md) · [Conformance](conformance.md)

These pages specify each package boundary. The interface sketches describe the design. Follow the Python links for executable examples and the available API. A live checked change needs a qualified backend and the inverse evidence required by its plan. The offline protocol is version 1.

These items have independent versions:

- packages
- language bindings
- work messages
- checkpoints
- schemas of domain records.

## Select the smallest interface

Use the object model or planner for local work. Open [an adaptor](../../glossary.rst#term-Adaptor) for observations. A checked change runs through execution. Use an estate transaction when the change depends on more than one authority.

<a id="README-flow-diagram"></a>

<!-- diagram: linked control-layers -->

![A caller selects reading through the adaptor or applying a checked estate plan through execution.](../../guides/control-layers.svg)

[Read a checkout listener](../../../bindings/python/docs/layers.md) · [Use one appliance](adapter.md) · [Choose a host execution model](runtime.md) · [Diagram source](../../guides/control-layers.dot)

## Start with the smallest interface

| I want to | Entry point | What I supply |
|---|---|---|
| Inspect one object or compare two configurations | [Appliance](adapter.md) | Open reader or drivers over connections, authority, pack |
| Follow live traffic through an estate | [Traffic diagnostics](../traffic-diagnostics.md) | Selective member filter or typed probe with a named origin |
| Implement another device dialect | [Driver and codec](adapter.md#how-to-bind-a-driver) | Typed driver, mapping and equivalence cases |
| Add resource semantics | [Resource semantics](adapter.md#one-meaning-for-each-field) | Pack and pure rules |
| Render my own intent | [Intent sources and renderers](intent.md) | Customer records, components or a service graph |
| Manage reservations or approve a plan outside the runtime | [Allocation and admission](intent.md#allocations-outside-the-journal) | Allocator, plan references and review evidence |
| Select placement or manage a fleet directly | [Estate planner](../planning.md#interchange-between-planners) | Graph, inventory snapshot and policy |
| Control a release | [Host operations](../reconciliation.md#public-operations) | Plan, deployment identity and evidence |
| Audit existing devices or supplied observations | [Audit and repair](audit.md) | Expected projection, evidence and comparison rules |
| Supply credentials, structured logging, OpenTelemetry or operational policies | [Host providers](operations.md) | Scoped provider instances and optional sinks |
| Host an external runtime or agent | [Direct, push and pull execution](runtime.md) | Execution ports, local providers and result path |

An operation takes values. The host decides how to supply them. It can do one of these actions:

- supply the values directly
- look them up
- call an extension
- decode a message.

A caller can pass the same domain record by value, by immutable reference, or by borrowed view for the duration of a call. A reference always resolves to exactly the approved value. These items cannot replace that value:

- an opaque cursor of a provider
- an SDK object
- a database connection
- a broker receipt
- the name of a mutable branch.

For examples of use, failure cases and rules for scale, see [reference consumers and conformance](conformance.md).

## Signature conventions

Each row in a table defines one operation, unless the row lists variants. `A → B` is a pure function that returns `Result<B, Problem>`. A call to a provider that does I/O also accepts `&Call` and returns `Io<'a, B>`. At a process boundary, all the arguments of an operation form one named request record. In Rust, the asynchronous form for a native registration is equivalent to this code.

```rust
type Io<'a, T> = Pin<Box<dyn Future<Output = Result<T, Problem>> + Send + 'a>>;

trait ObservationSource: Send + Sync {
    fn observe<'a>(&'a self, call: &'a Call, request: Read) -> Io<'a, Observation>;
    fn scan<'a>(&'a self, call: &'a Call, request: Scan) -> Io<'a, Page<Observation>>;
}
```

**Providers and data**

- A host can store a provider behind `Arc<dyn Trait>`.
- A request and a result own their data. They can share immutable buffers.
- A future can borrow the provider and the call until the future completes.
- An executor that is local to a browser can use a separate binding to the same records. That binding is not `Send`.
- The blocking facade drives a bounded executor outside an existing runtime. The sync API of each binding calls it, as [sync and async calls](../layers.md#sync-and-async-calls) says.
- Pure logic has no global runtime and no singleton registry. It does not read the environment.

**The `Call` value** supplies these items:

- the identity of the caller, which the host established
- the tenant and the permitted scope
- the correlation and an optional trace context
- the remaining time and the cancellation
- the limits on items and bytes.

These rules apply to a `Call`:

- Limit each child call to the budget of its parent.
- Do not serialise a clock or a token that is local to a process.
- Across a hop, send an expiry and the remaining budget. The receiver must apply its local limits, the transit time and the permitted clock skew.
- Reject expired work.
- The clock of the store controls leases.

**Cancellation** stops new work. If a program discards a future, that does not revoke an effect that it submitted. After a possible effect, return uncertainty, or recover the recorded attempt after a restart. An operation can fail and give no result. Thus it must have a recoverable identity before dispatch.

**Pure functions** get the values from providers as inputs. During comparison, planning and `decide`, a pure function must not do these actions:

- read a clock
- make a random ID
- do implicit I/O
- call a callback.

Supply the time, the generated IDs and the materialised results of extensions as explicit inputs. A coordinator can request missing inputs and continue with a new snapshot.

## Common records

These words have a fixed meaning in these pages:

- A **facet** is one state of an object: running, active, persisted, state or statistics, as the [model](../layers.md#coverage-and-facets) gives them.
- A **baseline** is the evidence that a change starts from.
- An **inverse** is the change that restores the state before an operation.
- To **admit** a plan is to register it as a run after the necessary checks.

| Words | Meaning |
|---|---|
| Adaptor | The canonical surface of one appliance. One spelling in packages, guides and examples. |
| Device, authority, writer, principal | The physical or virtual equipment; the scope of one writable configuration; the endpoint or member that is selected; the actor that authenticated. A role is a job in the estate. An access role and a failover state have their own names. |
| Object key, logical ID, placement, name binding | The canonical writable identity; the stable identity of the application intent; the assignment to an authority; the versioned link from that placement to its native name. A staged copy has its own physical generation. |
| Unit, placement target, run, attempt | One native commit group of a transaction (the [estate definition](../estate-definition.md) calls a group or a device that the planner selects a unit too, and says so); a candidate serving assignment; a durable execution; one submission identity. |
| Store, apply, publish, exposure | Write pending content; put a version into use; promote a draft; select a serving population. Save, sync and staged enforcement have their own meanings. |
| Preview, qualify, admit, compensate | A pure description; a check of capability and proof now; durable authority to start; a new checked change that restores a verified objective. |
| Profiler, connection | Timing and samples; the carrier to one authority. |

Each binding uses the same canonical IDs, with the case, abbreviations and reserved words of its language. The examples use the installed package names, such as `bigip_control` in Python and `BigIP` in Ruby. The verbs for the pure preview, the live submission and the recovery are the same in every binding.

| Record | Required semantics |
|---|---|
| `Key` | The [canonical native key](../naming.md#identity), in the scope of an administrative domain. The authority stays the same when the writer changes. |
| `Scope` | The tenant, the administrative domain, and an explicit set of authorities or a bounded selector. It can also contain narrower folders, kinds and fields. Before a read, intersect the scope with the permissions of the caller. If this makes the coverage narrower, report that. |
| `Revision` | The source ID, the identity of the object or stream, the incarnation of the source and an opaque version. Equality applies only in the contract of the source. To put revisions in order, you must use the explicit comparator of the source. |
| `Ref<T>` | The type ID, the major and minor schema versions, the immutable digest, the length and an optional opaque locator. When you resolve a reference, make sure that the type, access, size and digest are correct. A locator is never a credential. |
| `Page<T>` | The snapshot ID, the items, the coverage, an optional continuation and an expiry. Bind the continuation to the query, projection, caller scope, order and snapshot. An empty page can have a continuation. If a cursor is stale, start again, or use an explicit delta from a known complete revision. |
| `Coverage` | The requested and proved scopes, the observed facets, the gaps with reasons, the start and end times, the consistency level and the expiry. A complete page proves only its range. A complete scan must have every range and a valid final snapshot. |
| `Problem` | A stable code with a namespace, the class, a redacted message and the source path. It also has the scoped IDs of the target and the operation, the delivery certainty, the retry advice and an optional evidence reference. Never use the text to make a decision. |

`Problem.class` is one of these values: invalid, unsupported, missing input, unauthenticated, denied, not found, conflict, stale, refused, unavailable, exhausted, deadline, cancelled, integrity or internal. [Retries and errors](../errors.md) give the native type of each class in each language. Retry advice is one of these values: never, refresh, after a delay, inspect attempt or operator action. Record the certainty of the transport independently.

If a request succeeds but gives no proof, the observation is `Unknown` and has a reason. A failed call carries a problem. Neither result proves absence. In a batch, each failed item keeps its key. If the outcome of an effect is unknown, you must inspect it, even if a transport recommends a retry.

## Interchange and versions

Use typed IDs, even where the wire representation is a string. A record has a type ID with a namespace and a schema version, in its container or its envelope. A consumer advertises the major versions, the ranges of minor versions and the features that it supports. Before you admit work, select a version that the two sides support. Pin that version for the run.

- Keep unknown observed data.
- Reject unknown executable semantics.
- Accept an unknown optional diagnostic only if it is safe to ignore.
- Before a replacement provider takes control, it must be able to read pinned inputs and to recover outstanding attempts.

To make the input for a portable digest, serialise the validated domain value as UTF-8 JSON. Obey these rules:

- Do not include insignificant whitespace.
- Sort the keys of an object by their UTF-8 bytes. Keep the order of an array.
- Sort a declared set by the canonical bytes of its elements. Reject duplicates.
- Write an integer in its shortest decimal form. Write a large counter as a decimal string.
- Write a fraction as an exact scaled number. Use explicit units.
- Escape the quotation mark and the backslash. Encode a control character as lowercase `\u00xx`. Keep all other code points.
- Reject duplicate keys, invalid Unicode and numbers that are not finite.
- Normalise a value only as the schema of the field specifies.
- Before you encode, expand the defaults. Keep absence, null and unknown distinct.

Then hash the type ID, the schema version and the bytes. Give each component a length prefix, and use the digest domain from the [plan contract](../reconciliation.md#identity-and-revision). A different transfer encoding must decode to the same value.

Calls, records and implementation packages change independently. An extension to an optional capability cannot add a mandatory method to an existing provider. Use one of these methods instead:

- Add a companion capability.
- Supply an explicit compatibility adaptor.
- Negotiate a new major version.

Keep the reader for a deprecated record until all active runs, retained rollback targets and referenced artefacts expire or migrate.
