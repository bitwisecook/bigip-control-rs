# Configurable estates and application releases

**Proposed design** · [Workspace](workspace.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and wrappers](shared-catalogue.md) · [Naming and ownership](naming.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

An estate is a collection of resources, capabilities and relationships. A deployment selects a subgraph. **Tier, environment, project, device size, HA membership and the source of configuration are independent choices.** An operator can assign multiple roles to a device, use different rules within the same network and manage only the resources they own. [Applications](application-schema.md) can combine any BIG-IP modules, and [existing names](naming.md) stay as they are.

The estate planner answers “where can this service run, which objects and paths does it need, and how can we change them safely?” The application planner answers “which releases should serve which traffic, in what order, under whose approval, and where should rollback stop?” Both compile to the same checked execution plan.

## Inputs and ownership

| Versioned input | Supplied by | Contract |
|---|---|---|
| Inventory snapshot | Static file, CMDB, discovery adapter or host | Stable device and group IDs, endpoint references, administrative and network scopes, labels, match keys, typed relationships, declared and observed capabilities, capacity, timestamps, completeness and source revisions |
| Role catalogue | Operator | Named capabilities and obligations, allowed operations, selectors, configuration policy, evidence requirements and defaults. A role is reusable across fleets. |
| Estate policy | Operator or trusted plugin | Placement, exclusions, traffic paths, shared resources, dependencies, activation conditions, rollout limits, recovery and retention |
| Module packs | This project, vendors or operators | [Kinds, schemas, slots, policy apply and controls](application-schema.md#module-packs) for each BIG-IP module |
| Naming and ownership policy | Operator | [Naming rules, recognition rules, label sources, ownership providers](naming.md) and folders owned by other tools |
| Service intent | Host | An [application document](application-schema.md#application-document) or resource graph, with a stable owner, environment, constraints and desired revision |
| Release policy | Application team within estate limits | Revision identities, eligible blue and green targets, traffic controls, stages, gates, verification windows and rollback scope |
| Observations | Adapters and evidence providers | Resource identity, writer, current value and revision, provenance, coverage, health, role epoch, expiry and restoration evidence |
| Previous binding | Store or imported inventory | Prior placement, native names, address and capacity reservations, ownership and retained rollback targets. Reuse these unless the plan explicitly moves them. |

Inventory joins use stable IDs within an administrative domain. Keep a separate physical-device ID, configuration authority ID, writer ID, resource identity and service ownership ID. The same VIP may occur on several devices. Two projects may share a pair. A [native key](naming.md#identity) identifies one writable object by authority, kind, folder path and parent. Route domains and environments don't separate names. Resolve aliases for the same writable resource to one key before conflict checks. Reject collisions and unresolved references.

### Configuration axes

- **Roles** express functions such as DNS publisher, L4 distributor, TLS termination, WAF enforcement, iRule execution, L7 service, egress SNAT, or a customer-defined capability. Bind a role to a device, group, resource or scoped subset. Names like `t1` are operator labels. A device may host many unrelated roles and applications.
- **Relationships** distinguish traffic forwarding, DNS answers, route advertisements, configuration replication, failover, shared capacity, ownership, environment promotion and administrative delegation. An edge carries its direction, scope, source and verification policy. An HA peer need not be a configuration peer.
- **Management policy** is set per component. A role or target binding can impose a stricter ceiling. Modes are managed, delegated, borrowed, observe-only and static reference. Only managed and delegated resources enter the change set. Delegated resources change only through the [deployer](#bundles) that owns them. A static reference may require a health or capacity check. Its configuration stays outside apply, compensation and retirement. A shared resource has a designated owner and explicit consumers. Sharing never implies write permission.
- **Configuration delivery** belongs to a device group and [sync domain](application-schema.md#sync-domains), optionally narrowed by folder. It is never a property of a role, so one role can span synchronised and independent pairs. Modes are individual writer, sync group with designated writer and required peer convergence, or independently programmed members with per-member writers. Compare the declared mode with the folder's observed device group and block on a mismatch. Define the required member set, ordering, concurrency and readback per group. `All` is the default for independently programmed failover peers. Sync, save and failover are [explicit steps](#step-kinds) with separate qualification.
- **Serving policy** describes standalone active, active/standby, active/active, or a custom set of eligible traffic receivers. Supply active role and failover epoch evidence independently of configuration delivery. An unplanned role change invalidates affected qualification and traffic gates. A failover step in the plan records the role epoch it expects to produce. Re-observe the group and settle outstanding attempts before rebinding.
- **Access profiles** map a target and operation to an ordered choice of driver, transport, adapter, credential reference, trust profile, worker route, rate limits and evidence requirements. Assignments may differ for discovery, readback, verification and mutation on the same target. Project permissions intersect with provider capabilities and estate restrictions.
- **Environment** is a scope and a promotion graph. Lab, UAT, Staging and Production may use different topologies, device versions and policies. Carry the approved release identity and artefact digest between them. Resolve each environment's targets, references, credentials, addresses, allocations and baselines afresh.

### Rules and planner extensions

Both planners accept a versioned declarative policy and a registry of named, versioned extensions. The following is an illustrative fragment of an operator policy. The final schema should reject unknown operations, undeclared roles, duplicate keys and unbound references at validation time.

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

These example labels, weights and gate sets are choices for one site. `match`, `scope` and `select` accept roles, kinds, dimensions and any label. The first matching delivery rule applies. A release rule supplies the default strategy and limits. An application's own `release` section can choose controls and stages within them. Inventory supplies the member lists and relationships. A rule declared for a required role must resolve the requested cardinality. An optional role can be omitted explicitly. A missing required role blocks that intent. A plan with no DNS role has no DNS steps.

| Extension point | Input → output | Authority of the result |
|---|---|---|
| `InventorySource.snapshot` | Scope and revision cursor → consistent snapshot or deltas with completeness markers | Supplies candidates. Gaps trigger resnapshot or block affected work. |
| `ModulePack` | Kind, version and field values → validated resource, slots, bridges, implicit objects, policy apply and controls | Defines what a kind means. The worker adapter proves what a device supports. |
| `CodeAnalyser.analyse` | Source, language and version → references, requirements, computed names and diagnostics | Reports what code depends on. An incomplete result protects every object that a computed name might match. |
| `ContentConverter` | Document or observed objects ↔ structured content, with a list of anything not understood | Used only if the rendered result matches the original. |
| `CompositeKind.expand` | Parameters and dimensions → components and references | Produces ordinary components, which are validated like any others. |
| `NamingPolicy.render` / `recognise` | Logical ID, dimensions and labels → native path, or observed object → labels and candidates | Proposes names and matches. Cannot grant ownership. |
| `OwnershipProvider.read` / `claim` / `relinquish` | Native key, requested scope, observation and store records → lifecycle owner, scoped grants, evidence or a claim to commit | Decides ownership within the authority chosen by policy. |
| `RoleResolver.resolve` | Snapshot, intent and roles → candidate bindings, exclusions and reasons | Adds constraints and labels. Actual driver evidence controls eligibility. |
| `PlacementPolicy.place` | Constraints, eligible bindings, previous placements, capacity and reservations → ordered candidates and provisional reservations | Ranks alternatives reproducibly. The store admits reservations conditionally at execution. |
| `EstatePlanner.plan` | Bound intent and rules → resource graph, changes, dependencies, gates and recovery obligations | Replaces or extends graph generation, including custom resource types. |
| `ReleasePlanner.plan` | Release, graph, previous verified allocation and permitted controls → ordered stage intents and rollback targets | Can replace the stage generator or customise one strategy. Each stage goes through estate planning and validation. |
| `ReleaseControl.describe` | [Control](application-schema.md#controls), candidate placements and capabilities → eligible mechanisms, generated resources, dependencies, limits and selection unit | Supplies constraints before final placement. |
| `ReleaseControl.compile` | Selected mechanism, bound resources, verified start and requested settings → ordered actions, effective settings, exposure barriers, readback, drain and inverses | Must stay within the declared resources and supported transitions. Unsupported settings block the stage. |
| `GatePolicy.evaluate` | Gate definition, scoped evidence, decision history and supplied time → pass, hold with wake condition, or reject with reason | Evidence providers collect measurements. Policies evaluate immutable input. |
| `ResourceAdapter` | Kind and schema version, desired and observed values → normalised comparison, dependencies, changes, inverse and required capabilities | Implements a pack's semantics. Must normalise both sides, so `/Common/192.0.2.10:443` and `192.0.2.10:443` compare equal in `/Common`. Worker-side qualification validates them on the selected writer. |
| `Deployer` | Bundle and previous artefact → predicted effects, submission, inspection and restoration | Changes only its declared footprint. |

Extensions return data and diagnostics. Planning runs without device side effects or queue access. Supply time and evidence as inputs. Pin extension versions, defaults and materialised outputs with the plan. A non-Rust host can submit the same versioned graph or stage representation through a validation API.

**Resolution order.** Apply defaults, then role, then each entry in the policy's `scopes` list from least to most specific, then explicit deployment settings. Each scope is a label key, so an organisation can add a region, business unit or customer, or change the order. Skip a scope with no value for the target. Order rules within a scope by declared priority. Reject equally ranked conflicting assignments. Permission denials accumulate, allowed capabilities intersect, prerequisites combine, and ceilings take the stricter value. A role requiring all peers cannot be weakened by application policy. A static resource cannot become writable through an override. Require explicit administrative policy revision for such a change. Record the winning rule, competing rules, source revision and exclusions for every decision.

### Writing an extension

Choose the simplest level that can express the rule.

| Level | Suits | Contract |
|---|---|---|
| Expression | Selectors, conditions, names and label values | A documented subset of [CEL](https://cel.dev). Typed, free of side effects and limited in cost. No clock, network or file access. |
| Template | Composite kinds, naming rules and policy bundles | Versioned YAML or JSON, checked against a published schema |
| Process | A customer's own algorithm in any language | One JSON request on standard input and one JSON response on standard output |
| Rust trait | Packs with code, and hosts that embed the planner | Compiled into the host. No dynamic library ABI is required. |

A process extension receives the operation and its complete input. It returns `result` or `error` in the same envelope as the language bindings.

```json
{"version": 1, "extension": "acme-naming@4", "operation": "naming.render",
 "input": {"logical_id": "payments/checkout/entry{site=east}", "kind": "ltm/virtual", "labels": {"port": "443"}}}
```

```json
{"version": 1, "result": {"path": "/Common/VS_CHECKOUT_443", "rule": "east-legacy"}}
```

Run the process with a deadline, size limits and only the environment variables that its registration names. It receives no device credentials. Pin the executable by digest. A non-zero exit, extra output or unknown field is an error. Store its output in the plan, so recovery never needs to run it again. Validate that output like any other untrusted input.

## Interchange between planners

These are the minimum logical records for a customer planner. The [planning interfaces](api/intent.md#independent-planning-interfaces) define where each record becomes concrete. The host can replace a single planning pass or provide the complete graph. Persist typed records with a schema version. Resolve IDs in the enclosing tenant and administrative domain before admission.

| Record | Fields and meaning |
|---|---|
| `Binding` | Stable ID, role assignments, labels, inventory revision, authority, sync domain, required member IDs, delivery mode by folder, worker route, access profile, fault domains and management mode |
| `Placement` | Deployment key, logical ID, authority and binding ID. Resolve each placement to one native key for this revision. |
| `Resource` | Canonical native key, placements, owning component and part, kind and schema version, labels, effective owner, desired value reference, field classes, sharing policy, read projection, capability requirements and retention |
| `NameBinding` | Placement, native key, name source and rule version, ownership evidence, adoption record and bound revision |
| `OwnershipClaim` | Native key, deployment, logical ID, lifecycle or [content scope](naming.md#shared-writes), approval, evidence and revision |
| `Relationship` | Source, destination, typed relation, link settings, scope, direction, verification rule and provenance. References can cross authority boundaries. |
| `ControlPoint` | Resource ID, control type, eligible targets or modes, mechanism ID and version, generated resource IDs, selection unit and eligible population, granularity, scope, exposure conditions, convergence and drain checks |
| `StageIntent` | Release and stage IDs, predecessor stages, selected cohorts, starting predicates and baseline references, requested and effective control settings after each change, gate IDs, failure policy, retained targets and rollback destination |
| `PlanStep` | Stable ID, [step kind](#step-kinds), resource or bundle, exact member or group writer, action, reversibility, prerequisites, claim revisions, write footprint, conflict keys, evidence requirements, affected traffic, inverse requirements, wave and source rules |
| `Bundle` | Deployer and version, artefact digest, footprint, previous artefact, predicted effects and completion evidence |
| `Barrier` | Required step IDs and evidence, scope, freshness window, completion predicate, timeout response and dependent actions that remain closed |

For a complete candidate assignment the estate planner supplies a validated serving graph and feasible control points using logical references. Native names are bound after the release stages pass placement checks. The application planner emits stage intents against that graph. The estate planner lowers each intent into a step DAG and checks intermediate allocations and resource reservations. The validator rejects references outside the authorised scope, unrecognised semantics, and arbitrary executable content. This round trip lets a customer choose a different staging algorithm without duplicating multi-device safety checks.

For an independently programmed pair, one logical virtual produces two physical steps. Use a distinct configuration authority per peer for unsynchronised state, plus a shared group conflict key for the traffic transition. A sync group instead has a common configuration authority and a designated writer. This distinction keeps two independent before-images even when both devices have an object at the same path.

### Step kinds

| Kind | Examples | Inverse |
|---|---|---|
| Object change | Create, update or delete one resource | Restore the saved fields and entries within the [approved scope](naming.md#shared-writes), including prior absence |
| Policy apply | Apply an access or WAF policy, publish an LTM policy draft | Restore the stored value, then apply it |
| Group operation | Sync, save, fail over | Defined for each operation, as described below |
| Bundle | An AS3 declaration, iApp or Terraform module | Redeploy the previous artefact |
| External action | Change ticket, external DNS record, CMDB update, acceptance test | Declared by its provider, or none |

- **Sync** names its source, destination group and sync domain. Block it if another member has changes that the sync would overwrite. Restoring configuration on a synchronised group needs another sync.
- **Save** writes running configuration to disk. It can include changes made by others, so list unsaved changes outside the plan before approval. Any later restoration needs another save. BIG-IP also saves by itself. On a 21.1 device, creating or deleting a WAF policy saved the whole configuration within seconds, and a GTM change saved the GTM part. Never rely on a restart to discard unsaved changes.
- **Fail over** names a traffic group, its current device and its destination. The inverse fails back. It is available only while the former active device is healthy and still holds the configuration recorded for rollback.

**Irreversible steps.** A step without an inverse must be declared irreversible, explain why, and have approval from the role named in policy. Place it after every check that can run without it. The plan marks it as a point of no return, lists the rollback targets it removes and says what recovery remains. An undeclared missing inverse is still an error.

### Bundles

Some tools change many objects together. AS3 submits a declaration for a tenant, an iApp owns the objects it created, and a Terraform module has its own state. Treat such a change as one bundle.

1. Declare the footprint as exact native keys or a closed folder. Claim all of it. Block direct steps and other bundles that overlap.
2. Ask the tool for a dry run where it supports one. Otherwise compare the artefacts and mark the prediction as incomplete.
3. Save the previous artefact and verify its digest before submission. If there isn't one, the step is irreversible.
4. Submit once. Keep the tool's task ID as the receipt and use it to inspect an uncertain result.
5. Read back every object in the footprint. Require [independent evidence or isolation](api/runtime.md#worker-backend-operations) for the boundary. An attributable change outside it fails verification and raises a conflict.

A control point inside the footprint changes through the same deployer. A release can therefore ramp weights in an AS3 application without writing to its pools directly. Bundles usually cannot use the [device fence](execution-contracts.md#delivery-and-recovery). They need the exclusive footprint policy described there.

## Compiling a plan

1. **Expand symbolic intent.** Pin inventory, policy, pack, planner, capability and intent revisions. Run [initial validation](application-schema.md#validation). Trace required serving paths from the selected entry points, including conditional dependencies. Preserve out-of-scope consumers as protected references.
2. **Rank candidate placements.** Filter by tenant, project, role, locality, versions, health, failure domains and known requirements. Prefer valid prior placements. Apply the placement policy and break ties with stable authority and member IDs.
3. **Expand against candidates.** Bind placement dimensions and evaluate target-dependent branches. Add bridges, implicit objects and resources from `ReleaseControl.describe`. Recheck capabilities, references and constraints on the expanded graph. Include any new role requirements in the search.
4. **Finalise placement and allocations.** Check complete paths, affected consumers and cross-authority relationships. Validate the release planner's stages against available mechanisms. Account for VIPs, TLS capacity, connection budgets, shared egress and retained rollback capacity in explicit units. Missing required measurements stay unknown and block qualification. Show relocation and temporary double capacity. The plan proposes reservations. Only execution admits them.
5. **Bind names and owners.** Reuse existing name bindings. [Render names](naming.md#naming-policy) for new resources, check them for collisions and resolve ownership. Report unowned matches as adoption candidates.
6. **Compile changes.** Run `ReleaseControl.compile` for each stage and placement. Compare normalised projections. Lower logical changes into per-authority and per-member [steps](#step-kinds) in a [safe order](object-model.md#the-order-of-steps), including policy applies and group operations, with [baseline references](api/intent.md#admission-and-future-revisions), owners, inverse requirements, dependencies and verifier identities. Retain the serving graph separately from the execution DAG. Bidirectional traffic and shared egress can create cycles in the former. Reject a cycle in the latter with the involved rule IDs.
7. **Build barriers and waves.** Group work by affected scope, readiness, exposure, shared capacity, conflict keys and failure domain. Validate that every path newly exposed has satisfied prerequisites. Recheck the barrier immediately before a traffic change. For independent peers, a partial configuration is a recorded intermediate condition. A peer can receive live traffic while programming is incomplete. Require an admissible transition through each intermediate state or hold for a maintenance procedure.
8. **Validate and explain.** Reject incomplete coverage, unsupported operations, ambiguous ownership, undeclared irreversible steps, missing rollback capacity, allocation totals outside policy, unsupported split points and unqualified activation. Emit a redacted explanation of selected and rejected targets, resolved names and their rules, effective policy, points of no return, change order, protected resources, failure scope and expected traffic deltas. Stable ordering and pinned inputs produce a reproducible plan digest. Execution preflight refreshes mutable evidence.

The shared validator always enforces identity, write authority, conflict exclusion, dependency order, verified activation, immutable rollback evidence and safe retirement. A custom planner can choose among valid plans. A placeholder for unknown state cannot satisfy a prerequisite.

### Candidate search and termination

Passes 2–4 use a bounded search. Pick the next unresolved requirement in stable dependency and logical ID order. Try the highest ranked remaining candidate. If expansion adds requirements, rank candidates for those requirements with the tentative assignment in scope. Count provisional allocations once per physical resource. If a branch fails, discard its derived resources and reservations, record the failing constraint and try the next choice. Backtrack to the preceding choice when alternatives run out. Keep a previously bound implementation unless an explicit replacement is authorised.

Pin the search budget, expansion depth and object count limits in the policy. Count attempted assignments, independent of wall time and worker order. Within a branch reject recursive expansion. Skip previously explored identical states using the assignment, selected alternatives, outstanding constraints and provisional allocations. Exhausting the candidates means no feasible placement. Hitting a limit means the search was incomplete. Neither outcome produces executable work. Return the limiting rule, attempted bindings and rejection reasons. A host timeout cancels planning without choosing a partial result.

Later passes cannot silently change placement, expand the footprint or relax policy. A naming collision, changed claim or undeclared dependency blocks compilation with a diagnostic. Changed evidence at execution requires revalidation and a new plan if a material decision changes.

**Example.** A preferred east target supports the virtual but lacks capacity for the WAF bridge introduced by its selected composite. Discard its tentative VIP and capacity entries and evaluate the next eligible target. Reversing inventory order must give the same assignment, explanations and digest. With a one-attempt budget and a second candidate remaining, return an incomplete search with no reservations committed.

### Composable plan shapes

The planner has one input, a general `ServiceGraph` with typed nodes, multiple entry points, relationship sets and explicit activation points. Application documents compile into it, and a host can supply it directly. It replaces the current `Manifest`, `Site`, `Ingress` and `Release` types, which require an A wide IP and exactly two pools per listener. Keep their checks for serving paths and publication as rules for graphs that publish a DNS name. A listener-only service can have a virtual as its entry point. An application stage can control an intermediate distributor. An existing resource may be an observed prerequisite shared with other deployments.

Keep the opinionated application defaults small.

| Strategy | Second cohort | Sequence | Rollback |
|---|---|---|---|
| Blue/green | Yes | Prepare the new cohort, then switch | Switch back while the old cohort is retained |
| Canary | Yes | Increase the new cohort's share per scope until it has all traffic | Previous verified share, or the release baseline |
| In place | No | Change existing objects in dependency order, one failure domain at a time | Saved values |
| Rolling failover | No | Change the standby, verify, fail over, observe, then change the other member | Fail back until the second member changes. After that, restore in place. |
| Mode promotion | No | Move a security policy from staged or transparent to enforced or blocking | Previous mode, within the [approval limits](application-schema.md#controls) |
| Custom | Optional | Supplied by a `ReleasePlanner` | Declared for each stage |

Rolling failover needs the two members to differ for a time. It suits independent peers, or a sync group with automatic sync turned off. Otherwise block it. A failover moves every application in the traffic group, so list them all in the plan.

For weighted controls, use integer basis points totalling 10,000 per split, with omitted scopes retaining the previous allocation. Custom strategies may add more targets, pauses, regional sequencing and reversals. Each specified split must include every cohort, including zero shares. The compiler checks every intermediate distribution and records the actual supported values. Require exact settings by default. Allow rounding only under an explicit tolerance and deterministic rounding rule. Show requested and effective values before approval. Never round a required zero to a positive share. Use verified effective settings for rollback and separate observations for traffic gates. Nested controls require an explicit order and a path-level traffic model. Default to one changing split per path per stage.

## Four-layer global estate

The following example distinguishes a DNS lookup from the subsequent connection. Each box represents a role with potentially many placements.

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
| T0 GTM | Standalone active devices. Track each selected writer and its answers. A DNS change requires all affected T1 groups and required route observations to pass. |
| T1 global LTMs | HA, independently configured peers. Create one step and baseline per peer. Program both explicitly and verify both. A configuration sync is never scheduled for these device groups. Track advertised prefixes, eligible receivers and L4 distribution independently. |
| T2 application LTMs | Thousands of standalone active targets. Install accelerated TLS, LTM, WAF and iRule configuration on a distinct green cohort. Require evidence for each selected device and the application path before sending it traffic. |
| T3 egress | Static HA SNAT devices shared by many T2 devices. Check the configured egress path, expected source identity and available headroom. Exclude these devices from every mutation and cleanup set. |

The example policy uses active/standby as one possible HA mode. Actual traffic roles, programming order, health checks and failover mechanisms come from inventory and operator rules. Track HA and configuration replication separately even when both are enabled elsewhere.

**New service.** Check T3 dependencies. Prepare T2 and verify each selected path. Prepare T1 peers and verify the group's configuration and serving readiness. Validate route exposure separately, including paths that an existing advertisement might already expose. Only then make an eligible T0 change. A route change itself is an activation step wherever it can admit traffic. External routing can be read-only evidence or a separately qualified provider action. Block activation if a required external transition cannot be verified.

**T1 failure before publication.** Freeze dependent activation. The GTM mutation count is zero. Reconcile any uncertain T1 submission, restore the changed peers to their own before-images, verify all affected forwarding paths and drain new traffic. Restore modified T2 configuration and remove newly created owned T2 resources as dependencies permit. Unresolved T1 paths retain only their protected dependency closure. Keep T3 static. This is the general reverse dependency rule applied to the recorded changes, independent of tier numbers.

**L7 upgrade.** Show the [split mechanism](application-schema.md#how-a-split-becomes-device-changes) and generated resources on each T1 peer. Prepare green on different T2 devices while blue remains available. Ramp at T1, verifying both peers for every affected group at each step. Check observed traffic, TLS and application health, WAF readiness, error rate and egress headroom over the policy window. A failed stage restores the prior verified split. A full rollback walks back to the original blue allocation before retiring green. GTM and BGP remain outside this change set when the front door is unchanged.

**T1 upgrade.** Prepare a second T1 cohort, both members of each HA group, against already verified T2 paths. Use T0 to shift traffic only if its answer sets distinguish the cohorts. If both cohorts advertise the same anycast VIP, a DNS weight cannot select between those receivers. Require independently steerable VIPs or an explicitly supported routing policy. Record DNS convergence, route visibility, existing connections and observed distribution separately. Keep the prior cohort available through drain and the rollback window.

### Scaling the same rules

| Estate | Policy and expected plan |
|---|---|
| One HA pair | Select exactly one group. Resolve its delivery and serving policy, then plan the pool and virtual directly. No GTM, routing provider, additional tiers or external queue are required. If the pair lacks capacity for two cohorts, block blue/green and offer in-place or rolling failover for explicit selection. |
| Hundreds of mixed-size GTM and LTM devices | Resolve project, environment and application boundaries first. Select eligible devices using capabilities, reserved and spare capacity, failure domains and locality. A project may use dedicated appliances, shared partitions or an external DNS owner. Updating one service touches its dependency closure and accounts for shared consumers. |
| Lab → UAT → Staging → Production | Promote the same release digest through independently planned environments with environment-specific gates. Lab may use a single listener, UAT a pair and Production a multi-region estate. A failed Production stage preserves verified lower environments. |
| Combined network | Reuse the above policies in named scopes. One project can use a separate planning extension or deployment strategy while the central estate enforces shared-device limits and ownership. Scheduling and rollback follow resource conflicts and traffic dependencies across scope boundaries. |

### Scale and contention

Index inventory by scope, role, capability and reverse resource references. Pin cohort membership at approval. A changed membership or writer triggers a targeted replan. A new inventory timestamp alone need not invalidate an unrelated deployment. Include the relevant input versions and selection evidence in the plan digest.

Persist the graph once and page ready work by wave. Use stable per-step IDs, a bounded ready set and incremental dependency counts. Partition large fan-outs by region and failure domain. Apply global, project, site, group and device concurrency budgets together. Permit parallel preparation of independent targets and impose explicit barriers before converging on shared distributors. Schedule fairly across projects. Gate activation on the actual required member set, with partial success permitted only by an explicit eligibility rule that excludes failed targets from traffic.

Use authority-wide write exclusion by default. Allow narrower conflict keys only with proof that operations, rollback and device-wide actions cannot interfere. Shared GTM, routing and SNAT dependencies often constrain otherwise independent projects. Model capacity reservations separately from write claims. A static dependency may consume capacity without granting a right to change it. Hold rollback capacity until the retention window closes. A plan waiting for human approval should release execution claims at a stable boundary while keeping reservations and protected references. Recheck before continuing.
