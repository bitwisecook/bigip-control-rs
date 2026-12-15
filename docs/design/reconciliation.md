# Reconciliation and host API

**Proposed design** · [Workspace](workspace.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and wrappers](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Execution contracts](execution-contracts.md)

Hosts own [intent sources, rendering and admission](api/intent.md), event handling and presentation. The orchestrator owns the meaning of each transition. Workers own bounded operations on one configuration authority. The store records the decisions that must survive process failure.

## Public operations

These are language-independent signatures. Rust exposes typed equivalents. A host may drive a single transition, run until a wait condition, or inspect a plan entirely offline.

| Operation | Inputs | Result |
|---|---|---|
| `discover` | Scope, kinds, read provider or archive, naming and ownership policy | Observed graph with coverage gaps, recognised labels, other owners and proposed [name bindings](naming.md#adoption). No configuration or ownership change |
| `adopt` | Reviewed mapping, managed fields, expected observations, actor and approval | Name bindings and ownership claims, or conflicts. An on-device marker is returned as a separate plan |
| `relinquish` | Placements, claim scopes and revisions, actor and approval | Ownership removed and configuration left in place. Refused while a run or retained rollback needs the resource |
| `validate` | Application document or resource graph, inventory, packs, policy bundle, extension registry | Diagnostics with stable code, severity, source path, rule ID and affected bindings |
| `plan` | Validated inputs, previous binding, explicit evidence snapshot | Immutable graph, selected bindings, stage plans, prerequisites, digest and explanation |
| `preview` | Plan and observations | Already satisfied, create, update, adoption candidate, blocked and separately reviewed retirement candidates. Redacted changes with reasons and missing evidence |
| `check` | Plan and read/qualification provider | Refresh observations and qualify all proposed forward and inverse actions. Return every blocker. No execution checkpoint or configuration change |
| `submit` | Deployment key, expected desired-state version, intent revision, resolvable plan reference with digest, approval references, idempotency key and operation mode | Durable run reference or existing identical submission, supersession record or conflict |
| `decide` | Immutable run snapshot, available events, supplied time and transition budget | Pure proposed transition, work intents, consumed event IDs, next wake condition and public status |
| `reconcile` | Deployment key, store, clock, bounded work budget and cancellation | Load, decide and conditionally commit one bounded batch. Return committed status and wake condition. Dispatch reads only committed work. |
| `signal` | Run, scoped gate, decision ID and expected status revision | Record an approval, hold, rejection, cancellation, rollback request or new evidence reference. Return accepted, duplicate or stale |
| `status` / `explain` | Deployment or run ID and optional cursor | Versioned public status, paged step diagnostics and redacted rule trace |
| `retire` | Owner, exact resource bindings, inventory completeness, retention policy and revision | Checked retirement plan using the same execution and recovery path |

An implementation may wrap these operations in an async runner. Expose a pull API for hosts that already own an event loop. Keep the reducer deterministic and independent of runtime, clock, credentials and I/O. Hosts provide current time, stable identifiers and immutable events. Enforce maximum events, ready steps and elapsed time per call. Reads, worker calls and sleep belong outside database transactions. A busy deployment yields to other keys.

### Identity and revision

- `DeploymentKey` combines tenant, host domain and immutable owner identity. Give each environment or independently controlled scope its own key. Maintain a distinct parent promotion ID for a release spanning environments.
- `DesiredRevision` is an opaque host value. A conditional update against the store's desired-state version establishes ordering. Include relevant referenced inputs such as membership and policy in the desired digest. Reusing the same revision for conflicting material is an error.
- `PlanDigest` covers the schema and planner versions, normalised desired graph, pack and composite versions, placements, resolved native names, ownership scopes and revisions, write footprints, name and ownership policy revisions, relevant inventory bindings, rule revisions, search limits, chosen implementations, control mechanism versions, requested and effective settings, stage boundaries, gate policy, owner, required capabilities and [baseline references](api/intent.md#admission-and-future-revisions). Specify a canonical UTF-8 encoding, sorted map keys and set members, ordered stage lists, explicit defaults, integer weights and a domain-separated SHA-256 digest. Canonicalise typed addresses and names first. Exclude credentials, transient timestamps and presentation fields. Preserve evidence IDs or content versions that change a decision.
- `RunId` identifies an execution of an approved plan. A duplicate submit resolves to that run. A later drift repair against the same desired revision gets a fresh run and fresh baselines. `StatusVersion` advances on committed public changes. It is independent of the host's resource version.
- Every decision refers to the plan digest, run, stage, scope, gate and expected gate generation. Duplicating an approval cannot consume the next gate. Store the accepted decision and stage transition atomically.

## Orchestrator layout

| Under `crates/bigip-orchestrator/src/` | Responsibility |
|---|---|
| `schema/` | Application document validation, composite and dimension expansion, slots and bridges |
| `naming/` | Rendering, recognition, label resolution, name bindings, ownership decisions and adoption |
| `estate/` | Inventory views, role binding, resource and traffic graphs, placement, allocation, dependencies, activation, retirement |
| `application/` | Release policy, blue/green, canary, environment promotion, gates, rollback target and retention |
| `remediation/` | Project a verified checkpoint, revalidate repair requests and call the ordinary estate compiler. Audit scheduling, collection and comparison live outside the orchestrator. |
| `reconcile/` | Validated input events, pure state transitions, scheduling, recovery and status projection |
| `runner/` | Bounded calls to the store, outbox relay, clock and direct or remote adapter interfaces |

A host may import the estate planner alone. Application stages compile into estate changes. An application retains each verified stage as a rollback target. Fixture rehearsals drive the same transitions until a gate, terminal state or error.

## State transitions

| Phase | Durable fact and allowed progress |
|---|---|
| Planned | Exact plan and scope registered. Observe, qualify and acquire the claims and reservations for the next execution unit. |
| Preflight | Check ownership, identity, available baselines, capacity, forward and inverse support, and stage allocations. Qualify all operations and inverse recipes before the stage's first change. Resolve future evidence at a verification barrier before any dependent action. |
| Preparing | Work on independent prerequisites within configured limits. A satisfied object is verified and recorded without acquiring an inverse for it. |
| Activating | Recheck the affected paths, member set, gate and traffic baseline. Apply one admitted exposure change and verify its effect. |
| Verifying | Require authoritative readback and readiness evidence for the affected scope. Wait for convergence within the configured deadline. |
| Awaiting decision | A verified allocation is serving. Persist current stage and evidence. Hold, promote or roll back according to the scoped gate. |
| Recovering | Resolve uncertain submissions and stale qualifications. Retain the protected dependency set and the first failure. Only safe independent recovery may proceed. |
| Rolling back | Restore verified changes in reverse dependency order. A restored activation requires convergence and drain before releasing dependencies. |
| Settled | Record verified success, cancellation before effects, or verified rollback with the actual serving allocation. Release eligible claims and keep retention references. |
| Blocked | Report the missing capability, changed baseline, unresolved operation or policy conflict and the event needed to continue. Protect any unresolved state. |

A wake condition is one of `Ready`, `At(time)`, `OnEvent(keys, rescan_at)` or `Settled`. Return the earliest relevant timer for leases, evidence expiry, retries and drains. A periodic scan recovers missed events. The status includes desired and active revisions, plan and run IDs, stage, phase, last verified allocations, per-scope progress, outstanding work counts, protected resources, original failure, pending recovery IDs and a suggested wake condition. Large lists are paged. Configuration values and before-images stay private.

### Step and rollout semantics

1. **Prepare.** For each step record the exact observation, designated writer, role epoch, effective operation and inverse. Re-read before submitting. If the desired state is already satisfied, verify it without assuming ownership. An unowned match is an adoption candidate. An unowned mismatch blocks until it is [adopted](naming.md#adoption). A borrowed mismatch blocks progress.
2. **Submit.** Record intent and dispatch through the [work contract](execution-contracts.md#delivery-and-recovery). A receipt starts readback. Where a module separates stored and active configuration, run its [policy apply](application-schema.md#policy-apply) step and verify the active version. A verified change retains both the before-image and observed after-image. Unknown delivery enters recovery.
3. **Expose.** A change that can admit traffic has its own barrier, including route, DNS, virtual and pool selection changes. Recheck prerequisite revisions and readiness immediately before each exposure. A changed prerequisite invalidates the barrier. Coordinate multiple controls through explicit intermediate states.
4. **Evaluate.** Each gate names its scope, required samples, minimum observation period, freshness, thresholds, deadline, missing-data policy and authorised decision source. Hold on missing mandatory evidence. Evaluate the rule's explicit timeout action. Record requested weights, verified effective settings and observed traffic independently. Keep completed stages, the current verified allocation and pending decision in the release checkpoint.
5. **Recover.** A failure stops subsequent dependent activation. Reconcile possibly delivered work before issuing conflicting inverses. Restore only changes attributable to this run whose after-images still match the [owned fields and entries](naming.md#shared-writes). Recheck the approved prerequisites. A new revision affecting only unrelated entries permits a fresh fenced merge where qualified. Verify restoration against the saved value and owner, allowing a new authoritative revision. Protect all transitive prerequisites of an unresolved consumer. Independent branches may recover in parallel. Recovery stops at an [irreversible step](planning.md#step-kinds) and reports the options that remain.
6. **Retire.** After retention and drain, collect a fresh complete inventory with references across all affected projects, scopes, active plans and retained revisions. Close the target to new attachments using the [retirement epoch](api/intent.md#inventory-and-relationship-consistency). Delete one eligible owned candidate per checked intent and re-evaluate reachability before deleting its dependencies. Verify absence. An incomplete inventory blocks deletion. So does a reference computed at run time, until its [possible names are declared](naming.md#changing-names). Adopted resources are kept unless their deletion is separately approved. Borrowed, externally managed and static resources remain protected.

The default failure policy restores the last verified stage. A release-baseline policy traverses prior stages through separately qualified reverse transitions using their saved checkpoints. Recheck current baselines at each step. An explicit rollback target may be a retained, verified stage of the same release. If a target is no longer available, report a blocker with the current observed routing.

In the [two-site checkout example](../../fixtures/estate/checkout-two-site-release.json), stage one assigns east 500 basis points to green and leaves west on blue. Stage two requests full promotion at both sites. If west refuses after east changes, compensate east to 500. A full rollback then restores east to zero. A repeated approval for stage one cannot trigger stage two.

### Drift, replacement and cancellation

A wake-up asks the host to re-read desired state. Multiple events may coalesce. A new accepted revision supersedes unstarted work. For a partially applied run, record the latest requested successor and stop issuing obsolete forward work. Settle active attempts and reach the configured safe boundary by verification or compensation. Rebuild the successor against actual state and re-evaluate approval. Never splice new desired values into a committed step. Deletion or cancellation follows the same discipline. Cancellation of a host call stops local waiting. A durable signal changes deployment intent.

A settled run is immutable. An [independent audit](api/audit.md) can detect drift without a running orchestrator. A separate consumer may request a new repair plan subject to ownership and approval. The shared `bigip-model` records let a host replace either side independently. Compare managed fields only. Report changes to [operational fields](application-schema.md#field-classes), such as a pool member disabled by an operator, without reverting them. For conflicting ownership or an unexpected after-image, surface the conflict for resolution. Avoid a continuous fight between hosts over a shared resource.

## External controller integration

Kubernetes controllers, OpenTofu or Terraform providers, Ansible modules and custom platforms live in their own projects. Use the same public contracts in process or behind a host-operated service. The library owns no watch, provider lifecycle, playbook scheduler or external broker. The offline binding protocol moves to version 2 with the new model. A remote host protocol would have a separate version and capability negotiation.

| Host | Mapping to the public API |
|---|---|
| Kubernetes controller | Use a cluster-scoped owner identity and resource UID. Re-read the resource and dependencies on events, submit material changes, reconcile a bounded batch, project verified status and schedule the next wake. |
| OpenTofu or Terraform provider | Map stable resource IDs to deployment keys. Use read and preview for refresh and planning. Pin the approved digest, recheck at apply, and return a changed-plan diagnostic if approval is stale. Resume by run ID after a provider timeout. Map import to `adopt`. |
| Ansible integration | Map check mode to preview, report a redacted diff, and use the same deployment key on repeat invocation. Report changed only for an actual change in execution mode. Return pending run identity for asynchronous use. |
| CLI or internal portal | Display rule explanations, request stage approvals and either wait up to a deadline or return a run reference. A later process can resume the same run. |

**Example controller lifecycle.** A future Service controller can select its load-balancer class, map a Service and its current endpoints into listener intent, and publish verified addresses through Service status. A rollout-specific resource can supply release policy. The controller handles platform-specific address allocation, endpoint readiness, watches, permissions and status conflicts. [Kubernetes Services](https://kubernetes.io/docs/concepts/services-networking/service/#load-balancer-class) · [EndpointSlices](https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/)

1. Key by cluster identity and resource UID. Include endpoint and policy changes in the material input digest even if the Service specification is unchanged. Before first creation, establish the host's cleanup obligation.
2. Submit conditionally. On stale resource or store version, refresh both snapshots. Avoid duplicate runs on status-only events. Make the execution store authoritative for progress.
3. Call `reconcile`. Translate the wake condition into host scheduling. Work results can trigger another call. Publish verified addresses for the matching resource identity. Keep detailed release progress in an appropriate host-owned status or event stream. Retry a failed status update independently of device work.
4. On deletion, request retirement, reconcile pending writes and verify cleanup or an explicitly approved ownership transfer before releasing the host's cleanup obligation. A recreated object with the same name receives a distinct key. [Kubernetes object UIDs](https://kubernetes.io/docs/concepts/overview/working-with-objects/names/#uids) · [Finalizers](https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/)

A conformance host should exercise those four steps with ordinary input documents and a fake clock. Test duplicate events, endpoint-only updates, restart between submit and status publication, conflicting desired revisions, deletion while work is pending and recreation under the same name. The test should run with an in-memory fixture authority and require no cluster.
