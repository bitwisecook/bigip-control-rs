# Reconciliation and host API

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and bindings](shared-catalogue.md) · [Naming and ownership](naming.md) · [Planning rules](planning.md) · [Execution contracts](execution-contracts.md)

Each part has one responsibility:

- The **host** owns [intent sources, rendering and admission](api/intent.md), event handling and presentation.
- The **orchestrator** owns the meaning of each transition.
- The **workers** own bounded operations on one configuration authority.
- The **store** records the decisions that must survive the failure of a process.

## Ownership of the rollout

The [adaptor](../glossary.rst#term-Adaptor) speaks for one
[authority](../glossary.rst#term-Authority). The orchestrator coordinates
placement, readiness, exposure and recovery across authorities. The host can
inspect a plan before submission and use the persisted [run](../glossary.rst#term-Run)
to resume after interruption. Which work may continue depends on the durable
record and the latest verified observations.

<a id="reconciliation-diagram"></a>

![The host sends intent to the application and estate layer, execution records the checked plan, and the adaptor returns observations from the authority.](../guides/control-layers.svg)

[Host operations](#public-operations) · [Transition rules](#state-transitions) ·
[Execution contracts](execution-contracts.md) · [Diagram source](../guides/control-layers.dot)

<a id="rehearse-a-failed-publication-example"></a>

For a runnable offline example, use the [Python pool observation and rehearsal
script](../../bindings/python/examples/estate/observed_object.py) from the
repository root:

```bash
python bindings/python/examples/estate/observed_object.py
```

It prints a proposed create for versioned absence and a blocker for unknown
evidence. It then runs the estate procedure against two fixture backends. On the
second, the publication step refuses, so the rehearsal undoes the simulated pool
creation and reports the pool absent. The
[Python rehearsal guide](../../bindings/python/docs/reference/estate/rehearse.md)
explains the inputs and result. The host operation signatures below describe
the controller contract. The fixture exercises the estate procedure through the
Python helper.

## Public operations

These are the operations of a host controller, such as an orchestrator or an operator. A program uses the [estate transaction](layers.md#estate-transactions) for more than one device, and the [device transaction](layers.md#virtual-transactions) for one. These signatures do not depend on a language. Rust uses typed equivalents. A host can run one transition, run until a wait condition, or inspect a plan fully offline.

| Operation | Inputs | Result |
|---|---|---|
| `discover` | Scope, kinds, read provider or archive, naming and ownership policy | Observed graph with coverage gaps, recognised labels, other owners and suggested [name bindings](naming.md#adoption). It does not change configuration or ownership. |
| `adopt` | Reviewed mapping, managed fields, expected observations, actor and approval | Name bindings and ownership claims, or conflicts. A marker on the device is returned as a separate plan. |
| `relinquish` | Placements, claim scopes and revisions, actor and approval | Removes ownership and leaves the configuration in place. Refused while a run or a retained rollback depends on the resource. |
| `validate` | Application document or resource graph, inventory, packs, policy bundle, extension registry | Diagnostics with a stable code, severity, source path, rule ID and affected bindings |
| `plan` | Validated inputs, previous binding, explicit evidence snapshot | Immutable graph, selected bindings, stage plans, prerequisites, digest and explanation |
| `preview` | Plan and observations | Resources in these groups: already satisfied, create, update, adoption candidate, blocked, and retirement candidates with a separate review. Redacted changes with reasons and missing evidence. |
| `qualify` | Plan and a provider for reads and qualification | Reads the observations again. Qualifies all the forward and inverse actions in the plan. Returns every blocker. It makes no execution checkpoint and no configuration change. |
| `submit` | Deployment key, expected desired-state version, intent revision and plan reference with digest. Approval references, idempotency key and operation mode. The plan reference must resolve. | Durable run reference, an identical submission that exists, a supersession record, or a conflict |
| `decide` | Immutable run snapshot, available events, supplied time and transition budget | A candidate transition, with work intents, consumed event IDs, next wake condition and public status. The function is pure and commits nothing. |
| `reconcile` | Deployment key, store, clock, bounded work budget and cancellation | Loads, decides and conditionally commits one bounded batch. Returns the committed status and the wake condition. Dispatch reads only committed work. |
| `signal` | Run, scoped gate, decision ID and expected status revision | Records an approval, hold, rejection, cancellation, rollback request or reference to new evidence. Returns accepted, duplicate or stale. |
| `status` / `explain` | Deployment or run ID and optional cursor | Versioned public status, step diagnostics in pages and a redacted rule trace |
| `retire` | Owner, exact resource bindings, inventory completeness, retention policy and revision | Checked retirement plan that uses the same path for execution and recovery |

An implementation can put these operations in an async runner. It must also give a pull API to hosts that already own an event loop.

The reducer is the code that `decide` runs. It must be deterministic. It must not depend on a runtime, a clock, credentials or I/O. These rules apply to each call:

- The host supplies the current time, stable identifiers and immutable events.
- Set a maximum for events, ready steps and elapsed time.
- Keep reads, worker calls and sleep out of database transactions.
- A busy deployment must give other deployment keys their turn.

### Identity and revision

**`DeploymentKey`** combines the tenant, the host domain and the immutable identity of the owner. Give each environment, or each scope with its own control, its own key. If a release includes more than one environment, keep a separate parent promotion ID for it.

**`DesiredRevision`** is an opaque value from the host. A conditional update of the desired-state version in the store sets the order. Include the related inputs that the intent refers to, such as membership and policy, in the desired digest. It is an error to use the same revision again for different material.

**`PlanDigest`** covers these items:

- the schema version and the planner version
- the normalised desired graph, with the versions of packs and composites
- placements and resolved native names
- ownership scopes and revisions, and write footprints
- the revisions of the naming policy, the ownership policy and the rules
- the related inventory bindings
- search limits
- the selected implementations and the versions of the control mechanisms
- requested and effective settings
- stage boundaries and gate policy
- the owner and the necessary capabilities
- [baseline references](api/intent.md#admission-and-future-revisions)

The digest has a canonical form:

- The encoding is UTF-8.
- Map keys and set members are sorted. Lists of stages keep their order.
- Defaults are explicit and weights are integers.
- The digest is SHA-256 with domain separation.
- Typed addresses and names are in canonical form before the digest is calculated.
- Credentials, transient timestamps and presentation fields are not part of the digest.
- Evidence IDs or content versions that change a decision are part of the digest.

**`RunId`** identifies one execution of an approved plan. A duplicate submission resolves to that run. A later repair of drift for the same desired revision gets a new run and new baselines. `StatusVersion` increases when a public change is committed. It does not depend on the resource version of the host.

**Decisions.** Every decision refers to the plan digest, run, stage, scope, gate and expected gate generation. Thus a duplicate approval cannot consume the next gate. Store the accepted decision and the stage transition in one atomic commit.

## Orchestrator layout

The design divides the `bigip-orchestrator` crate into these modules:

| Module | Responsibility |
|---|---|
| `schema/` | Validation of application documents, expansion of composites and dimensions, slots and bridges |
| `naming/` | Name rendering, recognition, label resolution, name bindings, ownership decisions and adoption |
| `estate/` | Inventory views, role binding, resource and traffic graphs, placement, allocation, dependencies, activation, retirement |
| `application/` | Release policy, blue/green, canary, environment promotion, gates, rollback target and retention |
| `remediation/` | Projects a verified checkpoint, validates repair requests again and calls the ordinary estate compiler. The schedule, collection and comparison of audits are not in the orchestrator. |
| `reconcile/` | Validated input events, pure state transitions, scheduling, recovery and status projection |
| `runner/` | Bounded calls to the store, the outbox relay, the clock, and the direct or remote adaptor interfaces |

A host can import the estate planner alone. Application stages compile into estate changes. An application keeps each verified stage as a rollback target. A rehearsal with fixtures runs the same transitions until a gate, a terminal state or an error.

## State transitions

To *verify* is to read the authoritative state and compare it with the expected state.

| Phase | Durable fact and permitted progress |
|---|---|
| Planned | The exact plan and scope are registered. Observe, qualify, and get the claims and reservations for the next unit of execution. |
| Preflight | Examine ownership, identity, available baselines, capacity, forward and inverse support, and stage allocations. Qualify all operations and inverse recipes before the first change of the stage. Resolve future evidence at a verification barrier before any dependent action. |
| Preparing | Work on independent prerequisites in the configured limits. If an object is already satisfied, verify and record it. Do not get an inverse for it. |
| Activating | Examine the affected paths, member set, gate and traffic baseline again. Apply one admitted exposure change and verify its effect. |
| Verifying | There must be authoritative readback and readiness evidence for the affected scope. Wait for convergence until the configured deadline. |
| Awaiting decision | A verified allocation serves traffic. Store the current stage and evidence. Hold, promote or roll back as the scoped gate decides. |
| Recovering | Resolve uncertain submissions and stale qualifications. Keep the protected dependency set and the first failure. Only safe, independent recovery can continue. |
| Rolling back | Restore verified changes in reverse dependency order. After you restore an activation, wait for convergence and drain before you release its dependencies. |
| Settled | Record verified success, cancellation before effects, or verified rollback with the allocation that serves traffic. Release eligible claims and keep the retention references. |
| Blocked | Report the missing capability, changed baseline, unresolved operation or policy conflict. Report also the event that is necessary to continue. Protect all state that is not resolved. |

A wake condition is one of `Ready`, `At(time)`, `OnEvent(keys, rescan_at)` or `Settled`. Return the earliest applicable timer for leases, evidence expiry, retries and drains. A periodic scan recovers events that were lost.

The status includes these items:

- desired and active revisions
- plan and run IDs
- stage, phase and last verified allocations
- progress for each scope
- counts of outstanding work
- protected resources
- the original failure
- pending recovery IDs
- a suggested wake condition

Large lists are in pages. Configuration values and before-images stay private.

### Step and rollout semantics

#### Prepare

1. For each step, record the exact observation, the designated writer, the role epoch, the effective operation and the inverse.
2. Before you submit, read the resource again.
3. If the resource already has the desired state, verify it. Do not assume ownership.

These rules apply to a resource that the deployment does not own:

- If the resource has no owner and matches the desired state, it is an adoption candidate.
- If the resource has no owner and does not match, the step is blocked until the resource is [adopted](naming.md#adoption).
- If the resource is borrowed and does not match, progress is blocked.

#### Submit

Record the intent and dispatch it through the [work contract](execution-contracts.md#delivery-and-recovery). A receipt starts readback. If a module separates stored and active configuration, run its [policy apply](application-schema.md#policy-apply) step and verify the active version. A verified change keeps both the before-image and the observed after-image. If the delivery is unknown, the step goes into recovery.

#### Expose

A change that can admit traffic has its own barrier. This includes changes to routes, DNS, virtual servers and pool selection.

- Immediately before each exposure, examine the prerequisite revisions and the readiness again.
- A changed prerequisite makes the barrier invalid.
- Use explicit intermediate states to coordinate more than one control.

#### Evaluate

Each gate names these items:

- its scope
- the necessary samples
- the minimum observation period
- freshness
- thresholds
- the deadline
- the policy for missing data
- the authorised source of the decision

If mandatory evidence is missing, hold. Evaluate the explicit timeout action of the rule. Record the requested weights, the verified effective settings and the observed traffic independently. In the release checkpoint, keep the completed stages, the current verified allocation and the pending decision.

#### Recover

1. After a failure, stop all later activation that depends on the failed step.
2. Reconcile work that was possibly delivered before you issue an inverse that conflicts with it.
3. Restore only changes that this run made and whose after-images still match the [owned fields and entries](naming.md#shared-writes).
4. Examine the approved prerequisites again.
5. Verify the restoration against the saved value and owner. A new authoritative revision is permitted.

If a new revision changes only unrelated entries, a new fenced merge is permitted where it is qualified. If a consumer is not resolved, protect all its direct and indirect prerequisites. Independent branches can recover in parallel. Recovery stops at an [irreversible step](planning.md#step-kinds) and reports the options that remain.

#### Retire

1. After retention and drain, collect a new, complete inventory. Include the references from all affected projects, scopes, active plans and retained revisions.
2. Use the [retirement epoch](api/intent.md#inventory-and-relationship-consistency) to close the target to new attachments.
3. For each checked intent, delete one eligible candidate that the deployment owns.
4. Before you delete its dependencies, find again which objects are reachable.
5. Verify the absence of the object.

An incomplete inventory blocks deletion. A reference that is computed at run time also blocks deletion, until its [possible names are declared](naming.md#how-to-change-names). Adopted resources are kept unless their deletion has a separate approval. Borrowed resources, static resources and resources with external management stay protected.

#### Failure policy

The default failure policy restores the last verified stage. A release-baseline policy goes back through the previous stages. Each reverse transition has its own qualification and uses the saved checkpoint of its stage. Examine the current baselines again at each step. An explicit rollback target can be a retained, verified stage of the same release. If a target is not available, report a blocker with the current observed routing.

In the [two-site checkout example](../../fixtures/estate/checkout-two-site-release.json), there are two stages:

- Stage one assigns 500 basis points to green in east and leaves west on blue.
- Stage two requests full promotion at both sites.

If west refuses after east changes, restore east to 500. A full rollback then restores east to zero. A second copy of the approval for stage one cannot start stage two.

### Drift, replacement and cancellation

A wake-up tells the host to read the desired state again. One wake-up can combine more than one event. A new accepted revision supersedes work that did not start.

If a run is partially applied, obey these rules:

1. Record the latest successor that was requested. Issue no more forward work for the old revision.
2. Settle the active attempts. Use verification or compensation to reach the configured safe boundary.
3. Build the successor again from the actual state and evaluate its approval again.

Never put new desired values into a committed step. The same rules apply to deletion and cancellation. The cancellation of a host call stops only the local wait. A durable signal changes the intent of the deployment.

A settled run is immutable. An [independent audit](api/audit.md) can detect drift when no orchestrator runs. A separate consumer can request a new repair plan, subject to ownership and approval. Because of the shared planner lifecycle records, a host can replace either side independently.

Compare managed fields only. Report changes to [operational fields](application-schema.md#field-classes), such as a pool member that an operator disabled, and do not revert them. If ownership conflicts or an after-image is not the expected one, report the conflict for resolution. Two hosts must not continuously overwrite each other on a shared resource.

## External controller integration

Kubernetes controllers, OpenTofu or Terraform providers, Ansible modules and custom platforms are in their own projects. They use the same public contracts, in process or behind a service that the host operates. The library does not own a watch, a provider lifecycle, a playbook scheduler or an external broker. A protocol for a remote host must have its own version and its own negotiation of capabilities.

| Host | How it maps to the public API |
|---|---|
| Kubernetes controller | Use an owner identity with cluster scope, and the resource UID. On an event, read the resource and its dependencies again and submit material changes. Reconcile a bounded batch, project the verified status and schedule the next wake. |
| OpenTofu or Terraform provider | Map stable resource IDs to deployment keys. Use read and preview for refresh and planning. Record the approved digest and compare it again at apply. If the approval is stale, return a diagnostic that the plan changed. After a provider timeout, resume by run ID. Map import to `adopt`. |
| Ansible integration | Map check mode to preview and report a redacted diff. Use the same deployment key when the module runs again. In execution mode, report changed only for an actual change. For asynchronous use, return the identity of the pending run. |
| CLI or internal portal | Show the explanations of the rules and request stage approvals. Wait until a deadline, or return a run reference. A later process can resume the same run. |

### Example of a controller lifecycle

A controller for Kubernetes Services can do this work:

- Select its load-balancer class.
- Map a Service and its current endpoints to listener intent.
- Publish verified addresses through the Service status.

A separate resource for the rollout can supply the release policy. The controller handles the address allocation of the platform, endpoint readiness, watches, permissions and status conflicts. See [Kubernetes Services](https://kubernetes.io/docs/concepts/services-networking/service/#load-balancer-class) and [EndpointSlices](https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/).

1. **Identify the resource.**
   - Make the key from the cluster identity and the resource UID.
   - Include endpoint and policy changes in the digest of the material input, even if the Service specification is unchanged.
   - Before the first creation, set the cleanup obligation of the host.
2. **Submit conditionally.**
   - If the resource version or the store version is stale, read both snapshots again.
   - Do not start a duplicate run for an event that changes only the status.
   - The execution store is the authority for progress.
3. **Call `reconcile`.**
   - Convert the wake condition into the schedule of the host. A work result can also start another call.
   - Publish verified addresses for the resource identity that matches.
   - Keep detailed release progress in an applicable status or event stream of the host.
   - If a status update fails, retry it independently of the device work.
4. **Handle deletion.**
   - Request retirement and reconcile pending writes.
   - Verify the cleanup, or make sure that a transfer of ownership has explicit approval. Only then release the cleanup obligation of the host.
   - A resource that is created again with the same name gets a different key. See [Kubernetes object UIDs](https://kubernetes.io/docs/concepts/overview/working-with-objects/names/#uids) and [Finalizers](https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/).

To test your own host, do these four steps with ordinary input documents and a fake clock. Use an in-memory fixture authority. A cluster is not necessary. Include these cases:

- duplicate events
- updates that change only endpoints
- a restart between submission and status publication
- desired revisions that conflict
- deletion while work is pending
- creation again under the same name
