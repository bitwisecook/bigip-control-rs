# Execution contracts for stores, queues and workers

**Proposed design** · [Workspace](workspace.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and wrappers](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Host API](reconciliation.md)

A host chooses [direct invocation, push, pull or a mixture](api/runtime.md#deliver-work-in-either-direction). A customer can plug in a queue by implementing one publish operation and connecting a consumer to the worker entry point. A polling agent can read committed offers directly from a scoped feed. The orchestrator records the next authorised operation durably. A queue delivers a reference to it. The worker claims the reference, performs the scoped operation and records the result. The host can poll or receive a wake-up. A broker acknowledgement proves delivery only.

## Separate orchestrator and agent processes

The customer runs an orchestrator service and any number of agents. The service can operate entirely from intent, policy, inventory and returned evidence. Only agents need network paths and credentials for the appliances they manage. An agent embeds the chosen managed adapters, drivers and transports. The agent may be a long-running process, a job handler in an existing worker, or a local service invoked by that handler.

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
    L-->>A: Grant, target binding and operation
    A-->>F: Progress or readiness evidence
    opt Qualified mutation
        A->>L: Record attempt and consume submit permit
        L-->>A: Authorisation for this attempt
    end
    A->>B: Execute through local adapter and driver
    B-->>A: Observation or receipt
    A->>F: Submit correlated result
    F->>L: Persist result and wake-up
    F-->>A: Confirm durable receipt
    A-->>Q: Acknowledge where supported
    O->>L: Read result and decide next action
```

The diagram shows logical exchanges. The ledger can be a service owned by the orchestrator. A remote agent needs only the public worker protocol. It never needs direct database access or the entire deployment plan. The feedback receiver can run separately and continue accepting results while the planner restarts.

### Agent protocol

| Message or operation | Direction | Required information and effect |
|---|---|---|
| `advertise` / `heartbeat` | Agent to registry | Agent and process incarnation IDs, supported schema and operation versions, reachable scopes, driver capabilities, available slots, health and expiry. Static registration also works. |
| `work_available` | Relay to eligible agent pool | Opaque reference and configured route. One eligible consumer claims a work item. Per-peer operations have distinct work IDs. |
| `claim` / `renew` / `begin_submit` | Agent to ledger and back | Correlated command and decision bound to the authenticated agent incarnation, work ID, request ID, expiry and epoch. Use the same admission checks for local calls and remote messages. |
| `progress` | Agent to feedback receiver | Work ID, agent incarnation, claim epoch, monotonic sequence, phase, timestamp and optional evidence reference. Progress may be coalesced. It cannot fulfil a gate or extend a lease. |
| `work_result` / `result_stored` | Agent to feedback receiver and back | Immutable terminal outcome for this work, then durable acceptance or a duplicate, stale or conflict disposition. Retry the identical result on lost confirmation. |
| `cancel_requested` | Coordinator to agent | Advisory wake-up to refresh the ledger. Revocation of unstarted work is durable. A consumed permit requires inspection even after cancellation. |

Use the authenticated agent identity and the administrative route allowlist to restrict eligible authorities. An advertisement narrows the allowed target set. It cannot expand it. Bind each target to an allowed agent pool, operation schema, adapter version and compatible driver profile. Choose one eligible agent per work item. Give separate backlogs and quotas to latency-sensitive verification, long-running collection and bulk deployment where needed. On shutdown stop claiming, finish or report active work and let the ledger recover unfinished attempts. A lost heartbeat removes the agent from new scheduling decisions.

### Feedback and coordination options

- **Connected agents** can call a scoped ledger endpoint for grants and results. The work queue carries invitations. A durable result commit wakes the orchestrator, with periodic scans as a fallback.
- **Messaging-only agents** can carry the same control requests, grants and results over separate request and reply destinations. A coordinator-side service serialises claims against the ledger. Use an authenticated control channel for protected operation data. Keep credentials at the agent. Correlate replies by request ID and issuing process incarnation. Duplicate grants cannot mint another permit. An agent that restarts or loses its submit decision asks for inspection before any further mutation.
- **Intermittent connectivity** requires a durable local result outbox or a confirmed durable reply channel. Persist the original outcome and resend until accepted. If the agent cannot reach the authority that grants execution rights, defer new mutations. A local timeout or disconnected session cannot establish a remote outcome.

Providers can implement the messaging ports in another language. Map `WorkConsumer.receive` to an envelope and an opaque delivery handle, `settle` to the available completion mechanisms, and `FeedbackSink.report` to durable result submission. Broker handles are local to the consumer. Persist domain IDs independently. A customer can replace either channel without changing the state machine.

| Customer integration | Suggested mapping | Recovery responsibility |
|---|---|---|
| Resque | A registered job class takes the JSON-compatible work reference as its argument. Its handler invokes the local agent. Report through the ledger endpoint or a separate result job. | Treat a job retry as a fresh delivery of the same ID. A lost or failed job is recovered from outstanding ledger work. [Resque job format](https://github.com/resque/resque#persistence) |
| RabbitMQ | Route work to agent pools by destination. Use publisher confirms with routing checks and manual consumer acknowledgements. Provide a separate result route or endpoint. | Confirm and deduplicate each direction independently. A publisher confirm cannot prove agent completion. [RabbitMQ acknowledgement semantics](https://www.rabbitmq.com/docs/confirms) |
| Kafka | Publish the work reference to a topic per route, with the work ID as the key and `acks=all`. Consume with a share group, which acknowledges each record separately and can have more agents than partitions. Use a second topic or the ledger endpoint for results. | See [Kafka](#kafka). [Share group semantics](https://kafka.apache.org/42/design/design/) |
| ZeroMQ | Use a routed request/reply pattern with explicit correlation, readiness, bounded in-flight requests and heartbeat timeouts. | Keep authoritative pending work in the ledger. Reconnect and re-offer unresolved references. Persist results until confirmed. [ZeroMQ reliability patterns](https://zguide.zeromq.org/docs/chapter4/) |

These are mappings for external integrations. Broker clients, agent daemons, deployment manifests and queue-specific settings belong to the host. Require an adapter to declare whether it supports acknowledgements, delayed redelivery, durable handoff and bounded intake. For a destructive receive, rely on the outstanding-work scan to recover a crash after delivery. For a transient channel, local send completion is only a delivery hint.

#### Kafka

Kafka works as the work queue, the result channel or both. The ledger remains the record of what is authorised and done. A topic is never replayed to rebuild that state.

- **Share groups** suit this work best. They are production-ready from Kafka 4.2. A record is locked for 30 seconds by default, and the broker caps the lock at one minute unless configured otherwise. Renew the lock during long work. Alternatively, acknowledge once the ledger claim is durable and let the outstanding-work scan recover a crash.
- **Delivery limits.** A share group stops delivering a record after five attempts by default. The scan publishes the same work ID again as a new record. Reject a malformed record and release one that the agent cannot take yet.
- **Consumer groups** work with older clusters. Committing an offset also covers every earlier record in that partition, so one slow job holds up those behind it. An agent that exceeds `max.poll.interval.ms` loses its partitions and the work is delivered again. Commit the claim to the ledger, commit the offset, then run the operation outside the polling loop.
- **Ordering.** Don't use partition order to protect a device. Ledger claims and fences do that, whatever order records arrive in.
- **Transactions.** A Kafka transaction covers Kafka topics. It cannot include the ledger or a BIG-IP, so the outbox and duplicate checks are still needed.
- **Retention.** Keep records at least as long as the longest expected agent outage. Older work is offered again from the ledger.

Kafka can also carry evidence, inventory changes and wake-ups into the host. Treat these as inputs with a source and revision. They cannot authorise work.

## Public ports

These signatures specify responsibilities and outcomes, independent of SDK or broker. Implementations support explicit deadlines, cancellation and bounded pages. Native asynchronous adapters may expose futures. Use owned, versioned values at process boundaries. Borrowed Rust values such as `CheckedChange<'_>` are reconstructed inside the worker.

| Interface | Operation | Semantics |
|---|---|---|
| `RunStore` | `load(key, cursor, limit) → Snapshot` | Return a consistent version, immutable plan reference, release and stage checkpoints, claims, pending input events, results and wake condition. Pages share a snapshot version or require reload. |
| `RunStore` | `commit(expected_version, coordinator_epoch, transition_id, changes) → CommitReceipt` | Atomically compare ownership and version, record the transition, consume events, update claims and reservations, append work and advance the checkpoint. Repeating an identical committed transition returns its receipt. |
| `RunStore` | `append_event(key, event_id, expected_scope, event) → EventReceipt` | Deduplicate desired-state changes, scoped decisions and evidence. A repeated ID with different content conflicts. |
| `RunStore` | `due(now, cursor, limit) → DeploymentKeys` | Find due timers, missed notifications and abandoned runs. Multiple scanners may return the same key. |
| `Coordination` | `acquire / renew / release(scope, holder, epoch, ttl) → Grant` | Issue monotonic fencing epochs in the store's time domain. Separate renewable process leases from persistent resource claims. Require the current grant for relevant commits. |
| `Outbox` | `ready(now, cursor, limit) → Deliveries`, `record_delivery(id, outcome, next_at)` | Enumerate committed work and track delivery hints. A lost publish result can cause redelivery. A stale delivery update cannot regress a claimed or completed operation. |
| `Dispatcher` | `publish(route, envelope, deadline) → Accepted(receipt) / Retry(after) / Uncertain / Rejected(reason)` | Enqueue or hand off directly. Preserve the work identity. Provide backpressure and distinguish temporary outages from invalid routes. |
| `WorkLedger` | `claim(work_id, worker, ttl) → Granted / Busy / Finished / Stale` | Atomically verify tenant, worker permission, plan, target binding, current claims, deadline and execution state. Return a scoped operation and claim token only on success. |
| `WorkLedger` | `renew(token)`, `begin_submit(token, attempt_id, evidence)`, `record_receipt(token, receipt)` | Maintain ownership, record the single-use submission boundary and retain any device transaction identity as soon as known. |
| `WorkLedger` | `finish(token, result_id, result) → Stored / Duplicate / Stale / Conflict` | Durably record the result and a wake-up in one commit. Conditional on the exact work and attempt. A stale report may be retained as evidence for recovery. |
| `Worker` | `handle(envelope, ledger, providers, deadline) → DeliveryDisposition` | Claim, resolve protected inputs, perform the admitted work, record its result and return acknowledge, retry later or quarantine. |
| [`AuthorityBackend`](api/runtime.md#worker-backend-operations) | `discover / observe / qualify / submit / apply_policy / operate / inspect_attempt / verify / verify_restored / drained` | Execute one operation on the verified binding. `operate` covers sync, save and failover. Return typed evidence and delivery certainty. |
| `Deployer` | `predict / submit / inspect / verify / restore` | Change one [bundle's](planning.md#bundles) declared footprint through an external tool. Return the tool's task ID as the receipt. |
| `ActionProvider` | `run / inspect / undo` | Perform an external action once per attempt ID. Declare whether `undo` is supported. |
| `OwnershipProvider` | `read / claim / relinquish` | Return [ownership evidence](naming.md#ownership), or a claim to commit with the related transition. |
| `EvidenceProvider` | `sample(query, window, scope) → Evidence` | Report subject, scope, source, value and units, sample window, freshness, completeness and provenance. Missing mandatory data holds the gate. |
| [`CredentialProvider`](api/operations.md#secrets-and-sessions) | `resolve(binding, purpose, deadline) → ScopedSession or CredentialGrant` | Resolve worker-local credentials for the admitted target and operation. Limit lifetime to the authorised exchange or session. |

A provider may expose a single transactional implementation of the store ports. A remote worker may use an authenticated ledger service with access limited to its own route. The interfaces are independent integration points, **with one consistency boundary for authorisation and progress**. Separate databases require an equivalent atomic protocol. A queue alone cannot satisfy that contract.

### Durable records

| Record | Required contents |
|---|---|
| Deployment | Owner and scope, current desired version and digest, active run, queued successor, status version, next wake |
| Run | Immutable input and plan references, exact schema and plugin versions, execution mode, approval records, claim set, original failure, retained revisions |
| Release | Stage sequence, current and last verified stage, actual allocations per scope, gate generations and consumed decisions, rollback target and protected cohorts |
| Name binding | Deployment, logical ID, authority, native key, name source, rule version, adoption actor and approval, observed revision |
| Ownership claim | Native key, owner deployment and logical ID, lifecycle or content scope, approval, evidence and revision. Persists independently of execution claims. |
| Step | Stable step ID, step kind, reversibility, prerequisites, target binding, authority and writer, operation, before-image and observed after-image references, inverse, state, evidence and issue times |
| Work | Immutable request, outbox metadata, claim, attempt state, device receipt, terminal result and consumed marker |
| Run resource claims | Write footprint, ownership claim revisions, canonical conflict keys, logical owner, run, epoch, capacity reservations, protected resource references and release conditions |

Use [separate conditional records](api/runtime.md#store-scaling) for work, evidence and run transitions. Store a plan once. Reference immutable content by digest, verify it on load, and write durable blobs before committing a reference. Checkpoint only changed rows plus a versioned run summary. Large plans can pre-stage immutable chunks, then atomically publish the manifest and ready-set pointer. An incomplete staged plan cannot issue work. Retain the ability to reconstruct a consistent snapshot at the committed version.

Follow the [artefact and evidence contract](api/operations.md#artefacts-and-evidence) for externally stored content. Use authenticated, access-controlled storage for desired values, before-images and worker evidence. The supplied local store must preserve encrypted checkpoints and authority claims. A customer store must implement the same observable guarantees, including failure on an unavailable key or incompatible schema. Define limits for object, result and checkpoint sizes and reject oversized inputs before committing dependent work.

### Local restart and recovery

Live mutations require a durable store, including direct delivery to a single worker. Use the local journal or a customer store meeting the same guarantees. An in-memory store supports fixture rehearsal only. Check this at admission and again before granting a live submit permit. Discovery and offline preview need no journal.

The local journal admits one writer process per store. A successful commit survives process and machine restart on the declared filesystem. Persist the plan, claims, baseline, inverse and pending work before permitting execution. Acknowledge `begin_submit` only after the attempt and consumed permit are durable. A lost acknowledgement requires inspection. On reopen, verify the store identity, schema, integrity, referenced blobs and keys before granting work. Recover the last complete commit and reject ambiguous or missing state. Never initialise an empty store over an unreadable journal.

Run these checks with a real journal, a fixture authority that survives worker restarts and a new process for each recovery. Stop the process at each boundary in both forward and inverse operations.

| Stop point | Required result after restart |
|---|---|
| Before committing work | No worker sees the uncommitted intent. |
| After committing work, before consuming the permit | Recover the original work ID and revalidate the claim, writer and baseline. |
| After consuming the permit, even before a receipt exists | Inspect the recorded attempt. Hold if a late commit remains possible. |
| After device commit, before saving the result | Verify the effect against the stored intent and evidence without submitting it again. |
| After saving the result, before advancing the stage | Consume the result once. Preserve the gate generation and last verified split. |
| During compensation | Resume the same rollback target and protected dependencies. Keep the original failure visible. |

Also try a second writer, failed durable commit, unavailable key and damaged checkpoint. None can authorise new work. After restoring access, compare claims, submission counts, device values and verified allocation with an uninterrupted run where the outcome can be proven. Otherwise require an explicit unresolved status.

## Work identity and wire protocol

Use an opaque work ID allocated once in the transition that creates a work item. Bind it to the tuple of tenant, run, plan digest, stage, scope, step, operation, direction and occurrence. Enforce uniqueness on that tuple. A repeated broker delivery carries the same work ID. A new measurement, verification poll, recovery inspection or inverse is distinct work. A physical submission has a separate attempt ID. Redelivery cannot mint a fresh submission permit.

The v1 delivery envelope is a UTF-8 JSON object. The example uses opaque IDs. Route selection is resolved from the committed binding.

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

All fields except `trace_id` are required. The sample trace value is an opaque correlation hint. Use [separate carrier metadata](api/operations.md#telemetry-without-coupling) for distributed tracing. The envelope is a lookup hint. Authorise the caller and compare its tenant, route and run to the ledger. Resolve device endpoints, operations and credentials from trusted bindings. Ignore broker ordering for correctness. Keep the payload free of secrets, shell commands, before-images and writable destinations.

The claimed request contains the identity tuple, operation schema, target and member ID, binding revision, observed role epoch, expected baseline reference, desired or inverse reference, evidence requirements, logical claim epoch, deadline and capability requirements. Return a claim token scoped to this work and worker. Single-use submit authorisation is recorded separately.

| Operation | Required outcome |
|---|---|
| Observe | Present, absent, versioned absent or unknown, plus coverage and source identity |
| Qualify | Forward and inverse support, writer and build evidence, baseline and commit protection, or explicit refusal |
| Submit / compensate / retire | Refused before effect, provably unsent, submitted with receipt, or uncertain. Follow any possible effect with authoritative inspection. |
| Apply policy | Active version matches, still applying, refused, or uncertain. Stored and active versions are reported separately. |
| Sync / save / fail over | Completed with the resulting group state and role epoch, refused, still converging, or uncertain |
| Deploy bundle | Completed, refused, still running or uncertain, with the tool's receipt and differences from the predicted footprint |
| External action | Completed, refused, still running or uncertain, with the provider's receipt |
| Inspect attempt | Proven committed, proven rejected or aborted, still pending, or unresolved. Include supporting references and current readback. |
| Verify / verify restored | Matches and ready, converging with retry time, diverged, or unknown. Include member, path and revision evidence. |
| Drain / measure | Complete, still active, unknown or failed, with sample scope and observation window |

A result is stored against the work record. Optional result notifications carry its ID and version. If a customer uses a reply queue, its consumer writes through `finish` and deduplicates before acknowledging the reply. A worker must durably hand off the result before acknowledging the original delivery. A minimal stored submission result looks like this.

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
  "binding_revision": "binding-14",
  "claim_epoch": "38",
  "delivery": "maybe_delivered",
  "outcome": "uncertain",
  "evidence_ref": "evidence-48",
  "reason_code": "response_lost"
}
```

Use a tagged outcome with operation-specific fields. Attempt IDs are required for writes and their inspections. Return safe reason codes, retry hints and references for large or sensitive evidence. Verify returned writer, operation, binding, claim and attempt against the ledger. Store an identical repeated result once. Conflicting results quarantine the operation and trigger reconciliation. Late reports from retired epochs cannot advance progress.

Pin the supported major wire version and operation schemas at admission. Ignore only additive, optional diagnostic fields. Reject unknown versions, required capabilities, command variants, duplicate JSON keys and incompatible shapes before execution. Use strings for opaque IDs and counters that can exceed a language's exact integer range. Bound message sizes. Retain deduplication records through the configured redelivery and recovery horizon. An expired or missing work record always fails closed.

## Delivery and recovery

1. **Commit intent.** The coordinator takes a short lease on a deployment, calculates a transition, and conditionally persists its inputs, claims, step state and pending work in one store transaction. A lost store response is resolved by transition ID before continuing. Storage failure stops new authorisations.
2. **Offer.** Make pending work discoverable to a direct dispatcher or pull feed. For push, scan the outbox and publish outside the transaction. Re-offer due unclaimed work using the same ID even if a broker accepted an earlier offer. Bound retries, use backoff with jitter and expose queue age. Permanent rejection blocks the route and alerts the host. A delayed or dead-lettered message retains its ledger state.
3. **Claim.** Authorise the worker and check that work is still runnable. A completed or revoked delivery is harmless. Defer a busy claim. An expired pre-submit lease can be reclaimed with a higher epoch. Limit in-flight work to the configured per-route and per-device budgets.
4. **Fence submission.** Recheck writer identity, role, baseline, capability and deadline. `begin_submit` consumes the permit and persists the attempt before sending. Only its successful claimant can submit once. If acknowledgement of this transition is lost, enter inspection. Record device transaction IDs before any subsequent commit where supported. Require device-side concurrency protection for every qualified write, except under the exclusive footprint policy below.
5. **Record and acknowledge.** Save the result and wake-up before acknowledging. If persistence fails, retry recording the same result or recover by inspection. A lost acknowledgement leads to a duplicate claim, which returns the saved disposition. Only the reducer consumes results and advances the deployment.
6. **Verify.** Resolve delivery ambiguity and verify authoritative object state, ownership, member convergence and readiness. Progress requires the expected evidence. Compensation follows the same protocol with its own operation ID, expected after-image and inverse.

A process lease controls who can update the store. A durable resource claim controls which deployment may work on a resource. A device fence protects the object at commit. A lease timeout cannot prove an earlier worker stopped or that a native transaction failed. Retain resource claims through every uncertain effect. A replacement coordinator takes over the same run with a higher epoch and inspects outstanding attempts. Reissue a write only after proof of non-commit **and** exclusion of a late commit from the former attempt, followed by fresh qualification. Otherwise hold for reconciliation. A backend unable to enforce the required exclusion is eligible for reads and rehearsal only, unless the exclusive footprint policy covers it.

Derive conflict keys from the [physical write footprint](naming.md#shared-writes). A whole-object operation conflicts with all entry operations on that key across adapters and queues. Use common object-level exclusion unless every participating writer supports compatible finer-grained fencing. Check ownership revisions at admission and submission. Releasing a run claim leaves ownership intact.

For cooperative fencing retain the current object, state and authoritative revision or absence epoch as the conflict identity. Competing owners using the same baseline must derive the same fence. The backend proves the fence and protected change commit atomically in the required order. An equivalent native conditional operation needs its own qualification. Stable work IDs support deduplication. No queue is assumed to deliver exactly once.

**Fence objects.** A cooperative fence is a small object created on the appliance. Its prefix, folder and kind are settings of the configuration authority, so it can follow local naming rules and the access granted to the worker's account. Every writer to an authority must use the same settings. Otherwise two writers would create different fences and neither would be stopped. Change the settings only when no run is active or unresolved on that authority. Show fences in preview and exclude them from drift and adoption. Remove one only when its baseline revision can no longer be reused and no attempt is unresolved.

On a 21.1 device, one REST transaction changed a pool, a virtual and a wide IP together with a new fence. A second transaction that tried to create the same fence was refused and changed nothing. A fence cannot protect an Advanced WAF change, because that [does not join the transaction](application-schema.md#policy-apply). Use the exclusive footprint policy for those.

**Exclusive footprint policy.** Some deployers and module interfaces offer neither a fence nor a conditional write. An administrator can permit them for a named footprint by declaring that nothing else writes there. The worker claims the whole footprint, re-reads it immediately before submission and compares it again afterwards. Another writer's change in that interval could still be overwritten, so preview and approval must show the weaker guarantee. An uncertain submission is inspected through the tool's receipt and never repeated blindly. An application policy cannot enable this.

### Failure trace across two independently programmed peers

| Event | Persisted consequence |
|---|---|
| T2 green is ready. T1 peer A applies and verifies. | A's before-image, after-image and evidence are retained. The group barrier remains closed. |
| Peer B receives work 148. Its reply is lost after submission. | Attempt 7 is in doubt. GTM has no eligible mutation. Protect green wherever it could still receive traffic. |
| Another worker receives work 148 after a restart. | The ledger sees the consumed permit. Schedule an inspection of attempt 7 through the verified binding. |
| Inspection proves B committed. | Capture its actual after-image, verify both peers and path readiness, then evaluate the next gate. A cancelled run instead proceeds to verified compensation. |
| Alternatively, B conclusively refused and cannot commit later. | Record the original cause. Restore A, check B's original state, verify traffic restoration and drain, then clean up eligible T2 changes. |
| B remains indeterminate. | Hold affected resources in recovery. Report pending IDs. Independent recovery can continue. T3 remains static in every branch. |

## Adapter implementation guide

For a customer queue, map `route` to a configured destination and return `Accepted` only at the broker's documented acceptance point. Map backpressure to `Retry` and loss of publication confirmation to `Uncertain`. Feed each delivery to `Worker.handle`. Map dispositions to the customer's acknowledgement, redelivery and quarantine mechanisms. Broker visibility renewal and ledger claim renewal are independent. If the broker lacks delayed delivery, the relay uses the persisted next-at time. Results may wake the host through notifications or polling.

For a custom store, implement conditional commits, durable claims, bounded reads, unique identities and atomic outbox/result updates. Supply a consistent time source for lease expiry. Acquire conflicting keys in stable order or atomically reject the group. Record the canonical authority and member conflict keys even when work is routed to different queues. Keep claims after a crash. Release at a verified safe boundary and revalidate on resumption.

For a custom worker, publish its supported operation versions and target classes. Bind routes to allowed authorities. Resolve credentials locally, construct typed changes from validated inputs and report delivery certainty. A backend can implement a read-only subset. Missing capability is visible during preview and prevents execution needing that capability.

## Conformance suite

Run the same scenarios against the direct worker, a deliberately disorderly test queue, and each user-supplied adapter. Use a fake clock and crash injection at every durable boundary. Compare final observations, verified allocations, retained claims, authorised submissions and reason codes. Delivery counts may vary.

| Case | Required assertion |
|---|---|
| Crash before commit, after commit, after publish or before acknowledgement | No uncommitted effect. Committed work remains discoverable. Duplicates preserve work and attempt identity. |
| Parallel coordinators, revoked lease or lost commit response | One accepted transition per expected version. Stale writers cannot authorise work. |
| A changes a record, B changes a sibling after A verifies, then A rolls back | Restore A's prior value or absence and preserve B. Repeat with a fenced whole-table replacement. A conflicting change to A's entry blocks restoration. |
| Concurrent runs sharing an authority or scarce capacity | Conflicting claims and over-reservation fail atomically. Disjoint scopes can progress. |
| Out-of-order result, wrong writer, stale approval, replayed result, invalid schema | No unintended progression or repeated submission. Conflicts produce actionable diagnostics. |
| Worker death before and after consuming a permit, timeout after device commit | Retry safe pre-submit work, inspect uncertain attempts and never issue a blind second write. |
| One peer fails, one fails over, or a required readiness check goes stale | No downstream activation. Recheck all affected paths and protect dependencies until recovery. |
| Weighted control on a single pool slot without a split mechanism | Block planning. No hard switch or partial work. Reject identical cohort destinations and unsupported granularity outside policy. |
| East T1 peer A reaches 500 basis points, peer B refuses | Hold GTM, restore A to its own checkpoint and verify both paths. Preserve west and protect green until drain. |
| Canary fails in a later scope | Restore the previous verified distribution or selected release baseline. A repeated decision cannot advance another stage. |
| Shared egress at capacity, missing inventory, borrowed resource mismatch | Block affected work. No mutation of static, borrowed or unowned resources. |
| Journal upgrade, key failure, restart during rollback | Retain claims, before-images, outcomes and failure cause. Incompatible state issues no new work. |
| Slow downstream queue or unavailable region | Bounded memory and concurrency, visible backpressure, independent projects progress, cross-region barriers hold. |
| Agent restarts under the same name, result acknowledgement is lost, or feedback arrives before a progress update | Reject stale incarnation grants, deduplicate results and preserve terminal state. Repeat with direct ledger calls and messaging-only control. |
| Broker lock expires, partitions move to another agent, or the delivery limit is reached during a long operation | One submission. The second delivery finds the existing claim. Work that the broker has stopped delivering is offered again. |
| Queue drops a received job or discards messages during reconnection | The outstanding-work scan re-offers the original reference. An already consumed permit leads to inspection. |
| Adoption of an existing estate, then one field change | No write during adoption. One write afterwards, with unmanaged and unmodelled fields preserved. |
| Two independent declarations collide on one native key, or an owner marker disagrees with the ledger | Both are reported. No write is authorised. |
| Naming policy changes between runs | Bound names are unchanged. No replacement is planned. |
| Stored policy differs from the active one, or policy apply is lost | Exposure stays closed. Inspect the active version before another apply. |
| Planned failover, unplanned failover, or sync with changes on another member | Continue only for the expected role epoch. Block a sync that would overwrite changes. |
| Bundle changes an object outside its footprint | Verification fails and reports the conflict. |
| Failure after an irreversible step | Rollback stops there and reports the remaining options. |
| Controller replay, provider timeout, repeated automation run | Same deployment and run for the same submission. Settled matching state yields no additional changes. |
