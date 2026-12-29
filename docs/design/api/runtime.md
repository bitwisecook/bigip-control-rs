# How to run the contracts in different hosts

This page is part of the [design](../workspace.md). The [language manuals](../../../bindings/README.md) describe the functions that are available.

[API conventions](README.md) · [Plan admission](intent.md#admission-and-future-revisions) · [Execution ports](../execution-contracts.md#public-ports) · [Reconciliation](../reconciliation.md)

Select the input, the control and the delivery independently. For example:

- A document that a customer pushes can cause work that site agents pull.
- A controller that polls can call an appliance worker directly.
- An external workflow engine can schedule every transition.

Only an execution host must implement the durable semantics of a write. Pure planning, read-only appliance clients and independent audits do not use a run store.

## Keep work identity when the execution host changes

The [journal](../../glossary.rst#term-Journal) records the authorised work. A direct caller, queue or polling agent delivers the work reference. The worker claims the same identity and stores the result through the execution contract.

<a id="runtime-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The host submits a request ID. The journal stores the admitted run. The worker sends a scoped attempt and verifies its effect.](../../guides/execution-flow.svg)

[Recover an admitted Python run](../async-calls.md#recovering-an-admitted-run) · [Understand worker ports](../execution-contracts.md#public-ports) · [Diagram source](../../guides/execution-flow.dot)

<a id="runtime-worked-example"></a>

In a checkout with the Python binding installed, run the fixture below. It opens the same admitted run through the blocking and asynchronous facades. Both report `committed`.

```bash
python bindings/python/examples/adaptor/durable_run.py
```

## Host levels

| Host | Uses | Owns |
|---|---|---|
| Embedded client | `ObservationSource`, pack semantics and optional planner functions | Lifetime of readers and input values |
| Existing automation system | Validated graph, plan export, evidence and operation contracts | Scheduling, durable state, gates, retries. Also recovery, if it replaces the reducer. |
| External controller | `submit`, `reconcile`, `signal` and `status` | Resource mapping, watches, work scheduling, platform status and deletion obligations |
| Customer execution service | `decide`, execution ports and selected delivery mechanisms | Store, worker placement, deadlines, dispatch and callbacks |
| Site worker | `Worker.handle` or granted operation with a local backend | Local sessions, readiness evidence and reliable transfer of results |

A host that only exports a plan receives no authorisation to write. An external executor can implement the execution contract without the supplied orchestrator. To claim equivalent recovery, it must pass the same conformance cases. They include durable permits and the protection of the inverse. No specific service, broker or database is mandatory.

## Default single process

Compose explicit providers one time. The convenience runner uses these parts:

- direct function calls
- a bounded local ready list
- an injected clock
- optional audit timers
- one local writer for live operation.

The runner can continue to the first wait, return immediately to the host, or wait until the deadline of the caller. No background loop starts when an appliance opens.

Fixture mode uses a disposable store and refuses live writes. A host that can do live writes uses the [durable journal](../execution-contracts.md#local-restart-and-recovery) or an equivalent store. This applies even to an edit of a single pool.

This is the code of a host, not of a program. A program uses the [estate transaction](../layers.md#estate-transactions).

```python
plan = planner.compile(inputs)
preview = planner.preview(plan, observations)
ref = plans.put(plan, refs, retention)
run = host.submit(deployment, desired_revision, ref, approval, request_id)
status = host.reconcile(run.deployment, budget)
```

This example uses the short form of the facade. The facade takes the expected deployment version and the execution mode from the supplied inputs. It validates the candidate and resolves the exact plan and approval. It cannot infer an approval from a preview. `reconcile` returns the next wake. An external scheduler can ignore the runner completely.

## Control from an external scheduler

```text
DecisionInput = run summary and version, immutable plan slice, ready and pending indexes,
    evidence and event pages, supplied time, transition budget, allocated IDs
Decision      = expected versions, transition ID, consumed events and results, record changes,
    claims and reservations, new work or inspection intents, public status delta, wake
Wake          = Ready | At(time) | OnEvent(keys, rescanAt) | Settled
```

1. Load a consistent bounded slice. Before the commit, `decide(input)` can request more pages by snapshot and cursor. A partial slice cannot prove that all dependencies are satisfied.
2. Commit conditionally with the expected versions and the coordinator epoch. If the commit is stale, load again. If the response is lost, look up the transition ID before you propose another transition.
3. Offer the committed work outside the transaction. To supply outcomes, call the ledger or accept equivalent correlated messages. A later `decide` consumes them.
4. Return a bounded status page and a wake. The host schedules the timer or watches the event. A scan for due work recovers lost wake-ups.

More host operations use [scoped signals](../reconciliation.md#public-operations). Every command carries the caller, deployment, run, decision ID and expected revision. A stale signal cannot affect a successor.

| Operation | Effect |
|---|---|
| `pause(scope)` / `resume(scope)` | A pause stops new forward grants. Inspection and the expiry of evidence continue. A resume validates again before it issues more work. |
| `preview_rollback(checkpoint)` | Return a checked reverse candidate, the blockers and the protected resources. Do not change the intent. |
| `request_rollback(checkpoint)` | Admit a permitted target, or request a fresh approval. First reconcile the outstanding effects. |
| `retry_blocked(reason, evidenceRefs)` | Evaluate the blocked condition again. Keep the attempt identity and any consumed permit. |
| `resolve_attempt(attempt, evidenceRefs)` | Append evidence that has a known source, and schedule verification. The statement of an operator alone cannot prove a device effect or exclude a late commit. |
| `supersede(desiredRevision, planRef)` | Register a successor. Get to a safe boundary. Before admission, validate the successor again with the actual state. |
| `changes_since(scope, cursor)` | Return status changes or an explicit gap. A consumer can always continue with a fresh status query. |

The table of [state transitions](../reconciliation.md#state-transitions) gives the expected outcome of each state. While a run waits for approval, it does not keep a worker thread or a broker delivery open.

## Work delivery in either direction

An `Offer` carries the [versioned work reference](../execution-contracts.md#work-identity-and-wire-protocol). The store can be embedded, behind an API, or available through a correlated command service. An agent never uses database credentials. A delivery handle that belongs to one transport stays in the process that receives it.

| Optional operation | Request → result |
|---|---|
| `WorkPublisher.publish` | Route, offer, deadline → accepted with receipt, retry after delay, uncertain or rejected. This is the `Dispatcher` contract. |
| `WorkFeed.poll` | Eligible routes, worker incarnation, available slots, cursor, limit, wait → offers, continuation, retry time or gap |
| `WorkConsumer.receive` | Local subscription, available slots and deadline → offers and local delivery handles |
| `WorkConsumer.extend / settle` | Handle and duration or disposition → confirmed, expired, unknown or unsupported |
| `AgentRegistry.advertise / heartbeat` | Incarnation, supported profiles, scopes, operation versions, slot counts and expiry → accepted restrictions or rejection |
| `FeedbackSink.report` | Immutable result or progress record → stored, duplicate, stale, conflict or retry |
| `FeedbackConsumer.accept` | Authenticated result and delivery handle → record through `finish`, then return disposition |

- **Direct.** Read the committed pending work and call `handle`. The ledger is the recoverable ready list. A publish API is not necessary.
- **Push.** A relay offers references to a queue, a callback or an agent endpoint. A consumer gives each offer to `handle`. A callback can return busy before it accepts an offer. Retry unclaimed work that is due, independently of transport acknowledgements.
- **Pull.** An agent polls a scoped index of pending work and claims an ID from the result. The cursor is only a hint for the traversal. After a timeout or a lost page, read the unclaimed work again. A service can combine the selection and the claim atomically. It must then return the same grant and record the same checks.
- **Mixed.** A push can be only a wake-up to poll. A host can pull results from a durable outbox of the agent. The agent keeps the immutable result until the coordinator acknowledges that it is stored. An empty feed never proves completion.

A host can replace one direction independently. Adapt the retries of the broker to the ledger. When a visibility timeout expires, it can cause another invitation, but it cannot grant a second submission. Results can arrive before progress, or through more than one channel. If a route is rejected, the pending work stays and the host gets an alert.

### Worker decisions

| Command | Required identity and payload | Reply |
|---|---|---|
| `claim` | Work ID, agent incarnation, request ID, expiry and requested lease | Grant with operation, claim epoch, scoped token and expiry, or busy until a time, finished disposition or stale |
| `renew` | Token, request ID and requested expiry | Renewed expiry, stale or revoked |
| `begin_submit` | Token, attempt ID, expected target and role epoch, qualification, baseline and footprint evidence | One recorded permit, or refusal with reason. If the decision is lost, an inspection is necessary. |
| `record_receipt` | Token, attempt ID, native receipt reference, sequence | Stored, identical duplicate, conflict or stale evidence |
| `finish` | Token or authenticated correlated grant reference, result ID, terminal operation outcome and evidence refs | Stored, duplicate, stale or conflict |
| `inspect` | New read work ID, original attempt, approved target and receipt if available | Applied, proved rejected, pending or unresolved, with evidence |

If an agent operates only through messages, use a protected envelope for each request and reply. The envelope contains these items:

- the protocol version, the message kind and the request ID
- the tenant and the route
- the run ID and the work ID
- the incarnation and the expiry
- the typed payload.

These rules apply to the messages:

- Bind a reply to the request ID, the operation and the grant epoch.
- Never put a grant that can be used again in an invitation, a status event or a log.
- If a request ID is used again with different content, that is a conflict.
- A replay of a recorded decision cannot make another permit.
- If an agent cannot determine if a submit decision was consumed, it must yield to an inspection.

For the behaviour after a disconnection, see [agent feedback](../execution-contracts.md#feedback-and-coordination-options).

## Worker backend operations

These methods are the wire form of the [`Source` and `Transactions`](../layers.md#the-parts) ports of the adaptor, for a remote worker, with the checks of a group of devices. They add no other route to a device. All methods take a bound target. The target has an authority, member, writer identity, role epoch, pack version, adaptor version, capability requirements and a deadline. Commands carry references to immutable values. A method that has a live effect must also have the consumed attempt permit, the verified scope and the current protection. A poll for status is a separate read operation.

| Method | Other input | Output |
|---|---|---|
| `discover` | Scope, projection and cursor | Native keys, references, coverage and continuation |
| `observe` | Key, facet and projection | Canonical observation |
| `qualify` | Operation, baseline, inverse, required evidence and conflict scope | Qualification with expiry, effective footprint, protection and inverse support, or named blockers |
| `submit` | Qualified change and direction (forward, inverse or retirement) | Refused, proved unsent, submitted with receipt, or uncertain. An apply is a step of the change, as the [apply cycles](../layers.md#apply-cycles) say. |
| `revoke` | Original attempt ID and receipt references | Proof that the attempt cannot commit, or unresolved |
| `operate` | Sync, save or failover, expected members, approved impact and epochs | Resulting group state, pending task, refusal or uncertainty |
| `resolve` | Original attempt ID and receipt references | Effect classification and evidence, as for `inspect`. It never sends a change. |
| `verify` | Required after-image, members, path and active version | Ready, converging with next check, divergent or unknown |
| `verify_restored` | Saved projection, ownership, member set and permitted revision change | Restoration verdict and the actual revision |
| `drained` | Protected path, old cohort, thresholds, required interval | Drained, active, unknown or failed, with sample scope |

A content reference can point to the bundle of an external tool. `Deployer.predict` must state if all the effects are attributable. A comparison of only the declared objects cannot show a change outside the scope. Thus, the affected authority must have an isolated boundary or independent evidence of change. If this proof is missing, the qualification is limited. `submit`, `inspect`, `verify` and `restore` use the same rules for attempts and receipts.

## Store scaling

Keep one consistency contract for authorisation. An implementation can use more than one index and version.

| Conditional record | Scope of contention |
|---|---|
| Desired revision and successor | Deployment |
| Coordinator grant, plan and phase | Run |
| Gate generation and readiness summary | Stage, group or barrier shard |
| Attempt, result and consumed marker | Work ID |
| Reservation, conflict and relationship epoch | Physical footprint or capacity pool |
| Observation, report or sample | Evidence ID and subject |

These rules apply to results:

- A terminal result atomically updates its work row and puts a wake-up in the queue.
- Do not compare the version of the whole run for each sample.
- Consume terminal results in bounded batches under the coordinator epoch.
- In one transition, mark those results as consumed, and update the affected dependency counts and claims.
- When you clear an older wake, do not lose a concurrent wake. Compare a wake watermark, or keep separate pending events.

These rules apply to a large barrier:

- Pin the membership. For each shard, keep the sets of satisfied, outstanding, invalidated and failed subjects, and the earliest expiry.
- Apply evidence one time for each subject and revision.
- Aggregate only the shards that changed.
- Immediately before exposure, validate the membership, the affected readiness and the freshness again.
- An incomplete shard or a changed epoch blocks activation.

No algorithm can promise an atomic observation across devices. Declare the permitted window for evidence and the failure policy.

The default is exclusion by authority. Finer concurrency must have compatible conflict detection for these items:

- device, authority, folder, key and path
- group operations that overlap
- explicit shared footprints.

Sync domains and traffic groups can overlap. Resolve all the keys that conflict, then admit or refuse them atomically. Partition ordinary work by authority. For an operation that crosses partitions, keep the same conditional admission, or report that this coordination is not supported.
