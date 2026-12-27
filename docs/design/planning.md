# Configurable estates and application releases

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Workspace](workspace.md) · [Estate definition](estate-definition.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and bindings](shared-catalogue.md) · [Naming and ownership](naming.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

An estate is a collection of resources, capabilities and relationships. A deployment selects a part of the estate, which is a subgraph. **Tier, environment, project, device size, HA membership and the source of configuration are independent choices.**

An operator can do these things:

- Give more than one role to a device.
- Use different rules in the same network.
- Manage only the resources that the operator owns.

[Applications](application-schema.md) can combine any BIG-IP modules, and [existing names](naming.md) stay as they are.

There are two planners:

- The **estate planner** finds where a service can run and which objects and paths it must have. It also finds how to change them safely.
- The **application planner** finds which releases serve which traffic, in what order, and with whose approval. It also finds where rollback stops.

Both planners compile to the same checked execution plan.

## Select scope before choosing the release stages

The host supplies inventory, desired resources and policy. The estate planner selects the scope and dependencies. The release planner turns the selected topology into [stages](../glossary.rst#term-Stage). The checked executor owns applying a stage.

<a id="planning-flow-diagram"></a>

<!-- diagram: linked plan-flow -->

![Desired resources enter the estate planner. Qualify the preview before admitting checked execution.](../guides/plan-flow.svg)

[Plan a two-site release](../../bindings/python/docs/reference/application/plan.md) · [Qualify and execute a stage](execution-contracts.md) · [Diagram source](../guides/plan-flow.dot)

<a id="planning-worked-example"></a>

Run the fixture with the Python binding installed. Inspect the east canary and the allocations for both sites in the promotion stage.

```bash
python bindings/python/examples/estate/estate.py release fixtures/estate/checkout-two-site-release.json
```

## Inputs and ownership

| Versioned input | Source | Contract |
|---|---|---|
| Inventory snapshot | Static file, CMDB, discovery adaptor or host | Stable device and group IDs, endpoint references, administrative and network scopes, labels, match keys and typed relationships. Declared and observed capabilities, capacity, timestamps, completeness and source revisions. |
| Role catalogue | Operator | Named capabilities and obligations, permitted operations, selectors, configuration policy, evidence requirements and defaults. More than one fleet can use the same role. |
| Estate policy | Operator or trusted plugin | Placement, exclusions, traffic paths, shared resources, dependencies, activation conditions, rollout limits, recovery and retention |
| Module packs | This project, vendors or operators | [Kinds, schemas, slots, policy apply and controls](application-schema.md#module-packs) for each BIG-IP module |
| Naming and ownership policy | Operator | [Naming rules, recognition rules, label sources, ownership providers](naming.md) and the folders that other tools own |
| Service intent | Host | An [application document](application-schema.md#application-document) or a resource graph, with a stable owner, environment, constraints and desired revision |
| Release policy | Application team, in the limits of the estate | Revision identities, eligible blue and green targets, traffic controls, stages, gates, verification windows and rollback scope |
| Observations | Adaptors and evidence providers | Resource identity, writer, current value and revision, provenance, coverage, health, role epoch, expiry and restoration evidence |
| Previous binding | Store or imported inventory | Previous placement, native names, address and capacity reservations, ownership and retained rollback targets. The planner uses these again unless the plan explicitly moves them. |

To join inventory records, use IDs that are stable in one administrative domain. Keep these five IDs separate:

- physical device ID
- configuration authority ID
- writer ID
- resource identity
- service ownership ID

The same VIP can occur on more than one device. Two projects can share a pair. A [native key](naming.md#identity) identifies one writable object by authority, kind, folder path and parent. Route domains and environments do not separate names.

Before you look for conflicts, resolve all aliases of one writable resource to one key. Reject collisions and references that do not resolve.

### Configuration axes

**Roles.** A role is a function. Examples are DNS publisher, L4 distributor, TLS termination, WAF enforcement, iRule execution, L7 service and egress SNAT. A customer can define other capabilities.

- Bind a role to a device, a group, a resource or a part of one of these.
- Names such as `t1` are labels that the operator selects.
- A device can host many roles and applications that have no relation to each other.

**Relationships.** A relationship has one of these types:

- traffic forwarding
- DNS answers
- route advertisements
- configuration replication
- failover
- shared capacity
- ownership
- environment promotion
- administrative delegation

Each edge carries its direction, scope, source and verification policy. An HA peer is not always a configuration peer.

**Management policy.** Set the management mode for each component. A role or a target binding can set a stricter limit. The modes are managed, delegated, borrowed, observe-only and static reference.

- Only managed and delegated resources go into the change set.
- Delegated resources change only through the [deployer](#bundles) that owns them.
- A static reference can have a mandatory health check or capacity check. Its configuration stays out of apply, compensation and retirement. Compensation is the use of an inverse to remove the effect of a change.
- A shared resource has a designated owner and explicit consumers. Shared use never gives permission to write.

**Configuration delivery.** The delivery mode belongs to a device group and a [sync domain](application-schema.md#sync-domains). You can limit it to a folder. It is never a property of a role, so one role can include synchronised pairs and independent pairs. There are three modes:

- an individual writer
- a sync group that has a designated writer and the necessary convergence of its peers
- independently programmed members, each with its own writer

Compare the declared mode with the device group that you observe for the folder. If they are different, block the plan. For each group, define the necessary member set, the order, the concurrency and the readback. For failover peers that you program independently, the default member set is `All`. Sync, save and failover are [explicit steps](#step-kinds), and each one has its own qualification.

**Serving policy.** This policy describes the devices that can receive traffic. The options are standalone active, active/standby, active/active, or a custom set of receivers.

- Supply evidence of the active role and the failover epoch independently of configuration delivery.
- A role change that is not in the plan makes the affected qualification and traffic gates invalid.
- A failover step in the plan records the role epoch that it expects to produce.
- Before you bind the role again, observe the group again and settle all outstanding attempts.

**Access profiles.** An access profile applies to a target and an operation. It gives an ordered selection of drivers, transports, adaptors, credential references, trust profiles and worker routes. It also gives rate limits and evidence requirements. The assignments for discovery, readback, verification and writes can be different on the same target. An operation is possible only if the project permissions, the provider capabilities and the estate restrictions all include it.

**Environment.** The environment is a scope and a promotion graph. Lab, UAT, Staging and Production can have different topologies, device versions and policies. Carry the approved release identity and the artefact digest from one environment to the next. In each environment, resolve the targets, references, credentials, addresses, allocations and baselines again. A baseline is the state that a change must start from.

### Rules and planner extensions

Both planners accept a declarative policy that has a version. They also accept a registry of named extensions, each with a version. This example shows a part of the policy of one operator. At validation, the schema must reject unknown operations, undeclared roles, duplicate keys and references without a binding.

```yaml
version: 1
scopes: [region, site, environment, project, service]
roles:
  dns:
    require: [dns.answer]
  edge:
    require: [ltm.l4, traffic.pool_selection]
    verify_members: all
  application:
    require: [ltm.l7, tls.acceleration, waf.policy, irule]
  egress:
    require: [snat.egress]
    management: static
delivery:
  - match: {folder: /LOCAL_ONLY}
    mode: independent_members
  - match: {device_group: shared-services}
    mode: sync_group
    serving: active_standby
  - match: {role: edge}
    mode: independent_members
    serving: active_standby
  - match: {role: [dns, application]}
    mode: individual
    serving: standalone_active
estate_rules:
  - id: select-green
    scope: {project: checkout, environment: production}
    select: {role: application, cohort: green}
    placement: {strategy: capacity_spread, distinct_from: blue}
  - id: edge-ready
    for_each: edge
    require_before: expose_target
    evidence: [target_verified, egress_available]
  - id: publish
    for_each: dns
    require_before: change_answer
    evidence: [all_selected_edge_groups_verified, route_ready]
release_rules:
  - id: l7-upgrade
    change_role: application
    steer_at: edge
    strategy: canary
    green_basis_points: [100, 500, 2500, 5000, 10000]
    gates: [readiness, errors, latency, snat_headroom]
    rollback: previous_verified_stage
  - id: edge-upgrade
    change_role: edge
    steer_at: dns
    strategy: canary
    green_basis_points: [500, 2500, 5000, 10000]
    gates: [edge_groups_ready, distinct_dns_targets, route_ready]
    rollback: release_baseline
```

The labels, weights and gate sets in this example are the choices of one site.

- `match`, `scope` and `select` accept roles, kinds, dimensions and any label.
- The first delivery rule that matches applies.
- A release rule supplies the default strategy and the limits. The `release` section of an application can select controls and stages in those limits.
- The inventory supplies the member lists and the relationships.
- A rule for a necessary role must resolve to the requested cardinality. If that role is missing, the intent is blocked.
- You can explicitly omit an optional role. A plan that has no DNS role has no DNS steps.

| Extension point | Input → output | Authority of the result |
|---|---|---|
| `InventorySource.snapshot` | Scope and revision cursor → consistent snapshot, or deltas with completeness markers | Supplies candidates. A gap causes a new snapshot or blocks the affected work. |
| `ModulePack` | Kind, version and field values → validated resource, slots, bridges, implicit objects, policy apply and controls | Defines the meaning of a kind. The worker adaptor proves what a device supports. |
| `CodeAnalyser.analyse` | Source, language and version → references, requirements, computed names and diagnostics | Reports the dependencies of the code. An incomplete result protects every object that a computed name can match. |
| `ContentConverter` | Document or observed objects ↔ structured content, with a list of all content that the converter does not understand | The planner uses it only if the rendered result matches the original. |
| `CompositeKind.expand` | Parameters and dimensions → components and references | Produces ordinary components. The planner validates them like all others. |
| `NamingPolicy.render` / `recognise` | Logical ID, component and kind, owner, deployment, authority and permitted folder, dimensions and declared dependencies → proposed native key with rule ID, version and explanation; or observed object → evidence and candidates | Suggests names and matches. It cannot grant ownership. |
| `OwnershipProvider.read` / `claim` / `relinquish` | Native key, requested scope, observation and store records → lifecycle owner, scoped grants, evidence or a claim to commit | Decides ownership in the limits of the authority that the policy selects. |
| `RoleResolver.resolve` | Snapshot, intent and roles → candidate bindings, exclusions and reasons | Adds constraints and labels. Evidence from the driver controls eligibility. |
| `PlacementPolicy.place` | Constraints, eligible bindings, previous placements, capacity and reservations → ordered candidates and provisional reservations | Ranks the alternatives in a reproducible order. The store admits reservations conditionally at execution. |
| `EstatePlanner.requirements` / `place` / `compile` | Bound intent and rules → resource graph, changes, dependencies, gates and recovery obligations, in the three calls that [intent](api/intent.md) gives | Replaces or extends the generation of the graph. This includes custom resource types. |
| `ReleasePlanner.stages` | Release, graph, previous verified allocation and permitted controls → ordered stage intents and rollback targets, as in [intent](api/intent.md) | Can replace the stage generator or customise one strategy. Each stage goes through estate planning and validation. |
| `ReleaseControl.describe` | [Control](application-schema.md#controls), candidate placements and capabilities → eligible mechanisms, generated resources, dependencies, limits and selection unit | Supplies constraints before the final placement. |
| `ReleaseControl.compile` | Selected mechanism, bound resources, verified start and requested settings → ordered actions, effective settings, exposure barriers, readback, drain and inverses | Must stay in the declared resources and the supported transitions. A setting that is not supported blocks the stage. |
| `GatePolicy.evaluate` | Gate definition, scoped evidence, decision history and supplied time → pass, hold with wake condition, or reject with reason | Evidence providers collect measurements. Policies evaluate immutable input. |
| Resource semantics: `ResourceSchema`, `Normaliser`, `ResourceComparator`, `ResourcePlanner` and `ResourceVerifier` | Kind and schema version, desired and observed values → normalised comparison, dependencies, changes, inverse and necessary capabilities | The roles of the [adaptor](api/adaptor.md#one-meaning-for-each-field). Together they implement the resource semantics of a pack. It does not bind a worker, validate a plan or give authority to submit: these are three other interfaces. It must normalise both sides, so `/Common/192.0.2.10:443` and `192.0.2.10:443` are equal in `/Common`. Qualification at the worker validates them on the selected writer. |
| `Deployer` | Bundle and previous artefact → predicted effects, submission, inspection and restoration | Changes only its declared footprint. |

Extensions return data and diagnostics. During planning, there are no side effects on a device and no access to a queue. Supply the time and the evidence as inputs. In the plan, record the exact version, the defaults and the materialised output of each extension. A host that is not written in Rust can submit the same versioned graph or stage representation through a validation API.

#### Resolution order

Apply the policy settings in this order:

1. Apply the defaults.
2. Apply the role.
3. Apply each entry in the `scopes` list of the policy, from the least specific to the most specific.
4. Apply the explicit deployment settings.

Each scope is a label key. Thus an organisation can add a region, a business unit or a customer, or change the order. If a target has no value for a scope, skip that scope. In one scope, sort the rules by declared priority. Reject assignments that have the same rank and conflict.

Settings from different rules combine as follows:

- All denials of permission apply.
- A capability is available only if every rule includes it.
- All prerequisites apply.
- The stricter value of a limit applies.

An application policy cannot weaken a role that must have all its peers. An override cannot make a static resource writable. Such a change must have an explicit revision of the administrative policy. For every decision, record the rule that applied, the other rules that matched, the source revision and the exclusions.

### How to write an extension

Select the simplest level that can express the rule.

| Level | Use | Contract |
|---|---|---|
| Expression | Selectors, conditions, names and label values | A documented subset of [CEL](https://cel.dev). It has types, no side effects and a limited cost. It has no access to the clock, the network or files. |
| Template | Composite kinds, naming rules and policy bundles | Versioned YAML or JSON that agrees with a published schema |
| Process | An algorithm of the customer in any language | One JSON request on standard input and one JSON response on standard output |
| Rust trait | Packs with code, and hosts that contain the planner | Compiled into the host. A dynamic library ABI is not necessary. |

A process extension receives the operation and its complete input. It returns `result` or `error` in the same envelope as the language bindings.

```json
{"version": 1, "extension": "acme-naming@4", "operation": "naming.render",
 "input": {"logical_id": "payments/checkout/entry{site=east}", "kind": "ltm/virtual", "labels": {"port": "443"}}}
```

```json
{"version": 1, "result": {"path": "/Common/VS_CHECKOUT_443", "rule": "east-legacy"}}
```

These rules apply to a process extension:

- Run the process with a deadline and with size limits.
- Give it only the environment variables that its registration names.
- Never give it device credentials.
- Identify the exact executable by its digest.
- A non-zero exit, more output than one response, or an unknown field is an error.
- Store its output in the plan. Thus recovery never has to run it again.
- Validate its output in the same way as all other input that you do not trust.

## Interchange between planners

A customer planner must supply or accept at least these logical records. The [planning interfaces](api/intent.md#independent-planning-interfaces) define where each record becomes concrete. The host can replace one planning pass or supply the complete graph. Store typed records with a schema version. Before admission, resolve the IDs in the tenant and the administrative domain that contain them.

| Record | Fields and meaning |
|---|---|
| `Binding` | Stable ID, role assignments, labels, inventory revision, authority, sync domain and necessary member IDs. Delivery mode for each folder, worker route, access profile, fault domains and management mode. |
| `Placement` | Deployment key, logical ID, authority and binding ID. Each placement resolves to one native key for this revision. |
| `Resource` | Canonical native key, placements, the component and part that own it, kind and schema version, labels, effective owner and desired value reference. Field classes, sharing policy, read projection, capability requirements and retention. |
| `NameBinding` | Placement, native key, name source and rule version, ownership evidence, adoption record and bound revision |
| `OwnershipClaim` | Native key, deployment, logical ID, lifecycle or [content scope](naming.md#shared-writes), approval, evidence and revision |
| `Relationship` | Source, destination, typed relation, link settings, scope, direction, verification rule and provenance. A reference can go from one authority to another. |
| `ControlPoint` | Resource ID, control type, eligible targets or modes, mechanism ID and version, and generated resource IDs. Selection unit and eligible population, granularity, scope, exposure conditions, convergence checks and drain checks. |
| `StageIntent` | Release and stage IDs, predecessor stages, selected cohorts, start predicates and baseline references. Requested and effective control settings after each change. Gate IDs, failure policy, retained targets and rollback destination. |
| `PlanStep` | Stable ID, [step kind](#step-kinds), resource or bundle, exact member or group writer, action, reversibility and prerequisites. Claim revisions, write footprint, conflict keys, evidence requirements, affected traffic, inverse requirements, wave and source rules. |
| `Bundle` | Deployer and version, artefact digest, footprint, previous artefact, predicted effects and completion evidence |
| `Barrier` | Necessary step IDs and evidence, scope, freshness window, completion predicate, timeout response and the dependent actions that stay closed |

For a complete candidate assignment, the planners exchange data in this order:

1. The estate planner supplies a validated serving graph and feasible control points. These contain logical references. Native names are bound after the release stages pass the placement checks.
2. The application planner sends stage intents for that graph.
3. The estate planner converts each intent into a directed acyclic graph (DAG) of steps. It also examines the intermediate allocations and the resource reservations.
4. The validator rejects references outside the authorised scope, semantics that it does not recognise, and arbitrary executable content.

Thus a customer can select a different staging algorithm and does not have to write the safety checks for many devices again.

For an independently programmed pair, one logical virtual server produces two physical steps. For state that is not synchronised, use a separate configuration authority for each peer. For the traffic transition, also use a conflict key that the group shares. A sync group is different: it has one common configuration authority and a designated writer. This distinction keeps two independent before-images, also when both devices have an object at the same path.

### Step kinds

| Kind | Examples | Inverse |
|---|---|---|
| Object change | Create, update or delete one resource | Restore the saved fields and entries in the [approved scope](naming.md#shared-writes). If the object did not exist before, the inverse restores its absence. |
| Policy apply | Apply an access or WAF policy, publish an LTM policy draft | A candidate: restore the stored value, then apply it. It is an inverse only after a restore of that content is proved. |
| Group operation | Sync, save, fail over | Defined for each operation in the list below |
| Bundle | An AS3 declaration, iApp or Terraform module | A candidate: deploy the previous artefact again. It needs a qualified replay, and a check of the earlier effects and of the content outside the bundle that stays. |
| External action | Change ticket, external DNS record, CMDB update, acceptance test | Declared by its provider, or none |

**Sync** names its source, destination group and sync domain. If another member has changes that the sync will overwrite, block the sync. After you restore configuration on a synchronised group, another sync is necessary.

**Save** writes the running configuration to disk.

- A save can include the changes of other writers. Thus, before approval, list the unsaved changes that are not in the plan.
- After each later restoration, another save is necessary.
- BIG-IP also saves without a request. In version 21.1, the creation or deletion of a WAF policy saves the full configuration in a few seconds. A GTM change saves the GTM part after a delay. The delay is a setting, and its default is 15 seconds. The same setting can stop this save. After a manual sync, the devices that receive the configuration save it.
- Never use a restart to discard unsaved changes.

**Fail over** names a traffic group, its current device and its destination. The inverse fails back. The inverse is available only while the former active device is healthy and still holds the configuration that was recorded for rollback.

**Irreversible steps.** If a step has no inverse, these rules apply:

- The plan must declare that the step is irreversible and give the reason.
- The role that the policy names must approve the step.
- Put the step after every check that can run without it.
- The plan marks the step as a point of no return. It lists the rollback targets that the step removes, and it shows which recovery is still possible.
- If an inverse is missing and the plan does not declare this, it is an error.
- The transaction sends such a step only after the program accepts it. A program or a call can forbid such steps. Refer to [See the preview](layers.md#see-the-preview).

### Bundles

Some tools change many objects together. AS3 submits a declaration for a tenant, an iApp owns the objects that it created, and a Terraform module has its own state. The planner handles such a change as one bundle.

1. Declare the footprint as exact native keys or as a closed folder. Claim all of it. Block direct steps and other bundles that overlap it.
2. If the tool supports a dry run, use it. If not, compare the artefacts and mark the prediction as incomplete.
3. Before submission, save the previous artefact and make sure that its digest is correct. If there is no previous artefact, the step is irreversible.
4. Submit one time. Keep the task ID of the tool as the receipt, and use it to inspect an uncertain result.
5. Read back every object in the footprint. There must be [independent evidence or isolation](api/runtime.md#worker-backend-operations) for the boundary. If the bundle caused a change outside its footprint, verification fails and reports a conflict.

A control point in the footprint changes through the same deployer. Thus a release can ramp weights in an AS3 application and does not write to its pools directly. Bundles usually cannot use the [device fence](execution-contracts.md#delivery-and-recovery). They must have the exclusive footprint policy that the same section describes.

## How the planner compiles a plan

The planner compiles a plan in eight passes:

1. **Expand the symbolic intent.**
   - Record the exact revisions of the inventory, policy, packs, planner, capabilities and intent.
   - Run the [initial validation](application-schema.md#validation).
   - Trace the necessary serving paths from the selected entry points. Include conditional dependencies.
   - Keep consumers that are out of scope as protected references.
2. **Rank the candidate placements.**
   - Filter by tenant, project, role, locality, versions, health, failure domains and known requirements.
   - Use previous placements that are still valid before new ones.
   - Apply the placement policy. If candidates are equal, use stable authority and member IDs to set the order.
3. **Expand against the candidates.**
   - Bind the placement dimensions and evaluate the branches that depend on the target.
   - Add bridges, implicit objects and resources from `ReleaseControl.describe`.
   - Examine the capabilities, references and constraints again on the expanded graph.
   - Add all new role requirements to the search.
4. **Complete the placement and the allocations.**
   - Examine complete paths, affected consumers and relationships between authorities.
   - Validate the stages from the release planner against the available mechanisms.
   - Count VIPs, TLS capacity, connection budgets, shared egress and retained rollback capacity in explicit units.
   - A necessary measurement that is missing stays unknown and blocks qualification.
   - Show each relocation and each temporary use of double capacity.
   - The plan only suggests reservations. Only execution admits them.
5. **Bind names and owners.**
   - Use existing name bindings again.
   - [Render names](naming.md#naming-policy) for new resources, look for collisions and resolve ownership.
   - Report each match without an owner as an adoption candidate.
6. **Compile the changes.**
   - Run `ReleaseControl.compile` for each stage and placement.
   - Compare the normalised projections.
   - Convert the logical changes into [steps](#step-kinds) for each authority and each member, in a [safe order](object-model.md#the-order-of-steps). Include policy applies and group operations.
   - Give each step its [baseline references](api/intent.md#admission-and-future-revisions), owners, inverse requirements, dependencies and verifier identities.
   - Keep the serving graph separate from the execution DAG. The serving graph can contain cycles, because of bidirectional traffic and shared egress. If the execution DAG contains a cycle, reject the plan and report the related rule IDs.
7. **Build barriers and waves.**
   - Group the work by affected scope, readiness, exposure, shared capacity, conflict keys and failure domain.
   - Make sure that the prerequisites of every path that becomes exposed are satisfied.
   - Examine the barrier again immediately before a traffic change.
   - For independent peers, record a partial configuration as an intermediate condition. A peer can receive live traffic while its configuration is incomplete.
   - Each intermediate state must have a permitted transition. If it does not, hold for a maintenance procedure.
8. **Validate and explain.**
   - Reject incomplete coverage, unsupported operations, ambiguous ownership and irreversible steps that are not declared.
   - Reject missing rollback capacity, allocation totals outside the policy, unsupported split points and unqualified activation.
   - Write a redacted explanation. It shows the selected and rejected targets, the resolved names and their rules, the effective policy and the points of no return. It also shows the change order, the protected resources, the failure scope and the expected traffic changes.
   - Stable order and recorded inputs produce a reproducible plan digest. The preflight of the execution reads mutable evidence again.

The shared validator always enforces these rules:

- identity
- write authority
- exclusion of conflicts
- dependency order
- verified activation
- immutable rollback evidence
- safe retirement

A custom planner can select one of the valid plans. A placeholder for unknown state cannot satisfy a prerequisite.

### Candidate search and termination

Passes 2 to 4 use a bounded search:

1. Select the next requirement that is not resolved. Use a stable order of dependencies and logical IDs.
2. Try the candidate with the highest rank that remains.
3. If expansion adds requirements, rank candidates for those requirements with the tentative assignment in scope.
4. Count each provisional allocation one time for each physical resource.
5. If a branch fails, discard its derived resources and reservations. Record the constraint that failed and try the next candidate.
6. If there are no more alternatives, go back to the previous choice.

Keep an implementation that is already bound, unless an explicit replacement is authorised.

Record the search budget, the expansion depth and the limits on object counts in the policy. Count the assignments that the search tries. This count does not depend on elapsed time or on the order of the workers. In one branch, reject recursive expansion. Skip a state that the search examined before. To compare states, use the assignment, the selected alternatives, the outstanding constraints and the provisional allocations.

The search can end without a placement in two ways:

- If no candidate remains, there is no feasible placement.
- If the search reaches a limit, the search is incomplete.

Neither result produces executable work. Return the rule that set the limit, the bindings that the search tried and the reasons for rejection. If the host timeout occurs, the planner stops and does not select a partial result.

A later pass never silently changes the placement, expands the footprint or relaxes the policy. A name collision, a changed claim or an undeclared dependency blocks compilation with a diagnostic. If evidence changes at execution, validate the plan again. If a material decision changes, a new plan is necessary.

**Example.** The preferred east target supports the virtual server. It does not have the capacity for the WAF bridge that its selected composite adds. The planner discards the tentative VIP and capacity entries of that target and evaluates the next eligible target. If you reverse the inventory order, the assignment, the explanations and the digest must be the same.

If the budget is one assignment and a second candidate remains, the planner returns an incomplete search. It commits no reservations.

### Composable plan shapes

The planner has one input, a general `ServiceGraph`. The graph contains typed nodes, one or more entry points, sets of relationships and explicit activation points. Application documents compile into it, and a host can supply it directly.

- A service that has only a listener can use a virtual server as its entry point.
- An application stage can control an intermediate distributor.
- An existing resource can be an observed prerequisite that other deployments share.
- If a graph publishes a DNS name, the rules for serving paths and publication apply to it.

The types `Manifest`, `ServingPath`, `Ingress` and `Release` have a narrower shape than a `ServiceGraph`. They must have a wide IP of type A and exactly two pools for each listener.

The set of default strategies for an application is small.

| Strategy | Second cohort | Sequence | Rollback |
|---|---|---|---|
| Blue/green | Yes | Prepare the new cohort, then switch | Switch back while the old cohort is retained |
| Canary | Yes | Increase the share of the new cohort in each scope until it has all the traffic | Previous verified share, or the release baseline |
| In place | No | Change existing objects in dependency order, one failure domain at a time | Saved values |
| Rolling failover | No | Change the standby, examine the result, fail over, observe, then change the other member | Fail back until the second member changes. After that, restore in place. |
| Mode promotion | No | Move a security policy from staged or transparent to enforced or blocking | Previous mode, in the [approval limits](application-schema.md#controls) |
| Custom | Optional | Supplied by a `ReleasePlanner` | Declared for each stage |

During a rolling failover, the two members are different for a time. This strategy is applicable to independent peers, or to a sync group that has automatic sync set to off. In all other cases, block it. A failover moves every application in the traffic group, so list them all in the plan.

These rules apply to weighted controls:

- Use integer basis points that have a total of 10,000 for each split. A scope that you omit keeps its previous allocation.
- A custom strategy can add more targets, pauses, a sequence of regions and reversals.
- In Rust, `ReleaseStrategy` gives the stages and `TrafficControl` gives the edits for a share. `ReleaseView::stages` checks the stages: each scope is known and not excluded, each share changes and is a multiple of the granularity of the control. `EstateTransaction::use_traffic_stage` checks the control: it changes only the objects that it declared, on all the devices of the scope. The preview and the prepare compare the share on each device with the plan. The journal keeps the shares and the version of the control. A pause is a decision of the host between two stages.
- Each split that you specify must include every cohort, also a cohort with a share of zero.
- The compiler examines every intermediate distribution and records the values that the device supports.
- By default, the settings must be exact. Rounding is possible only with an explicit tolerance and a deterministic rounding rule.
- Show the requested and the effective values before approval.
- Never round a required zero to a positive share.
- Use the verified effective settings for rollback. Use separate observations for traffic gates.
- Nested controls must have an explicit order and a traffic model for each path. By default, one split changes for each path in each stage.

## The application, the estate and the adaptor

The application owns the service and the release intent. The estate makes a plan for the topology that serves, under the policy of the operator. The adaptor tells the estate what each operation means on an authority and what it can prove. Shared execution alone does not give the two handoffs below.

The release path now uses estate allocation and the estate transaction runner for each stage. Its input has physical IDs and a fixed manifest, and it calls `Plan::build` and `allocate`, not `Plan::for_placement`, which checks the change rules. Its backend gives success or an error for one object. The existing rollout and fixture behaviour stays through compatibility entry points while the general path takes over.

### Application and estate

| Direction | Contract |
|---|---|
| Application to estate | A versioned logical service graph: entry points, typed dependencies and imports, requested roles or capabilities, purposes of allocations, management intents, acceptable alternatives and release limits. An explicit physical binding can stand for an adopted resource, with the same ownership and capability checks. |
| Estate to application | A scoped candidate view: logical placements, the serving graph and the feasible control points. It includes the populations and selection units, granularity, distinctness, readiness and drain needs, shared dependencies, rollback limits, verified controls, and typed reasons why a candidate was excluded. A release strategy works on stable logical references. The explanation keeps the physical details. |
| Application to estate | Stage intents with checkpoints, transitions, tolerances, gates and rollback targets. A stage can ask for one or more settings, a hold, a change of mode or a scoped reversal. The verified settings before it are the baseline, and a setting that a stage omits keeps its value. |
| Estate to application | A validated plan, or a typed request for refinement, with the requested and effective settings, alternatives, obligations and reasons. Execution publishes outcomes by the same logical references. |

A release rule can ask for a canary of five percent, a place to steer and an observation window. The estate binds that control to a mechanism that can serve that population, includes each writer and serving member, and checks that the observations and the inverse are possible. A typed exclusion, such as cohorts that DNS cannot tell apart or too little capacity, lets the planner try another candidate within the same request. The application decides if another control position, another granularity, an in-place release or maintenance is acceptable. The selection is frozen for approval, and a changed choice is a new candidate.

**The place and plan loop.** On a pinned inventory and capability snapshot, the planner explores placements and mechanisms together. A stage or a mechanism can give typed new requirements to the bounded search. Rejections and search limits stay on their candidate. Then the choice, the outputs of extensions and the baselines are frozen before admission. Workers continue approved stages from verified checkpoints, also a brownfield deployment that is already at a split that is not zero.

**Replacement points.** An application needs only a service shape and a policy choice to use the built-in packs. Composites, naming, release strategy, control mechanisms and gates are each replaceable. A strategy gets the same candidate and checkpoint data as the built-in one. A mechanism describes its resources, capabilities, settings and exposure before the selection, and its compiler gives semantic operations and barriers with a pack version and an explanation. An evidence provider gives scoped observations to a pure gate. Native-language code uses the same contracts as Rust and external planners. The defaults are ordinary packs, so an adopted listener, an imported policy of a security team or a delegated bundle keeps its names and ownership.

### Estate and adaptor

| Direction | Contract |
|---|---|
| Estate to adaptor planner | Logical operations bound to candidate authorities, native identities, allowed routes and requested guarantees, with topology, ownership, writer and member limits, earlier evidence and the expected scope. The adaptor alone accepts the same inputs for one authority, without an estate. |
| Adaptor to estate planner | Observations and capability evidence, and a pure preview of effects: footprints, coverage gaps, possible implicit effects, verification and inverse needs, eligible atomic units, and obligations outside the authority. It asks for new observations when the evidence is not sufficient. The result is provisional until the live path qualifies. |
| Estate to execution | Work with operation IDs, pinned versions, member or writer policy, allowed bindings, proofs and claims, approved bounds of effect, and the dependencies to verify before submission. The worker resolves its own session and secret grants. |
| Worker to estate and application | A qualification for the authority, route and principal, or a typed refusal, then receipts and scoped evidence. Running, active, serving, peer and saved outcomes are separate. A verified device effect can pass one gate while the estate waits for the serving population. |

- **The estate sees the expanded footprint while it plans.** An edit of one entry that replaces a shared table shows its full footprint before the estate reserves work or approves an edit of another tenant. With incomplete visibility, it asks for bounded observations or selects another candidate. A wider footprint or a route that was not approved goes back through validation and approval.
- **Independent peers** have separate baselines. A sync domain has its own writer and member evidence. Routes for discovery, verification and writes are separate from the authority and from the transport of the worker.
- **One reading of desired state.** The placement rule bridge now maps a closed kind enum to tmsh names, scans text for paths, and treats an unknown observation as a modify. Rules instead get the canonical key and action, or an unresolved action, typed reference edges, semantic deltas, coverage, ownership, and the logical and physical scopes. A rule that depends on create or modify gets evidence, explicitly allows both, or holds. The policy check and execution use the same qualified reading.

### Prove both boundaries with one service

A brownfield checkout service whose listener and names must stay:

- Adopt only the approved fields of the listener, borrow the policy of a security team and an egress path, and use a control mechanism of the customer for a shared table.
- On independent edge peers, separate baselines and a verified readback of the control on both before readiness.
- In a second estate, a delegated bundle can change only its own folder. In a third, DNS cannot tell the two cohorts apart, because they use the same address.

The same service graph runs in all three, with the built-in release strategy, a typed strategy of the customer in an installed binding, and an external planner that gives stage intents. A direct adaptor call makes the same table change. With equal inputs, the direct and estate paths agree on the differences, the widened footprint, the eligibility and the recovery needs. An unknown create or modify holds where the policy separates them. A read permission does not qualify a write. A narrower capability of the worker stops the exposure. A change of only the dispatcher exercises replacement. A restarted worker inspects the first attempt and resumes from the verified checkpoint with the recorded outputs of the extensions.

**A customer extension, end to end.** A customer pack gives a kind, inventory and placement functions, an allocator and a naming policy. Each part registers alone, in Rust or in one binding, and each can run in its own host. Inventory gives custom nodes. Placement gives constraints or preferences. Expansion adds logical dependencies. Compilation makes registered actions and barriers, such as reserve the address, verify the firewall path, configure and verify the listener, then publish DNS. The user selects where each external operation runs, and the planner needs evidence from each one before exposure. The acceptance case is a `VipPool` kind, a placement rule, a fixture allocator and a brownfield naming policy, from Rust and one binding: a snapshot round trip with the custom kind, a preview with no write, two allocations in a race, a lost reply to a reservation, an adopted name that stays, an allocation selected at execution, a release after a verified drain, and a provider of a different version. The [allocation steps](api/intent.md#allocations-outside-the-journal) apply. A pack that adds an external operation gives its effects, the resources that it affects, an authorised executor, evidence of completion and its inverse obligations. It cannot grant itself access or add executable content to a plan.

## Four-layer global estate

This example shows the difference between a DNS lookup and the connection that follows it. Each box is a role that can have many placements.

```mermaid
flowchart LR
  C[Client] -. FQDN lookup .-> G["T0 · GTM"]
  G -. DNS answers .-> V["VIP set"]
  R["BGP advertisements"] -. reachability .-> V
  C -->|"connect to VIP"| A["T1 · anycast L4 distributors"]
  V -. eligible receivers .-> A
  A --> B["T2 · blue L7 devices"]
  A --> N["T2 · green L7 devices"]
  B --> S["T3 · shared static SNAT"]
  N --> S
  S --> O[Origins]
```

| Role in this estate | Operational contract |
|---|---|
| T0 GTM | Standalone active devices. Record each selected writer and its answers. Before a DNS change, all affected T1 groups and all necessary route observations must pass. |
| T1 global LTMs | HA peers with independent configuration. Create one step and one baseline for each peer. Program both peers explicitly and make sure that both are correct. Never schedule a configuration sync for these device groups. Record advertised prefixes, eligible receivers and L4 distribution independently. |
| T2 application LTMs | Thousands of standalone active targets. Install the configuration for accelerated TLS, LTM, WAF and iRules on a separate green cohort. Before you send traffic to a device, there must be evidence for that device and for the application path. |
| T3 egress | Static HA SNAT devices that many T2 devices share. Examine the configured egress path, the expected source identity and the available headroom. Exclude these devices from every write set and cleanup set. |

The example policy uses active/standby as one possible HA mode. The traffic roles, the order of the peers, health checks and failover mechanisms come from the inventory and the rules of the operator. Record HA and configuration replication separately, also in an estate that uses both.

**New service.**

1. Examine the T3 dependencies.
2. Prepare T2. Make sure that each selected path operates correctly.
3. Prepare the T1 peers. Make sure that the group has the correct configuration and is ready to serve traffic.
4. Validate route exposure separately. Include the paths that an existing advertisement can already expose.
5. Only then, make an eligible T0 change.

A route change is an activation step in each place where it can admit traffic. External routing can be read-only evidence or a provider action with its own qualification. If there is no proof of a necessary external transition, block activation.

**T1 failure before publication.**

1. Stop all dependent activation. The number of GTM writes is zero.
2. Reconcile each uncertain T1 submission.
3. Restore each changed peer to its own before-image.
4. Make sure that all affected forwarding paths operate correctly, and drain new traffic.
5. In the order that the dependencies set, restore the changed T2 configuration and remove the new T2 resources that this deployment owns.

A T1 path that is not resolved protects only its own direct and indirect dependencies. T3 stays static. This procedure is the general rule of reverse dependency order for the recorded changes. It does not depend on tier numbers.

**L7 upgrade.**

1. Show the [split mechanism](application-schema.md#how-a-split-becomes-device-changes) and the generated resources on each T1 peer.
2. Prepare green on different T2 devices while blue stays available.
3. Ramp at T1. At each step, make sure that both peers of every affected group are correct.
4. During the policy window, examine the observed traffic, TLS and application health, WAF readiness, error rate and egress headroom.

A stage that fails restores the previous verified split. A full rollback goes back to the original blue allocation, and then retires green. If the front door does not change, GTM and BGP stay out of this change set.

**T1 upgrade.**

1. Prepare a second T1 cohort, with both members of each HA group. Use T2 paths that are already verified.
2. Use T0 to move traffic only if its answer sets can distinguish the cohorts.
3. Record DNS convergence, route visibility, existing connections and observed distribution separately.
4. Keep the previous cohort available during the drain and the rollback window.

If both cohorts advertise the same anycast VIP, a DNS weight cannot select between their receivers. In that case, there must be VIPs that you can steer independently, or a routing policy with explicit support.

### The same rules at different scales

| Estate | Policy and expected plan |
|---|---|
| One HA pair | Select exactly one group. Resolve its delivery and serving policy, then plan the pool and the virtual server directly. GTM, a routing provider, more tiers and an external queue are not necessary. If the pair does not have capacity for two cohorts, block blue/green. Offer in-place or rolling failover for explicit selection. |
| Hundreds of mixed-size GTM and LTM devices | Resolve the project, environment and application boundaries first. Select eligible devices by capabilities, reserved and spare capacity, failure domains and locality. A project can use dedicated devices, shared partitions or an external DNS owner. An update to one service includes its direct and indirect dependencies and takes shared consumers into account. |
| Lab → UAT → Staging → Production | Promote the same release digest through environments that have independent plans and their own gates. Lab can use one listener, UAT a pair and Production an estate with many regions. If a Production stage fails, the lower environments stay verified. |
| Combined network | Use the policies above again in named scopes. One project can use its own planning extension or deployment strategy. The central estate still enforces ownership and the limits of shared devices. Scheduling and rollback follow resource conflicts and traffic dependencies from one scope to another. |

### Scale and contention

**Inventory.** Index the inventory by scope, role, capability and reverse resource reference. At approval, record the exact members of each cohort. If the membership or the writer changes, plan the affected part again. A new inventory timestamp alone does not have to make an unrelated deployment invalid. Include the related input versions and the selection evidence in the plan digest.

**Work.** Store the graph one time, and read ready work in pages for each wave. Use stable step IDs, a bounded ready set and incremental dependency counts. Divide a large fan-out by region and failure domain.

- Apply the global, project, site, group and device concurrency budgets together.
- Let independent targets prepare in parallel. Put explicit barriers before they converge on shared distributors.
- Schedule fairly between projects.
- Gate activation on the actual set of necessary members. Partial success is permitted only if an explicit eligibility rule excludes the failed targets from traffic.

**Conflicts and capacity.** By default, a write excludes all other writes on the same authority. Use narrower conflict keys only with proof that operations, rollback and actions on the full device cannot interfere.

- Shared dependencies on GTM, routing and SNAT often limit projects that are otherwise independent.
- Model capacity reservations separately from write claims. A static dependency can use capacity and does not give a right to change it.
- Hold rollback capacity until the retention window closes.
- A plan that waits for human approval must release its execution claims at a stable boundary. It keeps its reservations and protected references. Before it continues, it must examine them again.
