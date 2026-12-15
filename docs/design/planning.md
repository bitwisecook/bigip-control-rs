# Configurable estates and application releases

**Proposed design** · [Workspace](workspace.md) · [Reconciliation](reconciliation.md) · [Execution](execution-contracts.md)

An estate is a collection of resources, capabilities and relationships. A deployment selects a subgraph. **Tier, environment, project, device size, HA membership and the source of configuration are independent choices.** An operator can assign multiple roles to a device, use different rules within the same network and manage only the resources they own.

The estate planner answers “where can this service run, which objects and paths does it need, and how can we change them safely?” The application planner answers “which releases should serve which traffic, in what order, under whose approval, and where should rollback stop?” Both compile to the same checked execution plan.

## Inputs and ownership

| Versioned input | Supplied by | Contract |
|---|---|---|
| Inventory snapshot | Static file, CMDB, discovery adapter or host | Stable device and group IDs, endpoint references, administrative and network scopes, typed relationships, declared and observed capabilities, capacity, timestamps, completeness and source revisions |
| Role catalogue | Operator | Named capabilities and obligations, allowed operations, selectors, configuration policy, evidence requirements and defaults. A role is reusable across fleets. |
| Estate policy | Operator or trusted plugin | Placement, exclusions, traffic paths, shared resources, dependencies, activation conditions, rollout limits, recovery and retention |
| Service intent | Host | Stable owner, environment, explicit entry points, desired resources or templates, required roles, constraints, external references and desired revision |
| Release policy | Application team within estate limits | Revision identities, eligible blue and green targets, traffic controls, stages, gates, verification windows and rollback scope |
| Observations | Adapters and evidence providers | Resource identity, writer, current value and revision, provenance, coverage, health, role epoch, expiry and restoration evidence |
| Previous binding | Store or imported inventory | Prior placement, address and capacity reservations, ownership and retained rollback targets. Reuse these unless the plan explicitly moves them. |

Inventory joins use stable IDs within an administrative domain. Keep a separate physical-device ID, configuration authority ID, writer ID, resource identity and service ownership ID. The same VIP may occur on several devices. Two projects may share a pair. Repeated names in separate route domains, partitions or environments have distinct identities. Resolve aliases for the same writable resource to one canonical key before conflict checks. Reject collisions and unresolved references.

### Configuration axes

- **Roles** express functions such as DNS publisher, L4 distributor, TLS termination, WAF enforcement, iRule execution, L7 service, egress SNAT, or a customer-defined capability. Bind a role to a device, group, resource or scoped subset. Names like `t1` are operator labels. A device may host many unrelated roles and applications.
- **Relationships** distinguish traffic forwarding, DNS answers, route advertisements, configuration replication, failover, shared capacity, ownership, environment promotion and administrative delegation. An edge carries its direction, scope, source and verification policy. An HA peer need not be a configuration peer.
- **Management policy** is per binding. Modes are managed, borrowed, observe-only and static reference. Only managed resources enter the change set. A static reference may require a health or capacity check. Its configuration stays outside apply, compensation and retirement. A shared resource has a designated owner and explicit consumers. Sharing never implies write permission.
- **Configuration delivery** selects individual writer, sync group with designated writer and required peer convergence, or independently programmed members with per-member writers. Define the required member set, ordering, concurrency and readback per group. `All` is the default for independently programmed failover peers. Sync, save and failover are distinct explicit operations with separate qualification.
- **Serving policy** describes standalone active, active/standby, active/active, or a custom set of eligible traffic receivers. Supply active role and failover epoch evidence independently of configuration delivery. A role change invalidates affected qualification and traffic gates. Re-observe the group and settle outstanding attempts before rebinding.
- **Access profiles** map a target and operation to an ordered choice of driver, transport, adapter, credential reference, trust profile, worker route, rate limits and evidence requirements. Assignments may differ for discovery, readback, verification and mutation on the same target. Project permissions intersect with provider capabilities and estate restrictions.
- **Environment** is a scope and a promotion graph. Lab, UAT, Staging and Production may use different topologies, device versions and policies. Carry the approved release identity and artefact digest between them. Resolve each environment's targets, references, credentials, addresses, allocations and baselines afresh.

### Rules and planner extensions

