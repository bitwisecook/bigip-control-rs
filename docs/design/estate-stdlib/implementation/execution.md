# Execution, evidence and recovery

[Plan](../implementation.md) · [CARS](../cars.md) · [Driver](driver.md) · [Existing ports](../../execution-contracts.md#public-ports)

Keep one reducer over a checked deployment graph. A direct call repeats bounded decisions. A controlled call yields after a decision. Neither path gets special permissions. This section fixes the transition rules for the trial. Preserve the existing [work identity and fencing protocol](../../execution-contracts.md#work-identity-and-wire-protocol).

## One history

| Durable record | Identity or conditional key | Minimum retained state |
|---|---|---|
| Desired head | Deployment key and incarnation | Ordered store version, opaque revision, accepted material digest, prior active binding and latest successor |
| Request | Principal scope, deployment, incarnation and request ID | Immutable command digest, driver owner and epoch, run reference and replay outcome |
| Plan and stage | Run, exact candidate digest and stage | Input vector, sealed sets, obligations, dependencies, approved footprint, recovery scope and policy decisions |
| Checkpoint | Run and monotonic version | Per-unit states, outstanding references, attempt history, retained resources, original failure, transition ID and wake |
| Work and outbox | Stable logical operation and delivery reference | Eligibility, release state, target and write scope, route, worker epoch, lease and current attempt |
| Attempt | Operation ID and distinct attempt ID | Expected before-image reference, qualification, single-use permit, submission state, correlation, response and inspection links |
| Fact and output | Producer, authority, generation, schema and output key | Effective value or protected reference, scope, coverage, provenance, predicate, expiry and consumer links |
| Claims and bindings | Conflict domain or stable slot and expected generation | Owner, holder, exclusion, obligations, provider reference, inspection route, lifetime and prior generations |
| Shared state | Projection key and revision, release head and edge keys | Material digest, publication epoch, proof records, pending, active, uncertain and retained uses |
| Assessment | Contract, target generation and obligation | Observations, comparison, unresolved gaps and recorded consistency report |

Use conditional transactions, either in one local durable authority or through a store implementing the same protocol. The existing [journal store](../../../../crates/journal/src/lib.rs) commits an encrypted payload with authority claims on Unix. Its current terminal flag releases claims. It does **not** by itself implement the multi-record version checks, durable cross-job bindings, head updates and transactional outbox above. For a first local implementation use one exclusive local writer for the complete conflict domain, one transactional state image with a conditional version and retained records, or extend the store with atomic keyed updates. Never store conflicting jobs in independent local files. Keep persistent allocation and consumer ownership separate from temporary execution claims. Reopening must recover both.

A second process must acquire the same writer exclusion and reread the committed version before deciding. A remote host must supply equivalent conditional exclusion. If conditional storage, capability or inspection is unavailable, allow scoped planning and refuse affected mutations. Retain protected material only in authorised stores. Use opaque handles in ordinary state, logs and errors. A failed durable write stops subsequent sends until the committed state is known.

## Reducer and executor boundary

```text
decide(snapshot, events, clock, remainingBudget)
    -> (expectedVersion, transitionId, consumedEventIds, writes,
        optionalActionRef, eligibleRefs, reason, wake)
commit(decision) -> Applied(newCursor) | Replay(originalResult)
                  | Conflict(currentCursor) | StorageUncertain
```

This is the internal decision returned to the adapter implementing `advance`. It is never a network transaction. Sort and deduplicate only equivalent events. Preserve the authority's order for competing revisions. Keep original event IDs and evidence. An identical transition retry returns the prior committed result. Reusing an ID with different material is a conflict. After a stale version, reload and recompute. Never replay a decision against an unchecked newer snapshot.

| Commit boundary | Check and write atomically | Next permissible external action |
|---|---|---|
| Accept request | Compare desired version, grants and request digest. Record head, request identity and run | Bounded discovery reads |
| Admit stage | Check material vector, current owner, claims and exact approvals. Store candidate, exclusions, bounded pending uses, work and outbox record | Deliver a released work reference. Future dependent work stays non-dispatchable |
| Release and claim | Confirm predecessor success, outputs, current driver permission, worker eligibility, target generation and lease. Claim the logical operation | Worker can inspect and qualify the exact attempt |
| Begin submission | Revalidate head, active graph, generations, native before-image, grant, claim, deadline and fencing. Persist the attempt as possibly sent and consume its permit | One call for this attempt. Never reuse that permit |
| Record outcome | Correlate immutable operation and attempt, store response once, preserve earlier uncertainty and compute next check | Readback, task inspection or authorised recovery |
| Complete unit | Validate native obligations on every required member. Persist success, outputs already available, binding changes and affected join progress together | Return eligible references. A required late value still blocks its consumer |
| Settle job | Check the current desired head and every CARS obligation, all required joins and remaining attempts. Record accepted deployment and consistency report. Release only eligible execution claims | Return the scoped result. No scheduled work |

If the store cannot atomically include an external provider, record a distinct preparation and its receipt. A local transaction cannot guarantee a remote device processed a send once. Never dispatch outside the protocol because the caller and agent happen to share a process.

### Unit states

These states refine the [deployment outcomes](../planning.md#deployment-success-and-handover). A waiting state is never a terminal success. Derive eligibility from the current input and dependency records each time.

| Current state and event | Result | Forbidden shortcut |
|---|---|---|
| Unresolved inputs, owner or placement | Waiting for named prerequisite or blocked with reason | Omit the producer |
| Fully resolved and all guards true | Eligible reference | Submit from a reference alone |
| Admitted, released and claimed | Qualify under the current authority | Use cached writer identity after failover |
| Already matches and is attributable | Verify obligations and record `Succeeded(AlreadySatisfied)` | Adopt a matching unmanaged object |
| Permit consumed | Outstanding, possibly sent until evidence resolves it | Issue another send on restart |
| Accepted task or running job | `Pending` with original task identity | Release descendants on HTTP acceptance |
| Lost reply, partial state, divergent evidence or uncertain persistence | `InDoubt`, preserve scope and inspect | Infer failure from timeout or fresh absence alone |
| Confirmed native effect with obligations outstanding | Verifying, retain each sub-result | Mark a tenant, pair or owner release complete too early |
| Exact effects and all required checks complete | `Succeeded(Changed)` with scoped evidence | Count another consumer's success or omit a peer |
| Proven terminal failure with known partial changes | `Failed` with exact changed subset and recovery boundary | Apply an unconditional inverse |
| Evidence contradicts a prior success | Preserve historical receipt and invalidate dependent eligibility. Reassess or require a successor | Edit the receipt or mark the whole job current |

Use [effect results](../interfaces.md#effects-and-inspection) independently of unit state. A single `Applied` can satisfy only its own operation. For `Refused` or `Conflict` stop the attempted branch and inspect any earlier uncertain send. A fresh attempt requires positive proof that the prior attempt cannot still commit, valid current authority, an explicit bounded retry policy and a fresh permit. With no safe inspection path remain blocked for reconciliation. Never rotate to a different source to escape ambiguity.

### Native completion

- For native work record exact owned fields, entry keys, effective defaults, references, required module activation, persistence and peer readbacks. A WAF content upload alone does not establish applied blocking mode. For an HA writer check membership, direction and the entire sync delta. Reject unrelated changes even when this application owns every requested object.
- For a provider require the declared postcondition. A held address may satisfy preparation while a separate commit still guards exposure. A published DNS effect requires successful authoritative configuration under its contract. Resolver propagation and client requests can be tested by the host.
- For AS3 verify the exact tenant set, lock precondition, correlated terminal result and required realised state. One failed or absent tenant prevents aggregate success. Partial effects are retained for inspection. Reject overlap with native, onboarding and shared changes, including generated objects.
- For an external installation require the same exact owner, target, revision and equivalent proof. A planned name or unscoped success flag is insufficient. Configuration receipts never substitute for required output values.

## Shared resources across jobs

Use the [shared release lifecycle](../shared-releases.md) for all installed imports. The shared owner has an independent operation and recovery scope. A workload can trigger it in the same direct call without taking ownership.

1. Resolve the exact release and current head. Validate a reusable projection against members, scope, material, epoch and native evidence. For stale evidence renew the proof first. An unknown ownership result cannot lead to creation.
2. On confirmed absence use the selected installation mode. For on-demand installation claim the owner operation conditionally by owner assignment and incarnation, target, representation, revision and material. An equivalent second request joins the same operation or waits and re-reads. A conflicting materialisation cannot share the claim.
3. After successful owner deployment, commit the attestation and conditional publication. If the owner head moved, reconcile publication. Never create a second installation to fix a lost catalogue reply. A failed publication means the consumer still lacks a usable export.
4. Before consumption, validate **all** required releases and conditionally insert pending use edges under the current epochs. A failed insert leaves the workload closed. If separate catalogues are involved, keep durable partial claims, finish or safely unwind the preparation, and allow no consumer write until all protections exist.
5. On confirmed attachment mark its edge active. On an uncertain send keep it protected. Clear an unneeded pending edge only after proving non-use. Successful owner releases survive a failed Shop job. Do not remove pending or active edges of other consumers. Retirement fences new attachments first and accounts for external, retained and rollback uses.

## Crash and change matrix

| Fault injection | State on reopen | Required action and count |
|---|---|---|
| Crash before admission commit | No committed work or an uncertain transaction | Reread by transition ID. Zero device sends from an uncommitted record |
| Admission durable, broker reply lost | Existing logical work reference | Redeliver that reference. One claimed operation |
| Worker expires before permit consumption | No send under that worker | Fence it, requalify and use a new eligible worker |
| Process dies after permit consumption but before observable response | Possible send, even if the test stopped just before the socket call | Inspect first. Zero blind retries |
| WAF applied, proof or promotion reply lost | Owner operation protected, Shop has no usable release | Inspect device and catalogue. Publish only once. Zero second WAF installations |
| One peer succeeded, the other cannot be read | Incomplete configuration evidence | Keep the unit open. Zero dependent writes or successful job receipts |
| Receipt recorded twice | Same bytes or contradictory evidence | Identical replay advances one edge once. Contradiction protects the scope and blocks progress |
| Writer changes after qualification | Old attempt is fenced | Inspect previous writer before requalification. Preserve logical names and owner bindings |
| Desired version changes mid-flight | Latest accepted head, old attempts and active binding retained | Reject forward work under the old head. Settle and replan as in [CARS](../cars.md#accuracy-when-intent-moves) |
| Deadline expires during provider inspection | No conclusion about non-delivery | Return a continuation or intervention request. Keep exclusions |
| Storage fails after a remote effect | Last durable attempt is still possibly sent | Stop and recover the original record. No subsequent mutation before inspection |
| Restore reaches a revoked certificate, reassigned address or unknown consumer | Inverse precondition is false or unknown | Block that inverse and its dependencies. Retain serving and recovery references |

### Recovery and deletion

Preserve the original failure separately from any recovery failure. The default local policy stops forward work for the failing root and seeks the last verified boundary within its own authorised scope. Verify the current after-image, original ownership, inverse footprint, rights, consumers and usability of each prior dependency. If an inverse cannot be proved safe, report protected objects and the next required evidence. Never call a broad rollback across combined owner and application plans.

Withdraw service publication before its destination. Use actual reverse edges, cached-client and drain obligations where required, then remove attachments and consumers before providers. A controlled host can impose stronger service holds. A missing inventory row does not prove a release is unused. Final settlement distinguishes successful requested deployment, verified recovery of a previous revision, incomplete recovery and retained rights. Only the first can return `Succeeded` for the new request.
