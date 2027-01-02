# Service continuity across concurrent changes

[Design index](README.md) · [Admission](admission.md) · [Shared projections](shared-releases.md) · [Four-tier rehearsal](examples/four-tier.md)

[CARS](cars.md) also governs the controller. An SDK consistency report is one input to rollout. When a host requires a service floor it must preserve that floor across concurrent operations. A fast partial rollout cannot count as success. Record actual served revisions and the outstanding differences during a transition.

**This chapter describes a controller such as Control Offsite.** Its service graph, health checks, shared capacity ledger, approval workflow and claim protocol are host responsibilities. BIG-IP Control supplies the deployment graph, configuration footprint, operation results and next eligible steps. A direct SDK caller needs no continuity service. A controller enforcing a continuity policy must control dispatch, including retries, at every affected boundary.

A maintenance drain, deployment, pool reconciliation and certificate rotation can all reduce the same service's capacity. They may use different controllers, plans, device credentials and native object keys. Every controller must account for its possible impact against the **same current serving commitments** before the first step that could remove capacity.

## Contract

```text
ServiceKey = (tenant, deploymentIncarnation, serviceId, site, audience, pathClass)
ContinuityPolicy = (key, revision, desiredReplicas, minimumServing,
                    minimumDistinctDomains, minimumThroughput, unit,
                    requiredPaths, failureScenarios, allowedDegradation,
                    overlapLimits, drainPolicy, rollbackPolicy)
ServingGraph = (revision, subjects, verifiedPaths, capacities, sharedDomains,
                trafficOwners, dependencies, healthProofs, expiries, coverage)
Transition = (candidate, stage, affectedKeys, dependencyClosure,
              predecessor, allowedIntermediateStates, proposedEnd,
              possibleLosses, extraDemand, retainedCapacity, recoveryOptions)
ContinuityClaim = (transitionId, keys, expectedVersions, fence, chargedEffects,
                   startBy, state, evidenceRefs, settlementConditions)
Decision = Admissible(proof, expectedVersions, claims)
         | Hold(reasons, impactedScopes, missingProofs, earliestRecheck?)
         | Infeasible(counterexample)
```

The workload can demand an application floor. The estate adds site obligations, eligible failure domains, transport limits, acceptable disruptions and recovery policy. Use the stricter compatible requirements. A local override cannot weaken the mandatory floor. Reject contradictory policy with both origins. Scope capacity in meaningful units, such as new connections per second, concurrent TLS sessions, throughput, SNAT port use or verified serving instances. Do not mix units in an aggregate.

| Operation | Inputs → result | Owner |
|---|---|---|
| `continuity.affected` | Footprint, reverse relationships and evidence → affected services, shared constraints and gaps | Host derives service impact from SDK dependencies and its own index |
| `continuity.evaluate` | Policies, graph, existing charges and proposed transitions → decision with limiting path and margin | Controller policy over current serving facts |
| `continuity.claim` | Expected versions, decision and transition ID → conditional reservation or conflict | Durable host authority, usually joined to admission |
| `continuity.recheck` | Claim, current graph, current grants and proposed action → permit prerequisite or hold | Controller and shared ledger before dispatch |
| `continuity.settle` | Claim, proven resulting state, outstanding effects and expected versions → revised graph and remaining protections | Controller ledger using deployment outcomes and service evidence |

These are reference host interfaces. A workload can declare policy. It cannot grant itself continuity exceptions or send a claim.

## What counts as serving

1. Resolve service roots, sites, ports, routing classes, controllers and owners. Follow shared dependencies both ways. A certificate might protect 30 listeners. A single physical egress can support applications that have separate VIPs and effect owners. If coverage is incomplete, protect the wider known interference domain or block.
2. Count a replica only when every required dependency is proven for that replica and path. Check real ingress, TLS identity, policy enforcement, correct origin, return path and available capacity as applicable. A prepared listener, standby peer, healthy monitor or acknowledged configuration alone supplies no independent serving replica.
3. For each stage and every permitted intermediate state, include the worst still-possible losses from all admitted transitions. Deduplicate by actual resource and path identity. Remove ineligible, draining-for-new-work, unproved, failed and possibly impaired routes from the new-connection set. Retain the cost of existing flows and rollback assets.
4. Evaluate each configured failure scenario on this residual graph. Check replica count, distinct required domains and deliverable capacity. A shared origin, egress, licence or NIC is charged once against its physical budget across all consumers. Two paths sharing a bottleneck cannot each consume the whole bottleneck. A shared host failure can remove several logical replicas.
5. Check ceilings and overlap for the old, new, draining and retained states. Check every allowed activation order, including lost-response branches. A safe end state does not excuse a transient loss during replace, save, failover or restart.
6. Prove a viable forward completion or permitted recovery path for each irreversible boundary. If the bound cannot be established within the planning budget, return a hold with the missing check. A host may supply a more detailed proof for the same validator.

For simple equal-sized replicas the decisive comparison is the size of the **remaining verified set** after the union of possible losses. In a routed estate require a feasible flow assignment for all dependent services, subject to residual capacity on each shared edge, admissible direction, failure domains and route selection. Use the traffic split actually enforceable by the selected mechanism. Insufficient knowledge of distribution requires a conservative bound. A solver witness is a proposed allocation whose identities, conservation and capacities must be checked.

