# From customer intent to an estate plan

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[API conventions](README.md) · [Appliance](adaptor.md) · [Application schema](../application-schema.md) · [Planning rules](../planning.md)

A source of truth records what the customer wants. A renderer translates that into a portable document or graph. The estate planner calculates feasible placements and changes. An optional release planner selects the transitions between feasible states.

The host can run each of these parts in a different process. It can save a result for review, or it can supply an equivalent value directly.

The [estate standard library proposal](../estate-stdlib/README.md) relates these ports to portable workloads, shared resources and native onboarding. Start with the [provider interfaces](../estate-stdlib/provider-api.md) to see how a customer supplies a single operation.

## Separate rendering, planning and admission

The host renders its desired resources and policy. The estate planner combines them with inventory. The caller can inspect that plan before execution admits work.

<a id="intent-flow-diagram"></a>

<!-- diagram: linked plan-flow -->

![Desired resources enter the estate planner. Qualify the preview before admitting checked execution.](../../guides/plan-flow.svg)

[Plan a two-site release](../../../bindings/python/docs/reference/application/plan.md) · [Choose application resource shapes](../application-schema.md) · [Diagram source](../../guides/plan-flow.dot)

<a id="intent-worked-example"></a>

Run the fixture with the Python binding installed. Inspect the east canary and the allocations for both sites in the promotion stage.

