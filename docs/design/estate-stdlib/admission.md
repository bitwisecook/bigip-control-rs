# Replaceable placement and checked execution

[Design index](README.md) · [Planning](planning.md) · [Continuity](continuity.md) · [Execution protocol](../execution-contracts.md#public-ports)

Apply [CARS](cars.md) to a local caller, scheduler and replacement worker identically. Seal the required configuration scope before admission. A higher placement score, recent timestamp or faster executor cannot relax a consistency obligation. Recheck the accepted head and generations before submission and at [job settlement](implementation/execution.md#reducer-and-executor-boundary).

**Admission covers the exact configuration operation.** [Successful deployment](planning.md#deployment-success-and-handover) resolves the corresponding SDK dependency. A host may apply its own release checks before submitting an eligible operation. The host owns the rollout decision and its evidence. Service observations are only material SDK inputs when they actually select or change the configuration, target or operation.

A customer can plug in a scoring function, an existing scheduler or a queue on which eligible workers pull offers. All three produce proposals. The SDK checks the selected resources and the consequences of using them. The host supplies the authoritative facts, grants and durable conditional transitions. A direct, single-process deployment takes the same path.

## Three independently versioned inputs

| Record | Authority | Changes when | Example |
|---|---|---|---|
| `EstateDesign` | Published network and operating policy | Intent, topology, constraints, allowed provider routes or authorities change | East requires two web replicas in different hypervisors and egress through approved pairs |
| `ObservationSet` | Attributed sources, each over its own scope and time | A device joins, a link fails, a capability changes or a new worker appears | Three devices currently match the East selector. One has yet to prove WAF readiness |
| `ClaimSet` | Placement, allocation and execution authorities | A deployment secures, retains, transfers or releases capacity or control | Slots 1 and 2 have accepted holders at epoch 6. The third device has no allocation |

Store and display these independently. An estate may contain explicit targets as a policy constraint. In a discovery-driven estate a new server joining an existing selector needs a new observation, with no edit to the design. Replacing an execution worker requires a new authenticated worker incarnation. Rebuilding the appliance invalidates the target identity and the applicable proofs. Neither event silently changes the intended topology.

### Scoped input vector

```text
InputVector = (assignmentPin, rootPins, estatePin, policyPins, packPins,
               functionPins, selectionWindows, authoritySlices, sourceSlices,
               previousBindingRefs, claimsRead, projections, predicates, context)
SelectionWindow = (rulePin, role, allowedDomain, requiredPopulation,
                   predicate, visibilityScope, coverage, candidateIds,
                   exclusions, selectedSlots, membershipEpoch)
AuthoritySlice = (id, scope, incarnation, configMembers, servingDomains,
                  writerPolicy, writerEpoch, grantsRequired, boundaryRevision)
SourceSlice = (authority, incarnation, query, relevantProjection, proofScope,
               observedRevision, consistency, coverage, resultRef)
InputUse = (sourceRef, fieldPath, consumer, classification,
            comparisonRule, expectedValueOrPredicate, provenance)
```

An input may be used for several purposes. Track each use, retaining the strongest consequence. A pack declares the required material fields and proof obligations. A custom function declares every field it consumes. Unknown influence defaults to material. Opaque dependencies require conservative invalidation over the full declared domain. Reject an unbounded or unauthorised read.

| Classification | Bound to approval | When a newer fact arrives |
|---|---|---|
| Material | Effective values, dependency identities and generations, topology, ownership, selection window, write and recovery scope and policy semantics | An effective difference needs a successor candidate and approval. Keep the prior run and unsettled effects linked |
| Evidence predicate | Exact subject, permitted evidence source, expected property, freshness, coverage, strength and acceptance rule | Re-prove the same predicate on the same material facts. Retain the new evidence alongside the original. Unknown or false holds the relevant permit |
| Informational | Separate, attributable explanation or telemetry record | Update the display. An annotation cannot affect a rule, grant, approval or device input |

Keep a full trace digest for replay and a separate canonical approval digest for the decision. Include the material vector and predicate specifications in the latter. Store actual observations, timestamps and routing history in the trace. A newer source-wide revision can leave the consumed projection identical. Require a consistent scoped comparison proving that equivalence. A source gap cannot be waved away as an informational change.

**Example.** An East-only deployment reads rack and hypervisor identity, the selected set, their sync peers and T3 gateways. A new counter sample at West cannot invalidate it. A changed hypervisor for the same two target names may invalidate spread. A third writer in a sync group changes the security and delivery boundary. A globally shared route can make a West change relevant to East. A healthy refresh for the same accepted slot may satisfy the predicate again. If a placement rule depends on the best score over *all* eligible members, a new eligible member reopens selection. For a sealed cohort with a declared retain-valid policy, verify the pinned domain and incumbents. A new standby alone need not rebalance the live cohort.

## What users implement and what every host must check

| Extension | Typed input → result | Invariant at the SDK boundary |
|---|---|---|
| `capability.evaluate` | Operation requirements, target facts and evidence → candidate support, reasons, missing facts | Check actual build and operation support, entitlement, current provisioning, scope and required proofs independently |
| `placement.rank` | Eligible candidates, constraints and prior placements → scores with reasons | Validate candidate identities, coverage, deterministic ordering and constraints |
| `placement.propose` | Typed requirements, inventory slice, eligibility, exclusions, quotas, prior bindings → proposed set or partial result | Recompute membership, distinctness, slots, placement rights, declared path constraints, required capabilities and placement capacity |
| `delivery.route` | Opaque work reference and allowed dispatch dimensions → route hint | Enforce allowed destinations and disclosure. The hint confers no selection, device scope or permission |
| `assignment.authorise` | Principal, exact candidate digest, policy, budget and parent preparation → recorded decision | Require the deciding authority's grant, scope, version and expiry. Fail closed outside delegation |
| `association.lookup` | Scoped workload or native key → attributed evidence, match strength, disagreement, completeness | A possible match can support investigation. Adoption requires a separate explicit control grant and conflict check |

For instance, an editor can publish a bounded decision table or a checked expression using a language such as CEL. Declare the input schema, output type, revision, cost limit, missing-field behaviour and fixtures. A small rule might prefer a prior placement and then rank lower occupancy first. Test a missing capability, tied scores, conflicting failure domains and exhaustion. An equivalent program can use the same host registry in any binding language. External reads enter as declared questions. Store the decision and reasons for replay across environments.

A provisioned module is one fact. An applicable implementation of policy inheritance on that build, an eligible writer for that folder and a listener actually enforcing the policy require different evidence. Each predicate carries its own operation, target, time and coverage. A rule can narrow the admissible choices or return missing evidence. Returning `true` cannot turn an unsupported mechanism into a qualified one.

### Pull and direct placement

1. **Offer selection.** A host may solicit interest from workers before selecting devices. The invitation includes a bounded population, selection epoch, slot constraints and expiry. It carries no admitted write. A message may reach many workers.
2. **Propose.** A host-selected target or a worker responding to a slot supplies the device identity, applicable evidence and domain labels. Validate against the same eligibility contract. Reject duplicate identity, duplicate slot, stale observations or incompatible membership.
3. **Claim and seal.** Conditionally record the selected slots, provisional capacity, failure-domain set and expected population revision. A losing claim has no effect. Seal an exact cohort before using its material projections. An abandoned selection with no possible side effect can relinquish its tentative claims under the expected generation.
4. **Render and decide.** Generate each pack's full footprint. A controller may use it for a [service transition](continuity.md). Bind the exact candidate and review decision. A new address or other material preparation result creates a child plan. A scheduled or automatic approval must identify the exact digest just as a human decision does.
5. **Deliver.** Enqueue an opaque work reference only after durable admission. A host policy may select site, priority, bucket, group, capability or specific agent. Redelivery or a replacement broker can change the route to an eligible worker. It cannot change a target, scope, permit or operation. Changing the sealed cohort requires a successor placement.
6. **Dispatch.** A worker claims delivery for its own incarnation. Revalidate target, authority epoch, ownership, approved configuration preconditions, deadlines and grants before `begin_submit`. Consume a single-use permit for that attempt. Record attributable results and verify the required state. A delivery acknowledgement cannot satisfy an execution gate.

Separate the continuing right to occupy a placement slot, the claim to process a work reference and the right to submit one exact effect. The worker's lease can end while the slot and service protections remain in force. A replacement can inspect an existing attempt without acquiring permission for another submission.

## Exact footprints and observable results

```text
Footprint = (engine, engineRevision, authority, admittedPrincipal,
             ownedObjectsAndEntries, fieldPaths, replacements, deletions,
             generatedDomains, protectedDependencies, attachmentDeltas,
             groupAndTenantEffects, applySyncSave, trafficTransitions,
             externalEffects, inverseScope, verificationObligations)
Obligation = (facet, subjectAndIncarnation, vantage, expected,
              requiredCoverage, freshness, producer, consequence)
```

A pack returns the projection and this footprint together. The checker resolves aliases to canonical keys, expands indirect ownership, includes generated and omitted objects under replacement semantics and verifies that the proposal covers every possible change. Any wider inferred impact needs a wider preview, provenance, authority, claims and approval. If full impact cannot be bounded or authorised, block. Observing an existing object or a shared dependency does not confer permission to overwrite it.

| Engine | Minimum scope to consider | Separate proof |
|---|---|---|
| Native | Exact entries and fields where independently writable, implicit nodes, attachments, policy application, group replication and save scope | Direct readback, applied state, peer state and persistence where included in the unit |
| AS3 | Tenant replacement, generated descendants, dependencies outside the tenant, declaration revision and lock key | Stored declaration, attributed task, realised objects in the declared scope |
| Built-in Declarative API | Covered classes, collection replacement and generated keys for the exact release | Accepted declaration plus independently observed affected objects |
| FAST or application template | Template version, rendered owner domain and downstream engine footprint | Resolved template inputs, generated application and underlying deployment proof |
| Onboarding | Member and group settings, device-wide management, provisioning, reachability and restart effects | Re-established identity, readiness, trust, convergence and control path |

An AS3-owned tenant can conflict with a native edit to an object it would regenerate. Disjoint paths may still share a chassis-wide save, sync or availability claim. Allow a disjoint operation only after checking all dimensions. The same model covers inverse and cleanup effects. Expose a common row for intended state, realised running state, saved state and served behaviour. An engine's success response only satisfies the obligations it actually proves.

## Admission and crash boundaries

The [inside-out deployment rule](planning.md#inside-out-deployment) applies to first writes, including preparation. A combined preview can include T1 and T2. T1 becomes eligible when all declared T2 deployments have succeeded and the pool values are available. If a host wants additional checks, it retains the eligible reference and withholds dispatch. An enqueued reference is never itself a write permit.

Use [RunStore, Outbox and WorkLedger](../execution-contracts.md#public-ports). In one transaction check the input and claim versions, reserve the required native claims, commit the immutable candidate and decision, update pending bindings, and append the work and outbox record. When separate authorities are necessary, record a bounded preparation, inspect each external effect and obtain durable exclusion before allowing any dependent permit. A best-effort sequence of independent writes cannot enforce a shared invariant.

| Interruption | Resume from durable state | Forbidden outcome |
|---|---|---|
| Before admission commits | Retry the same transition ID and compare expected versions | Worker sees uncommitted authority |
| After admission, before publication | Relay the existing outbox reference or let a poller claim it | Create a second operation |
| Broker accepts work but reply is lost | Republish the same reference. A claim returns current work state | Change target to match a new route |
| Claim holder disappears before submission | Fence it, confirm no permit consumed, recheck and issue eligible work under the new grant | Reuse the old worker's credentials or token |
| Permit consumed, device acceptance uncertain | Inspect original target, correlation and baseline. Preserve effects and service claims until settled | Treat a lease timeout as proof of non-delivery |
| Device accepts, result is lost | Inspect the operation and required independent readback. An identical value without attribution may still be unknown | Blind replay or automatic compensation |
| Receipt recorded, verification missing | Deduplicate the receipt and run only the outstanding checks | Expose traffic from an unverified receipt |
| A controller probe expires after SDK success | The host can pause dispatch and repeat the probe under its policy. Keep the successful deployment | Reapply a successful configuration merely to obtain a new service observation |
| Verification committed, event acknowledgement lost | Return the stored result and complete pending delivery bookkeeping | Charge the availability budget again |

A provider replacement must preserve an inspection route for every unresolved operation, keyed by source incarnation, implementation version, authority, request and correlation. Resolve the operation before retiring that inspection route. If resolution is impossible, hold replacement of that scope. There is no requirement to maintain an older SDK or translate persisted trial data. Never silently inspect a new source for an old effect.

## Three review views

| View | Can show | Action |
|---|---|---|
| Authoring | Logical service graph, eligibility rules, candidate domains and missing facts | Validate, compare estates and request scoped evidence |
| Preparation | Proposed selection, rejected alternatives, placement and reservation receipts, unresolved material inputs and dependencies | Authorise only the named preparation effects |
| Exact change | Per-authority and member differences, dependencies, continuity impact, before-images, exposure, checks and recovery | Approve the exact bounded change or record a policy refusal |

An automatic policy can approve a class of exact children, for example replacing one healthy member inside the same site, private subnet and ownership boundary. Record the parent, allowed deltas, maximum risk, expiry, policy version, concrete child digest, evaluator and reason. A new socket outside the delegated set, new public exposure, weaker health floor or a changed authority falls outside the decision. The [view contract](inventory.md#scoped-views-and-links) governs what each caller may see.
