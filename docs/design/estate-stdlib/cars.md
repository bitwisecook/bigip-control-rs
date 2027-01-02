# The CARS hierarchy

[Design overview](README.md) · [Implementation plan](implementation.md) · [Driver](implementation/driver.md) · [Execution](implementation/execution.md)

**Consistency, Accuracy, Resilience, Speed.** Apply this hierarchy to every decision in BIG-IP Control and Control Offsite. A gain at a lower priority can never pay for a loss at a higher one. A job that reports success must carry strong evidence that the configuration implements the same intended behaviour everywhere in its scope.

| Priority | Question to answer first | Example of a decision it forces |
|---|---|---|
| 1. Consistency | Can we establish the intended behaviour on every required target, including failover peers, using a coherent set of inputs? | A healthy active member with an unverified standby cannot complete a pair deployment. |
| 2. Accuracy | Given that constraint and actual device, source and ownership limits, which accepted version most accurately represents current customer intent? | A new approved WAF revision replaces an older proposal even when its installation costs more. A newer unsupported mode remains an explicit gap. |
| 3. Resilience | How can we finish that same change through worker, network, process or provider failures? | Inspect a lost installation response through the original authority. A replacement worker can finish without a second install. |
| 4. Speed | Which equivalent, equally recoverable execution is more efficient? | Batch compatible scoped reads, reuse proven projections and parallelise independent units. Never skip the peer check to meet a deadline. |

Operate within reality. The available hardware, protocol guarantees, grants, safety constraints, retained state and observable evidence bound the choices. Report an impossible request with its cause. No priority grants write rights, manufactures proof or permits silent degradation. Never combine these four criteria into a weighted score.

## What success certifies

**A step succeeds within its declared scope. A job succeeds across its entire declared scope.** A plan is an expectation. A write acknowledgement is a transport event. A successful deployment is a terminal configuration result with the required native checks. A successful job also accounts for the complete target population and the relationships between those results. A controller can require additional evidence of customer service before reporting its own success.

| Level | Success means | Insufficient evidence |
|---|---|---|
| Operation | A correlated effect fulfilled its own contract | Transport acceptance or a pending task |
| Deployment unit | Every required effect completed or was already satisfied, with the unit's native installation and member checks | Only the intended writer reports success |
| SDK job | The complete approved graph is satisfied at the accepted revision. Effective configuration and cross-target relationships meet the contract. No unresolved required effects or conflicting changes remain | A count of successful calls, a majority, matching names or a controller health check |
| Control Offsite rollout | The underlying SDK jobs meet their contracts and the host's rollout policy passes, including applicable service checks and continuity | A completed SDK job alone when service tests were requested |

A successful deployment makes each outgoing deployment dependency satisfied immediately. Material output references must also resolve. The SDK performs its configuration checks **as part of deployment**. It never waits for a separate controller verdict to credit a deployment. The final job check uses recorded evidence and renews only configuration facts that became uncertain, stale or invalidated. It cannot retroactively release a write with missing prerequisites.

### The comparison is functional

Freeze the contract before making the change. Divide it into common behaviour, explicit role or site differences, per-member facts and cross-target constraints. Compare every required target with its own rendered expectation. Also compare the common behaviour across every group and check the relationships. Two machines can agree with each other and both be wrong.

| Class | Compare | Legitimate difference | Must fail or remain unproved |
|---|---|---|---|
| HA pair | Same owned virtual, destination, policy attachment and effective mode, TLS selection, pool and monitor semantics on all required members | Nonfloating self IP, management endpoint and current traffic role as declared for that member | Writer has blocking mode, standby has transparent mode or no readable active-policy evidence |
| Two T2 sites | Same listener contract, HTTP rule precedence, redirect, TLS policy, WAF behaviour and applicable identity requirements | Local origin set, local frontend and an explicitly authorised per-site certificate binding | Same policy name with different content or inherited behaviour, or a stale attachment on one replica |
| T1 and T2 | Per-port T1 membership equals the complete approved site-local projection of deployed T2 exports | T1 forwards while T2 terminates TLS | Extra, missing, wrong-site or wrong-port member, even if an HTTPS probe happens to pass |
| T3 and origins | Selected route, ordered gateway choices, translation owner, source identity and required return adjacency match the estate contract | Amber may be preferred on one T2 and Blue on another | T2 automap silently replaces an explicitly required T3 SNAT path |
| Public and private DNS | Each authoritative configuration contains its approved view, destination set, policy and TTL. Protected names occur only in their allowed views | Different site-private answers or dynamic answers selected from the same declared pool | One writer lacks a destination or publishes a private endpoint |
| Onboarding | Each assigned member implements the required capabilities, approved networks, trust and peer relationships | Device-specific ports, addresses and capabilities permitted by the assignment | An unqualified peer is silently removed from the required set |

