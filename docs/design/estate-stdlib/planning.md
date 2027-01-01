# Planning, rendering and feedback

[Design index](README.md) · [Interfaces](interfaces.md) · [Examples](shop.md)

## The caller's view

```text
PlanningInput = (assignment, definitionPins, estateDesign, observationSet,
                 claimSet, priorBindings, policy, packVersions, suppliedTime, budget)
plan(input) → NeedsInputs | NeedsDependency | Preparation | Candidate | Blocked
resume(continuation, acceptedAnswers, verifiedOutputs, suppliedTime) → same choices
preview(candidate, observations) → Preview
qualify(candidate, currentProofs) → Qualified | NeedsInputs | Blocked
admit(planRef, expectedVersions, approvals, requestId) → Run | Duplicate | Conflict
advance(run, expectedVersion, suppliedEvents, time, budget) → Progress | Waiting | Settled | Blocked
explain(ref, scope, cursor) → Page<Decision>
```

These are the proposed high-level views of [intent planning](../api/intent.md), [host operations](../reconciliation.md#public-operations) and [work delivery](../api/runtime.md). `advance` uses the existing bounded decision and reconciliation semantics. A host can supply materialised inputs, a placed graph or an externally generated candidate. All paths face the same checks before admission.

| Result | What the host gets | Possible action |
|---|---|---|
| NeedsInputs | Question batch and replayable continuation | Answer locally, query providers, or return missing evidence |
| NeedsDependency | Exact dependency, target, owner, required proof, waiting consumers and reason it cannot be produced here | Obtain the missing owner assignment or external result. An authorised on-demand installation enters the plan as preparation |
| Preparation | Exact external operations or prerequisite units, costs, possible outcomes, release rules and unresolved dependants | Review and admit this bounded stage only |
| Candidate | Fully determined changes for the next executable stage, gate predicates and any later unresolved objectives | Review, qualify and admit |
| Blocked | Reasons, affected scope, retained work and safe next actions | Supply proof, change the request or stop |
| Progress | Updated checkpoint and at most one exact next action for this decision | Check the required grant and permit before a submission. See [agent handover](maintenance.md) |
| Waiting | Work references, event predicates, deadlines or expiry warnings | Host arranges the next invocation |
| Settled | Verified state, status, remaining retention and dependency index changes | Persist and return. There is no implicit refresh |

A read-only tool can collect all reachable requirements and show a partial preview without a worker, journal or provider write grant. Mark unresolved values and their downstream effects as conditional. Do not assign illustrative addresses to the executable plan.

Compile the [scoped input vector](admission.md#scoped-input-vector) from these separate inputs. Keep each selection rule and the relevant population boundary, prior binding generations, shared projection pins and complete authority membership. The authoring, preparation and exact approval views expose different permitted decisions. An externally supplied placement, manifest or decision must pass the same checks as a built-in one.

## Compilation passes

1. **Resolve roots.** Authenticate scope. Pin assignments, imports, versioned policy, provider descriptors, module packs, source records and the accepted desired revision. Normalise identities or return explicit intake work.
2. **Expand logical requirements.** Validate expressions, compose settings, expand bounded dimensions and build the service, dependency and publication graphs. Keep placements symbolic. Distinguish application behaviour, platform dependencies and device work. Reject cycles that have no qualified activation mechanism.
3. **Request evidence.** Fetch the needed inventory slice, source answers, previous assignments, allocation and name bindings, ownership and current device projections. Carry coverage and unavailable candidates. Only the host performs I/O.
4. **Consider placements.** Filter candidates by capabilities, observed readiness, paths in both directions, locality, visibility, constraints, permission, delivery, capacity and inverse requirements. Prefer valid prior placements. Apply the registered deterministic score and tie-break or validate a recorded external choice. Explain each rejection. [Seal selected slots](admission.md#pull-and-direct-placement) separately from the work delivery route.
5. **Expand the selected path.** A logical listener can need several linked concrete listeners. Turn inter-authority relationships into endpoints or other declared projections. An object link requiring locality cannot become a path string on another authority. Recursively add [shared installation work](shared-releases.md#on-demand-installation) for the authorities that actually consume it. Account for all generated resources and repeat bounded placement when expansion creates new demands.
6. **Select release stages.** For a new installation, prepare dependencies before exposure. For an update, include coexistence, drain and rollback. Validate control points, intermediate capacities, failure domains and irreversibility. A shared revision and a baseline have their own owners and approvals. Derive the [continuity obligations](continuity.md) for all affected consumers, including concurrent controllers.
7. **Resolve reservation decisions.** Reuse bindings, record proposals or return a preparation stage. Search never performs a speculative reservation. A returned value that changes feasibility starts a new validated pass. Preserve or dispose of earlier holds explicitly.
8. **Name and render.** Apply naming rules after selection. Derive canonical keys, claims, concrete links, pack projections, access profiles, native change units and expected values. Check collision domains, prior bindings, undeclared consumers, field ownership, engine footprints and output predicates again.
9. **Validate and explain.** Produce a per-authority plan and a per-device view. Compare desired state with scoped evidence. Separate already satisfied, create, update, dependency, unknown, adoption, retirement and blocked outcomes. Verify effect order, exposure gates and inverses. Record rules, alternatives, evidence and source paths.
10. **Admit, execute and observe.** Pin the exact candidate and scope. Check the [pack footprint](admission.md#exact-footprints-and-observable-results) and commit conditional availability reservations with the required native claims. Authorise one qualified operation at a time through the existing ledger. Recheck grants, expiry, writer epoch, baselines and remaining service capacity before submission. Accept typed receipts, verify the required state and continue only through satisfied gates.

Bound search by deterministic counts of assignments, expansions, graph edges, fan-out and input rounds. Keep a distinct wall-clock limit for the caller. Roll back tentative accounting when rejecting a branch. Return `incomplete` when a budget runs out and `infeasible` only when all candidates in adequate coverage were considered. Never replace a live binding merely because a different unit scores higher.

### One render, two views

```text
AuthorityPlan = (authority, members, writerRule, delivery, resources,
                 orderedUnits, claims, dependencies, gates, inverses, effects,
                 inputVectorRef, footprints, continuityTransitions)
DeviceView = (physicalId, incarnation, memberLocalPlan, commonProjections,
              intendedWriterOrReceiver, requiredObservations, servingProofs)
ResourceView = (logicalOrigins, nativeKey, management, effectiveFields,
                references, priorProjection, change, reasons, sourceMap,
                credentialHandles, unresolvedInputs, verification)
```

A full render includes effective managed fields and references for every generated object, the coverage of untouched fields, and scope boundaries. Show external actions, shared dependencies and prerequisites separately. A pasteable native representation is optional and must match a qualified pack. Redact handles where access requires it. Do not claim to reconstruct an entire appliance from a workload.

For a synchronised HA group, show one writer, the common desired projection on both members, any local baseline changes, explicit sync if required, and separate peer, persistence and serving evidence. For independent peers show separate before-images, changes and recovery. Confirm actual delivery per scope. GTM configuration sharing is its own authority decision. Failover state does not establish configuration convergence.

## Resolve dependencies from the estate

**The invariant is that a consumer must wait for its producers. The estate and the resolved facts tell us which producers those are.** The planner has no built-in sequence for web, T2, T1 or DNS. It can explain every wait by following the consumer back to an application requirement, estate rule, observed relationship or device constraint.

### From a request to an executable graph

1. **Find the permitted paths.** Resolve the root, active services, imported exports and [estate dependency rules](definitions.md#estate-dependency-rules). Map each listener to its exposure and the selected publication view. Expand actual caller relationships, redirect targets and generated requirements. A path lists traffic direction. A consumer depends on the next service it uses. DNS answers, address advertisements, policy attachments and reverse traffic require their own semantics. Reversing an array of devices would miss these edges.
2. **Ask for the facts.** Request typed reads by purpose. Examples include the site of a device, selected HA members, the source of a handoff, the owner of the DNS view, the route to an origin and the exact installed WAF projection. Use the same interfaces for literals, a pinned snapshot and a live response supplied by the host. Distinguish relationship evidence from evidence that the related service is working.
3. **Resolve and place together.** Start with symbolic role requirements. Evaluate the rule over eligible candidates. A proposed placement supplies the keys for more specific reads. Expand newly discovered prerequisites, charge their capacity and validate the resulting paths before sealing. Bound questions, expansions and attempts. Return a continuation for missing facts. If no eligible route can meet the requirements, explain the failed edge.
4. **Build concrete edges.** Identify a producer by assignment, component, service, authority, incarnation and relevant dimensions. One member can implement several separate services. A sync pair shares a write while retaining two member checks. An external hop can contribute a required observation with no writer at all. Coalesce only identical operations. Preserve every consumer and its proof conditions.
5. **Resolve the checks and joins.** Add mandatory workload, owner, pack and continuity requirements to the proposed predicates. Seal the expected members from the authorised selection before checking results. A lookup can define an additional release group. That group determines who waits together. Pool membership still comes from the independently scoped endpoint join. A shared barrier across two sites never creates a cross-site member.
6. **Validate and order.** Independently account for every reference, exposure, route, shared object and effect, including hidden effects such as sync. Reject a missing edge or an unresolvable cycle. Return a cycle trace with the input paths. Split installation, restricted probe, attachment and public verification into separate operations where that breaks the cycle legitimately. Run independent ready branches concurrently within the claims and execution limits.
7. **Pin and explain.** Persist the rule pins, question and result references, lookup population and coverage, selected membership, predicates, graph digest and decision reasons. Replaying the same inputs produces the same graph regardless of response order. An operator can ask why a write is held and which source would unblock it.

The [site-directory example](library.md#selecting-the-path-and-its-checks-by-lookup) shows how a lookup can choose the path itself and a second lookup can choose its test profile. The [group comparison](examples/README.md#same-estate-different-lookup) keeps the paths unchanged and varies only which authorities must wait for one another.

### How the planner learns more

The graph may contain a declared but unresolved set of producers. Keep that branch closed until its lookup is complete. A pure rule returns typed questions to the host and resumes with the recorded answers. When a producer supplies a late address or identifier, a later lookup may use that typed output as its key. An already known consumer can be displayed conditionally during discovery.

For example, the selected web units disclose their front-end attachment IDs. Resolve those attachments against the inventory and the site's permitted ingress relationship. If they confirm the exact addresses, attachment generations and paths already in the candidate, current serving evidence can satisfy the gate. If they reveal a different authority, extra hop, group, attachment or member, stop affected work. Retain the completed stages, recompute the affected dependency closure and require an exact successor decision. A new graph cannot be patched into an approved run.

Detect changes to the selector's population as well as changes to returned rows. A new relationship can invalidate an earlier claim of uniqueness. Incomplete pages, stale facts, ambiguous owners and conflicting sources leave the affected edge unresolved. A verified empty result may omit a branch only when an explicit rule permits it and no mandatory obligation remains. Never fall back to direct service after a gateway lookup fails.

Derive withdrawal from the accepted bindings, actual reverse consumers and current evidence. A route or member that vanished from today's lookup may still be carrying traffic from yesterday's deployment. Protect it until the responsible owner proves withdrawal and drain.

### Explain a held write

For the [routed example](examples/README.md#same-estate-different-lookup), the following is a shortened explanation for the first East ingress write. The full record retains every pin and proof reference.

```text
consumer    east-edge / HTTPS pool / first write
path        public → ingress → web → egress → origins
selection   routed-shop-claims@7 / east / web → east-l7-1, east-l7-2
pool join   east, HTTPS, 443 → 10.42.8.21, 10.42.8.22
barrier     handoff / by-relation / domains → public-ring
source      routed-inventory@24 / east and west / releaseGroup
expected    2 sites × 2 selected web units × 2 ports = 8
missing     west-l7-2 / 443 / served certificate
decision    Blocked by the wrong leaf. No East ingress permit.
```

## Inside-out deployment

**Prove the service behind each layer before the first write to the layer that consumes it.** A planner can render every known target for review. A worker cannot install even a disabled T1 pool, monitor or virtual server for this release while a required T2 is unproved. Service DNS waits for a verified virtual server and a successful request through it. This rule applies equally to an initial deployment, a new destination on a live service and a replacement path.

### Derive the order from use

Build the graph from the selected estate path, workload references, resolved shared imports, onboarding requirements and the device pack's actual effects. A listener depends on its pools, effective policies and lower services. A redirect depends on its destination. A publication depends on the paths it advertises. Reverse those relationships for execution. Tier numbers have no scheduling meaning. An HA pair needs no dummy T1 or T2. On the routed estate T3 is an externally proved prerequisite, with zero Shop writes.

1. **Start at the leaves.** Read inventory, authenticate owners, check routes and reserve approved inputs. Verify external services. Prepare required shared installations under their owners. Each producer emits a scoped proof. Independent branches can progress together.
2. **Join every required predecessor.** Freeze the exact membership at approval. Account for every selected target, port, serving path and failure domain in the join. Where a pool declares a health minimum, prove its complete membership and that minimum. A minimum for surviving an incident cannot satisfy an incomplete installation.
3. **Permit one bounded change.** A complete join releases the first write to the consuming layer. Restrict its candidate to a test path until its own exposure requirements hold. Verify actual delivery, effective settings, peer convergence, persistence and service behaviour. Emit a new proof for the next layer. An accepted task, an address, a sync receipt or a green TCP check alone cannot advance the graph.
4. **Publish last for each name and view.** After the target VIP works, create or change the service record or GTM objects. Verify authoritative answers, expected resolver behaviour and a request by name. A private name can now support a higher service. The public name waits for the entire advertised path. A redirect on the same address needs its own proof even when it declares no separate DNS record.

An edge protects the consumer of a specific result. Unrelated applications can proceed. The estate can require a wider join, such as a first release across all selected sites. In that case the planner must prove the whole set before releasing any of its protected writes. Preserve separate evidence for each site and port. A device that performs several roles still has separate stages. For example, a single pair can host Shop's private and public virtual servers. The private checks precede the dependent web release even when both use the same writer.

### Enforce order at the first write

```text
ReadinessGate = (consumerStage, protectedEffects, requiredOutputs,
                 membershipPin, predicate, proofMaxAge, onFailure)
GateDecision  = (gateRef, candidateDigest, observedVersions, acceptedProofs,
                 missingOrInvalid, checkedAt, validUntil, result)
result        = Ready | Waiting | Replan | Blocked
```

Use the [output records](#step-outputs) below for both produced and externally verified facts. Bind the assignment incarnation, exact material and projection pins, site, path, authority, member incarnations, placement and writer epochs, port, protocol and probe vantage where applicable. A readiness decision expires with its earliest required proof, allowing for clock uncertainty. Recheck the transitive requirements at dispatch and immediately before each effect. A queue message carries a work reference only. The agent must obtain a current permit even after restart, replay or reassignment.

| Condition | Decision and observable result |
|---|---|
| All current proofs cover the exact approved dependencies | `Ready` for the named operation only. Journal the proof references with the permit |
| Missing, expired or inconclusive evidence, including a lost reply | `Waiting`. Return the exact missing checks and blocked effects. Inspect uncertain writes. Obtain fresh evidence for unchanged inputs |
| Changed endpoint, cohort, authority, attachment, projection or write scope | `Replan`. Invalidate dependent permits and preview the affected successor from the last verified checkpoint |
| Failed required check, forbidden effect or impossible proof order | `Blocked`. Stop new exposure. Explain the failed path and retain any still-needed dependencies |

Include every effect that can implement or expose the next layer. This covers generated children, member enables, route and advertisement changes, indirect writes through a tenant replacement, sync of a pending delta and GTM auto-discovery. Split a batch that would install both sides of an unsatisfied gate. If isolation or ordering cannot be enforced, refuse that mechanism. The same check applies to a custom planner, queue or device adapter.

### Prove a path before its consumer exists

For T2, use an authorised test source on the ingress attachment with equivalent filtering, source translation or adjacency. Address the handoff directly. Preserve the intended SNI and Host, exercise the routes, validate TLS and WAF behaviour and observe the return path. Check the redirect separately. Pre-existing probe infrastructure can supply this proof without creating Shop objects on T1. A direct management-side probe cannot establish the ingress path. If no equivalent test is available, require an independently qualified test path or hold.

After T1 is installed, pin the hostname to the VIP for an outside probe without changing DNS. Verify the real T1 → T2 → origin flow, including the selected return route. Test the public VIP itself under restricted admission before opening client access. An unadvertised address can still receive direct, cached or wildcard traffic. Treat the first effect that could admit real clients as exposure and enforce the [continuity rules](continuity.md) there. If a probe would require premature public access, hold the deployment.

DNS inventory reads, delegation checks and name reservations without a serving answer can run early. An explicitly authorised ACME DNS-01 TXT challenge proves domain control and cannot route service traffic. It can precede certificate issuance under its own grant. It cannot grant an A, AAAA, alias, delegation or wide IP change. Apply the service gate to every way of advertising the destination, including private views.

### Change and withdrawal

Apply the order to the changed path. Reuse an unchanged dependency only with current proof. Keep the prior verified path serving while qualifying its replacement. A pool-only repair can finish with zero T1 or DNS writes. When an exposed path loses proof, freeze new exposure and evaluate the approved continuity or incident policy. An expired observation alone authorises no destructive action.

Withdraw from the outside in. Remove the affected destination from publication or steering, verify propagation and account for cached answers, direct callers, persistence and open flows. Stop new admissions at the outer listener before draining it. Detach upstream references and prove drain before withdrawing the next inner service. Preserve shared installations through all active, pending, uncertain and rollback uses. A failed first deployment with no published name has no DNS change to undo. A partial publication requires inspection of every writer before cleanup.

## Step outputs

A later step may use a fact that did not exist in the original snapshot. The dependency is declared before execution. The value becomes an immutable typed observation.

```text
OutputSpec = (name, schema, producerKind, scope, sensitivity,
              requiredFacets, cardinality, acceptPredicate, maxAge)
OutputRef = (producerStep, outputName, projection, targetField,
             requiredScope, joinKeys?, cardinality, reduction?, onMissing)
OutputRecord = (planDigest, runId, stageId, stepId, operationId, attemptId,
                placementId, assignmentRevision, authority, writerEpoch,
                schema, valueOrRef, evidenceRefs, observedAt, expiresAt?)
Checkpoint = (parentPlan, acceptedOutputRefs, verifiedBaselines,
              outstandingAttempts, bindingVersions, retentionRoots)
```

- A producer must precede the consumer on every applicable path. For a conditional branch require an explicit join with a deterministic missing-branch rule. Reject untyped substitutions, forward references, cycles and implicit last-writer-wins.
- A submitted receipt, a progress message and verified state are different. Accept only the specified state, authenticated producer, exact scope, current epoch and correlated attempt. Keep duplicates idempotent. Conflicting results quarantine the affected scope.
- Validate a supplied address, key, site, port, family and visibility against the selected facts. Treat unexpected fields as diagnostics or reject them. Never use a returned string as code, a command, a route to another authority or a credential.
- Seal a fan-in over a declared population or a conditionally admitted bounded set. Sort using stable typed keys. Check completeness, membership, distinctness, failure domains, freshness and required minimums. A missing result remains unknown unless an approved exclusion rule proves it can be safely omitted.
- Recheck the live predicate before a dependent permit. A newer observation may satisfy a freshness gate for the same approved value. If it changes a material input, hold and obtain a new preview.

### Two ways to consume an output

**An evidence dependency.** A planned next step already contains every desired field. It needs the actual revision left by its predecessor or evidence that a specific listener is serving. Include the `VerifiedOutput` reference and predicate in the approved digest. At execution bind the observed revision in the journal and recheck it. The approved change stays identical.

**A material dependency.** The address, selected member set, certificate version, generated name, target or write footprint is still unknown. The first approval covers only the preparation or discovery step. Freeze its result in a checkpoint. Derive a child candidate from the pinned parent inputs plus verified outputs. Validate, preview and approve the child's exact digest. A host with an automation policy may make that approval decision. Record the decision, scope and policy version. Never patch the original approved plan.

An approval covers the canonical application, estate slice, bindings, effective projections, effects, constraints, pack and policy versions, evidence predicates, stage order and recovery commitments. Include material provider answers and the parent checkpoint in a child plan. Apply the [portable encoding](../api/README.md#interchange-and-versions). A timestamp used as a scheduling hint cannot change the desired state. An expiry predicate can invalidate permission to proceed.

## T2 selection and T1 pool construction

A four-tier estate lets different application devices pick up work. The estate specifies eligibility and admission. A host supplies placement results, including the outcome of random or queue-based selection. Planner replay uses the accepted set. It never picks again from live workers.

1. East needs two independent L7 units in separate racks. Admit two placement slots with a selection epoch, eligible inventory snapshot, allowed site, capabilities and capacity limits. A worker claim for job delivery is separate from permission to place an application.
2. Selected devices claim placement slots through a conditional authority. Reject late claims, duplicated physical identity, wrong site, capacity conflicts and obsolete epochs. Seal the population. Material device selection requires an exact T2 candidate before T2 writes.
3. Each selected member obtains a local projection and proves the correct listener, service identity, port, TLS/WAF state, site, interface, reachability and readiness. Confirm the self IP belongs to the expected front-end attachment and actually receives this service. A self IP by itself is insufficient. Use a dedicated approved handoff VIP where that combination is unsupported or conflicts with another service.
4. An accepted handoff record includes `(serviceId, cohort, placementId, siteId, targetId, attachmentId, space, family, address, transport, port, listenerKey, observedRevision, servingProof, validUntil)`, plus the output metadata above.
5. Join on service, cohort, selection epoch, site, handoff space, address family, transport and intended listener port. Reconcile translated addresses with the T1 vantage. Deduplicate physical sockets and verify distinct eligible targets. Never use a stale result to replace a missing slot.
6. With fixed handoff addresses, preview T1 and T2 together immediately after sealing. Compare each reported endpoint with its approved slot. If an endpoint is allocated later, first admit its producer and render the exact dependent candidate after that result. In both cases satisfy every required join before the first T1 write. T0 then needs T1 and application path checks at every eligible receiver. See the [Shop trace](shop.md#stage-trace) for the complete release.

| Report for East HTTPS | Disposition |
|---|---|
| East slot 1, `east-l7-1`, `10.42.8.21:443`, verified | Accept once |
| Duplicate slot 1, identical evidence | Acknowledge, count once |
| West slot 1, `10.43.8.21:443` | Exclude from East, eligible only for a matching West join |
| East slot 2, old placement epoch | Retain as history, hold East with one of two |
| East slot 2, `east-l7-2`, `10.42.8.22:443`, current verified listener | The East HTTPS join is complete. Check the remaining required sites and ports before the first T1 write |

The port 80 redirect needs its own handoff evidence where it runs at T2. A late third worker cannot silently expand either T1 pool. A failed T2 join preserves the last verified T1 pool. For a new installation there are zero Shop writes on T1. A newly selected replacement requires a successor placement and exact preview.

### A fixed-address evidence gate

For the global estate both addresses are known when selection is sealed. Bind them before approving the combined T2 and T1 plan. Each T2 returns its site and front-end address with its service proof. The join verifies that the observed endpoints exactly match the desired T1 pool. Give the other site and the redirect their own gates.

```yaml
port:
  name: servingFrontend
  from: verify-t2
  type: VerifiedEndpointSet
  subject: svc-901
  membership: {selection: shop-web-42, epoch: 7, site: east, sealed: true}
  require: [current-attachment, exact-listener, served-identity, enforcement, path-from-ingress]
outputs:
  - {slot: 1, target: east-l7-1, site: east, space: east-default, address: 10.42.8.21, port: 443, transport: tcp, evidence: proof-a}
  - {slot: 2, target: east-l7-2, site: east, space: east-default, address: 10.42.8.22, port: 443, transport: tcp, evidence: proof-b}
consume:
  target: east-ingress
  field: pools.to-web-443.members
  approved: ["10.42.8.21:443", "10.42.8.22:443"]
  from: verify-t2.servingFrontend
  where: {site: east, space: east-default, family: ipv4, port: 443, transport: tcp}
  require: {allSlots: true, distinctPhysicalTargets: 2}
  project: socket-and-source-identity
  onIncomplete: hold
result:
  members: ["10.42.8.21:443", "10.42.8.22:443"]
  action: satisfy-existing-gate
```

The all-slots gate applies to initial activation and capacity restoration. A proved failure against an accepted binding can instead start [a separate exclusion request](maintenance.md) subject to the incident floor. A timeout on initial activation cannot switch to that request. Retain the complete output envelopes and both proofs. Verify the handoff VLAN in `east-default` and the ingress vantage. A different worker on the same target can supply fresh proofs under an appropriate grant. Changing the selected target, attachment generation or actual address invalidates the dependent decision even if a socket happens to compare equal.

### A material feedback example

Suppose the algorithm can draw any two eligible global T2 devices and their handoff addresses do not exist yet. After the draw, seal the selected physical identities, placement epochs and site constraints. An authorised producer reserves a front-end address for each target, verifies its attachment and reports `(target, site, address, port, allocationRef, epoch, evidence)`. The planner groups the results by site, rejects stale or cross-site records and creates the exact T1 member sets. For example, two East results of `10.42.8.71:443` and `10.42.8.72:443` now determine the previously unknown East pool. Verify the actual address rights and scope. Store a checkpoint and preview a child containing those sockets and T2 projections. The child's own serving checks remain evidence gates. Likewise an issued identity or allocator-selected next free IP requires a child when it determines actual writes.

## Failure and supersession

After a lost acknowledgement inspect the same attempt. After writer failover settle outstanding attempts and qualify the new writer. After a delayed result record the historical outcome even if it is ineligible for a current gate. A newly desired revision cannot erase an outstanding effect.

Stop new exposure first. Inspect uncertain actions and preserve dependency edges and continuity charges. [Requalify recovery against current facts](continuity.md#drain-withdrawal-and-recovery). Where the prior state is still safe and permitted, reverse confirmed changes in reverse dependency order and use each peer's applicable baseline and sync policy. Verify restoration and drain connections before retiring dependencies. A lost address, revoked identity, changed owner or unsafe inverse requires a different authorised recovery or a hold. A disconnected site can allow an independent site to progress only if the latter's capacity, policy, routes and publication set do not depend on it.

The host receives outstanding operations, affected deployments, suggested observation deadlines and protected resources. Once the call returns, further work requires another explicit invocation.