```bash
python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

## Inputs from any source of truth

```text
IntentKey      = tenant, source domain, stable subject ID, environment
SourceRecord   = key, revision, schema, value or immutable ref, dependency refs, provenance
SourceChange   = event ID, key, revision, previous revision?, Upsert(record) | Delete(proof) | Invalidate
InputSet       = subject, selected records and revisions, resolution rules, coverage, content digest
DesiredIntent  = deployment key, accepted input digest, intent revision, renderer receipt, payload
Payload        = ApplicationDocument | ServiceGraph | PlacedServiceGraph | CandidatePlan
```

An accepted intent is immutable. The host can build it again from any of these sources:

- a Git commit
- database rows
- a CMDB
- a controller resource with endpoint sets
- an uploaded document
- a direct function argument.

The host maps the identity of the subject to a [deployment key](../reconciliation.md#identity-and-revision). The identity of the source includes its incarnation. Thus, if an object is deleted and created again with the same display name, the new object cannot inherit ownership. If more than one host controls the same resources, the hosts must share an ownership authority, or their approved scopes must be disjoint.

| Optional port | Request → response | Use |
|---|---|---|
| `IntentSource.fetch` | Key and exact revision or latest → record, tombstone, unavailable or unknown | Get one input when it is necessary. A missing row alone cannot authorise retirement. |
| `IntentSource.list` | Scope and snapshot cursor → page of records | Read an authoritative collection for the first time, or scan it again. |
| `ChangeFeed.read` | Source, partition, cursor, limit and wait budget → changes, next cursor or gap | Pull events. A host that receives callbacks can submit the same changes directly. |
| `IntentSink.accept` | Source change and expected local revision → accepted, duplicate, stale, conflict or refresh required | Optional durable inbox. Save the record of duplicates and the pending refresh together before you acknowledge. |
| `InputResolver.assemble` | Root, available records, dependency rules and authority policy → input set, missing requests or conflict | Pure. A customer can supply a complete set directly. |
| `IntentRenderer.render` | Input set, output schema, pinned renderer settings and permitted context → rendered payload, source map, diagnostics and receipt | Pure with respect to the declared inputs. No writes, implicit lookups or device access. |

### Push and pull

Push and pull give the same input set. The host can accept a complete authorised delivery and not read the source. A notification alone requests a refresh. A caller can also pass a complete snapshot with no feed.

- Move a cursor only past events that were accepted durably.
- After a gap or a loss of order, take a new snapshot of the affected partition. Then reconcile it with its last accepted version.
- If versions are opaque and have no order, there must be an authoritative read of the current version, or an explicit comparison with the predecessor. The time of arrival never decides which version is newer.
- An incomplete scan is unknown.
- A deletion must have authoritative evidence. The policy can make a separate approval of the retirement necessary.

### How to combine sources

Declare these items:

- the authority for each path
- the order of the merge
- the keys of collections
- the permitted overrides
- the required dependencies.

For example, Git supplies the listener and the release policy. A CMDB supplies the environment and the owner. A service registry supplies the members. If the registry times out, the last accepted members stay. A proved empty set of members is a material change, and the availability policy applies to it.

Reject conflicting writers and incompatible combinations of snapshots. Pin a vector of source revisions and the effective content digest. An update to unrelated metadata does not have to cause a new deployment.

### Renderer receipts

A receipt records these items:

- the digest of the input
- the renderer ID
- the digests of the implementation and the configuration
- the output schema
- the dependencies
- the source paths
- the digest of the output.

The host can connect renderers in a chain with typed contracts for input and output. It can reject cycles and limit the expansion. Store the exact approved output for recovery. A process, a template engine or an external application platform can make the output. An untrusted output goes through the same validator. The host does not have to store YAML, use a desired-state database that the library owns, or install a watcher.

## Independent planning interfaces

A customer has four kinds of port, and each is separate:

| Port | The customer gives | Boundary |
|---|---|---|
| Carrier or native driver | An HTTP sender, a shell carrier, a byte source or a protocol | A scoped exchange callback, or request and answer. It reports limits, delivery and the native problem. |
| Observation source or resource route | Typed observations from a tool, or a codec with a qualified write | Bounded projections and observations with coverage and provenance. A write registers apart from a read-only source. |
| Inventory, naming, placement, expansion, release policy | A typed function, a protocol, a trait or a command prefix | Rust calls a compiled trait, or yields typed questions that the binding or a process plugin answers. Validated answers and the revisions of their inputs are stored. |
| Allocator, deployer, evidence, credentials, store | A durable worker or service port | It registers on a scoped worker, and submits and inspects against immutable work and attempt IDs. Its capabilities decide which guarantees the planner can offer. |

**A hosted question** has an ID, the version of the handler and the schema, a typed subject and arguments, a digest of its inputs, a deadline and the scope of the answer. The contract says how a suspended query or plan resumes, how questions over more than one round are batched, and how async answers and cancellation work. An absent answer, incomplete coverage, a denial and a failed provider are different. A rule of the estate gives typed violations, with the rule ID, the subject, the path and the origin. Answers are inputs to a snapshot, with a scoped freshness. Recovery uses the recorded outputs, and never needs the first interpreter to be alive.

All the transformations in this section are pure. If inputs are missing, the planner returns a `NeedsInputs` list. The caller gets those inputs outside the planner, then calls again with pinned observations. Each pass returns diagnostics and a trace. The trace maps each decision to its source paths, rule IDs and rejected alternatives. The [bounded search](../planning.md#candidate-search-and-termination) controls repeated passes over candidates.

Before names are assigned, a `PlacedServiceGraph` contains logical placements. A change to an object that is already bound can also carry a proven name binding.

| Operation | Input | Output |
|---|---|---|
| `ApplicationCompiler.expand` | Application document, pack registry, imports and parameters | `ServiceGraph` with logical nodes, typed links, exposed entry points, unresolved constraints and optional release preferences |
| `EstatePlanner.requirements` | Graph, previous name bindings, policy and scope | Inventory queries, evidence requests, and constraints on capability and allocation |
| `EstatePlanner.place` | Graph, supplied inventory slice, previous assignments, constraints and budget | Candidate `PlacedServiceGraph` with placements, feasible control points, protected consumers and provisional reservations |
| `ReleasePlanner.stages` | Placed graph, current verified allocations, release policy and requested goal | `StageIntent` records with a full or partial order, and rollback targets |
| `EstatePlanner.compile` | Placed graph, selected stages, naming and ownership evidence, observations and pack semantics | `CandidatePlan` with native resources, steps, dependencies, barriers, prerequisites and inverses |
| `PlanValidator.validate` | Candidate, original intent, input proofs, scope and policy | Immutable validated plan with digest, a request for inputs, or a rejection with diagnostics |
| `ExpectedState.project` | Validated plan, selected checkpoint, current name bindings and ownership | Expected managed projections for each authority, dependencies, permitted intermediate values and coverage requirements |

A customer can use these interfaces in parts:

- The estate planner can make an explicit single-stage change to a virtual server and a pool. An application, a DNS role and a cohort are not necessary.
- A tool for releases only can call `stages` and return the result to an external workflow engine.
- A supplied placed graph skips the selection, but it must prove the placement constraints.
- A candidate from an external planner must carry sufficient evidence to establish its obligations again.

The validator calculates these items again: ownership, physical conflicts, dependency closure, capacity, permitted transitions and recovery requirements. A supplied digest or a claimed validation status has no authority.

Use the [interchange records](../planning.md#interchange-between-planners) at the phase where their fields are available. Before names are assigned, links and control points refer to logical IDs and placement IDs. After that, they resolve to canonical resource keys.

A stage states the starting values that it must have. Only execution can attest that those values were observed. A planned later stage cannot contain an invented verification.

## An example at three levels

1. An appliance script reads `/Payments/checkout` and uses the [adaptor](adaptor.md#one-pool-without-an-estate) to prepare an edit of a member ratio. Its preview shows one affected path and any other evidence that is necessary.
2. An estate tool supplies a graph that contains that pool and the virtual server that uses it. Each of the two independent T1 peers gets its own placement and before-image. The planner uses the same pack comparator on each peer. An operator can stop at the preview or run the checked plan with one stage.
3. An application platform renders a checkout service from an internal product ID and an endpoint set. It requests a green cohort on T2, with a step of 5% at T1. The release planner asks for a distribution. The estate planner uses a [qualified mechanism](../application-schema.md#how-a-split-becomes-device-changes) to make concrete resources and changes. An edit of a member ratio alone does not prove any specific distribution of traffic.

## Inventory and relationship consistency

| Port | Request → response |
|---|---|
| `Inventory.snapshot` | Scope, required freshness and coverage → snapshot ID, source revisions, expiry and gaps |
| `Inventory.query` | Snapshot, typed predicate, projection and cursor → stable page of devices, capabilities, roles or resources |
| `Inventory.edges` | Snapshot, keys, direction, relation types, depth and cursor → links, completeness and possible runtime references |
| `Inventory.affected` | Changed keys, capabilities or labels and the earlier snapshot → affected deployment and placement IDs, or the scope of a new scan |
| `Inventory.changes_since` | Scope and previous source revisions → changed records, proved tombstones and new revisions, or gap |
| `RelationshipRegistry.attach / detach` | Consumer, target, lifecycle epoch, expected edge revision and operation ID → conditional edge receipt or conflict |
| `RelationshipRegistry.begin_retire` | Target, expected epoch and complete reverse-reference evidence → retiring epoch or blockers |

A snapshot can use a local immutable view, a remote query service or an index.

- Pin the membership and the coverage.
- Read the reachable graph in batches by scope. Limit the pages, the fan-out and the depth.
- If a closure is incomplete, do more reads or block the affected action.
- A change to a label can add a candidate that was not in the old result. Thus, index the dependencies of selectors and also the existing edges.
- Build a full inventory only when the query must have it.

### Attachment and retirement

These rules apply to writers that cooperate:

1. When an attachment is admitted, register its reference to an active target atomically. Do this before submission to the device.
2. Keep the reference through uncertain effects. Remove it only after the detachment is verified.
3. For the change `Active → Retiring`, examine the registered readers, the pending attachments and the rollback references under the same exclusion.
4. While the target retires, reject new attachments.
5. Before the deletion, read the external consumers again and qualify the exclusion.
6. Mark the target as retired only after its absence is verified.

If a retirement is cancelled, inspect the target, then open it again with a new epoch. If external writers cannot be excluded under the approved policy, hold the deletion.

### Ownership transfer

A transfer of ownership can include a ledger and an external marker. For that transfer, do these steps:

1. Enter `TransferPending` with the two approvals. Block the writes of the two owners.
2. Apply the marker as a checked step.
3. Make sure that the two sources are correct.
4. Change the grants and the epoch.

If the evidence of the two sources differs, the transfer enters `TransferConflict`. Recover by inspection. A transfer that is only in the store can use one conditional transaction.

## Allocations outside the journal

`AllocationProvider` supports these operations:

- `candidates(query, snapshot)`
- `reserve(proposal, expectedRevision, operationId)`
- `inspect(operationId)`
- `renew(reservation, expiry)`
- `commit(reservation, name_binding)`
- `release(reservation, proof)`

Each call that changes an allocation carries a stable operation ID and the expected epoch of the reservation. The result is tentative, committed, released, expired, refused or unknown. Where applicable, it includes the authoritative allocation, the units and the expiry.

- Planning uses only the candidates that were supplied.
- Record the intent to reserve before you contact IPAM or another allocator.
- If the reply is lost or the local save fails, inspect the same operation before you retry.
- Do not assign a different VIP under an approved plan.
- A changed allocation or a lost reservation blocks the dependent exposure. It can make a new plan necessary.
- A committed allocation stays after the run ends. Keep the allocations of the two cohorts while a rollback is possible.
- Release an allocation only with proof that no active, uncertain or retained path must have it.

An external allocation does not have to share a distributed transaction with the execution store. The run history records the receipt and the expected epoch of each allocation. A partial allocation gets a checked compensation.

**In Rust.** `bigip_execution::allocation` has the trait and `Allocations`, which joins one provider and one durable journal. `Adaptor::allocations` gives the same operations with the reads of the devices, for a provider that `Providers::allocator` added. No binding has it.

- The caller gives a request ID, and the operation ID comes from it. The journal saves the request before the provider gets it.
- The provider answers with the status, the epoch, the address, the units and the expiry. An answer that is different from the request has the state `changed` and `bigip.allocation.changed`. The journal keeps its address as reserved.
- After an error other than `not-sent`, the worker inspects the operation. If the provider cannot prove the outcome, the error is `in-doubt`, and `reserved` still gives the address. The same request sends the operation again only if the provider declares `repeats`.
- Use `check` before each step that uses the address. It asks the provider, and stops for a reservation that expired, was released or changed.
- A renewal, a commit and a release send the epoch that they expect. The new epoch must be higher. The journal saves the change before the provider gets it, and a lost reply is resolved by the same operation.
- `EstateTransaction::use_allocation` joins a reservation to a stage, with the objects that get the address. The prepare checks the reservation, and that the draft gives the address to each object. The stage commits the reservation after each participant prepared and just before the decision. If the commit fails or is in doubt, no participant switches.
- For an address that the provider selects at execution, reserve it first. Then use its value in the draft, and review that preview.
- `drain` reads each virtual server of the binding. It records the time only if all of them are disabled and have no connection. Then remove the address from the objects. `release` reads them again.
- A release gets `bigip.allocation.in-use` while a stage with the reservation is not complete, while the time `keep_until` of the rollback did not pass, or if an object still has the address or has no recorded drain. A stage that stopped before its decision never served, so it needs no drain.
- After the drain, the library does not detect that an operator enabled the virtual server again before its removal. The fence of the change that removes the address detects it only if the draft came after the drain.
- The record has the name and the version of the provider. A different name, or a version that the provider does not accept, gets `bigip.allocation.provider`. A second allocator for a scope with a reservation gets the same error.
- `FixtureAllocator` is an allocator in the process, for tests. It can lose a request or a reply. There is no provider for NetBox or Infoblox.

**By purpose.** The application asks for a purpose. Estate policy resolves it to pools by tenant, site, environment, address family and address space. A candidate is excluded with a typed reason: for example, its target cannot receive traffic for the prefix, its quota is full, or it has no verified route to the required firewall. A user rule can add a score, a constraint, an evidence requirement or a candidate. The core still validates scope, placement, authority, claims, order and retirement.

**Four steps of an allocation.**

1. **Discover.** Code of the user reads prefixes, availability, tenancy and routing. The planner asks in bounded batches and searches with pinned answers. Availability is a candidate with a freshness and a coverage.
2. **Propose.** Select a pool and, where possible, an address. The requirement has a stable allocation ID from the deployment, the slot, and the scope and family of the address. A shared or anycast identity is explicit: one address can serve more than one user, and an HA listener can have steps on more than one device with one claim. Existing, borrowed and new managed addresses have different dispositions.
3. **Reserve.** The worker records an admitted operation ID before it calls the provider. The provider gives the record identity, the address, evidence of the owner and the expiry. The provider qualifies what it can do: reserve a value, give the next value, hold for a time, find an earlier intent, and release on a condition. After a lost reply, the worker inspects the same operation. An outcome that cannot be proved blocks the dependent work and protects the possible reservation.
4. **Bind and keep.** The result is checked against the approved requirement before a dependent device step can start. The reservation stays through doubt, drain and the rollback window. Its release is separate checked work.

For a preview with an exact address, reserve that address or make a new plan. For an allocator that gives the value only when it creates it, admit a narrow allocation first, then use its verified result in the device and naming preview. An approval cannot change to another address, name, route or footprint without a new preview.

**One allocator for each scope.** NetBox gives prefix availability and IP creation. Infoblox gives the next available address and reservations in its network views. A provider maps the records of its vendor into this contract and qualifies its own concurrency and recovery. The NetBox prefix and VRF, the Infoblox network view and record, and the BIG-IP route domain are different, and each binds explicitly to an address space of the estate. One allocator is authoritative for each scope, or shared exclusion is proved. Doubt in one provider never causes a fallback to another allocator for the same scope.

## Admission and future revisions

To admit a plan is to register it as a run after the checks in this section.

```text
BaselineRef = Observed(observationRef) | VersionedAbsence(proofRef)
            | VerifiedOutput(stepId, key, facet, projection)
            | Checkpoint(checkpointId, key, facet, projection)