A role can use a different native representation only with an explicit, versioned equivalence rule in the selected pack. Compare effective defaults and inherited settings against the qualified vendor reference and actual running configuration. Preserve ordered rules, significant priority, identity and ownership. Ignore a counter or generated display field only when the comparison rule explicitly excludes it. Unknown influence cannot be ignored. An opaque artefact needs an approved verifiable identity, active binding and any required device state. Where the engine cannot prove those properties, return a capability gap.

### Evidence contract

```text
ConsistencyContract = (jobKey, desiredVersion, planDigest, inputVectorRef,
  selectionEpoch, requiredTargets, obligationSet, comparisonRulePins,
  allowedDifferences, relationships, freshnessPolicy)
Obligation = (id, unit, targetIdentity, generation, facet, expectedRef,
  expectedScope, comparisonRule, requiredEvidence, sourcePaths)
Assessment = (obligationId, observedRef?, source, targetGeneration,
  versionOrFence, coverage, observedAt, validUntil?, result, differences)
result = Match | Mismatch | Unknown
ConsistencyReport = (contractRef, checkedAt, cutRefs, assessments,
  groupResults, relationshipResults, disposition, limitations)
```

Generate the required set independently of incoming results. Include each member, each declared configuration state such as running, saved or applied, the operative references, and any required negative assertions such as forbidden publication. A negative assertion needs coverage of its full authorised domain. Keep a reason and rule pin for every permitted difference. Never expand an exception after looking at a failing target.

1. At graph sealing derive obligations from the requested behaviour, role, owner, native expansion and pack. Refuse an empty mandatory target set, missing comparison rule or unobservable required property. Record which properties a direct terminal response can prove and which need a subsequent native read.
2. On completion bind each item to the exact candidate, target incarnation, authority, writer epoch where applicable and relevant observation revision. A stale generation, incomplete view or absent proof is `Unknown`. A positively wrong value is `Mismatch`. Duplicate evidence for one target cannot stand in for another.
3. Before any dependent exposure revalidate applicable fences, material inputs and predecessor configuration evidence. A subsequent conflicting native observation closes the affected path. Preserve the historical receipt. A failed customer probe by itself is a host decision.
4. At settlement check every required member and every relation against one coherent input vector. Use available version tokens, exclusion fences, scoped readbacks and the approved observation windows. Recheck earlier observations invalidated by a later write or authority change. If a target lacks a sufficient version fence, require qualified bounded reread and stability evidence under the declared policy. If coherence cannot be established, leave the job open or blocked.
5. In one conditional commit check the desired head, target and binding generations, outstanding effects and report. Record success only if every required assessment is `Match`. A newer head winning the race prevents success for the old request as current. Save the observed cut, assurance limits and digest of the evidence with the job. A recovered run can reproduce the decision.

The report establishes configuration consistency over the named scope and observation window. It does not promise simultaneous distributed writes, perfect semantic equivalence for arbitrary scripts, future availability or immunity to an outside writer. Never claim a stronger assurance than the evidence supports. Later drift creates a new finding against an immutable historical result. No watcher runs inside the SDK.

### Example of a failed consistency check

