# One SDK, two ways to drive a deployment

[Plan](../implementation.md) · [CARS](../cars.md) · [Compilation](compiler.md) · [Execution](execution.md) · [Trace data](conformance.md)

A small estate calls the SDK once with its assignment, sources, credentials, local state and change policy. The SDK can discover, prepare, install shared dependencies, deploy the application and publish DNS in dependency order. A controller can request each decision separately. Both paths use the same validated inputs, checkpoints, receipts and [consistency contract](../cars.md#evidence-contract).

## Proposed public surface

Names below are proposed SDK operations. The examples describe contracts and make no claim that these methods exist in a released package. Preserve each binding's idioms for sync, async, error handling and cancellation.

```text
Session = (definitionStore, registry, packs, observations, clock, limits,
           history?, credentials?, approvalPolicy?, executor?)
Request = (deploymentKey, assignmentPin, incarnation, requestId,
           expectedDesiredVersion, desiredRevision, inputRefs, principal)
RunRef = (authority, deploymentKey, runId, generation)
Cursor = (runRef, checkpointVersion)
Limits = (deadline, maxDecisions, maxExternalCalls, maxInputRounds,
          maxNodes, maxEdges, maxPlacements, maxInFlight)

session.plan(request)                           -> PlanningResult
session.preview(candidateRef, observations)     -> Preview
session.plan_and_deploy(request, limits)        -> Report
session.continue_deployment(cursor, limits)     -> Report
session.advance(cursor, events, now, budget)    -> Decision
session.dispatch(cursor, actionRef, worker)     -> DeliveryResult
session.inspect(runRef)                         -> Report
session.explain(runRef, scope, cursor, limit)   -> DecisionPage
```

`PlanningResult` and the lower-level `resume`, `qualify` and `admit` operations follow the [planner interface](../planning.md#the-callers-view). `Decision` follows [one decision per call](../maintenance.md#one-decision-per-call). The public cursor carries the expected version. `inspect` reads the durable record. A provider inspection is a distinct, authorised operation. All methods validate the caller's current access even on replay.

| Operation | May do | Must never do |
|---|---|---|
| `plan` and `preview` | Resolve local values and permitted bounded reads, expose missing inputs and conditional stages | Acquire IDs, reserve an address, order a certificate, write challenge or service DNS, deploy, promote or consume an execution permit |
| `plan_and_deploy` | Open or recover one request, resolve inputs and drive approved work until a return condition | Wait indefinitely, assume approval or start background work |
| `continue_deployment` | Resume a direct run through the same bounded loop | Take over a controlled run or abandon a previous attempt |
| `advance` | Record events, reconcile facts and return zero or one proposed action plus eligible references | Perform external I/O against devices or providers, or allow an eligible reference to authorise its own execution |
| `dispatch` | Validate authority and consume permission for the one identified action through the executor | Run a second eligible unit implicitly or change the approved target |
| `inspect` and `explain` | Return a scoped snapshot of progress and reasons | Change a checkpoint or trigger a refresh |

A first driver can implement the following pseudocode. `local` is caller configuration, including its registry, store and operation grants. None of these declarations require a standing service.

```text
session = Session.open(local)
request = Request.for_assignment("shop-pair@7", customerRequestId, expectedHead)
report = session.plan_and_deploy(request, boundedLimits)
if report.status == Succeeded:
    show(report.desiredVersion, report.consistencyReport)
else:
    show(report.status, report.cause, report.blockedBy, report.retained)
    preserve(report.cursor, report.outstandingAttempts, report.wake)
```

The caller can invoke `continue_deployment` when the reported condition changes. Reopen an unanswered request by the same ID when the original cursor never reached the caller. A separate preview is useful for review but is optional. The direct driver still performs the exact preview and policy checks before a write.

A direct session can be created with the SDK's local components. Provide the store location and protected key reference, provider settings, connection handles, authenticated authority grants and policy. Reads can use supplied snapshots. Mutating sessions require durable conditional storage and an executor. The local composition uses in-process delivery and the same outbox semantics as a broker. Use [storage capabilities](execution.md#one-history) to determine supported platforms. Reject an unsafe write setup before provider preparation.

### Return contract

```text
Report = (requestId, desiredVersion, cursor?, planRef?, status, cause?,
          completed, eligible, blockedBy, missingInputs, outstandingAttempts,
          changed, reused, retained, recoveryRefs, consistencyReport?,
          nextAction?, wake, traceRef)
status = Succeeded | NeedsInputs | NeedsDependency | NeedsApproval
       | Waiting | Blocked | Failed | Superseded | Cancelled | Conflict
```

Each entry is a scoped reference or a paged collection with a continuation. A missing cursor is allowed before accepting a request. Separate a driver report, the reducer's progress status, a unit outcome and a single effect's delivery certainty. They serve different purposes.

| Condition | Report and next action |
|---|---|
| Query cannot be answered with supplied data or permitted reads | `NeedsInputs` with exact schema, scope and continuation |
| A separately owned prerequisite cannot be provided here | `NeedsDependency` with responsible authority, missing requirement and acceptable evidence. A known denied attempt is a failure |
| A valid exact proposal awaits a decision | `NeedsApproval` with candidate digest, scope and pending decision. Denial blocks it |
| Budget expires or a provider or device has outstanding work | `Waiting` with wake and original correlation. Include possible effects and the protection still in force |
| Known policy violation, incompatible material, unsupported capability or irreconcilable evidence | `Blocked` with issue, affected nodes and what could change the decision |
| Required deployment definitively fails | `Failed` after accounting for outstanding effects. Record any partial deployment and recovery result. No dependent write |
| Desired version changes or durable cancellation wins | `Superseded` or `Cancelled` after safe settlement. A local timeout alone never has this meaning |
| Request identity, generation or expected version conflicts | `Conflict` with safe reread reference. No new send |
| All required units and final CARS checks pass | `Succeeded` with accepted version and report, including unchanged deployments |

Reject invalid invocation or request conflicts first. For an accepted run, record all known blockers. A possible unresolved effect takes priority over an otherwise terminal return. Report `Waiting` while inspection can progress or `Blocked` if inspection requires intervention. Retain the original failure, cancellation or supersession as the cause. After settlement choose supersession, durable cancellation, definitive failure, then a present blocker, in that order. For an incomplete healthy graph report the earliest unresolved dependency in stable graph order. Do not select `Succeeded` by falling through a list of negative checks.

## Direct loop

1. Check deployment and request identity. Lookup precedes opening new work. Equivalent retries recover the same run and current result. Reusing the request ID for different material returns `Conflict`. Bind the driver mode durably.
2. Run the [compiler](compiler.md) as far as current facts allow. Answer reachable read questions from supplied facts or registered operations. A partial response retains its coverage. Stop on a required unanswered question. Never call a mutating provider in order to finish a preview.
3. For each distinct preparation or deployment candidate, qualify it and obtain the exact policy decision. A configured local rule can decide immediately when its grant covers every field and effect. An absent approval is never an implicit yes. Admit and checkpoint the bounded stage. Recompile a child candidate after a new material result.
4. Ask `advance` for the next decision. If it returns an authorised proposal for this driver, use `dispatch`, record the result as an event and call `advance` again. Observe and inspect through the same channel. If no proposal is available, follow the return table. No network callback executes under the journal transaction.
5. The reference local driver uses one in-flight operation. For equal readiness pick the stable order in the [compiler](compiler.md#construct-the-graph). Stop new forward dispatch for this root on the first definitive mandatory failure. Settle already-started work. Do not wait on a remote event inside a busy loop.
6. On success write the final [consistency report](../cars.md#evidence-contract) with the checkpoint. A repeat invocation with the same request ID returns that historical outcome, labelled with its accepted version. A fresh request for the current desired state checks live bindings again.

Charge each decision and attempted external call, including reads and inspections, to its budget before starting it. If the remaining budget cannot safely start another action, return the durable continuation. An already observed result still needs recording. A rejected limit or exhausted search cannot produce a successful empty graph. A caller stopping after any return creates no further work in the SDK.

## Controlled loop

Use the same compile, admission, decision and dispatch operations. A host records its own decision between observing eligible work and releasing an action. The outbox can contain a future reference in a non-dispatchable state. Neither redelivery nor recovery can promote it without the authorised release. Fence driver ownership so a second local process cannot sidestep a host hold. Changing the driver requires an explicit transfer with inspection of outstanding work and a new fencing epoch.

The following two drivers see the same fourth T2 success with both sites in one group.

```text
SDK checkpoint 42     T2 success 4/4    eligible East T1, West T1
Direct caller         dispatch East T1 under the current grant
Controlled caller     keep 42, probe results 7/8, zero T1 attempts
Controlled resume     same 42, probes 8/8, revalidate then dispatch East T1
Both paths            after East T1 only, DNS still waits for West T1
```

These are alternative histories starting at checkpoint 42. A failed service probe leaves configuration success intact. A newly observed configuration discrepancy invalidates dependent evidence. If a repair changes material inputs, use a successor rather than replaying the old graph. For controls that can admit traffic, place any host hold **before** the relevant native write. Withholding DNS cannot protect a reachable VIP.

## One pair from an empty start

Use [Shop 1](../examples/workloads.yaml), [the pair](../examples/estates.yaml), [assignments](../examples/assignment.yaml), [mandates](../examples/mandates.yaml), [inventory](../examples/placements.yaml) and [observations](../examples/observations.yaml). Empty here refers to Shop and the two owner releases. The managed pair exists, its management path and vendor objects are available, and baseline verification can succeed.

| Input | Exact resolution |
|---|---|
| `shop-pair@7` | `commerce/shop@1` with `pair@19`. Issue a new claim for assignment 7. The example claim for assignment 9 is deliberately invalid here |
| `baseline-pair@3` | Verify `platform/application-delivery@7` separately on `east-edge-a` and `east-edge-b`. No new platform configuration in verify mode |
| `east-edge` | One common writer, initially `east-edge-a` at epoch 7. Both physical members remain required. Verify actual authority before each send |
| `release-http-pair@3` | `network-platform` owns `platform/http@4`. Qualify `/Common/http` and the effective child settings |
| `release-shop-waf-pair@3` | `application-security` owns `commerce/shop-waf@12`. Check approved content, applied blocking mode and peer convergence |
| `platform/client-tls@6` | A value. Bind the approved cipher settings and `commerce/webshop@r8` to the workload's own profile. No shared TLS installation |
| Local services | `localRegistry` supplies durable IDs. `localRange` owns the public address. `dnsPublic` owns the external A record. These providers can run in the calling process |

This trace assumes qualified synthetic implementations, visibility, owner mandates, concrete grants, automated approvals and a free address. These are test inputs, never rights implied by the YAML. Preflight the entire known closure before admitting its first effect.

| Stage | Successful result | Failure consequence |
|---|---|---|
| Resolve | Pinned input, role, owner, coverage, capacity, vendor and baseline checks pass | No effect for a known-invalid proposal |
| Prepare | Stable workload, listener and backend identities, address `203.0.113.40` and required credential handles bound | Stop and inspect any uncertain acquisition. Preserve owned values |
| HTTP owner | Install or prove the exact HTTP projection on the pair, then publish the owner record | No Shop writes. No permission to use an unrelated profile |
| WAF owner | Install or prove the exact policy and applied state, then publish the owner record | No Shop writes, including monitor, pool, profile, disabled virtual or DNS. Retain the HTTP owner result |
| Shared join | All required owner results and projections are current. Record pending consumer edges conditionally | If a head or generation moved, re-resolve before writing |
| Shop | Render and deploy the [native resources](../integration.md#a-concrete-expansion) for the pair. Save and sync as required. Verify both members and attachment edges | No A record. Report partial native work, retained resources and permitted recovery |
| Publication | Conditionally ensure `shop.example.com A 203.0.113.40`, TTL 120, public view | Preserve the verified pair and its address. Inspect uncertain DNS. No repeat WAF installation |
| Settle | Verify obligations, exact versions and relations, persist the report | Do not report the job successful while a discrepancy or missing obligation remains |

On a second session with the same desired values the normal case is **zero mutating provider or device calls**. Reopen identities and allocations, read the current installation proofs, recheck ownership and actual state, compare the DNS set and emit `AlreadySatisfied` where valid. Durable audit records and fresh observations may advance. A new customer revision or a changed source can legitimately produce work.

The [fixture suite](conformance.md) also tests the failure path after each stage. The [controlled deployment example](../shop.md#one-missing-proof) uses the same decision contract for a larger estate.