Both planners accept a versioned declarative policy and a registry of named, versioned extensions. The following is an illustrative fragment of an operator policy. The final schema should reject unknown operations, undeclared roles, duplicate keys and unbound references at validation time.

```yaml
version: 1
roles:
  dns:
    require: [dns.answer]
    serving: standalone_active
    delivery: individual
  edge:
    require: [ltm.l4, traffic.pool_selection]
    serving: active_standby
    delivery: independent_members
    verify_members: all
  application:
    require: [ltm.l7, tls.acceleration, waf.policy, irule]
    serving: standalone_active
    delivery: individual
  egress:
    require: [snat.egress]
    serving: active_standby
    management: static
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

These example labels, weights and gate sets are choices for one site. Inventory supplies the member lists and relationships. A rule declared for a required role must resolve the requested cardinality. An optional role can be omitted explicitly. A missing required role blocks that intent. A plan with no DNS role has no DNS steps.

| Extension point | Input → output | Authority of the result |
|---|---|---|
| `InventorySource.snapshot` | Scope and revision cursor → consistent snapshot or deltas with completeness markers | Supplies candidates. Gaps trigger resnapshot or block affected work. |
| `RoleResolver.resolve` | Snapshot, intent and roles → candidate bindings, exclusions and reasons | Adds constraints and labels. Actual driver evidence controls eligibility. |
| `PlacementPolicy.place` | Eligible bindings, previous placements, capacity and reservations → assignments and proposed reservations | Selects targets. The store admits reservations conditionally at execution. |
| `EstatePlanner.plan` | Bound intent and rules → resource graph, changes, dependencies, gates and recovery obligations | Replaces or extends graph generation, including custom resource types. |
| `ReleasePlanner.plan` | Release, graph, previous verified allocation and permitted controls → ordered stage intents and rollback targets | Can replace the stage generator or customise one strategy. Each stage goes through estate planning and validation. |
| `TrafficControl.compile` | Control point and requested distribution → supported native actions, effective weights, readback and drain requirements | Reports approximation before approval. Unsupported distributions block the stage. |
| `GatePolicy.evaluate` | Gate definition, scoped evidence, decision history and supplied time → pass, hold with wake condition, or reject with reason | Evidence providers collect measurements. Policies evaluate immutable input. |
| `ResourceAdapter` | Kind and schema version, desired and observed values → canonical comparison, dependencies, changes, inverse and required capabilities | Defines resource semantics. Worker-side qualification validates them on the selected writer. |

Extensions return data and diagnostics. Planning runs without device side effects or queue access. Supply time and evidence as inputs. Pin extension versions, defaults and materialised outputs with the plan. A non-Rust host can submit the same versioned graph or stage representation through a validation API. Trusted native extensions use Rust traits, with explicit versioned messages for out-of-process extensions. No dynamic library ABI is required.

**Resolution order.** Apply defaults, then role, environment, project, service and explicit deployment settings for overridable fields. Order rules within a scope by declared priority. Reject equally ranked conflicting assignments. Permission denials accumulate, allowed capabilities intersect, prerequisites combine, and ceilings take the stricter value. A role requiring all peers cannot be weakened by application policy. A static resource cannot become writable through an override. Require explicit administrative policy revision for such a change. Record the winning rule, competing rules, source revision and exclusions for every decision.

## Interchange between planners

These are the minimum logical records for a customer planner. The host can replace a single planning pass or provide the complete graph. Persist typed records with a schema version. Resolve IDs in the enclosing tenant and administrative domain before admission.

| Record | Fields and meaning |
|---|---|
| `Binding` | Stable ID, role assignments, inventory revision, authority, required member IDs, delivery mode, worker route, access profile, fault domains and management mode |
| `Resource` | Canonical object key, kind and schema, binding ID, effective owner, desired value reference, sharing policy, read projection, capability requirements and retention |
| `Relationship` | Source, destination, typed relation, scope, direction, verification rule and provenance. References can cross authority boundaries. |
| `ControlPoint` | Resource ID, eligible target IDs, traffic mechanism, supported granularity, scope, exposure conditions, convergence and drain checks |
| `StageIntent` | Release and stage IDs, predecessor stages, selected cohorts, allocations before and after each control change, gate IDs, failure policy, retained targets and rollback destination |
| `PlanStep` | Stable ID, resource, exact member or group writer, action, prerequisites, conflict keys, evidence requirements, affected traffic, inverse requirements, wave and source rules |
| `Barrier` | Required step IDs and evidence, scope, freshness window, completion predicate, timeout response and dependent actions that remain closed |

The estate planner supplies a validated serving graph and feasible control points. The application planner emits stage intents against that graph. The estate planner lowers each intent into a step DAG and checks intermediate allocations and resource reservations. The validator rejects references outside the authorised scope, unrecognised semantics, and arbitrary executable content. This round trip lets a customer choose a different staging algorithm without duplicating multi-device safety checks.

For an independently programmed pair, one logical virtual produces two physical steps. Use a distinct configuration authority per peer for unsynchronised state, plus a shared group conflict key for the traffic transition. A sync group instead has a common configuration authority and a designated writer. This distinction keeps two independent before-images even when both devices have an object at the same path.

## Compiling a plan

1. **Resolve scope.** Pin the relevant inventory, policy, capability and intent revisions. Select explicitly named entry points and compute their required serving paths, shared dependencies and affected consumers. Preserve out-of-scope consumers as protected references. Validate mandatory reachability and resource kinds.
2. **Place resources.** Respect tenant and project boundaries, locality, device versions, capability, allowed roles, health, failure domains and capacity. Reserve resources such as VIPs, TLS capacity, connection budgets and shared egress headroom in explicit units. Treat missing required measurements as unknown. Prefer a valid existing placement. Use stable IDs as deterministic tie breakers. Make relocation and its temporary double capacity visible in preview.
3. **Compile changes.** Compare typed projections. Lower logical changes into per-authority and per-member steps with expected baselines, owners, inverse requirements, dependencies and verifier identities. Retain the serving graph separately from the execution DAG. Bidirectional traffic and shared egress can create cycles in the former. Reject a cycle in the latter with the involved rule IDs.
4. **Build barriers and waves.** Group work by affected scope, readiness, exposure, shared capacity, conflict keys and failure domain. Validate that every path newly exposed has satisfied prerequisites. Recheck the barrier immediately before a traffic change. For independent peers, a partial configuration is a recorded intermediate condition. A peer can receive live traffic while programming is incomplete. Require an admissible transition through each intermediate state or hold for a maintenance procedure.
5. **Validate and explain.** Reject incomplete coverage, unsupported operations, ambiguous ownership, missing inverses, missing rollback capacity, allocation totals outside policy, unsupported split points and unqualified activation. Emit a redacted explanation of selected and rejected targets, effective rules, change order, protected resources, failure scope and expected traffic deltas. Stable ordering and pinned inputs produce a reproducible plan digest. Execution preflight refreshes mutable evidence.

The shared validator always enforces identity, write authority, conflict exclusion, dependency order, verified activation, immutable rollback evidence and safe retirement. A custom planner can choose among valid plans. A placeholder for unknown state cannot satisfy a prerequisite.

### Composable plan shapes

The existing `Manifest` schema requires an A Wide IP, sites and distinct listener-to-DNS-member links. Keep it as a strict legacy frontend. Introduce a general `ServiceGraph` with typed nodes, multiple entry points, relationship sets and explicit activation points. Lower the legacy manifest into that graph after its existing validation. A listener-only service can have a virtual as its entry point. An application stage can control an intermediate distributor. An existing resource may be an observed prerequisite shared with other deployments.

Keep the opinionated application defaults small. A blue/green release replaces one serving cohort with another. A canary monotonically increases the candidate share per selected scope and ends at full promotion. Use integer basis points totalling 10,000 per split, with omitted scopes retaining the previous allocation. Custom strategies may add more targets, pauses, regional sequencing and reversals. The compiler checks every intermediate distribution and records the actual supported values. Nested controls require an explicit order and a path-level traffic model. Default to one changing split per path per stage.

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
| T1 global LTMs | HA, independently configured peers. Create one step and baseline per peer. Program both explicitly and verify both. A configuration sync is never scheduled for this role. Track advertised prefixes, eligible receivers and L4 distribution independently. |
| T2 application LTMs | Thousands of standalone active targets. Install accelerated TLS, LTM, WAF and iRule configuration on a distinct green cohort. Require evidence for each selected device and the application path before sending it traffic. |
| T3 egress | Static HA SNAT devices shared by many T2 devices. Check the configured egress path, expected source identity and available headroom. Exclude these devices from every mutation and cleanup set. |

The example policy uses active/standby as one possible HA mode. Actual traffic roles, programming order, health checks and failover mechanisms come from inventory and operator rules. Track HA and configuration replication separately even when both are enabled elsewhere.

**New service.** Check T3 dependencies. Prepare T2 and verify each selected path. Prepare T1 peers and verify the group's configuration and serving readiness. Validate route exposure separately, including paths that an existing advertisement might already expose. Only then make an eligible T0 change. A route change itself is an activation step wherever it can admit traffic. External routing can be read-only evidence or a separately qualified provider action. Block activation if a required external transition cannot be verified.

**T1 failure before publication.** Freeze dependent activation. The GTM mutation count is zero. Reconcile any uncertain T1 submission, restore the changed peers to their own before-images, verify all affected forwarding paths and drain new traffic. Restore modified T2 configuration and remove newly created owned T2 resources as dependencies permit. Unresolved T1 paths retain only their protected dependency closure. Keep T3 static. This is the general reverse dependency rule applied to the recorded changes, independent of tier numbers.

**L7 upgrade.** Prepare green on different T2 devices while blue remains available. Ramp at T1, verifying both peers for every affected group at each step. Check observed traffic, TLS and application health, WAF readiness, error rate and egress headroom over the policy window. A failed stage restores the prior verified split. A full rollback walks back to the original blue allocation before retiring green. GTM and BGP remain outside this change set when the front door is unchanged.

**T1 upgrade.** Prepare a second T1 cohort, both members of each HA group, against already verified T2 paths. Use T0 to shift traffic only if its answer sets distinguish the cohorts. If both cohorts advertise the same anycast VIP, a DNS weight cannot select between those receivers. Require independently steerable VIPs or an explicitly supported routing policy. Record DNS convergence, route visibility, existing connections and observed distribution separately. Keep the prior cohort available through drain and the rollback window.

### Scaling the same rules

| Estate | Policy and expected plan |
|---|---|
| One HA pair | Select exactly one group. Resolve its delivery and serving policy, then plan the pool and virtual directly. No GTM, routing provider, additional tiers or external queue are required. If the pair lacks capacity for two cohorts, block blue/green or select an explicitly approved alternate strategy. |
| Hundreds of mixed-size GTM and LTM devices | Resolve project, environment and application boundaries first. Select eligible devices using capabilities, reserved and spare capacity, failure domains and locality. A project may use dedicated appliances, shared partitions or an external DNS owner. Updating one service touches its dependency closure and accounts for shared consumers. |
| Lab → UAT → Staging → Production | Promote the same release digest through independently planned environments with environment-specific gates. Lab may use a single listener, UAT a pair and Production a multi-region estate. A failed Production stage preserves verified lower environments. |
| Combined network | Reuse the above policies in named scopes. One project can use a separate planning extension or deployment strategy while the central estate enforces shared-device limits and ownership. Scheduling and rollback follow resource conflicts and traffic dependencies across scope boundaries. |

### Scale and contention

Index inventory by scope, role, capability and reverse resource references. Pin cohort membership at approval. A changed membership or writer triggers a targeted replan. A new inventory timestamp alone need not invalidate an unrelated deployment. Include the relevant input versions and selection evidence in the plan digest.

Persist the graph once and page ready work by wave. Use stable per-step IDs, a bounded ready set and incremental dependency counts. Partition large fan-outs by region and failure domain. Apply global, project, site, group and device concurrency budgets together. Permit parallel preparation of independent targets and impose explicit barriers before converging on shared distributors. Schedule fairly across projects. Gate activation on the actual required member set, with partial success permitted only by an explicit eligibility rule that excludes failed targets from traffic.

Use authority-wide write exclusion by default. Allow narrower conflict keys only with proof that operations, rollback and device-wide actions cannot interfere. Shared GTM, routing and SNAT dependencies often constrain otherwise independent projects. Model capacity reservations separately from write claims. A static dependency may consume capacity without granting a right to change it. Hold rollback capacity until the retention window closes. A plan waiting for human approval should release execution claims at a stable boundary while keeping reservations and protected references. Recheck before continuing.
