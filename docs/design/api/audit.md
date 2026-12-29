# Independent configuration audit and repair

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[API conventions](README.md) · [Observations](adaptor.md) · [Intent and planning](intent.md) · [Recovery](../reconciliation.md#step-and-rollout-semantics)

An agent can audit a device for months without a deployment. The proposed audit package depends only on `bigip-object`. See the [package boundary](../workspace.md#directories-and-dependency-direction). A read-only process can compare supplied projections with supplied observations. It does not use a broker, a controller, device credentials, a store of desired state or an execution journal.

Collection can run near the appliance. Comparison can run there too, or on a separate group of workers. An installation that only reports does not contain components that write.

```mermaid
flowchart LR
    S["Host or external source"] --> E["Expected projection"]
    E --> D["Detector"]
    A["Appliance adaptor or imported observations"] --> D
    D --> F["Findings and coverage"]
    F --> C["Compliance history"]
    F --> P["Drift policy"]
    P --> H["Host decision or notification"]
    P --> R["Repair request"]
    R --> V["Refresh intent, inventory and observations"]
    V --> B["Checked estate plan"]
```

Each arrow can be a function call, the transfer of an immutable record or a lookup by reference. The audit cycle stops at a report. A separate consumer decides what to do next. It can send a notification, request a repair, evaluate the serving eligibility again or do nothing.

## Compare supplied expectations with observations

A read-only collector loads observations. The audit comparator checks those [observations](../../glossary.rst#term-Observation) against expectations. A repair proposal goes back to the host for review and checked admission.

<a id="audit-flow-diagram"></a>

<!-- diagram: linked observation-flow -->

![A read supplies a view for comparison. Checked execution starts only if the host submits a repair.](../../guides/observation-flow.svg)

[Read a saved configuration](../../../bindings/python/docs/reference/adaptor/archive.md) · [Admit a repair safely](../reconciliation.md#public-operations) · [Diagram source](../../guides/observation-flow.dot)

## The states that an agent compares

| State | Meaning and producer |
|---|---|
| Desired | The intent of the customer that is accepted at this time. It can describe a release that is not approved or not complete. |
| Last applied | An attempt, and its receipt or its uncertainty. This cannot prove the value that resulted. |
| Last verified | A checkpoint of the actual configuration and routing, verified for each placement. |
| Running | The device configuration that is loaded. If storage and activation differ, collect the active policy revisions independently. |
| Persisted | The state that independent evidence shows as saved for a restart. If the evidence is not available, the state is unknown. A successful read of the running configuration cannot prove persistence. |

For an audit, derive an **expected projection** from the approved ownership, the placements, the verified checkpoints and any admitted transition. This projection is a materialised input for the comparison. It can also come directly from an external owner that supplies equivalent evidence.

Never compare a live canary only with the final desired release. Record a pending desired change as pending. For example, a release has a verified split of 5% and waits for approval. Do not repair that split to 100%.

```text
ExpectedProjection = id, revision, digest, scope, authority, required member identities,
    intent ref, placement revision, checkpoint refs, policy revision, semantics digest,
    generated time, valid until, transition epoch, entries[], coverage
Entry = native key, owner and claim revision, facet, managed paths, expected presence,
    canonical values or protected ref, allowed intermediate values with step and expiry,
    operational exclusions, dependency refs, required evidence
AuditRequest = audit ID, shard ID, scope, trigger, mode, expectation ref, baseline cursor?,
    requested facets, deadline, budget, freshness requirement
AuditReport = audit ID, shard ID, sequence, expectation ref, target incarnation, interval,
    observation refs, coverage, per-class counts, finding refs, next cursor?, completion
Finding = ID, expected revision, key, member, facet, field path, classification,
    expected and observed fingerprints, evidence refs, first seen, last seen, severity
```

A target is a member in an authority. Keep the evidence of each member, even for synchronised pairs.

The scope is explicit. If a partial projection has no entry for an object, that never gives permission to delete the object. To report an unexpected resource, you must have a complete inventory and the ownership context.

Protect expected lists, hashes and references in the same way as configuration. Do not put plaintext secrets in reports.

These rules apply to a transition:

- While a step is in flight, classify only the paths that it covers as in transition. Keep the independent findings.
- If a transition expired or a write is uncertain, send the case to execution inspection. Never create a competing repair.
- Compare the transition epoch again when a repair is admitted.
- If the proposals and the serving state disagree, and there is no verified checkpoint, a review or an adoption must come before automatic repair.

## Ports

Each port can have a separate implementation. Pure operations use supplied values, and time is one of them. The scheduler has no mandatory thread, queue or service.

| Operation | Input → output | Contract |
|---|---|---|
| `ExpectedStateProvider.resolve` | Scope, checkpoint selector and known revision → projection ref, unchanged, revoked or unknown | Optional when the projection is supplied inline. Validate the target, the authority, the ownership and the effective interval. |
| `AuditScheduler.due` | Policy, previous schedule state, supplied events, time and budget → requests, next state and wake | Pure. The jitter for each target is stable. Merge redundant triggers and keep the strongest coverage that was requested. |
| `AuditPlanner.partition` | Request, target snapshot and budgets → bounded shard manifest | Partition by authority, member, facet and key range. Record the required coverage and the assignment epoch. |
| `AuditProvider.collect` | Shard, expected entry projection and `ObservationSource` → observation pages and final coverage | I/O that only reads. Imported evidence is permitted if its identity, revision and freshness match. |
| `DriftDetector.compare` | Expected slice, immutable observations, coverage, semantics and time → finding page and counts | Pure. Use the comparison of the pack. Return gaps and incompatible versions explicitly. |
| `AuditReducer.merge` | Manifest, earlier summary and shard report → new summary, missing ranges and conflicts | Pure. Accept a shard one time for each assignment and sequence. A partial result cannot change a previous failure into compliance. |
| `ComplianceStore.record` | Report identity, expected history revision and report → stored, duplicate, stale or conflict | Save the findings, the coverage, the cursor and the pending notifications. If reliable delivery is required, save them together. |
| `ComplianceStore.query / changes_since` | Scope, classes, interval and cursor → paged findings or gap | Support independent reports, replay and alerts. Keep the last complete audit and the latest attempted audit separately. |
| `DriftPolicy.evaluate` | Findings, ownership, active attempts, maintenance rules and time → decisions | Pure. Return the reasons, the affected scopes, the necessary approvals and the expiry. |
| `ServingEligibilityPolicy.evaluate` | Member identity, role, readiness, coverage, drift and freshness policy → eligible, excluded or unknown | Evidence for placement and traffic gates. A change to live routing must have an admitted plan. |
| `RemediationPlanner.propose` | Decision and refreshed authoritative inputs → no action, inspection, blocked or candidate plan | Optional host integration. Uses the ordinary [estate compiler](intent.md#independent-planning-interfaces). |

This example shows a standalone comparison.

```python
page = detector.compare(expected_slice, observations, coverage, semantics, now)
for finding in page.findings:
    report(finding.key, finding.path, finding.classification)
```

An independent compliance system can own the last two lines. The detector and the collector do not have access to a write session.

## Policy and scheduling

This operator policy is an example. The scoped rule precedence and the permission ceilings of the estate apply to it.

```yaml
audit:
  defaults:
    interval: 15m
    jitter: 20%
    mode: incremental
    full_interval: 24h
    on_reconnect: full
    remediation: report
  rules:
    - match: {role: application, environment: production}
      interval: 5m
      require_before_serving: true
      managed_drift: propose_redeploy
      approval: automatic_within_policy
      max_repairs_per_hour: 2
    - match: {role: edge}
      interval: 2m
      verify_members: all
      managed_drift: propose_redeploy
      max_unavailable_per_group: 1
    - match: {role: dns}
      managed_drift: propose_redeploy
      approval: human
    - match: {role: egress}
      remediation: report
```

These modes are available for an audit:

- A **full** audit enumerates every required scope.
- An **incremental** audit uses a complete change history from a compatible checkpoint. The history includes deletions. These events make the affected baseline invalid: a gap, a changed device identity, a new projection, or semantics that cannot be compared. Schedule full coverage there.
- A **digest** audit compares canonical projections that have the same scope, fields, semantics, presence and coverage. If the digests differ, schedule a detailed observation. A hash that matches cannot improve evidence that is unknown, incomplete or expired.

These rules apply to the schedule:

- **Periodic, manual, reconnect, post-deployment and event-triggered** requests can select any adequate mode.
- Periodic deep audits limit the time that drift can stay undetected, even when events are lost.
- A request in a queue that refers to an obsolete projection is superseded.
- Use separate budgets for audits, for the verification of releases and for writes. Use one shared ceiling for the load on a device.
- Reserve capacity for inspection and rollback.
- After an outage, do not start all full scans at the same time.
- Set limits for pages, outstanding shard assignments, evidence bytes and retry backoff.
- An auditor with too much load reports its lag and its unknown coverage.

These rules apply to an agent that is offline:

- An agent can cache a scoped expectation and compare while it is offline. After the expiry, mark the results as historical and request a refresh.
- Spool a bounded number of reports with their original IDs. If records are lost, mark a gap.
- After a reconnection, refresh the identity and the expectations before any repair.
- A delayed result can add to the history. It cannot replace a newer assessment, healthy or failed.

## Decisions and repair

| Observation | Default disposition | Optional authorised action |
|---|---|---|
| A managed value differs, or an owned object is proved absent | Report the affected fields and dependants | Repair the owned paths, or redeploy the required dependency closure |
| An unexpected object, or a disagreement on ownership | Report and protect | Separate review for adoption or retirement |
| An operator disabled a member or changed an excluded field | Keep the change and report | Temporary control, only under a separately approved policy |
| Running matches but persistence differs | Report the unsaved changes and all affected consumers | A qualified save, after approval and an examination of unrelated changes |
| The stored policy matches but the active version differs | Report the inactive policy | A qualified apply, then make sure that the version is active |
| The identity or the build changed, or a capability is lost | Block the affected repair and refresh the inventory | An approved new binding, or a new qualification |
| A borrowed or static dependency changed | Notify the owner and evaluate the readiness again | No direct repair of that resource |
| Timeout, incomplete read or missing evidence of saved state | Unknown, with a request for a new scan | No write that is based on missing evidence |

Identify an open incident by deployment, placement, key, facet, path and expectation epoch. Merge identical evidence. Before an action, the drift must continue for the configured persistence window or for a number of consecutive fresh observations. For each suppression, record the actor, the reason, the scope and the expiry.

Limit the repair attempts for each incident and for each failure domain. Repeated drift, a competing owner or a broad simultaneous change causes a hold and an operator review. Expired observations and old incidents cannot open a settled repair again without fresh evidence.

A repair request supplies evidence only. It names these items:

- the finding IDs
- the expected projection
- the incarnation of the target
- the affected paths
- the desired remedy.

Before a repair, resolve these items again:

- the accepted intent
- the actual serving checkpoint
- the grants
- the work that is in flight
- the expected projection
- fresh observations.

If the incident is resolved, superseded or reassigned, close it or classify it again. If not, make a new plan and a new run. They must have fresh before-images, approval, and checks of capacity, maintenance and exposure. Remove duplicate concurrent requests at admission.

A repair can use a narrow patch or a full redeployment. Never replay a historical list of commands. After the repair, compare the running facet, the active facet and any required persisted facet. Close the incident only when all the required checks pass.

### Reconnect in the four-layer estate

This example uses the layers T0 to T3 of the [global estate](../planning.md#four-layer-global-estate).

1. A standalone T2 returns three releases behind. Establish its identity, inventory revision and capabilities again. Mark it ineligible for new exposure until the required checks pass. This does not prove that existing paths stopped traffic to it.
2. Resolve its **current** assignment. A reassigned or retired device cannot receive its old application. A replacement device with the same management address must have an explicit review of its binding.
3. Audit the assigned TLS, LTM, WAF and iRule projections. Validate the static T3 egress and its headroom. If the repair must withdraw live traffic, plan the T1 transition and the drain. Make sure that they are complete before the repair starts.
4. Redeploy the affected T2 closure through normal execution. Policy activation, application readiness and persistence must have evidence, as configured. If the restoration of T1 traffic is approved, make sure that it is correct. If the T0 answers do not change, keep T0 unchanged.
5. A T1 peer with independent programming can be stale. Compare the two members, repair only the affected peer and enforce the group barrier. HA does not prove config sync. If failover makes the intermediate state unsafe, hold the repair. Do not write to T3.

## Independent scaling

You can scale each part separately:

- Run the collector by network zone.
- Shard comparisons by authority and key range.
- Partition the compliance history by tenant and time.
- Scale repair by the number of permitted changes.

For healthy shards, an agent can send counts and protected evidence references. A manifest records the required membership, the observation interval and the missing coverage. Reject duplicate results that conflict. Never use silence as proof of health.

If all the repair workers stop, observation, reports and history continue to operate.

For identical pinned input, the findings and the policy decisions are the same in all these arrangements:

- inline values
- an agent that polls for projections
- a host that pushes projections
- a comparison in another process that has only evidence.
