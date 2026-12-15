# Running the contracts in different hosts

[API conventions](README.md) · [Plan admission](intent.md#admission-and-future-revisions) · [Execution ports](../execution-contracts.md#public-ports) · [Reconciliation](../reconciliation.md)

Choose input, control and delivery independently. A pushed customer document can lead to work pulled by site agents. A polling controller can invoke an appliance worker directly. An external workflow engine can schedule every transition. Only an execution host has to implement durable mutation semantics. Pure planning, read-only appliance clients and independent audits do not need a run store.

## Hosting levels

| Host | Uses | Owns |
|---|---|---|
| Embedded client | `ObservationSource`, pack semantics and optional planner functions | Lifetime of readers and input values |
| Existing automation system | Validated graph, plan export, evidence and operation contracts | Scheduling, durable state, gates, retries and recovery if it replaces the reducer |
| External controller | `submit`, `reconcile`, `signal` and `status` | Resource mapping, watches, work scheduling, platform status and deletion obligations |
| Customer execution service | `decide`, execution ports and chosen delivery mechanisms | Store, worker placement, deadlines, dispatch and callbacks |
| Site worker | `Worker.handle` or granted operation with a local backend | Local sessions, readiness evidence and reliable result handoff |

A host that only exports a plan receives no authorisation to mutate. An external executor can implement the execution contract without the supplied orchestrator. To claim equivalent recovery it must pass the same conformance cases, including durable permits and inverse protection. No requirement to run a particular service, broker or database.

## Default single process

Compose explicit providers once. The convenience runner uses direct function calls, a bounded local ready list, an injected clock, optional audit timers and one local writer for live operation. It can drive to the first wait, return immediately to the host or wait up to the caller's deadline. No background loop starts on opening an appliance. Fixture mode uses a disposable store and refuses live mutations. A live-capable host uses the [durable journal](../execution-contracts.md#local-restart-and-recovery) or an equivalent store even for a single pool edit.

```python
plan = planner.compile(inputs)
preview = planner.preview(plan, observations)
ref = plans.put(plan, refs, retention)
run = host.submit(deployment, desired_revision, ref, approval, request_id)
status = host.reconcile(run.deployment, budget)
```

This is facade shorthand. The facade carries the expected deployment version and execution mode from the supplied inputs, validates the candidate and resolves the exact plan and approval. It cannot infer approval from a preview. `reconcile` returns the next wake. An external scheduler can ignore the runner entirely.

## Control without owning the scheduler

```text
DecisionInput = run summary and version, immutable plan slice, ready and pending indexes,
    evidence and event pages, supplied time, transition budget, allocated IDs
Decision      = expected versions, transition ID, consumed events and results, record changes,
    claims and reservations, new work or inspection intents, public status delta, wake
Wake          = Ready | At(time) | OnEvent(keys, rescanAt) | Settled
```

1. Load a consistent bounded slice. `decide(input)` may request additional pages by snapshot and cursor before committing. A partial slice cannot prove that all dependencies are satisfied.
2. Commit conditionally using the expected versions and coordinator epoch. On a stale commit reload. On a lost response look up the transition ID before proposing another transition.
3. Offer committed work outside the transaction. Supply outcomes by calling the ledger or accepting equivalent correlated messages. A later `decide` consumes them.
4. Return a bounded status page and wake. Scheduling a timer or watching an event belongs to the host. A due scan recovers lost wake-ups.

Additional host operations build on [scoped signals](../reconciliation.md#public-operations). All commands carry caller, deployment, run, decision ID and expected revision. A stale signal cannot affect a successor.

| Operation | Effect |
|---|---|
| `pause(scope)` / `resume(scope)` | Stop new forward grants, continue inspection and evidence expiry. Revalidate before issuing more work. |
| `preview_rollback(checkpoint)` | Return a checked reverse candidate, blockers and protected resources without changing intent. |
| `request_rollback(checkpoint)` | Admit a permitted target or request a fresh approval. Reconcile outstanding effects first. |
| `retry_blocked(reason, evidenceRefs)` | Re-evaluate the blocked condition. Preserve attempt identity and any consumed permit. |
| `resolve_attempt(attempt, evidenceRefs)` | Append attributable evidence and schedule verification. An operator assertion alone cannot prove a device effect or rule out a late commit. |
| `supersede(desiredRevision, planRef)` | Register a successor. Reach a safe boundary and revalidate it against actual state before admission. |
| `changes_since(scope, cursor)` | Return status changes or an explicit gap. Consumers can always resume with a fresh status query. |

The expected outcome of each state is defined in [state transitions](../reconciliation.md#state-transitions). Waiting for approval never requires keeping a worker thread or a broker delivery open.

## Deliver work in either direction

An `Offer` carries the [versioned work reference](../execution-contracts.md#work-identity-and-wire-protocol). The store can be embedded, behind an API or exposed through a correlated command service. Agents never require database credentials. A transport-specific delivery handle stays in the receiving process.

| Optional operation | Request → result |
|---|---|
| `WorkPublisher.publish` | Route, offer, deadline → accepted with receipt, retry after delay, uncertain or rejected. This is the existing `Dispatcher` contract. |
| `WorkFeed.poll` | Eligible routes, worker incarnation, available slots, cursor, limit, wait → offers, continuation, retry time or gap |
| `WorkConsumer.receive` | Local subscription, available slots and deadline → offers and local delivery handles |
| `WorkConsumer.extend / settle` | Handle and duration or disposition → confirmed, expired, unknown or unsupported |
| `AgentRegistry.advertise / heartbeat` | Incarnation, supported profiles, scopes, operation versions, slot counts and expiry → accepted restrictions or rejection |
| `FeedbackSink.report` | Immutable result or progress record → stored, duplicate, stale, conflict or retry |
| `FeedbackConsumer.accept` | Authenticated result and delivery handle → record through `finish`, then return disposition |

- **Direct.** Read committed pending work and call `handle`. The ledger plays the role of the recoverable ready list. No publish API is required.
- **Push.** A relay offers references to a queue, callback or agent endpoint. A consumer passes each offer to `handle`. A callback can return busy before accepting an offer. Retry due unclaimed work independently of transport acknowledgements.
- **Pull.** An agent polls a scoped index of pending work and claims a returned ID. The cursor is a traversal hint. Revisit unclaimed work after timeout or a lost page. A service may combine selection and claim atomically if it returns the same grant and records the same checks.
- **Mixed.** A push can be just a wake-up to poll. A host may pull results from a durable agent outbox. The agent retains the immutable result until the coordinator acknowledges storage. Never infer completion from an empty feed.

A host can replace one direction independently. Adapt broker retries to the ledger. An expired visibility timeout can cause another invitation, and cannot grant a second submission. Results can arrive before progress or through several channels. A rejected route retains pending work and alerts the host.

### Worker decisions

| Command | Required identity and payload | Reply |
|---|---|---|
| `claim` | Work ID, agent incarnation, request ID, expiry and requested lease | Grant with operation, claim epoch, scoped token and expiry, busy until, finished disposition or stale |
| `renew` | Token, request ID and requested expiry | Renewed expiry, stale or revoked |
| `begin_submit` | Token, attempt ID, expected binding and role epoch, qualification, baseline and footprint evidence | One recorded permit or refusal with reason. A lost decision requires inspection. |
| `record_receipt` | Token, attempt ID, native receipt reference, sequence | Stored, identical duplicate, conflict or stale evidence |
| `finish` | Token or authenticated correlated grant reference, result ID, terminal operation outcome and evidence refs | Stored, duplicate, stale or conflict |
| `inspect` | New read work ID, original attempt, approved binding and receipt if available | Applied, proved rejected, still pending or unresolved with supporting evidence |

For messaging-only operation use a protected request/reply envelope with protocol version, message kind, request ID, tenant, route, run and work IDs, incarnation, expiry and typed payload. Bind replies to the request ID, operation and grant epoch. Never include a reusable grant in an invitation, status event or log. A repeated request ID with different content conflicts. Replaying a recorded decision cannot mint an additional permit. If the agent cannot determine whether a submit decision was consumed it must yield to inspection. See [agent feedback](../execution-contracts.md#feedback-and-coordination-options) for disconnection behaviour.

## Worker backend operations

All methods take a bound target with authority, member, writer identity, role epoch, pack and adapter versions, capability requirements and deadline. Commands carry immutable value references. Live effect methods also require the consumed attempt permit, verified scope and current protection. Status polling is a separate read operation.

| Method | Additional input | Output |
|---|---|---|
| `discover` | Scope, projection and cursor | Native keys, references, coverage and continuation |
| `observe` | Key, facet and projection | Canonical observation |
| `qualify` | Operation, baseline, inverse, required evidence and conflict scope | Qualification with expiry, effective footprint, protection and inverse support, or named blockers |
| `submit` | Qualified change and direction (forward, inverse or retirement) | Refused, proved unsent, submitted with receipt, or uncertain |
| `apply_policy` | Stored revision, required active revision and session policy | Active evidence, pending task, refusal or uncertainty |
| `operate` | Sync, save or failover, expected members, approved impact and epochs | Resulting group state, pending task, refusal or uncertainty |
| `inspect_attempt` | Original attempt ID and receipt references | Effect classification and evidence as above |
| `verify` | Required after-image, members, path and active version | Ready, converging with next check, divergent or unknown |
| `verify_restored` | Saved projection, ownership, member set and permitted revision change | Restoration verdict plus actual revision |
| `drained` | Protected path, old cohort, thresholds, required interval | Drained, active, unknown or failed with sample scope |

A content reference can point to an external tool's bundle. `Deployer.predict` must state whether all effects are attributable. Comparing only the declared objects cannot reveal an out-of-scope change. Require an isolated boundary or independent change evidence for the affected authority. Missing proof limits qualification. `submit`, `inspect`, `verify` and `restore` use the same attempt and receipt rules.

## Store scaling

Keep one consistency contract for authorisation. It can be implemented with several indexes and versions.

| Conditional record | Scope of contention |
|---|---|
| Desired revision and successor | Deployment |
| Coordinator grant, plan and phase | Run |
| Gate generation and readiness summary | Stage, group or barrier shard |
| Attempt, result and consumed marker | Work ID |
| Reservation, conflict and relationship epoch | Physical footprint or capacity pool |
| Observation, report or sample | Evidence ID and subject |

A terminal result atomically updates its work row and enqueues a wake-up. Avoid comparing the whole run version on every sample. Consume terminal results in bounded batches under the coordinator epoch. In one transition mark those results consumed and update the affected dependency counts and claims. Do not lose a concurrent wake when clearing an older one. Compare a wake watermark or keep separate pending events.

For a large barrier, pin membership and maintain per-shard satisfied, outstanding, invalidated and failed sets plus earliest expiry. Apply evidence once per subject and revision. Aggregate changed shards only. Revalidate membership, affected readiness and freshness immediately before exposure. An incomplete shard or a changed epoch blocks activation. No algorithm can promise an atomic cross-device observation. Declare the permitted evidence window and failure policy.

Default to authority exclusion. Finer concurrency needs compatible conflict detection for device, authority, folder, key and path, plus overlapping group operations and explicit shared footprints. Sync domains and traffic groups may overlap. Resolve all conflicting keys and atomically admit or refuse them. Partition ordinary work by authority. Preserve the same conditional admission for operations crossing partitions or report that coordination as unsupported.