In [case P10](implementation/conformance.md#fault-definitions), the approved WAF policy is revision 12. The previous HTTP prerequisite succeeded. The owner submits the WAF content once, then the required member readbacks disagree on the active mode. This is a reduced diagnostic projection for an authorised operator. Keep complete source, time, operation and authority records behind the references.

```json
{
  "assignment": "shop-pair@7",
  "status": "Failed",
  "cause": "estate.consistency.mismatch",
  "producer": "release-shop-waf-pair@3",
  "authority": "east-edge",
  "writerEpoch": 7,
  "facet": "effective-policy-enforcement",
  "expected": "blocking",
  "observed": [
    {"member": "east-edge-a", "mode": "blocking", "result": "Match"},
    {"member": "east-edge-b", "mode": "transparent", "result": "Mismatch"}
  ],
  "publishedWafProjection": false,
  "retained": ["platform/http@4"],
  "protectedForRecovery": ["commerce/shop-waf@12"],
  "blockedConsumers": ["shop-pair@7/web", "shop.example.com/A"],
  "attemptedWorkloadWrites": 0,
  "attemptedServiceDnsWrites": 0
}
```

This example assumes definitive readback after the native operation and its convergence window. While sync is still progressing, return a pending result. When a peer cannot be inspected, return `Unknown` for that obligation and withhold the consumer. When both report the wrong mode, both fail. When both report the requested mode, still check content identity, active attachment state where applicable and the remaining native obligations. A later client test belongs to Control Offsite.

### Settlement algorithm

```text
compare accepted input and authority versions with the current cut
if superseded: fence forward work, protect effects and settle the old run
if any required attempt may still complete: inspect it or report the blocker
if any required deployment definitively failed: report failure and recovery
if any required unit, export or material output is missing: return its reason
for each obligation in the frozen contract:
    select scoped, current evidence from the exact subject and generation
    record Match, Mismatch or Unknown with the comparison rule
evaluate each group and relationship against the same evidence cut
if any Mismatch: reject success and identify the affected dependencies
if any Unknown: request the missing evidence or report a capability gap
commit only if head, cut, contract and checkpoint versions still match
if the conditional commit loses: reload, re-evaluate and do not send again
```

An accepted head change and an outstanding attempt can coexist. Fencing stops new work immediately. The old run cannot claim terminal settlement until the outstanding attempt is accounted for. The first failure and every remaining unknown stay visible even when the report has a single primary cause.

## Accuracy when intent moves

Order desired state by the authority's conditional version, as in [identity and revision](../reconciliation.md#identity-and-revision). Treat revision strings as opaque. An approved pin remains an instruction even when a catalogue has a newer release. A tracked resource advances through the delegated selection policy. A provider observation can change a material input without changing the workload's definition pin.

| Change | Required action |
|---|---|
| New desired revision accepted before any send | Fence old unsent work. Rebuild and qualify the newest accepted revision. Never interpret a pending submission as acceptance. |
| New revision while an earlier attempt may have committed | Record the new head. Stop issuing forward permits for the old one, settle possible effects and reach an authorised safe boundary. Replan from actual state. |
| Newer revision cannot be represented on one target | Explain the exact missing capability and preserve the last consistent deployment where possible. Do not mark the new job successful by falling back to an older or weaker policy. Offer an explicit customer decision. |
| Source returns a newer complete answer with the same effective members | Refresh source evidence if it satisfies the existing predicate. Preserve names, ownership and effective configuration. No churn for ordering alone. |
| Latest answer is incomplete, inconsistent or outside its freshness contract | Preserve known-good bindings. Request an authoritative answer. Never silently replace a population with a partial list. |
| Same desired version with different material | Reject the conflict. Do not use arrival order. |

**Worked race.** Both peers serve the approved policy revision 12. Revision 13 is admitted and the writer starts applying it. The customer publishes 14 while the reply is lost. Persist the new desired head and inspect the original attempt. If the peers now differ, record the split and block further exposure. Use an authorised recovery action to restore a coherent boundary or complete a safe transition under fresh approval. Recompute 14 from that observed state. Do not report 13 as the current deployment, relabel its receipt as 14 or move DNS merely because the active device answers. If 14 cannot be represented, report the unmet intent and the actual recovered revision separately.

## Choosing between acceptable executions

First discard inadmissible alternatives. Apply these comparisons in order, stopping at the first difference. For ordered decisions over candidates, store the compared values, rejected alternatives and reason. A customer rule may rank admissible alternatives within these constraints.

1. Preserve all consistency obligations and authorised transition boundaries. An unprovable path is ineligible. A smaller target set is a different request unless a declared selector and fresh approval explicitly permit it.
2. Prefer the latest accepted intent and the most faithful allowed realisation. Prefer a required exact pin over a newer unrequested one. Only the customer can authorise a change in semantics.
3. Among equal realisations prefer recoverable, attributable effects, independent failure domains and progress through recoverable faults. Retry only after the [execution rules](implementation/execution.md) establish safety. Unavailability of safe recovery can itself make a write inadmissible.
4. Among equally safe and recoverable options minimise external calls, unnecessary writes and critical path length within declared budgets. Use a stable key to break remaining ties. Measure attempts, work, retries and elapsed time separately.

A rolling maintenance policy may temporarily permit different revisions during an explicitly bounded transition. Expose which targets have each revision and which transition is active. The overall job remains incomplete until the final contract holds. Recovery to the previous consistent state is a recovery result. It cannot count as success for the requested change.

See the [CARS tests](implementation/conformance.md#cars-acceptance) for fault injections that distinguish all four priorities.
