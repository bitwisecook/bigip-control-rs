# Independent configuration audit and repair

[API conventions](README.md) · [Observations](adapter.md) · [Intent and planning](intent.md) · [Recovery](../reconciliation.md#step-and-rollout-semantics)

An agent can audit a device for months without a deployment. The `bigip-audit` package depends only on `bigip-model`. A read-only process can compare supplied projections and observations with no broker, controller, device credentials, desired-state store or execution journal. Collection can run beside the appliance. Comparison can run there or on a separate fleet of workers. A report-only installation needs no mutation components.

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

Every arrow can be a function call, immutable record transfer or lookup by reference. The audit cycle ends at a report. A separate consumer decides whether to notify, request repair, reassess serving eligibility or do nothing.

## Which state should the agent compare?

| State | Meaning and producer |
|---|---|
| Desired | The customer's current accepted intent. It can describe an unapproved or unfinished release. |
| Last applied | An attempt and its receipt or uncertainty. This cannot prove the resulting value. |
| Last verified | A checkpoint of the actual configuration and routing verified for each placement. |
| Running | Current loaded device configuration. Independently collect active policy revisions when storage and activation differ. |
| Persisted | State independently evidenced as saved for restart. Unavailable evidence is unknown. A successful running read cannot prove persistence. |

Derive an **expected projection** for auditing from approved ownership, placements, verified checkpoints and any admitted transition. This is a materialised comparison input. It can also come directly from an external owner that supplies equivalent evidence. Never compare a live canary blindly with the final desired release. Record a pending desired change as pending. Do not repair a verified 5% split to 100% while awaiting approval.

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

A target is a member within an authority. Preserve member evidence even for synchronised pairs. Scope is explicit. Absence of an entry in a partial projection never grants permission to delete. Unexpected resources require complete inventory and ownership context. Keep expected lists, hashes and references protected like configuration. No plaintext secrets in reports.

While a step is in flight, classify only its covered paths as transitioning. Preserve independent findings. An expired transition or uncertain write routes to execution inspection. Never create a competing repair. Check the transition epoch again at remediation admission. When proposals and serving state disagree without a verified checkpoint, require review or adoption before automatic repair.

## Ports

Each port can be implemented separately. Pure operations consume supplied values, including time. The scheduler has no mandatory thread, queue or service.

| Operation | Input → output | Contract |
|---|---|---|
| `ExpectedStateProvider.resolve` | Scope, checkpoint selector and known revision → projection ref, unchanged, revoked or unknown | Optional when supplied inline. Validate target, authority, ownership and effective interval. |
| `AuditScheduler.due` | Policy, previous schedule state, supplied events, time and budget → requests, next state and wake | Pure. Stable jitter per target. Collapse redundant triggers and preserve the strongest requested coverage. |
| `AuditPlanner.partition` | Request, target snapshot and budgets → bounded shard manifest | Partition by authority, member, facet and key range. Record required coverage and assignment epoch. |
| `AuditProvider.collect` | Shard, expected entry projection and `ObservationSource` → observation pages and final coverage | Read-only I/O. Permit imported evidence with matching identity, revision and freshness. |
| `DriftDetector.compare` | Expected slice, immutable observations, coverage, semantics and time → finding page and counts | Pure. Reuse pack comparison. Return gaps and incompatible versions explicitly. |
| `AuditReducer.merge` | Manifest, prior summary and shard report → new summary, missing ranges and conflicts | Pure. Accept a shard once per assignment and sequence. A partial result cannot turn a previous failure into compliance. |
| `ComplianceStore.record` | Report identity, expected history revision and report → stored, duplicate, stale or conflict | Persist findings, coverage, cursor and pending notifications together where reliable delivery is required. |
| `ComplianceStore.query / changes_since` | Scope, classes, interval and cursor → paged findings or gap | Support independent reporting, replay and alerting. Keep last complete and latest attempted audit separately. |
| `DriftPolicy.evaluate` | Findings, ownership, active attempts, maintenance rules and time → decisions | Pure. Return reasons, affected scopes, approval needs and expiry. |
| `ServingEligibilityPolicy.evaluate` | Member identity, role, readiness, coverage, drift and freshness policy → eligible, excluded or unknown | Evidence for placement and traffic gates. Changing live routing needs an admitted plan. |
| `RemediationPlanner.propose` | Decision and refreshed authoritative inputs → no action, inspection, blocked or candidate plan | Optional host integration. Uses the ordinary [estate compiler](intent.md#independent-planning-interfaces). |

A standalone comparison is as small as:

```python
page = detector.compare(expected_slice, observations, coverage, semantics, now)
for finding in page.findings:
    report(finding.key, finding.path, finding.classification)
```

An independent compliance system can own the last two lines. Neither the detector nor the collector needs access to a write session.

## Policy and scheduling

Illustrative operator policy, evaluated with the estate's scoped rule precedence and permission ceilings.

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

- **Full** enumerates every required scope. **Incremental** consumes a complete change history from a compatible checkpoint, including deletions. A gap, changed device identity, new projection or incomparable semantics invalidates the affected baseline. Schedule full coverage there.
- **Digest** compares canonical projections with the same scope, fields, semantics, presence and coverage. A mismatch schedules detailed observation. Unknown, incomplete or expired evidence cannot be promoted by matching a hash.
- **Periodic, manual, reconnect, post-deployment and event-triggered** requests can choose any adequate mode. Periodic deep audits bound undetected drift even when events are lost. A queued request that refers to an obsolete projection is superseded.
- Use separate budgets for audits, release verification and mutation, with a shared device pressure ceiling. Reserve capacity for inspection and rollback. Stagger full scans after outages. Bound pages, outstanding shard assignments, evidence bytes and retry backoff. An overloaded auditor reports lag and unknown coverage.
- An agent may cache a scoped expectation and compare while offline. After expiry mark results historical and request refresh. Spool bounded reports with their original IDs. Mark a gap if records are dropped. Reconnection must refresh identity and expectations before remediation. A delayed result can enrich history without overriding a newer healthy or failed assessment.

## Decisions and repair

| Observation | Default disposition | Optional authorised action |
|---|---|---|
| Managed value differs or an owned object is proved absent | Report affected fields and dependants | Repair owned paths or redeploy the required dependency closure |
| Unexpected object or ownership disagreement | Report and protect | Separate adoption or retirement review |
| Operator disabled a member or changed an excluded field | Preserve and report | Temporary control only under a separately approved policy |
| Running matches but persistence differs | Report unsaved changes and all affected consumers | Qualified save after checking unrelated changes and approval |
| Stored policy matches but active version differs | Report inactive policy | Qualified apply and verify active version |
| Identity changed, capability lost or build changed | Block affected repair and refresh inventory | Approved rebind or requalification |
| Borrowed or static dependency changed | Notify owner, re-evaluate readiness | No direct repair of that resource |
| Timeout, incomplete read or missing saved-state evidence | Unknown with rescan request | No mutation based on missing evidence |

Key an open incident by deployment, placement, key, facet, path and expectation epoch. Coalesce identical evidence. Require configured persistence windows or consecutive fresh observations before acting. Record suppression actor, reason, scope and expiry. Bound repair attempts per incident and per failure domain. Repeated drift, a competing owner or a broad simultaneous change triggers a hold and operator review. Expired observations and old incidents cannot reopen a settled repair without fresh evidence.

A repair request names the finding IDs, expected projection, target incarnation, affected paths and desired remedy. It supplies evidence only. Resolve the current accepted intent, actual serving checkpoint, grants, in-flight work, expected projection and fresh observations. If resolved, superseded or reassigned, close or reclassify the incident. Otherwise produce a new plan and run with fresh before-images, approval, capacity, maintenance and exposure checks. Deduplicate concurrent requests at admission. Repair can use a narrow patch or full redeployment. Never replay a historical command list. Verify running, active and any required persisted facets after repair. Close only when all required checks pass.

### Reconnect in the four-layer estate

1. A standalone T2 returns three releases behind. Re-establish identity, inventory revision and capabilities. Mark it ineligible for new exposure until required checks pass. This does not prove that existing paths stopped sending traffic.
2. Resolve its **current** assignment. A reassigned or retired device cannot receive its old application. A replacement with the same management address needs explicit binding review.
3. Audit the assigned TLS, LTM, WAF and iRule projections. Validate static T3 egress and headroom. If repair needs live traffic withdrawal, plan and verify the T1 transition and drain first.
4. Redeploy the affected T2 closure through normal execution. Require policy activation, application readiness and persistence evidence as configured. Verify any approved restoration of T1 traffic. Keep T0 unchanged when its answers need no change.
5. For a stale independently programmed T1 peer, compare both members, repair only the affected peer and enforce the group barrier. Do not infer config sync from HA. If failover makes the intermediate state unsafe, hold the repair. No T3 mutation.

## Independent scaling and acceptance

Run the collector by network zone, shard comparisons by authority and key range, partition compliance history by tenant and time, and scale remediation by allowed changes. Agents can send counts and protected evidence references for healthy shards. A manifest records the required membership, observation interval and missing coverage. Reject conflicting duplicate results. Never infer health from silence.

Test a six-month idle deployment with periodic audits under a fake clock, a stale offline report arriving after repair, a missing shard, a manual operational change during a canary, a restart with old saved configuration, unchanged running state with unverified persistence, a changed identity and a revoked expectation. Repeat with inline values, an agent polling projections, a host pushing projections and evidence-only comparison in another process. For identical pinned input the findings and policy decisions must match. Stopping every repair worker must leave observation, reporting and history operational.
