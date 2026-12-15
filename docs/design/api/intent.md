# From customer intent to an estate plan

[API conventions](README.md) · [Appliance](adapter.md) · [Application schema](../application-schema.md) · [Planning rules](../planning.md)

A source of truth records what the customer wants. A renderer translates that into a portable document or graph. The estate planner determines feasible placements and changes. An optional release planner chooses transitions among feasible states. The host can run any of these in a different process, save the result for review or supply an equivalent value directly.

## Inputs from any source of truth

```text
IntentKey      = tenant, source domain, stable subject ID, environment
SourceRecord   = key, revision, schema, value or immutable ref, dependency refs, provenance
SourceChange   = event ID, key, revision, previous revision?, Upsert(record) | Delete(proof) | Invalidate
InputSet       = subject, selected records and revisions, resolution rules, coverage, content digest
DesiredIntent  = deployment key, accepted input digest, intent revision, renderer receipt, payload
Payload        = ApplicationDocument | ServiceGraph | PlacedServiceGraph | CandidatePlan
```

An accepted intent is immutable. It may be rebuilt from a Git commit, database rows, a CMDB, a controller resource with endpoint sets, an uploaded document or a direct function argument. The host maps subject identity to a [deployment key](../reconciliation.md#identity-and-revision). Source identity includes incarnation, so deleting and recreating an object with the same display name cannot inherit ownership. Multiple hosts controlling the same resources must share an ownership authority or have disjoint approved scopes.

| Optional port | Request → response | Use |
|---|---|---|
| `IntentSource.fetch` | Key and exact revision or latest → record, tombstone, unavailable or unknown | Fetch one input on demand. A missing row alone cannot authorise retirement. |
| `IntentSource.list` | Scope and snapshot cursor → page of records | Bootstrap or rescan an authoritative collection. |
| `ChangeFeed.read` | Source, partition, cursor, limit and wait budget → changes, next cursor or gap | Pull events. A host receiving callbacks can submit the same changes directly. |
| `IntentSink.accept` | Source change and expected local revision → accepted, duplicate, stale, conflict or refresh required | Optional durable inbox. Persist deduplication and pending refresh together before acknowledging. |
| `InputResolver.assemble` | Root, available records, dependency rules and authority policy → input set, missing requests or conflict | Pure. A customer can supply a complete set directly. |
| `IntentRenderer.render` | Input set, output schema, pinned renderer settings and allowed context → rendered payload, source map, diagnostics and receipt | Pure with respect to declared inputs. No writes, implicit lookups or device access. |

**Push and pull converge at the input set.** A complete authorised delivery can be accepted without fetching from a source. A notification alone requests refresh. A caller can also pass a complete snapshot with no feed. Advance cursors only past durably accepted events. On a gap or lost ordering, resnapshot the affected partition and reconcile with its last accepted version. For opaque unordered versions, require an authoritative current read or an explicit predecessor check. Arrival time never decides freshness. Treat incomplete scans as unknown. Deletion requires authoritative evidence and separate retirement approval according to policy.

**Combining sources.** Declare authority per path, merge order, keys of collections, permissible overrides and required dependencies. For example, Git supplies the listener and release policy, a CMDB supplies environment and owner and a service registry supplies members. A registry timeout preserves the last accepted members. A proved empty member set is a material change subject to availability policy. Reject conflicting writers or incompatible snapshot combinations. Pin a vector of source revisions and the effective content digest. An update to unrelated metadata need not produce a new deployment.

A receipt records input digest, renderer ID, implementation and configuration digests, output schema, dependencies, source paths and output digest. The host can chain renderers with typed input and output contracts, reject cycles and limit expansion. Store the exact approved output for recovery. A process, template engine or external application platform may produce it. Untrusted outputs pass the same validator. No requirement to store YAML, use a library-owned desired-state database or install a watcher.

## Independent planning interfaces

All transformations below are pure. A caller satisfies a returned `NeedsInputs` list outside the planner, then calls again with pinned observations. Each pass returns diagnostics and a trace mapping decisions to source paths, rule IDs and rejected alternatives. The [bounded search](../planning.md#candidate-search-and-termination) controls repeated candidate passes. Before naming, a `PlacedServiceGraph` contains logical placements. A change to an already bound object can also carry a proven native binding.

| Operation | Input | Output |
|---|---|---|
| `ApplicationCompiler.expand` | Application document, pack registry, imports and parameters | `ServiceGraph` with logical nodes, typed links, exposed entry points, unresolved constraints and optional release preferences |
| `EstatePlanner.requirements` | Graph, previous bindings, policy and scope | Inventory queries, evidence requests, capability and allocation constraints |
| `EstatePlanner.place` | Graph, supplied inventory slice, previous assignments, constraints and budget | Candidate `PlacedServiceGraph` with placements, feasible control points, protected consumers and provisional reservations |
| `ReleasePlanner.stages` | Placed graph, current verified allocations, release policy and requested goal | Ordered or partially ordered `StageIntent` records and rollback targets |
| `EstatePlanner.compile` | Placed graph, selected stages, naming and ownership evidence, observations and pack semantics | `CandidatePlan` with native resources, steps, dependencies, barriers, prerequisites and inverses |
| `PlanValidator.validate` | Candidate, original intent, input proofs, scope and policy | Immutable validated plan with digest, needs inputs or rejected diagnostics |
| `ExpectedState.project` | Validated plan, selected checkpoint, current bindings and ownership | Expected managed projections per authority, dependencies, permitted intermediate values and coverage requirements |

A customer can invoke the estate planner for a virtual and pool with an explicit single-stage change. No application, DNS role or cohort is required. A release-only tool can call `stages` and return the result to an external workflow engine. A supplied placed graph skips selection but must still prove placement constraints. A candidate from an external planner must carry the evidence to reconstruct its obligations. The validator recomputes ownership, physical conflicts, dependency closure, capacity, permitted transitions and recovery requirements. A supplied digest or claimed validation status has no authority.

Use the [interchange records](../planning.md#interchange-between-planners) at the phase where their fields are available. Before naming, links and control points reference logical IDs plus placement IDs. After naming they resolve to canonical resource keys. A stage expresses required starting values. Only execution can attest that those values were observed. A planned downstream stage cannot contain a fabricated verification.

## An example at three levels

1. An appliance script reads `/Payments/checkout` and uses the [adaptor](adapter.md#one-pool-without-an-estate) to prepare a member ratio edit. Its preview shows one affected path and any additional evidence needed.
2. An estate tool supplies a graph containing that pool and the virtual that uses it. Both independent T1 peers get their own placement and before-image. The planner uses the same pack comparator on each. An operator can stop at preview or run the checked one-stage plan.
3. An application platform renders a checkout service from an internal product ID and endpoint set. It requests a green cohort on T2, with a 5% step at T1. The release planner asks for a distribution. The estate planner uses a [qualified mechanism](../application-schema.md#how-a-split-becomes-device-changes) to produce concrete resources and changes. A member ratio edit by itself proves no particular traffic distribution.

## Inventory and relationship consistency

| Port | Request → response |
|---|---|
| `Inventory.snapshot` | Scope, required freshness and coverage → snapshot ID, source revisions, expiry and gaps |
| `Inventory.query` | Snapshot, typed predicate, projection and cursor → stable page of devices, capabilities, roles or resources |
| `Inventory.edges` | Snapshot, keys, direction, relation types, depth and cursor → links, completeness and possible runtime references |
| `Inventory.affected` | Changed keys, capabilities or labels and prior snapshot → affected deployment and placement IDs, or rescan scope |
| `Inventory.changes_since` | Scope and previous source revisions → changed records, proved tombstones and new revisions, or gap |
| `RelationshipRegistry.attach / detach` | Consumer, target, lifecycle epoch, expected edge revision and operation ID → conditional edge receipt or conflict |
| `RelationshipRegistry.begin_retire` | Target, expected epoch and complete reverse-reference evidence → retiring epoch or blockers |

Back a snapshot by a local immutable view, remote query service or index. Pin membership and coverage. Batch the reachable graph by scope. Limit pages, fan-out and depth. Incomplete closure requires additional reads or blocks the affected action. A change to a label can introduce a candidate missing from the old result, so index selector dependencies as well as existing edges. Build a full inventory only when the query needs it.

For cooperating writers, admitting an attachment must atomically register its reference against an active target before device submission. Retain it through uncertain effects and remove it only after verified detachment. `Active → Retiring` checks registered readers, pending attachments and rollback references under the same exclusion. Reject new attachments while retiring. Re-read external consumers and qualify exclusion before delete. Mark retired only after verified absence. A cancelled retirement reopens with a new epoch after inspection. If external writers cannot be excluded under the approved policy, hold deletion.

For ownership transfer across a ledger and an external marker, enter `TransferPending` with both approvals and block either owner's writes. Apply the marker as a checked step, verify both sources, then switch grants and epoch. Divergent evidence enters `TransferConflict`. Recover by inspection. A store-only transfer can take one conditional transaction.

## Allocations outside the journal

`AllocationProvider` supports `candidates(query, snapshot)`, `reserve(proposal, expectedRevision, operationId)`, `inspect(operationId)`, `renew(reservation, expiry)`, `commit(reservation, binding)` and `release(reservation, proof)`. Mutating calls carry stable operation IDs and expected reservation epochs. Return tentative, committed, released, expired, refused or unknown, with authoritative allocation, units and expiry where applicable.

Planning uses supplied candidates only. Record reservation intent before contacting IPAM or another allocator. On lost reply or failed local persistence inspect the same operation before retrying. Do not assign a different VIP under an approved plan. A changed allocation or lost reservation blocks dependent exposure and can require replanning. A committed allocation outlives a run. Keep both cohorts' allocations while rollback is possible. Release only with proof that no active, uncertain or retained path requires them. External allocation needs no distributed transaction with the execution store.

## Admission and future revisions

```text
BaselineRef = Observed(observationRef) | VersionedAbsence(proofRef)
            | VerifiedOutput(stepId, key, facet, projection)
            | Checkpoint(checkpointId, key, facet, projection)
```

Hash the reference and required semantic predicate into the plan. A reference to a step must point to a required predecessor on every path to that operation. Reject forward references, missing projections and ambiguous producers. Bind it to actual immutable evidence at execution, before issuing the dependent permit. Recheck the current revision, writer, role and predicate. A changed dependency needs inspection. Never rewrite an approved digest to insert a future revision.

For a T1 ramp from 0 to 500 to 2,500 basis points, the first step can pin observation 123. The next step requires the verified output of the first on that peer with green at 500. The approval includes this dependency. The journal stores the actual new revision and the saved value for rollback. Preflight qualifies the entire stage's capabilities, inverse recipes and known inputs. Divide at a verification barrier when downstream baselines cannot yet be witnessed. No device action proceeds with an unresolved baseline.

| Plan lifecycle | Required operation |
|---|---|
| Register | `PlanStore.put(validatedPlan, refs, retention) → PlanRef`. Verify all content before publishing. Identical digest and scope are idempotent. Local admission can register an inline plan atomically. |
| Review | `get(ref)` and `explain(ref, cursor)` return authorised content or a redacted projection. `approve(ref, scope, actor, policyRevision, expiry, decisionId)` binds approval to the exact digest. |
| Admit | `submit(deployment, expectedVersion, desiredRevision, planRef, approvalRefs, idempotencyKey, mode)` rechecks authority, referenced inputs and expiry. Atomically register the run and its retention roots or return stale, duplicate or conflict. |
| Execute | Resolve pinned content by reference, materialise observations in the run and [reconcile](../reconciliation.md#state-transitions). Resuming requires no rerender. |
| Retain and expire | `pin(ref, reason)` and `unpin(ref, reason)` track active runs, inspections, audit projections and rollback windows. `expire(ref, expectedVersion)` rejects reachable plans. |

A host may keep approval and content in its own systems. Bind a verified snapshot or receipt into admission and recheck revocations at action boundaries. A digest that cannot be resolved and validated cannot be executed.