### Bootstrap and degradation

A new site may prepare below its floor while wholly isolated. It must meet the exposure requirements before any route, VIP, DNS answer or existing cached destination can accept traffic. For an existing service already below its target, preserve the measured deficit. Permit bounded recovery that cannot further reduce the required surviving service and improves the deficit under the recovery policy. Do not silently lower the configured floor. Escalate an unavoidable outage to an explicit maintenance decision with a separate risk policy, scope and expiry. A non-waivable constraint always blocks.

A policy must say which extra failures a planned wave tolerates. In the [four-tier example](examples/four-tier.md) two independent T2 paths are required during a planned operation, with capacity through either one of two T3 pairs. This does not promise survival of another T2 failure at that same floor. Requiring that additional failure would need another verified T2 or a different approved policy.

## Closing the concurrency race

Use conflict keys for both native write scopes and the service invariant. Derive shared capacity keys from actual dependencies, including cross-site and cross-tenant constraints under the governing authority. Maintain a version on each key covering reservations as well as observed changes. Read and compare all affected versions in one serialisable transition, or use an equivalent conditional authority over the full set. Separate per-run stores without a common coordinator cannot provide this guarantee.

1. Produce the decision against a pinned graph and admitted charges. Retain the proposed witness, proofs and exact path losses. Acquire the required domains in stable order. No worker may dispatch until every reservation is established.
2. Conditionally compare the aggregate versions, selector closure and authority fences. Re-evaluate or fail on a conflict. Atomically put the pending impact, native claims and work under the admitted ID. Increment every touched version. A separate service must enforce the same exclusion and provide an inspectable receipt. Read-only preflight never consumes the margin.
3. A provisional reservation has a bounded start window. Expiry can reclaim it only when the authority has fenced stale workers, excluded any outstanding submit rights and proved no possible effect. Once a submission could occur the charge persists through timeout, cancellation, process death and grant replacement.
4. Check again at the actual loss point. A spontaneous failure, changed traffic ownership or expired proof can invalidate a previously feasible transition. Stop further losses. Preserve existing traffic and reconcile uncertain work. No distributed planner can prevent an independent physical failure.
5. On verified completion atomically move the charge into the new observed state and remove only the settled part. Increment the versions. Never release a charge before recording the new loss in the graph. Keep the outstanding cost of drain and rollback. Recompute queued proposals from the new versions.

Short-lived exclusion serialises the decision over the affected domains. Independent transitions can proceed concurrently when their combined impact passes. Unrelated services or sites need no common lock unless a dependency connects them. Every controller with the ability to alter the protected service must use the authority. Direct unmanaged changes require invalidation and re-observation. A host cannot claim this guarantee for writers it cannot bring under the contract.

### Worked race across controllers

East has three verified paths A, B and C on separate hypervisors during a replacement. Two serving paths are mandatory. Maintenance intends to stop A. The membership controller intends to replace B's only usable origin. A certificate controller may remove C's current usable leaf. Each operation has a different native footprint.

| Event | Charged or observed loss | Safely available | Decision |
|---|---|---|---|
| All three read graph 40 | None | A, B, C | Three previews each appear feasible alone |
| Maintenance wins compare on 40 | A pending | B, C | Admit A and advance to 41 |
| Membership tries version 40 | A plus proposed B | C | Stale. Re-evaluate at 41 and hold |
| Certificate controller prepares a parallel identity | No serving change while detached | B, C | Allow preparation within overlap limits. Hold disruptive attachment |
| A's worker loses the reply | A possibly stopped | B, C | Retain A's charge and inspect, even after its lease expires |
| A is proved offline | A now in graph 42 | B, C | No remaining pending loss for A. There is still no spare |
| D joins with all proofs | A absent, D serving | B, C, D | Recompute. One disruptive operation can now win |

If C shares B's only origin, changing it removes **both** B and C. Even the initial membership proposal fails. If a distinct West operation shares no dependency, it can proceed throughout. If both sites rely on one shared origin or global capacity floor, include that key and evaluate the combined effect.

## Drain, withdrawal and recovery

Separate stopping new connections, handling persistent or cached traffic, draining established flows, transferring traffic ownership and decommissioning an object. Bind observations to both sides of any translation, traffic group, observation window and protocol. A drain policy names the permitted remaining count, quiet period, persistence behaviour, deadline and allowed outcome at timeout. Missing counters or a truncated query cannot prove zero. Refuse an unapproved forced reset. An authorised forced action has its own effect, impact and proof.

For an active/active member enumerate *all* traffic groups it currently serves, including groups belonging to other assignments. Verify allowed recipients, their cumulative capacity after each move, saved and replicated state, and observed owner epochs. Exclude the node from reacquiring a group during maintenance. Verify zero remaining served groups and required connection drain before powering down. An incomplete ownership view blocks maintenance even when the visible application moved successfully.

An inverse is a recovery proposal. Re-observe current ownership, authority, locks, installed versions, certificate validity and revocation, address rights, release eligibility, current paths and residual capacity. Recompute the footprint, charges and proofs. If the original approval covers the exact feasible recovery, record that decision. Otherwise ask for an approved successor. An expired certificate, reassigned VIP or withdrawn policy forbids blind restoration. Preserve evidence and choose forward repair, isolation, partial withdrawal or an explicit hold. Recovery must not race a later owner's valid change.
