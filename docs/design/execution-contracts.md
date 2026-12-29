# Execution contracts for stores, queues and workers

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and bindings](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Host API](reconciliation.md)

A host selects [direct invocation, push, pull or a mixture](api/runtime.md#work-delivery-in-either-direction). The work goes through these steps:

1. The orchestrator durably records the next authorised operation.
2. A queue delivers a reference to that operation. Alternatively, an agent polls a scoped feed and reads committed offers directly.
3. The worker claims the reference, does the scoped operation and records the result.
4. The host polls for the result or receives a wake-up.

To connect a queue, a customer implements one publish operation and connects a consumer to the worker entry point. An acknowledgement from a broker proves delivery only.

## Follow an admitted operation across processes

The orchestrator records the decision. A delivery channel moves the work reference. The worker claims it, sends a scoped [attempt](../glossary.rst#term-Attempt) and records verification evidence. A caller that loses its wait can resume through the journal.

<a id="execution-contracts-flow-diagram"></a>

<!-- diagram: linked execution-flow -->

![The host submits a request ID. The journal stores the admitted run. The worker sends a scoped attempt and verifies its effect.](../guides/execution-flow.svg)

[Recover an admitted Python run](async-calls.md#recovering-an-admitted-run) · [Select a host runner](api/runtime.md) · [Diagram source](../guides/execution-flow.dot)

<a id="execution-contracts-worked-example"></a>

In a checkout with the Python binding installed, run the fixture below. It opens the same admitted run through the blocking and asynchronous facades. Both report `committed`.

```bash
python bindings/python/examples/adaptor/durable_run.py
```

## Separate orchestrator and agent processes

The customer runs an orchestrator service and any number of agents. The service can operate fully from intent, policy, inventory and returned evidence. Only agents must have network paths and credentials for the devices that they manage.

An agent contains the selected managed adaptors, drivers and transports. It can be one of these:

- a process that runs for a long time
- a job handler in an existing worker
- a local service that such a handler calls

```mermaid
sequenceDiagram
    participant O as Orchestrator and relay
    participant L as Execution ledger
    participant Q as Customer work queue
    participant A as Site agent
    participant B as BIG-IP
    participant F as Feedback receiver
    O->>L: Commit authorised intent and outbox record
    O->>Q: Publish work reference
    Q->>A: Deliver work reference
    A->>L: Claim and resolve the scoped request
    L-->>A: Grant, bound target and operation
    A-->>F: Progress or readiness evidence
    opt Qualified mutation
        A->>L: Record attempt and consume submit permit
        L-->>A: Authorisation for this attempt
    end
    A->>B: Execute through local adaptor and driver
    B-->>A: Observation or receipt
    A->>F: Submit correlated result
    F->>L: Persist result and wake-up
    F-->>A: Confirm durable receipt
    A-->>Q: Acknowledge where supported
    O->>L: Read result and decide next action
```

The diagram shows logical exchanges. A mutation is a write to a device. The execution ledger records work, claims, attempts and results. The orchestrator can own the ledger as a service.

A remote agent uses only the public worker protocol. It never has to have direct access to the database, and it never has to have the full deployment plan. The feedback receiver can run separately. It can continue to accept results while the planner restarts.

### Agent protocol

| Message or operation | Direction | Necessary information and effect |
|---|---|---|
| `advertise` / `heartbeat` | Agent to registry | Agent and process incarnation IDs, supported schema and operation versions, reachable scopes, driver capabilities, available slots, health and expiry. Static registration is also possible. |
| `work_available` | Relay to eligible agent pool | Opaque reference and configured route. One eligible consumer claims a work item. The operations for different peers have different work IDs. |
| `claim` / `renew` / `begin_submit` | Agent to ledger and back | Correlated command and decision. They are bound to the authenticated agent incarnation, work ID, request ID, expiry and epoch. The same admission checks apply to local calls and remote messages. |
| `progress` | Agent to feedback receiver | Work ID, agent incarnation, claim epoch, monotonic sequence, phase, timestamp and optional evidence reference. Progress messages can be combined. Progress cannot satisfy a gate or extend a lease. |
| `work_result` / `result_stored` | Agent to feedback receiver and back | The immutable terminal outcome for this work, then its durable acceptance or a duplicate, stale or conflict disposition. If the confirmation is lost, send the identical result again. |
| `cancel_requested` | Coordinator to agent | Advisory wake-up to read the ledger again. The revocation of work that did not start is durable. A consumed permit must have an inspection, even after cancellation. |

**Eligibility.** Use the authenticated identity of the agent and the administrative list of permitted routes to limit the eligible authorities. An advertisement can make the permitted set of targets smaller. It cannot make the set larger. Bind each target to a permitted agent pool, an operation schema, an adaptor version and a compatible driver profile. Select one eligible agent for each work item.

**Backlogs.** If necessary, give separate backlogs and quotas to verification that is sensitive to latency, to long collections and to bulk deployment.

**Shutdown.** When an agent stops, it must claim no more work. It must complete or report its active work. The ledger recovers the attempts that the agent did not complete. If a heartbeat is lost, the agent gets no new work.

### Feedback and coordination options

**Connected agents** can call a scoped ledger endpoint for grants and results. The work queue carries invitations. The durable commit of a result wakes the orchestrator. Periodic scans recover a wake-up that was lost.

**Messaging-only agents** can carry the same control requests, grants and results through separate request and reply destinations.

- A service on the side of the coordinator serialises the claims against the ledger.
- Use an authenticated control channel for protected operation data. Keep credentials at the agent.
- Correlate each reply by its message ID and the process incarnation that sent the message. A message ID is of one exchange on the channel. It is not the request ID, which is the key of a submission.
- A duplicate grant cannot create another permit.
- If an agent restarts or loses its submit decision, it must ask for an inspection before any other write.

**Agents with intermittent connectivity** must have a durable local outbox for results, or a reply channel with durable confirmation.

- Store the original outcome and send it again until it is accepted.
- If the agent cannot reach the authority that grants execution rights, it must not start new writes.
- A local timeout or a disconnected session cannot establish the outcome on the remote side.

A customer can implement the messaging ports in another language:

| Port | Maps to |
|---|---|
| `WorkConsumer.receive` | An envelope and an opaque delivery handle |
| `settle` | The completion mechanisms that the broker has |
| `FeedbackSink.report` | Durable submission of a result |

Broker handles are local to the consumer. Store the domain IDs independently. A customer can replace either channel and does not have to change the state machine.

## Exclusion between onboarding and workload writers

The file store acquires authority locks and checks pending runs, ConfigSync pushes and estate reservations within its journal. The executor fixture `an_unsettled_device_run_holds_its_footprint_after_reopening_the_journal` exercises a competing workload after an onboarding process stops with a recorded possible submission. A reopened copy of the same journal blocks the workload. An independent journal admits it, even with the same authority and request ID. Use one journal for Terraform, Ansible and other cooperating executors that can mutate the same authority. Each execution path must resolve the appliance to the same configured authority. Use a filesystem that supports the journal's advisory locks. During a device-wide write, direct appliance writers also need to be excluded by operational controls.

A shared authority service for independent journals needs to admit both the onboarding writer and every competing workload or device writer. Bind each reservation to the canonical appliance identity, conflict footprint, journal namespace and run ID. For ConfigSync and estate group reservations, acquire all affected authorities in a stable order. Correlate an exception for an authorised estate participant with its originating journal and participant ID. Separate journals can independently generate identical run IDs.

Hold the authority through fresh qualification and record a durable reservation before granting permission to send. Keep that reservation until readback settles the possible submission or proves that the operation was refused. A worker exit or lease expiry may transfer recovery to another worker, while the conflict reservation persists. If the authority service cannot confirm reservation ownership, refuse submission and recover the original attempt using the existing receipt. Cutover requires quiescing existing writers and importing or settling outstanding reservations before authorising any new writes.

The REST session broker authenticates individual exchanges. It has no transaction identity or durable receipt and other carriers can reach the same appliance. A shared lock directory would cover overlapping processes but would lose the conflict footprint on exit unless it also registered durable reservations. Enforcing the authority service against direct REST, tmsh and GUI writers requires controlling write access at the appliance or routing those writers through a common authority. The current executor does not supply that enforcement.

| Customer integration | Suggested mapping | Responsibility for recovery |
|---|---|---|
| Resque | A registered job class takes the JSON-compatible work reference as its argument. Its handler calls the local agent. Report through the ledger endpoint or a separate result job. | A job retry is a new delivery of the same ID. Recover a lost or failed job from the outstanding work in the ledger. [Resque job format](https://github.com/resque/resque#persistence) |
| RabbitMQ | Route work to agent pools by destination. Use publisher confirms with routing checks, and manual consumer acknowledgements. Supply a separate route or endpoint for results. | Confirm and deduplicate each direction independently. A publisher confirm cannot prove that the agent completed the work. [RabbitMQ acknowledgement semantics](https://www.rabbitmq.com/docs/confirms) |
| Kafka | Publish the work reference to one topic for each route, with the work ID as the key and `acks=all`. Consume with a share group. It acknowledges each record separately and can have more agents than partitions. Use a second topic or the ledger endpoint for results. | See [Kafka](#kafka). [Share group semantics](https://kafka.apache.org/42/design/design/) |
| ZeroMQ | Use a routed request/reply pattern with explicit correlation, readiness, bounded in-flight requests and heartbeat timeouts. | Keep the authoritative pending work in the ledger. After a new connection, offer the references that are not resolved again. Store results until they are confirmed. [ZeroMQ reliability patterns](https://zguide.zeromq.org/docs/chapter4/) |

These mappings are for external integrations. The host owns the broker clients, agent daemons, deployment manifests and queue settings. An adaptor must declare if it supports acknowledgements, delayed redelivery, durable handoff and bounded intake. If a receive operation removes the message from the queue, a crash after delivery loses the message. The scan of outstanding work recovers it. For a transient channel, the completion of a local send is only a hint that delivery occurred.

#### Kafka

Kafka can be the work queue, the result channel or both. The ledger stays the record of the work that is authorised and completed. Never replay a topic to build that state again.

**Share groups** are the best Kafka mechanism for this work. They are ready for production from Kafka 4.2. By default, the broker locks a record for 30 seconds. Unless you configure another limit, the broker limits the lock to one minute. There are two ways to do long work:

- Renew the lock during the work.
- Acknowledge the record after the ledger claim is durable. The scan of outstanding work then recovers a crash.

**Delivery limits.** By default, a share group stops delivery of a record after five tries. The scan publishes the same work ID again as a new record. Reject a malformed record. Release a record that the agent cannot take at that time.

**Consumer groups** operate with older clusters. A committed offset also covers every earlier record in that partition. Thus one slow job delays the jobs after it. An agent that exceeds `max.poll.interval.ms` loses its partitions, and the work is delivered again. Use this sequence:

1. Commit the claim to the ledger.
2. Commit the offset.
3. Run the operation outside the polling loop.

**Order.** Do not use the order in a partition to protect a device. Ledger claims and fences protect the device for any order of records.

**Transactions.** A Kafka transaction covers Kafka topics. It cannot include the ledger or a BIG-IP. Thus the outbox and the checks for duplicates are still necessary.

**Retention.** Keep records for at least the longest agent outage that you expect. The ledger offers older work again.

Kafka can also carry evidence, inventory changes and wake-ups to the host. These are inputs with a source and a revision. They cannot authorise work.

## Public ports

These signatures specify responsibilities and outcomes. They do not depend on an SDK or a broker.

- Implementations must support explicit deadlines, cancellation and bounded pages.
- A native asynchronous adaptor can return futures.
- Use owned, versioned values at process boundaries.
- The worker builds borrowed Rust values, such as the views of a draft, again in its own process.

| Interface | Operation | Semantics |
|---|---|---|
| `RunStore` | `load(key, cursor, limit) → Snapshot` | Return a consistent version, immutable plan reference, release and stage checkpoints, claims, pending input events, results and wake condition. All pages have the same snapshot version. If they do not, load again. |
| `RunStore` | `commit(expected_version, coordinator_epoch, transition_id, changes) → CommitReceipt` | In one atomic operation, compare the ownership and version and record the transition. Also consume events, update claims and reservations, append work and advance the checkpoint. If an identical transition is already committed, return its receipt. |
| `RunStore` | `append_event(key, event_id, expected_scope, event) → EventReceipt` | Deduplicate changes of desired state, scoped decisions and evidence. If the same ID has different content, report a conflict. |
| `RunStore` | `due(now, cursor, limit) → DeploymentKeys` | Find due timers, missed notifications and abandoned runs. More than one scanner can return the same key. |
| `Coordination` | `acquire / renew / release(scope, holder, epoch, ttl) → Grant` | Issue monotonic fencing epochs in the time domain of the store. Keep renewable process leases separate from persistent resource claims. A related commit must have the current grant. |
| `Outbox` | `ready(now, cursor, limit) → Deliveries`, `record_delivery(id, outcome, next_at)` | List committed work and record delivery hints. A lost publish result can cause redelivery. A stale delivery update cannot move a claimed or completed operation back to an earlier state. |
| `Dispatcher` | `publish(route, envelope, deadline) → Accepted(receipt) / Retry(after) / Uncertain / Rejected(reason)` | Put the work in a queue or hand it off directly. Keep the work identity. Supply backpressure, and distinguish temporary outages from invalid routes. |
| `WorkLedger` | `claim(work_id, worker, ttl) → Granted / Busy / Finished / Stale` | In one atomic operation, compare the tenant, worker permission, plan, target binding, current claims, deadline and execution state. Return a scoped operation and a claim token only on success. |
| `WorkLedger` | `renew(token)`, `begin_submit(token, attempt_id, evidence)`, `record_receipt(token, receipt)` | Keep ownership and record the single-use submission boundary. Record the identity of a device transaction immediately after it is known. |
| `WorkLedger` | `finish(token, result_id, result) → Stored / Duplicate / Stale / Conflict` | Durably record the result and a wake-up in one commit. The commit is conditional on the exact work and attempt. The ledger can keep a stale report as evidence for recovery. |
| `Worker` | `handle(envelope, ledger, providers, deadline) → DeliveryDisposition` | Claim the work, resolve the protected inputs, do the admitted work and record its result. Return acknowledge, retry later or quarantine. |
| [`AuthorityBackend`](api/runtime.md#worker-backend-operations) | `discover / observe / qualify / submit / revoke / resolve / operate / verify / verify_restored / drained` | The wire form of the `Source` and `Transactions` ports. Run one operation on the verified target. `operate` includes sync, save and failover. Return typed evidence and the certainty of delivery. |
| `Deployer` | `predict / submit / inspect / verify / restore` | Change the declared footprint of one [bundle](planning.md#bundles) through an external tool. Return the task ID of the tool as the receipt. |
| `ActionProvider` | `run / inspect / undo` | Do an external action one time for each attempt ID. Declare if `undo` is supported. |
| `OwnershipProvider` | `read / claim / relinquish` | Return [ownership evidence](naming.md#ownership), or a claim to commit with the related transition. |
| [`AllocationProvider`](api/intent.md#allocations-outside-the-journal) | `candidates / reserve / inspect / renew / commit / release` | Do one change for each operation ID and expected epoch. Return the status, the epoch and the expiry. `unknown` holds the dependent work. |
| `EvidenceProvider` | `sample(query, window, scope) → Evidence` | Report the subject, scope, source, value and units, sample window, freshness, completeness and provenance. Missing mandatory data holds the gate. |
| [`CredentialProvider`](api/operations.md#secrets-and-sessions) | `resolve(target, purpose, deadline) → ScopedSession or CredentialGrant` | Resolve credentials that are local to the worker, for the admitted target and operation. Limit their life to the authorised exchange or session. |

A provider can supply one transactional implementation of all the store ports. A remote worker can use an authenticated ledger service with access only to its own route. The interfaces are independent integration points, **with one consistency boundary for authorisation and progress**. Separate databases must have an equivalent atomic protocol. A queue alone cannot satisfy that contract.

### Durable records

| Record | Necessary contents |
|---|---|
| Deployment | Owner and scope, current desired version and digest, active run, queued successor, status version, next wake |
| Run | Immutable references to inputs and plan, exact schema and plugin versions, execution mode, approval records, claim set, original failure, retained revisions |
| Release | Stage sequence, current stage and last verified stage, actual allocations for each scope, gate generations and consumed decisions, rollback target and protected cohorts |
| Name binding | Deployment, logical ID, authority, native key, name source, rule version, adoption actor and approval, observed revision |
| Ownership claim | Native key, owner deployment and logical ID, lifecycle or content scope, approval, evidence and revision. It persists independently of execution claims. |
| Step | Stable step ID, step kind, reversibility, prerequisites, bound target, authority and writer, operation and inverse. References to the before-image and the observed after-image. State, evidence and issue times. |
| Work | Immutable request, outbox metadata, claim, attempt state, device receipt, terminal result and consumed marker |
| Run resource claims | Write footprint, ownership claim revisions, canonical conflict keys, logical owner, run, epoch, capacity reservations, protected resource references and release conditions |

Use [separate conditional records](api/runtime.md#store-scaling) for work, evidence and run transitions.

- Store a plan one time. Refer to immutable content by its digest, and compare the digest when you load the content.
- Write durable blobs before you commit a reference to them.
- In a checkpoint, write only the changed rows and a versioned summary of the run.
- For a large plan, you can write immutable chunks first. Then publish the manifest and the pointer to the ready set in one atomic operation. A staged plan that is incomplete cannot issue work.
- It must be possible to build a consistent snapshot again at the committed version.

Obey the [artefact and evidence contract](api/operations.md#artefacts-and-evidence) for content in external storage. Use authenticated storage with access control for desired values, before-images and worker evidence.

The supplied local store must keep encrypted checkpoints and authority claims. A customer store must give the same observable guarantees. One of these guarantees is failure when a key is not available or a schema is not compatible.

Define limits for the size of objects, results and checkpoints. Reject inputs that are too large before you commit work that depends on them.

### Local restart and recovery

Live writes must have a durable store, also for direct delivery to one worker. Use the local journal, or a customer store that gives the same guarantees. An in-memory store supports only rehearsal with fixtures.

At admission, make sure that the store is durable. Do this again before you grant a live submit permit. Discovery and offline preview do not use a journal.

The local journal follows these rules:

- It admits one writer process for each store.
- A successful commit survives a restart of the process and of the machine, on the declared filesystem.
- The plan, claims, baseline, inverse and pending work must be in the journal before execution is permitted.
- It acknowledges `begin_submit` only after the attempt and the consumed permit are durable. If the acknowledgement is lost, an inspection is necessary.
- When it opens again, it examines the store identity, schema, integrity, referenced blobs and keys before it grants work.
- It recovers the last complete commit and rejects ambiguous or missing state.
- It never initialises an empty store over a journal that it cannot read.

If you write your own store, test these rules. Use a real journal, a fixture authority that survives worker restarts, and a new process for each recovery. Stop the process at each boundary, in forward operations and in inverse operations.

| Stop point | Necessary result after restart |
|---|---|
| Before the commit of work | No worker sees the intent that was not committed. |
| After the commit of work, before the permit is consumed | Recover the original work ID. Validate the claim, writer and baseline again. |
| After the permit is consumed, even before a receipt exists | Inspect the recorded attempt. If a late commit is still possible, hold. |
| After the device commit, before the result is saved | Verify the effect against the stored intent and evidence. Do not submit it again. |
| After the result is saved, before the stage advances | Consume the result one time. Keep the gate generation and the last verified split. |
| During compensation | Resume with the same rollback target and protected dependencies. Keep the original failure visible. |

Also try a second writer, a durable commit that fails, a key that is not available, and a damaged checkpoint. None of these can authorise new work. After access is restored, compare the claims, submission counts, device values and verified allocation with those of an uninterrupted run. Do this when it is possible to prove the outcome. When it is not possible, the status must explicitly show that the outcome is unresolved.

## Work identity and wire protocol

An opaque work ID is allocated one time, in the transition that creates the work item. Bind it to this tuple and make sure that the tuple is unique:

- tenant
- run
- plan digest
- stage
- scope
- step
- operation
- direction
- occurrence

A repeated broker delivery carries the same work ID. A new measurement, verification poll, recovery inspection or inverse is different work. A physical submission has a separate attempt ID. Redelivery cannot create a new submission permit.

The v1 delivery envelope is a UTF-8 JSON object. The example uses opaque IDs. The route comes from the committed target.

```json
{
  "version": 1,
  "kind": "work_available",
  "tenant": "payments",
  "run_id": "run-72",
  "work_id": "work-148",
  "route": "west-edge",
  "trace_id": "trace-29"
}
```

All fields except `trace_id` are mandatory. The trace value in the example is an opaque correlation hint. For distributed tracing, use [separate carrier metadata](api/operations.md#telemetry-without-coupling).

The envelope is only a hint for a lookup:

- Authorise the caller. Compare its tenant, route and run with the ledger.
- Resolve device endpoints, operations and credentials from trusted targets.
- Do not depend on the order of the broker for correct operation.
- Keep secrets, shell commands, before-images and writable destinations out of the payload.

The claimed request contains these items:

- the identity tuple
- the operation schema
- the target and member ID
- the binding revision
- the observed role epoch
- the reference to the expected baseline
- the desired reference or the inverse reference
- evidence requirements
- the logical claim epoch
- the deadline
- capability requirements

Return a claim token with a scope of this work and this worker. The single-use authorisation to submit is a separate record.

| Operation | Necessary outcome |
|---|---|
| Observe | Present, absent, versioned absent or unknown, with coverage and source identity |
| Qualify | Forward and inverse support, writer and build evidence, baseline and commit protection, or explicit refusal |
| Submit / compensate / retire | Refused before effect, provably unsent, submitted with receipt, or uncertain. After any possible effect, do an authoritative inspection. |
| Apply policy | Active version matches, still in progress, refused, or uncertain. Report the stored and active versions separately. |
| Sync / save / fail over | Completed with the resulting group state and role epoch, refused, still converging, or uncertain |
| Deploy bundle | Completed, refused, still in progress or uncertain, with the receipt of the tool and the differences from the predicted footprint |
| External action | Completed, refused, still in progress or uncertain, with the receipt of the provider |
| Inspect attempt | Proven committed, proven rejected or aborted, still pending, or unresolved. Include supporting references and current readback. |
| Verify / verify restored | Matches and ready, converging with retry time, diverged, or unknown. Include member, path and revision evidence. |
| Drain / measure | Complete, still active, unknown or failed, with sample scope and observation window |

### One outcome

The results above use the words of each operation. For a submission and its inspection, each maps to one [`Outcome`](layers.md#the-parts). The wire form uses these words, and `delivery` uses the words of the [errors](errors.md#structured-fields): `not-sent`, `maybe-delivered` or `answered`.

| Result of the worker | `outcome` on the wire | `Outcome` |
|---|---|---|
| Refused before effect, or proven rejected by the device | `refused` | `Refused` |
| Provably unsent, aborted before the commit, revoked, or stale | `not-committed` | `NotCommitted`, with its cause |
| Proven committed by this attempt, or by an earlier attempt of the same run | `committed` | `Committed`, with the attempt |
| Proven committed by an attempt of a different run | `lost-race` | `LostRace` |
| Not committed by this run, and the desired state is there | `satisfied` | `Satisfied` |
| Submitted with a receipt, still pending, uncertain or unresolved | `in-doubt` | `InDoubt`, with the receipt |

The ledger stores a result against the work record. An optional notification of the result carries its ID and version. If a customer uses a reply queue, its consumer writes through `finish` and deduplicates before it acknowledges the reply. A worker must durably hand off the result before it acknowledges the original delivery. This is a minimal stored result of a submission:

```json
{
  "version": 1,
  "kind": "work_result",
  "tenant": "payments",
  "run_id": "run-72",
  "work_id": "work-148",
  "result_id": "result-211",
  "operation": "submit",
  "attempt_id": "attempt-7",
  "writer_id": "edge-west-b",
  "target_revision": "target-14",
  "claim_epoch": "38",
  "delivery": "maybe-delivered",
  "outcome": "in-doubt",
  "evidence_ref": "evidence-48",
  "reason_code": "response_lost"
}
```

These rules apply to results:

- Use a tagged outcome with fields for the specific operation.
- Attempt IDs are mandatory for writes and for their inspections.
- Return safe reason codes and retry hints. For large or sensitive evidence, return references.
- Compare the returned writer, operation, target, claim and attempt with the ledger.
- Store an identical repeated result one time.
- Results that conflict put the operation in quarantine and start reconciliation.
- Late reports from retired epochs cannot advance progress.

These rules apply to versions and messages:

- At admission, record the supported major wire version and the operation schemas.
- Ignore only optional diagnostic fields that were added.
- Before execution, reject unknown versions, unknown required capabilities, unknown command variants, duplicate JSON keys and incompatible shapes.
- Use strings for opaque IDs, and for counters that can exceed the exact integer range of a language.
- Set limits for message sizes.
- Keep the deduplication records until the configured period for redelivery and recovery ends.
- If a work record is expired or missing, always refuse the work.

## Delivery and recovery

1. **Commit the intent.**
   - The coordinator takes a short lease on a deployment and calculates a transition.
   - In one store transaction, it conditionally stores the inputs, claims, step state and pending work.
   - If the response of the store is lost, use the transition ID to find the result before you continue.
   - A storage failure stops new authorisations.
2. **Offer the work.**
   - Make pending work available to a direct dispatcher or a pull feed.
   - For push, scan the outbox and publish outside the transaction.
   - If due work has no claim, offer it again with the same ID. Do this even if a broker accepted an earlier offer.
   - Limit the retries, use backoff with jitter and report the age of the queue.
   - A permanent rejection blocks the route and alerts the host.
   - A delayed message or a dead-letter message keeps its ledger state.
3. **Claim the work.**
   - Authorise the worker and make sure that the work can still run.
   - The delivery of completed or revoked work causes no effect. If another worker holds the claim, try again later.
   - If a lease expires before submission, another worker can claim the work with a higher epoch.
   - Limit the work in flight to the configured budgets for each route and each device.
4. **Fence the submission.**
   - Examine the writer identity, role, baseline, capability and deadline again.
   - `begin_submit` consumes the permit and stores the attempt before anything is sent. Only the worker that consumed the permit can submit, and only one time.
   - If the acknowledgement of this transition is lost, start an inspection.
   - Where the device supports it, record the device transaction ID before any later commit.
   - Every qualified write must have concurrency protection on the device. The only exception is the exclusive footprint policy that this section describes below.
5. **Record and acknowledge.**
   - Save the result and the wake-up before you acknowledge the delivery.
   - If the result cannot be stored, try to record the same result again, or recover by inspection.
   - A lost acknowledgement causes a duplicate claim. That claim returns the saved disposition.
   - Only the reducer consumes results and advances the deployment.
6. **Verify.**
   - Resolve the uncertainty of delivery.
   - Verify the authoritative state of the object, its ownership, the convergence of the members and the readiness.
   - Progress is possible only with the expected evidence.
   - Compensation uses the same protocol, with its own operation ID, expected after-image and inverse.

### Leases, claims and fences

Three mechanisms protect different things:

| Mechanism | Function |
|---|---|
| Process lease | Controls which process can update the store |
| Durable resource claim | Controls which deployment can work on a resource |
| Device fence | Protects the object at commit |

The timeout of a lease cannot prove that an earlier worker stopped. It also cannot prove that a native transaction failed. Keep resource claims through every uncertain effect. A replacement coordinator takes control of the same run with a higher epoch and inspects the outstanding attempts.

Issue a write again only when all these conditions are true:

- There is proof that the device did not commit the former attempt.
- A late commit from the former attempt is excluded.
- After that proof, there was a new qualification.

One exception: a new attempt with the same device fence, which is the same conflict key and the same baseline. The fence excludes a second commit, so the new attempt can start before the proof. The store keeps both attempts as unresolved until the record of the fence shows the winner. Then the loser is revoked.

If one condition is not true, and the exception does not apply, hold for reconciliation. A backend that cannot enforce this exclusion is eligible only for reads and rehearsal, unless the exclusive footprint policy covers it.

**Conflict keys.** Derive conflict keys from the [physical write footprint](naming.md#shared-writes). An operation on a full object conflicts with all entry operations on that key, for all adaptors and queues. Use common exclusion for the full object, unless every writer that takes part supports compatible fences at a finer level. Examine the ownership revisions at admission and at submission. When a run releases its claim, ownership does not change.

**Native workload creation.** A checked native workload reserves the name of
each managed object it will create in an atomic fenced transaction. The
reservation goes in the same journal before submission, blocks writes and
adoption from other runs, and stays pending through an uncertain outcome.
An attributed commit confirms the claim. A conclusive outcome without a
create releases the reservation. An inverse that deletes the object releases
only the automatic claim attributed to the original run. Existing objects
can acquire a claim through explicit adoption.

**Engine instances.** A classic iApp service and an iApps LX block have no
device fence, so a run reserves no name before it sends a create. The claim is
recorded when the create settles as committed, also in a recovery, and it goes
when the owner removes the instance. An iApps LX block is claimed under the UUID
that the device gave it.

`last_writer` tells which run made the generation that an instance shows, and
which version of the inputs it still has. Only a committed run that acknowledged
that generation is proof. A later generation is reported as outside the journal,
with no name, because the device does not record one. Other cases stay unknown.
The report covers the service or the block, not the objects that it made.

**The end of an engine run in doubt.** When the answer to a change of a classic
iApp or an iApps LX block is lost, no later read can settle the run, because the
device does not show who made the change. The run then holds the whole device.
`Run::review` reads the objects of the change and gives a digest. `Run::close`
reads them again, and records the actor, the reason, the time and the digest. It
refuses when the device shows something else, does not answer, or can still work
on the request. For an iApp service, the earliest close is
the `max-script-run-time` of `sys scriptd` plus 90 seconds in the queue, after the run
was first in doubt. The review reads the limit from the device, and the run keeps the
highest one. On 21.1.0.4 a template never ran after a wait of 62 seconds or more. For an
iApps LX block it is 300 seconds, which is provisional. A later effect stays possible. The state stays `in-doubt`, the
run holds nothing and sends nothing more, and it gives no owner to the instance.
A run that can still settle, that has locks or a draft, or that belongs to a
stage cannot be closed.

**Objects of an engine.** BIG-IP marks an object of an iApp or of a declaration
with `appService`. A direct edit of such an object, or of its parts, is refused
with `bigip.ownership.other`. For an absent object, the read looks at the marker
of each folder between it and the partition, so a create in the folder of an
application is refused too. A folder that the account cannot read leaves the
object unknown. An object of a user in that folder has no marker, and it can
change. A plan can still require an object of an engine.

**The profile of a WAF policy.** When an LTM policy of a virtual server names a
WAF policy, the device itself adds the profile `ASM_<policy>`. The comparison of
a declaration does not report it. A native edit cannot write the list of
profiles, so it cannot remove it.

**Cooperative fences.** The conflict identity is the canonical physical scope of the write, its state, and its authoritative revision or absence epoch. A write of a part and a write of the whole object have the same scope. Owners that compete and use the same baseline must derive the same fence. A changed baseline gives a new fence, so a new attempt with it first revokes each older attempt of the scope: the native transaction is deleted or proved closed, and the store records the revocation. The backend proves that the fence and the protected change commit atomically, in the necessary order. An equivalent native conditional operation must have its own qualification.

Stable work IDs support deduplication. The design does not assume that a queue delivers exactly one time.

**Fence objects.** A cooperative fence is a small object on the device. Its prefix, folder and kind are settings of the configuration authority. Thus it can obey local naming rules and the access rights of the account of the worker.

- Every writer to an authority must use the same settings. If not, two writers create different fences and the device stops neither of them.
- Change the settings only when no run is active or unresolved on that authority.
- Show fences in the preview. Exclude them from drift and adoption.
- Remove a fence only when its baseline revision cannot be used again, no attempt is unresolved, and no attempt that could submit with it remains unrevoked.

In BIG-IP 21.1, one REST transaction can change a pool, a virtual server and a wide IP, and also create a fence. If a second transaction tries to create the same fence, BIG-IP refuses the transaction and changes nothing. A fence cannot protect a change to Advanced WAF, because that change [does not join the transaction](application-schema.md#policy-apply). Stage the change as a copy of the policy, and attach the copy in a transaction with the fence, as a [virtual transaction](layers.md#virtual-transactions) does. Use the exclusive footprint policy for a change in place.

**Writers without the fence.** A person at a tmsh prompt makes no fence, so the fence does not stop them. Two reads find their changes:

- A revert, a compensation and a retry compare the device with the state that the earlier run left, field by field. This also holds for a run that another process admitted, because the request ID names the earlier run. A difference ends the run as `stale`, with nothing sent.
- For the first unit of a run in a native transaction, the SDK reads the object one more time when everything else is ready: over REST after the last queued step, and over tmsh before the input goes out. A difference from the baseline ends the run as `stale`, and a REST transaction is discarded.

BIG-IP has no conditional commit, over REST or tmsh. Thus a change that arrives after that last read and before the device commits is still overwritten. Over REST this is the time of one request. Over tmsh it is the start of one tmsh process and its transaction. The readback cannot show such a change, because it is gone. Only the audit log of the device has it. A later unit of the same run has no second read, because the units before it changed the device.

A group revert reads the object again before it pushes. If another writer changed it after the inverse, the group stays in doubt, is not `reverted`, and the change is not pushed.

**Exclusive footprint policy.** Some deployers and module interfaces have no fence and no conditional write. An administrator can permit them for a named footprint. To do this, the administrator declares that nothing else writes there.

- The worker claims the full footprint. It reads the footprint again immediately before submission and compares it again after submission.
- The submission can still overwrite the change of another writer in that interval. Thus the preview and the approval must show the weaker guarantee.
- Inspect an uncertain submission through the receipt of the tool. Never submit it again without that inspection.
- An application policy cannot give this permission.

Executors sharing a file journal take a shared authority lock for an ordinary
run and an exclusive authority lock for a device-wide run. The same journal
must use one authority name for the device. Unsettled records keep the
footprint claimed after a process exits. A prepared or unsettled ordinary run
blocks a device-wide write. An unsettled device-wide run blocks other writes
until recovery settles it. The administrator's exclusive footprint
policy still covers writers outside that journal.

An expired management password requires a separate first-contact path because
the account cannot establish a normal token session. The checked operation
requires an explicit expiry response over verified HTTPS for its bound account
and origin. It records possible submission before the password change. Recovery
uses only the replacement credential. Verified login after a lost
acknowledgement records a satisfied result with no attribution. If login remains
unconfirmed, the run stays in doubt and continues to hold its footprint.

### Failure trace across two independently programmed peers

| Event | Stored consequence |
|---|---|
| T2 green is ready. The change on T1 peer A is applied and verified. | The before-image, after-image and evidence of A are retained. The group barrier stays closed. |
| Peer B receives work 148. Its reply is lost after submission. | Attempt 7 is in doubt. No GTM write is eligible. Protect green in each place where it can still receive traffic. |
| Another worker receives work 148 after a restart. | The ledger sees the consumed permit. Schedule an inspection of attempt 7 through the verified binding. |
| The inspection proves that B committed. | Record its actual after-image. Verify both peers and the readiness of the path, then evaluate the next gate. If the run is cancelled, continue to verified compensation instead. |
| Alternatively, B conclusively refused and cannot commit later. | Record the original cause. Restore A and examine the original state of B. Verify the restoration of traffic and drain, then clean up the eligible T2 changes. |
| The state of B stays unknown. | Hold the affected resources in recovery. Report the pending IDs. Independent recovery can continue. In each of these cases, T3 stays static. |

## How to implement the ports

### Queue

- Map `route` to a configured destination. Return `Accepted` only at the point where the documents of the broker say that it accepts the message.
- Map backpressure to `Retry`. Map the loss of a publication confirmation to `Uncertain`.
- Give each delivery to `Worker.handle`. Map the dispositions to the acknowledgement, redelivery and quarantine mechanisms of the customer.
- The renewal of broker visibility and the renewal of a ledger claim are independent.
- If the broker has no delayed delivery, the relay uses the stored next-at time.
- Results can wake the host through notifications or polls.

### Store

- Implement conditional commits, durable claims, bounded reads, unique identities and atomic updates of the outbox and the results.
- Supply a consistent source of time for the expiry of leases.
- Get conflicting keys in a stable order, or reject the group atomically.
- Record the canonical conflict keys of the authority and the members, even when work goes to different queues.
- Keep claims after a crash. Release them at a verified safe boundary, and validate them again when work resumes.

### Worker

- Publish the operation versions and target classes that the worker supports.
- Bind routes to permitted authorities.
- Resolve credentials locally and build typed changes from validated inputs.
- Report the certainty of delivery.
- A backend can implement only a read-only subset. The preview shows each missing capability. A missing capability prevents execution that depends on it.

## Conformance suite

If you write a store, a dispatcher or a worker, run these cases against it. Run the same cases against the direct worker and against a test queue that deliberately sends messages out of order. Use a fake clock and cause a crash at every durable boundary. Compare the final observations, verified allocations, retained claims, authorised submissions and reason codes. The number of deliveries can be different.

| Case | Necessary result |
|---|---|
| Crash before commit, after commit, after publish or before acknowledgement | Work that was not committed has no effect. It is still possible to find committed work. Duplicates keep the work identity and the attempt identity. |
| Parallel coordinators, revoked lease or lost commit response | One accepted transition for each expected version. Stale writers cannot authorise work. |
| A changes a record, B changes a sibling after A verifies, then A rolls back | Restore the previous value or absence of A and keep the change of B. Repeat with a fenced replacement of the full table. A conflicting change to the entry of A blocks restoration. |
| Concurrent runs that share an authority or scarce capacity | Claims that conflict and reservations that exceed the capacity fail atomically. Separate scopes can progress. |
| Out-of-order result, wrong writer, stale approval, replayed result, invalid schema | No unintended progress and no repeated submission. Conflicts produce diagnostics that tell the operator what to do. |
| Worker stops before and after it consumes a permit, timeout after device commit | Retry safe work that was not submitted, and inspect uncertain attempts. Never issue a second write without an inspection. |
| One peer fails, one fails over, or a necessary readiness check goes stale | No activation of dependent steps. Examine all affected paths again and protect dependencies until recovery. |
| Weighted control on a single pool slot without a split mechanism | Block planning. Do no hard switch and no partial work. Reject identical cohort destinations. Reject unsupported granularity that is outside the policy. |
| East T1 peer A reaches 500 basis points, peer B refuses | Hold GTM, restore A to its own checkpoint and verify both paths. Keep west unchanged and protect green until drain. |
| Canary fails in a later scope | Restore the previous verified distribution or the selected release baseline. A repeated decision cannot advance another stage. |
| Shared egress at capacity, missing inventory, borrowed resource mismatch | Block the affected work. Do not write to static, borrowed or unowned resources. |
| Journal upgrade, key failure, restart during rollback | Keep claims, before-images, outcomes and the cause of failure. Incompatible state issues no new work. |
| Slow downstream queue or unavailable region | Memory and concurrency stay bounded, and backpressure is visible. Independent projects progress. Barriers between regions hold. |
| Agent restarts under the same name, result acknowledgement is lost, or feedback arrives before a progress update | Reject grants to a stale incarnation, deduplicate results and keep the terminal state. Repeat with direct ledger calls and with messaging-only control. |
| Broker lock expires, partitions move to another agent, or the delivery limit is reached during a long operation | One submission. The second delivery finds the existing claim. Work that the broker does not deliver again is offered again. |
| Queue drops a received job or discards messages during a new connection | The scan of outstanding work offers the original reference again. If the permit is already consumed, an inspection follows. |
| Adoption of an existing estate, then one field change | No write during adoption. One write after that, with unmanaged and unmodelled fields kept. |
| Two independent declarations collide on one native key, or an owner marker disagrees with the ledger | Both are reported. No write is authorised. |
| Naming policy changes between runs | Bound names are unchanged. No replacement is planned. |
| Stored policy differs from the active one, or policy apply is lost | Exposure stays closed. Inspect the active version before another apply. |
| Planned failover, unplanned failover, or sync with changes on another member | Continue only for the expected role epoch. Block a sync that overwrites changes. |
| Bundle changes an object outside its footprint | Verification fails and reports the conflict. |
| Failure after an irreversible step | Rollback stops there and reports the remaining options. |
| Controller replay, provider timeout, repeated automation run | Same deployment and run for the same submission. If the settled state matches, there are no more changes. |