```

Hash the reference and the required semantic predicate into the plan. A reference to a step must point to a predecessor that is required on every path to that operation. Reject these items:

- forward references
- missing projections
- ambiguous producers.

At execution, bind the reference to actual immutable evidence before the dependent permit is issued. Compare the current revision, writer, role and predicate again. If a dependency changed, inspect it. Never write an approved digest again to insert a future revision.

For example, a T1 ramp goes from 0 to 500 to 2,500 basis points. The first step can pin observation 123. The next step must have the verified output of the first step on that peer, with green at 500. The approval includes this dependency. The journal stores the actual new revision and the saved value for rollback.

Preflight qualifies the capabilities, inverse recipes and known inputs of the full stage. If later baselines cannot be observed yet, divide the stage at a verification barrier. No device action continues with an unresolved baseline.

| Plan lifecycle | Required operation |
|---|---|
| Register | `PlanStore.put(validatedPlan, refs, retention) → PlanRef`. Make sure that all the content is correct before you publish. An identical digest and scope are idempotent. Local admission can register an inline plan atomically. |
| Review | `get(ref)` and `explain(ref, cursor)` return authorised content or a redacted projection. `approve(ref, scope, actor, policyRevision, expiry, decisionId)` binds the approval to the exact digest. |
| Admit | `submit(deployment, expectedVersion, desiredRevision, planRef, approvalRefs, idempotencyKey, mode)` examines the authority, the referenced inputs and the expiry again. It registers the run and its retention roots atomically, or it returns stale, duplicate or conflict. |
| Execute | Resolve pinned content by reference, materialise the observations in the run and [reconcile](../reconciliation.md#state-transitions). It is not necessary to render again when a run continues. |
| Keep and expire | `pin(ref, reason)` and `unpin(ref, reason)` track active runs, inspections, audit projections and rollback windows. `expire(ref, expectedVersion)` rejects a plan that is reachable. |

A host can keep the approval and the content in its own systems. Bind a verified snapshot or receipt into admission. Look for revocations again at the boundary of each action. If a digest cannot be resolved and validated, the plan cannot run.
