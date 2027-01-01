# Planning, rendering and feedback

[Design index](README.md) · [Interfaces](interfaces.md) · [Examples](shop.md)

## The caller's view

The [one-call driver](implementation/driver.md) and incremental caller share this interface. The direct driver supplies the planning, execution and recovery loop in the SDK. No separate controller is required. [CARS](cars.md) determines the order of decisions and the evidence for final job success.

**A successful deployment satisfies its outgoing deployment dependencies.** BIG-IP Control makes the next step eligible as soon as its required deployments have succeeded and the values it consumes are available. The caller decides when to run that step. A controller such as Control Offsite can wait for live traffic tests or other release conditions. A direct caller can proceed immediately.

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
| Progress | Updated checkpoint, newly eligible step references and at most one exact next action for this decision | Execute under the current grant or retain the checkpoint while the host applies its own policy |
| Waiting | Work references, event predicates, deadlines or expiry warnings | Host arranges the next invocation |
| Settled | Deployment outcome, bindings, retention and dependency index changes | Persist the deployment result. The host tracks service rollout separately |

A read-only tool can collect all reachable requirements and show a partial preview without a worker, journal or provider write grant. Mark unresolved values and their downstream effects as conditional. Do not assign illustrative addresses to the executable plan.

Compile the [scoped input vector](admission.md#scoped-input-vector) from these separate inputs. Keep each selection rule and the relevant population boundary, prior binding generations, shared projection pins and complete authority membership. The authoring, preparation and exact approval views expose different permitted decisions. An externally supplied placement, manifest or decision must pass the same checks as a built-in one.

## Deployment success and handover

A step is one bounded deployment unit in the resolved graph. It can cover one independent target, a synchronised authority or a separately owned shared release. The selected engine and admitted scope define its completion conditions up front. The following are proposed language-neutral views over the existing execution outcomes.

```text
DeploymentReceipt = (planDigest, stepId, operationId, attemptId, authority,
                     targetGeneration, desiredRevision, outcome, outputRefs)
DeploymentOutcome = Succeeded(Changed | AlreadySatisfied)
                  | Pending | InDoubt | Failed
DeploymentProgress = (checkpoint, completed, eligible, waitingFor, outstanding)
JobSuccess = (runRef, desiredVersion, planDigest, acceptedBindingRefs,
              consistencyReportRef, confirmedAt)
```

| Result for a required producer | Effect on its consumer |
|---|---|
| Terminal success for the exact target and revision | Record the receipt, bind any required outputs and satisfy this edge once |
| Existing desired configuration accepted under the same ownership and revision rules | Record `AlreadySatisfied` and advance without another write |
| Accepted request, running task, partial completion or ambiguous timeout | Keep the edge unresolved. Inspect the same operation before retrying |
| Refusal, failed deployment or conflicting result | Withhold dependent work and report the failed step. Independent branches can continue |
| Successful deployment but a required address or reference is missing | Preserve success. Request the missing material input. Never deploy a consumer with an invented value |

**What counts as success.** Use the engine's terminal result for the whole declared unit. If a policy apply, save, ConfigSync or native readback is part of that unit, finish it. If it is a separate required step, keep its own dependency. An HTTP acknowledgement for a queued task is insufficient. A successful configuration deployment says nothing about the health of the resulting customer service. See the [adapter mapping](integration.md#deployment-outcomes).

**Job success.** A unit receipt has a narrower scope than a job result. After the final deployment, conditionally verify the [complete consistency report](cars.md#evidence-contract) and current desired head. Missing standby evidence, an unproved negative assertion or incorrect T1 membership prevents overall success even if every submitted command returned success. A reconciliation state of `Settled` can also describe cancellation or a verified recovery. Only `Succeeded` certifies the requested configuration.

**Eligibility.** For a consumer `C`, require a matching successful deployment for every required predecessor in the resolved set. Validate the output references needed to render `C`. An empty set is legitimate for a resolved root. An unresolved selector is never an empty set. Existing authorisation, ownership, generation and write-conflict checks apply when a step is submitted. The SDK requires no positive service-health token, external monitoring system or approval callback to mark a dependency satisfied.

**Two callers of the same graph.** A direct driver can immediately request the next eligible action. A managed driver calls `advance` one step at a time, durably records the returned checkpoint and eligible references, then decides whether to dispatch. It keeps any service hold in its own store. It must control every dispatch path, including retries, so a ready reference cannot bypass the hold. It should leave the next operation unsubmitted until it wants it to run. No host poller or live probe runs inside the SDK.

**Resume without redeployment.** On restart, recover the original receipt and outstanding attempts. Deduplicate by operation and generation. A fresh probe can clear a host hold without reapplying a successful deployment. A changed native target, material value or write footprint requires a successor decision. If the deployed configuration itself needs correction, plan that repair separately. A failed service test never rewrites an earlier deployment receipt.

### The same checkpoint in two drivers

Suppose `advance` receives the last T2 success for an already admitted candidate. It returns this logical result. Both T1 units are eligible. No T1 attempt has started.

```text
checkpoint     42
completed      [east-l7-1, east-l7-2, west-l7-1, west-l7-2]
eligible       [east-ingress, west-ingress]
waitingFor     public-dns → [east-ingress, west-ingress]
outstanding    []
```

- **Direct driver.** Request the next eligible action immediately. Record East's deployment result and advance again. With West still outstanding, DNS remains blocked. After both succeed the driver can publish DNS without a probe provider.
- **Managed driver.** Persist checkpoint 42 and the host's decision to wait. Do not enqueue an executable T1 action. When the host's policy permits, use the same checkpoint to request the next action under current authority. If another worker has advanced the run, reload the current checkpoint and reconsider the decision before submission.

An eligible reference identifies possible work. It carries no write authority. In a queue-based host, keep future references in the plan until the host releases them for delivery. If a single operation would combine two steps across a required dispatch boundary, split the operation or report that the requested boundary is unavailable. A callback after the combined write would be too late.

## Compilation passes

1. **Resolve roots.** Authenticate scope. Pin assignments, imports, versioned policy, provider descriptors, module packs, source records and the accepted desired revision. Normalise identities or return explicit intake work.
2. **Expand logical requirements.** Validate expressions, compose settings, expand bounded dimensions and build the service, dependency and publication graphs. Keep placements symbolic. Distinguish application behaviour, platform dependencies and device work. Reject cycles that have no qualified activation mechanism.
3. **Request evidence.** Fetch the needed inventory slice, source answers, previous assignments, allocation and name bindings, ownership and current device projections. Carry coverage and unavailable candidates. Only the host performs I/O.
4. **Consider placements.** Filter candidates by capabilities, observed readiness, paths in both directions, locality, visibility, constraints, permission, delivery, capacity and inverse requirements. Prefer valid prior placements. Apply the registered deterministic score and tie-break or validate a recorded external choice. Explain each rejection. [Seal selected slots](admission.md#pull-and-direct-placement) separately from the work delivery route.
5. **Expand the selected path.** A logical listener can need several linked concrete listeners. Turn inter-authority relationships into endpoints or other declared projections. An object link requiring locality cannot become a path string on another authority. Recursively add [shared installation work](shared-releases.md#on-demand-installation) for the authorities that actually consume it. Account for all generated resources and repeat bounded placement when expansion creates new demands.
6. **Select deployment stages.** Order the exact producer and consumer deployments. Resolve any group joins and material outputs. Keep shared owners and approvals separate. Report the affected services and exposure points so the host can plan [continuity](continuity.md), coexistence, drain and recovery.
7. **Resolve reservation decisions.** Reuse bindings, record proposals or return a preparation stage. Search never performs a speculative reservation. A returned value that changes feasibility starts a new validated pass. Preserve or dispose of earlier holds explicitly.
8. **Name and render.** Apply naming rules after selection. Derive canonical keys, claims, concrete links, pack projections, access profiles, native change units and expected values. Check collision domains, prior bindings, undeclared consumers, field ownership, engine footprints and output predicates again.
9. **Validate and explain.** Produce a per-authority plan and a per-device view. Compare desired state with scoped evidence. Separate already satisfied, create, update, dependency, unknown, adoption, retirement and blocked outcomes. Verify effect order, exposure gates and inverses. Record rules, alternatives, evidence and source paths.
10. **Admit, execute and observe.** Pin the exact candidate and scope. Check the [pack footprint](admission.md#exact-footprints-and-observable-results), native claims, grants, writer epoch and baselines before submission. Record the deployment outcome and return eligible successors. The host controls further dispatch.

Bound search by deterministic counts of assignments, expansions, graph edges, fan-out and input rounds. Keep a distinct wall-clock limit for the caller. Roll back tentative accounting when rejecting a branch. Return `incomplete` when a budget runs out and `infeasible` only when all candidates in adequate coverage were considered. Never replace a live binding merely because a different unit scores higher.

### One render, two views

```text
AuthorityPlan = (authority, members, writerRule, delivery, resources,
                 orderedUnits, claims, dependencies, gates, inverses, effects,
                 inputVectorRef, footprints, affectedServiceRefs)
DeviceView = (physicalId, incarnation, memberLocalPlan, commonProjections,
              intendedWriterOrReceiver, requiredObservations, deploymentResults)
ResourceView = (logicalOrigins, nativeKey, management, effectiveFields,
                references, priorProjection, change, reasons, sourceMap,
                credentialHandles, unresolvedInputs, verification)
```

A full render includes effective managed fields and references for every generated object, the coverage of untouched fields, and scope boundaries. Show external actions, shared dependencies and prerequisites separately. A pasteable native representation is optional and must match a qualified pack. Redact handles where access requires it. Do not claim to reconstruct an entire appliance from a workload.

For a synchronised HA group, show one writer, the common desired projection on both members, any local baseline changes, explicit sync if required, and separate peer and persistence results. A controller can add serving evidence. For independent peers show separate before-images, changes and recovery. Confirm actual delivery per scope. GTM configuration sharing is its own authority decision. Failover state does not establish configuration convergence.

## Resolve dependencies from the estate

**The invariant is that a consumer must wait for its producers. The estate and the resolved facts tell us which producers those are.** The planner has no built-in sequence for web, T2, T1 or DNS. It can explain every wait by following the consumer back to an application requirement, estate rule, observed relationship or device constraint.

### From a request to an executable graph

1. **Find the permitted paths.** Resolve the root, active services, imported exports and [estate dependency rules](definitions.md#estate-dependency-rules). Map each listener to its exposure and the selected publication view. Expand actual caller relationships, redirect targets and generated requirements. A path lists traffic direction. A consumer depends on the next service it uses. DNS answers, address advertisements, policy attachments and reverse traffic require their own semantics. Reversing an array of devices would miss these edges.
2. **Ask for the facts.** Request typed reads by purpose. Examples include the site of a device, selected HA members, the source of a handoff, the owner of the DNS view, the route to an origin and the exact installed WAF projection. Use the same interfaces for literals, a pinned snapshot and a live response supplied by the host. Distinguish relationship evidence from evidence that the related service is working.
3. **Resolve and place together.** Start with symbolic role requirements. Evaluate the rule over eligible candidates. A proposed placement supplies the keys for more specific reads. Expand newly discovered prerequisites, charge their capacity and validate the resulting paths before sealing. Bound questions, expansions and attempts. Return a continuation for missing facts. If no eligible route can meet the requirements, explain the failed edge.
4. **Build concrete edges.** Identify a producer by assignment, component, service, authority, incarnation and relevant dimensions. One member can implement several separate services. A sync pair shares a write while retaining two member checks. An external hop can contribute a required observation with no writer at all. Coalesce only identical operations. Preserve every consumer and its proof conditions.
5. **Resolve the deployment joins.** Derive expected producers from the authorised selection. A lookup can define an additional deployment group. Each required deployment must succeed. Keep the same-site pool join separate. A host may use this membership for its own rollout checks.
6. **Validate and order.** Independently account for every reference, exposure, route, shared object and effect, including hidden effects such as sync. Reject a missing edge or an unresolvable cycle. Return a cycle trace with the input paths. Split installation and attachment into separate operations where the delivery engine can enforce that boundary. A controller can check the restricted service between them. Run independent ready branches concurrently within the claims and execution limits.
7. **Pin and explain.** Persist selection, rule and input pins, lookup coverage, graph digest, successful receipts, material outputs and reasons for any wait. The host records its separate rollout decision against that graph. A new service probe alone does not change the deployment digest.

The [site-directory example](library.md#selecting-the-path-and-its-checks-by-lookup) shows how the SDK resolves a path and the host independently looks up a test profile. The [group comparison](examples/README.md#same-estate-different-lookup) keeps the paths unchanged and varies only which authorities must wait for one another.

### How the planner learns more

The graph may contain a declared but unresolved set of producers. Keep that branch closed until its lookup is complete. A pure rule returns typed questions to the host and resumes with the recorded answers. When a producer supplies a late address or identifier, a later lookup may use that typed output as its key. An already known consumer can be displayed conditionally during discovery.

For example, the selected web units disclose their front-end attachment IDs. Resolve those attachments against the inventory and the site's permitted ingress relationship. If they confirm the approved addresses and attachment generations, use the matching deployment receipts and output bindings. If they reveal a different authority, extra hop, group, attachment or member, stop affected work. Retain the completed stages, recompute the affected dependency closure and require an exact successor decision. A new graph cannot be patched into an approved run.

Detect changes to the selector's population as well as changes to returned rows. A new relationship can invalidate an earlier claim of uniqueness. Incomplete pages, stale facts, ambiguous owners and conflicting sources leave the affected edge unresolved. A verified empty result may omit a branch only when an explicit rule permits it and no mandatory obligation remains. Never fall back to direct service after a gateway lookup fails.

Derive withdrawal from the accepted bindings, actual reverse consumers and current evidence. A route or member that vanished from today's lookup may still be carrying traffic from yesterday's deployment. Protect it until the responsible owner proves withdrawal and drain.

### Explain a held write

For the [routed example](examples/README.md#same-estate-different-lookup), the following two records explain why T1 can be eligible in the SDK while Control Offsite has not submitted it.

```text
BIG-IP Control
  consumer      east-edge / HTTPS pool / first write
  selection     routed-shop-claims@8 / east → east-l7-1, east-l7-2
  pool join     east, HTTPS, 443 → 10.42.8.21, 10.42.8.22
  group         public-ring, from routed-inventory@24
  deployment    4 of 4 selected web authorities succeeded
  result        T1 eligible, required endpoint values bound

Control Offsite example
  service tests 2 sites × 2 web units × 2 ports = 8
  observation   west-l7-2 / 443 / wrong served certificate
  decision      hold dispatch of T1, 7 of 8 checks passed
```

The fixture groups both public ports into one T2 deployment per selected authority. A different pack can emit several units. Count the actual deployment units in the SDK and the actual service checks in the controller.

## Inside-out deployment

### Derive the order from use

Deploy a producer before writing its consumer. The estate resolves that order through paths, assignment and shared-resource lookups, placement and actual device dependencies. Tier labels carry no scheduling meaning. An externally owned T3 contributes topology, gateway and addressing inputs. It has no Shop deployment step. A missing required gateway identity blocks rendering. A through-path test is a separate host concern.

| Scope | BIG-IP Control can return the next step when | Example additional host decision |
|---|---|---|
| Shared WAF → listener | The required policy deployment or exact reuse succeeds and its reference is bound | Wait for security sign-off or a test of effective enforcement |
| Private virtual → private DNS | The corresponding virtual has deployed and its address and view are known | Test permitted and denied clients through that VIP |
| T2 → T1 | All required T2 deployments in the resolved join have succeeded and the pool members are known | Probe the handoffs, TLS, WAF, routes, redirects and return paths |
| Public virtual → GTM or external DNS | The required virtual deployments succeeded and the answer set is bound | Probe the VIP through the application with correct SNI and Host before publication |
| DNS → completion | The DNS change succeeded under its provider contract | Verify propagation, resolver views and the customer journey |

Where a pair hosts both internal and public services, preserve their dependency order even with one writer. A caller can preview later layers early. No first write to a dependent layer, even to create a disabled object, precedes the required deployment successes. An ACME validation TXT operation is an issuance prerequisite with its own authority. It does not publish a service address.

### Enforce order at the first write

[Build the shared prerequisite](implementation/compiler.md#construct-the-graph) over every required installed export of the selected workload. Until that join succeeds, allow no workload configuration, including private listeners. Owner preparation remains separately authorised. Apply the deployment dependency to generated children, sync deltas and tenant replacement as well as direct writes. Split a batch that would install both sides of an unsatisfied deployment edge. Recheck the approved input versions and attempt authority at execution. If all deployment dependencies have succeeded the SDK exposes the step to its caller. The application cannot widen its grants by supplying a success string.

Control Offsite may impose a stricter release policy at this boundary. In that case the host rechecks its evidence and continuity claims before dispatch. If a host needs to control a traffic switch separately it requests a staged configuration and a distinct activation operation where the engine supports that split. If the configuration write itself exposes traffic, place the host hold **before that write**. Withholding DNS cannot protect a directly reachable or cached VIP.

### Prove a path before its consumer exists

This is an optional **host rehearsal**. Control Offsite can test T2 from an authorised ingress attachment with equivalent filtering, source translation or adjacency. It can address the handoff directly, preserve the intended SNI and Host, exercise the routes, validate TLS and WAF behaviour and observe return traffic. The redirect has its own check. If an equivalent test is unavailable, the controller can withhold T1 despite successful T2 deployment.

After T1 deployment the host can pin the hostname to the VIP for an outside probe before changing DNS. If the probe fails, leave DNS unsubmitted. Report the successful deployment and the failed service test separately. The [worked example](shop.md#one-missing-proof) follows this policy.

### Change and withdrawal

Build the reverse dependency order from the last accepted bindings and current references. Withdraw publication before detaching its destinations, then work from the outer listener towards its providers. A shared installation remains protected while any consumer still requires it. Each successful withdrawal satisfies its deployment edge. A managed host can additionally wait for caches, drain, persistence, rollback windows and live capacity. Retain the old paths while those holds apply. Never infer absence from an incomplete current lookup.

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
- Recheck any material input used for the next operation. A changed address or target can invalidate a candidate. The expiry of a controller probe affects only that controller’s decision.

### Two ways to consume an output

**Completion.** A successful producer deploys exactly the desired revision and the consumer already knows its inputs. Record the operation receipt against the approved dependency. The next step is eligible as soon as its other deployment dependencies are satisfied. No active service test is implied.

**Material input.** An address, selected member, certificate version, generated name or native reference is still unknown. Store the accepted result at a checkpoint. Derive and review an exact child candidate from the pinned parent and the new values. The producer's success remains recorded. Never modify the original approved plan or guess a downstream field.

## T2 selection and T1 pool construction

1. Resolve the estate path, select the required L7 authorities and seal the placement epoch. Distinguish the claim on a target from the job delivery route. Pin site, attachment, address space, family, transport, port and selected service.
2. Render old and new layers together when all values are known. Deploy each selected T2. Return an exact deployment result plus front-end values for the listeners it installed. An accepted task still in progress supplies no successful completion.
3. Join the deployed outputs on site, service, selection, placement epoch, handoff space, address family, transport and port. Check distinct identities and scope. A self address alone cannot identify the correct deployed virtual. Keep West out of East's pool even if both share a deployment barrier.
4. Once every required unit succeeds and the fields are bound, offer T1. A direct caller may dispatch. A controller may hold. A successful T1 similarly makes the corresponding DNS change eligible.

### A fixed-address evidence gate

Here the evidence is the **deployment receipt**. The East HTTPS projection below uses two of the four T2 deployments in the selected global group. The same two East receipts can also provide port 80 for a workload that declares the redirect. These are illustrative receipt references.

```yaml
group: {id: public-ring, selection: routed-shop-claims@8, epoch: 8}
after: [deploy-east-1, deploy-east-2, deploy-west-1, deploy-west-2]
require: deployment-success
outputs:
  - {step: deploy-east-1, target: east-l7-1, site: east, address: 10.42.8.21, port: 443, receipt: d1}
  - {step: deploy-east-2, target: east-l7-2, site: east, address: 10.42.8.22, port: 443, receipt: d2}
consume:
  target: east-edge
  field: pools.to-web-443.members
  from: deployedFrontend
  where: {site: east, space: east-default, family: ipv4, port: 443, transport: tcp}
  approved: ["10.42.8.21:443", "10.42.8.22:443"]
```

With three successes and a pending West deployment the join waits. A duplicate East receipt counts once. With four successes, both T1 steps are eligible. A wrong certificate seen by a subsequent client probe is a host hold. A device reporting that it failed to install the configured certificate is a failed deployment. This distinction also applies after a restart.

### A material feedback example

If a placement supplies only the site and physical identity, let an authorised address operation return the actual handoff records, for example `10.42.8.71:443` and `10.42.8.72:443`. Verify the allocation rights, attachment and target scope. Preview a child plan for those sockets. If the deployment itself supplies the final address, keep its success and use the exact returned value in the T1 child. A different endpoint than an already approved one requires a new candidate. The host can independently decide when it wants to exercise the newly deployed service.

## Failure and supersession

After a lost acknowledgement inspect the same attempt. After writer failover settle outstanding attempts and qualify the new writer. After a delayed result record the historical outcome even if it is ineligible for a current gate. A newly desired revision cannot erase an outstanding effect.

Preserve the accepted dependencies and inspect uncertain effects first. Recover successful configuration changes in reverse dependency order under current authority and exact inputs. The host coordinates [traffic recovery and continuity](continuity.md#drain-withdrawal-and-recovery), including drains and independent site decisions. A lost address, revoked identity or unsafe inverse can require a replacement plan.

The host receives outstanding operations, affected deployments, suggested observation deadlines and protected resources. Once the call returns, further work requires another explicit invocation.
