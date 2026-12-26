# Replaceable parts and conformance

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[Public API](README.md) · [Device equivalence](adapter.md#equivalence-cases) · [Execution conformance](../execution-contracts.md#conformance-suite) · [Audit scaling](audit.md#independent-scaling)

You can replace the parts of the design with your own providers. This page gives examples of programs that use the public API. It also gives the behaviour that stays the same when you replace a part.

## Test a replacement at its public boundary

Use the same inputs and expected observations against the original provider and its replacement. Check refusal and [uncertain delivery](../../glossary.rst#term-Delivery) separately. Start with a fixture to exercise the contract without appliance access.

<a id="conformance-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The host submits a request ID. The journal stores the admitted run. The worker sends a scoped attempt and verifies its effect.](../../guides/execution-flow.svg)

[Check source equivalence](adapter.md#equivalence-cases) · [Check execution conformance](../execution-contracts.md#conformance-suite) · [Diagram source](../../guides/execution-flow.dot)

<a id="conformance-worked-example"></a>

In a checkout with the Python binding installed, run the fixture below. It opens the same admitted run through the blocking and asynchronous facades. Both report `committed`.

```bash
python bindings/python/examples/adaptor/durable_run.py
```

## Reference consumers

Each consumer in this table is a separate program that uses only public imports. It depends only on the parts that it uses. It does not contain a concrete transport, a vendor SDK or an application planner that it does not use.

| Consumer | Public calls in order | Dependencies |
|---|---|---|
| Offline inventory report | `open (archive) → device → scan → load → compare` | Archive reader and pack semantics. No network client or journal. |
| Script on one authority | `open → load → draft → edit → preview`, then optional `qualify → submit → status` | No estate or release planner. Only the path that writes must have an executor. |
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

## Breadth of operations

The coverage matrix has a row for each **operation and guarantee**. Where it applies, each row runs as a direct adaptor call, in a virtual transaction and in an estate plan. Each fixture asserts the canonical preview, the obligations, the real footprint, and the reasons why the planner refused the alternatives. A separate test qualifies the row against native evidence, and records the build, role, carrier, visibility, conflict mechanism and the effect that it proved. An offline fixture proves semantics, planning and recovery with fake effects. It does not qualify live support. The same fixtures run through the installed bindings for the core operation records and the outcomes.

| Family | What the test proves |
|---|---|
| Read, list and compare | A page through a collection while it changes, and archive and live facets together. The scope of the cursor, the limits of the snapshot, the incarnation and the source stay. An incomplete list gives positive observations. A delete from a list needs fresh proof of absence and the coverage of its users. |
| Create, adopt, transfer and retire | A name collision can be an unrelated object, a create that is pending, or an old binding. Create and adopt change ownership differently. A transfer handles a marker on the device and the epoch of the ledger separately. Retirement closes the attachments under exclusion, and waits for active references, uncertain effects and rollback dependencies. A delete gives no ownership of the targets of its links. |
| Patch fields, keyed collections and ordered lists | Omission, explicit clear, reset to the default or inheritance, removal of one entry, and replacement are different. Unmanaged entries and unknown fields stay. When one rule change needs a write of the full table, the input and the whole table are pinned and protected, and the order of the other rules stays. A codec that loses data is refused, also when it can send the request. |
| Replace values that cannot change, move scope, share a dependency | Identities and links that depend on it are calculated again. Uniqueness and coexistence are checked before a live object changes, and each intermediate state is qualified. A new destination of a virtual server can need a temporary target, one proved native unit, or downtime. A shared profile changes only with its full set of users. Rename, replacement, adoption checks and retirement use one engine of reverse dependencies. |
| Publish, apply or import a policy or source | The stored and the intended active content are pinned. Bodies with line breaks, symbolic references, whole documents, implicit effects, the order of publish and attach, and the check at run time. Where activation changes behaviour, the test needs serving or session evidence. An import that drops opaque parts or applies unrelated pending work needs scope and approval for those effects, or it is blocked. |
| Install a certificate, a key or an external data group file | Get or upload, the stage area, the import, the binding to a profile or file object, the check and the cleanup recover separately. The carrier and the reader are qualified together for the real role. The pairing of a key is tracked separately. An equal size proves only the size. |
| Change live traffic or controls at run time | The administrative state of a member, the readiness of the application and the connections that exist are separate. An operator can disable a member while a release changes the weights. Operational controls use explicit temporary claims, and the drain is verified before a removal. A valid routing configuration or a command that completed does not prove the population that serves. |
| Save, sync, fail over or restore | The writer, the receivers, the member that serves and each incarnation or revision. A save can include the changes of another writer. A sync can overwrite the work of a peer. During a failover that is not resolved, the active member is read before a new action. A restore is a boundary for old baselines, handles and grants. A failback is qualified again against the health and state now. |
| Run a task, make a snapshot, reset counters | The create, submit, poll, fetch of the result and cleanup of a task are separate. A read of statistics is not a reset, and a UCS can save the running state. A reset can be irreversible and have no after-image. Diagnostic data is protected, and an effect or a task that can outlive a cancelled wait is tracked. |
| Deploy a declaration, or use an external deployer | A replace and the members that it omits are a closed scope of ownership, with an exact footprint or proved containment. A direct write that overlaps it is blocked, also through another driver. Accepted, applied and independently verified are different. A previous declaration proves what was sent, not a restore. |
| Reserve or release an external resource | A typed provider reserves and commits, with an operation ID that can be inspected, an expected epoch and a lease. Resources that active, kept or unresolved work needs stay. A lost reply to a release is an obligation, not a reason to give a different resource. |

**What the lab already shows.** On 21.1.0.4, tmsh can report success for a command with line breaks that changed nothing, while a merge reports its refusals on stderr. A tenant can fetch some file objects from a URL, but has no general upload, and cannot use that path for certificates. The Declarative API can create and delete some kinds that it cannot replace or read. The declaration driver marks properties that are not confirmed in an accepted result, but its rehearsal accepts declarations without a qualified native encoding. The shared evidence model keeps each of these differences.

**Tests that the matrix includes.**

- **Parity and refusal.** The archive preview against REST and tmsh, for a patch of a member, an edit of an entry that needs a full replace, an edit of an ordered rule, and a rename. Incomplete visibility, an unknown field, a capability that does not match, a corrupt artefact of the same size, an old epoch of a collection, and a principal that can read but cannot stage.
- **Composition.** Two overlapping writes through different drivers, a direct edit in a declared folder, a common switch path and an empty one, a save with unrelated changes not saved, and a read fence that a new inbound attachment makes invalid. No effect before admission. Safe intermediate states, and an approved weaker guarantee where units cannot join.
- **Recovery.** A failure after the first effect and after each native submission, before the receipt is recorded, and between the check and the publication. An orphan upload, a task start that is not known, a silent normalisation or refusal, a failover during a sync, a cancellation during a live drain, and a restore from an older saved state. Durable pending obligations, no unsafe second send, and no removal of a dependency that something still uses.
- **Policy and extensions.** The same operation records with an external planner, a replaceable executor and a provider in another language. A changed footprint, a provider whose output leaves its scope, and a change of an approved guarantee from a callback are refused. A program with one edit needs no deployment and no estate. A plan sent to a worker keeps its meanings and its proof requirements.

The first release supports few kinds and many shapes of effect. Create, read, update and delete of a pool, and a rename, prove the object semantics. A write of a full table, a protected artefact with a staged switch, a job outside the configuration, and a save or sync of a scope prove different protection, verification and recovery. The contract passes these cases before a new pack is mostly mapping and generation.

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
