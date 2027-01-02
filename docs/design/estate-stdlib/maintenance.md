# Handover to customer agents

[Design index](README.md) · [Bounded planner](planning.md) · [Service continuity](continuity.md) · [Host tests](review.md)

Use the [driver return contract](implementation/driver.md#return-contract) for the public job outcome. The reducer's `Settled` means the run ended. Recovering a previous revision is different from [satisfying the current desired configuration](cars.md#what-success-certifies).

**A host can pause between successful deployments.** Persist the [SDK checkpoint and eligible work](planning.md#deployment-success-and-handover) before making a separate service decision. If the controller holds T1, the SDK still reports the completed T2 deployments. When the hold clears, the controller requests T1 against the saved checkpoint. A host restart must recover its holds before dispatching eligible work.

An agent needs to know what must stay true after settlement, how to observe it, and which change it may request when a condition fails. A device can react between host invocations only through behaviours already configured and qualified. The SDK runs no monitoring, scheduling or repair loop.

## One decision per call

```text
advance(run, expectedVersion, suppliedEvents, time, budget)
  → Progress(checkpoint, nextAction?, wake)
  | Waiting(checkpoint, wake, outstanding)
  | Blocked(checkpoint, reason, clearsWhen, protected, wake)
  | Settled(checkpoint, outcome, conditions, protected, wake=Settled)

Wake = Ready | At(time) | OnEvent(keys, rescan_at) | Settled
NextAction = (workRef, operation, subject, expectedEpoch, preconditions,
              permitRequired, deadline, inspectionRef?)
```

Use the [existing reconciliation states](../reconciliation.md#step-and-rollout-semantics). Read the current fenced checkpoint. Accept only scoped, correlated events. Record identical duplicates once. Retain the original trouble and quarantine a divergent receipt. Apply the bounded reducer. Commit the new checkpoint, consumed events, outstanding claims and at most one next action for this decision using the expected version and transition ID. A version conflict returns the winning checkpoint for reread. Independent work can advance in separate conditional decisions within the declared concurrency limits.

| Decision | Required behaviour |
|---|---|
| Progress | Supply an exact read, inspection, admitted effect or verification reference, or just a local state transition. A proposed action confers no permit. Use `Ready` only for immediately runnable work |
| Waiting | Name event keys and a bounded rescan time or an explicit timer. Use the earliest relevant retry, renewal, expiry, time limit or drain check. The host can wake sooner for a relevant event |
| Blocked | Name the typed reason, proof or operator decision needed, retained scopes and safe wake condition. No busy retry with the same evidence |
| Settled | Return the accepted state and continuing conditions. The run has no further work. A future host event can create a separate maintenance request |

An exhausted call budget returns a durable continuation, never an implicit empty result. A repeated request reads the same outstanding action. A crash after permit consumption calls for inspection. See [the crash matrix](admission.md#admission-and-crash-boundaries).

## What a settled plan returns

The host combines deployment results with its own monitoring conditions. These continuing service conditions never delay SDK settlement.

```text
Condition = (id, acceptedBinding, generation, subject, scope, protects,
             predicate, observationVantage, requiredCoverage, proofRefs,
             validUntil, evaluateBy, localProtection?, onFailure, onUnknown,
             permittedRequestTypes, limitsPin)
MaintenanceRequest = (id, principal, goal, acceptedBinding, expectedGeneration,
                      conditions, freshEvidenceRefs, permittedScope,
                      policyPin, bounds, deadline, approvalRef?)
```

The host derives the conditions from accepted paths, expiries, retained objects and rollout policy. Each has a durable link to the current accepted state. The host can persist this paged result and replace it conditionally on a successor. An expired observation is unknown, with an explicit recheck action. A definite failure needs separate positive proof. A newer binding generation makes an old request stale.

| Condition | Vantage and local reaction | Agent handover |
|---|---|---|
| `east-l7-1` serves Shop 443 with the expected identity, host, enforcement and healthy origin path | T1 ingress. Require a qualified service-aware check with SNI, Host, path and expected application response. Verify which local monitor disables new selection | On definite failure request exclusion or replacement. On stale proof refresh the exact path. Protect East public ingress |
| Redirect on 80 returns the fixed 308 and expected location | Separate HTTP probe from T1. Keep eligibility independent of 443 | Reassess the redirect path. Never infer HTTPS failure or health from it |
| T3 preferred and alternate paths work with the declared source | T2 and origin observers. Qualified gateway health and priority behaviour can change new-flow selection | On gateway loss recheck actual flow, surviving capacity, return translation and old sessions before new exposure |
| Shared identity remains usable | Check each client class and actual serving path. Local TLS behaviour cannot obtain a new certificate | Return issuer guidance, latest safe start, remaining validity, rollout budget and a renewal request reference |
| Membership remains authoritative | Named discovery source plus application-path health | Return source generation, selector, last useful revision, freshness and maximum removal bound. An empty partial page cannot remove members |

A TCP connection to the proxy alone cannot prove the origin path. A check must distinguish the intended application from the device's management service. Verify self-IP port lockdown, virtual selection and monitor behaviour with all origins unavailable. When the automatic protection required by the estate cannot be represented, report the gap. A periodic external check cannot substitute for a mandatory local reaction.

## Requests from accepted state

`maintenance.plan(request, currentVector)` uses the same planning outcomes as `plan`. Resolve the accepted binding and ownership first. Recompute the footprint, affected services, viable recovery, continuity claims and exact differences. A request can originate from a proved operational binding or a narrowly delegated field set, even when the original authoring document is unavailable. An association alone supplies no control rights.

| Goal | Minimum scope and result |
|---|---|
| `excludeFailed` | Identified failed endpoint and generation, positive failure proof and residual capacity. Propose stopping new use, persistence handling, drain and monitoring of survivors |
| `restoreCapacity` | Desired count and spread, failed slot, replacement candidates and headroom. Prepare a successor, prove it, then expose it under the normal gates |
| `evacuate` | Physical device and all current service and traffic-group dependencies. Cover capacity, withdraw new work, transfer groups and verify drain before isolation |
| `renewIdentity` | Current identity binding, approved names, custody and exact delegated fields. Renew and verify selection and service without claiming the rest of the virtual |
| `reconcileMembers` | Accepted selector and coverage, stabilisation policy, additions, removals and bounds. Produce only the owned member delta |
| `withdrawExposure` | Named publication and actual ingress paths, cached traffic, alternate capacity and emergency policy. A DNS change alone cannot isolate a routed VIP |

**Worked degraded repair.** In the global example require two T2s for initial publication and restoration. An explicitly delegated incident policy can allow a floor of one during proved failure. The agent observes that `.21:443` has failed and `.22:443` is independently healthy, has enough capacity and meets the degraded path policy. It requests `excludeFailed` for only the failed member and the current binding generation. The exact candidate stops new use of `.21` and retains its drain and evidence obligations. It adds no target, grants no new exposure and cannot promote a one-member site as a healthy two-member deployment. Report the missing replica and request restoration when capacity appears. A timeout without failure proof calls for a fresh observation.

In the routed example the mandatory floor remains two. Use the spare first for planned work. In a real incident with one surviving path, a no-further-loss isolation of a proven dead member may proceed only under the explicit deficit-recovery rule. Protect the survivor and keep the deficit visible. If there is no authorised safe action, hold or request a controlled withdrawal. An incident rule cannot silently reduce a non-waivable floor.

## A reusable policy for bounded automation

Offer `Rule<ApprovalInput, Decision>` over an exact delta, its bound limits and a continuity proof. The complete signature is `evaluate(ExactDelta, ApprovalBounds, ContinuityProof) → Allow(digest, reasons) | Deny(reasons) | NeedsReview(gaps)`. The host records its own approval against the returned digest and grant. The helper has no submit access.

```yaml
policy: east-shop-members@2
subject: svc-901
scope: {authority: east-l7-1, pool: website, generation: 18}
source: {binding: ec2, selectorRevision: "4", requireComplete: true}
allowed: {operations: [add, drain, remove], prefixes: [10.42.1.0/24], ports: [8443]}
limits: {maxAdds: 1, maxRemoves: 1, maxRemovalsPerHour: 1, minReady: 2}
forbid: [owner-change, public-change, new-attachment, new-credential, unproved-drain]
```

Apply the limit to cumulative intent and the committed history window. Count retries once and prevent an agent from splitting one large change into small approvals. A member at `10.42.1.23:8443` can be prepared, checked, then substituted for `.22` if all stages meet the floor. A second removal within the hour, a new prefix, an incomplete result or a shared capacity conflict prevents automatic approval. A privileged approval policy cannot weaken the SDK's invariant checks.
