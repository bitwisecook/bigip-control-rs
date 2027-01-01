# Definitions and composition

[Design index](README.md) · [Examples](examples/README.md) · [Operations](interfaces.md)

Use [the compiler passes](implementation/compiler.md) for parsing, typed equality, composition, graph expansion and diagnostics. Each selected site or role difference must be attributable to an input rule. A pack cannot invent an exception to [CARS](cars.md).

## Four definitions and one assignment

A definition answers what is required. An assignment says where and under which mandate to consider it. The estate resolves that mandate to inventory, policy, providers and configuration authorities. The same definition can have many independent assignments. A maintenance request can also start from an accepted binding without inventing a definition.

| Definition | Owns | Needs from the estate | Result of binding |
|---|---|---|---|
| Workload | Complete application contract, services, dependencies, acceptable behaviour and publication needs | Placement, traffic paths, sources, name and ownership rules, qualified mechanisms | Logical services projected into one or more authority plans |
| Shared resource | Versioned reusable values, artefacts or independently deployed resources, intended consumers and exports | Target selection, local representation, publication and verification policy | Typed values or installed projections with scoped evidence |
| Native onboarding | Desired baseline capabilities, parameters, scoped settings and readiness conditions | Physical identities, selected devices, ports, networks, addresses, peers, platform policy and bootstrap access | Per-member and group plans, then observed eligibility |
| Estate | Inventory selectors, topology, provider routing, authority and operating policy | Actual facts, applicable assignments and previous bindings | A scoped view combining the published design with independently versioned observations and placement claims |

An estate may be a program producing items, a serialised definition, or a mixture. The proposed YAML is one authoring form. The [current text helper](../estate-definition.md#text) is a source of examples. Use a single typed model for every front end. A program and a data file that produce the same validated values have the same meaning. A file cannot select executable code by path or import a module.

### Common record

```text
Definition<K> {
  api, kind: K, id, revision, owner,
  parameters?: Map<Name, Parameter>, requires?: Map<Name, Requirement>,
  imports?: Map<Name, Import>, values?: Map<Name, Expr>,
  spec: Body<K>, exports?: Map<Name, Export>, constraints?: [Predicate]
}
Assignment {
  id, revision, deployment: DeploymentKey, incarnation, definition: Pin,
  estate: Pin, subjectScope, arguments, overrides,
  purposeMap?, policyRefs, priorBindingRef?
}
Pin = {kind, id, revision, domain?, partition?}
Parameter = {type, required, default?, allowed?, overrideBy?}
Requirement = {contract, purpose, disposition, constraints?, when?, scopeFrom?}
Import = {pin, export, as: value | borrow | derive, representation?, selection?}
Export = {type, from, scope, consumers?, evidence?}
```

- Version the envelope, operation schemas, content revisions and provider implementations independently. Resolve short pins in the assignment's explicit domain. A published revision is immutable. A changed digest under the same pin is an integrity failure.
- The owner names the accountable team. Authenticate it through host grants. A string in content cannot grant access. The deployment key includes the tenant, host domain and immutable owner identity for the control scope. The assignment distinguishes applications of a definition and retains an incarnation through ordinary edits.
- Optional maps and lists default to empty. Absence leaves a field unmanaged unless a pack declares an explicit default or whole-object coverage. Null, clearing a field, a failed lookup and omission are distinct. Reject duplicate keys, unknown executable fields, implicit type coercion, cyclic imports and ambiguous references.
- Parameters have a type and may have a default. Evaluate defaults only when the caller supplied no value. A constraint narrows the allowed set. Empty intersections block compilation. Require explicit units for durations, byte counts and capacities.
- A requirement names a contract family, business purpose and disposition under a local alias. A consumer can constrain the allowed issuer, selector, view, family, source instance or scope. The estate supplies a compatible binding or a diagnostic. Nothing automatically falls back to another source.
- Author the need and disposition. Derive and check the complete operation set from the selected provider lifecycle and recipe. Reject an author-supplied method list. The [two-application example](examples/authoring.md) and [Shop](examples/workloads.yaml) use this same form. Assignment purpose mappings select only routes and zones delegated by policy.
- Resolve a field from a literal, parameter, pinned import, dimension, typed lookup result, resource reference, accepted predecessor output or named function of declared inputs. A reserved value cannot appear before an admitted producer. Carry source paths and revisions through every expansion. Strings are data unless the schema explicitly declares a template.
- In the examples, `{param: x}`, `{import: x}`, `{value: x}`, `{read: alias.operation, input: …}` and `{output: step.field}` denote expressions. A field declared as a reference may use its local key directly. An expression cannot access the host environment.

### Assignment resolution

1. Resolve the definition and estate pins in the assignment domain. Verify content digests and the authenticated right to use both. A host may select the pins from a reviewed channel before publishing the assignment. Changing either pin creates a new assignment revision. Rebuilding a device changes the snapshot, leaving those pins alone.
2. Select `subjectScope` by intersecting the requested sites, exposure classes or roles with the estate and the owner's grants. Reject any missing mandatory coverage. For example, `all-members` expands to physical members, `per-authority` deduplicates a synchronised pair, and workload classes expand along estate paths. An installation assignment evaluated for an already selected authority need not enumerate future consumers. Establish proposed placement before requesting the installation. Require verified installation before attaching it.
3. Bind typed arguments. `{fromRole: attachments}` and `{fromRole: capabilities}` evaluate once per selected role. Check the union for the same physical member against platform and tenant constraints. A contradictory mode, network attachment or device-wide setting is a conflict across assignments.
4. Compose the imported policy's `purposes`, estate `bindings` and delegated `purposeMap`. A map selects a registered provider or route for one logical purpose. Reject undelegated replacements and conflicting mappings. Intersect the provider scope with authenticated `policyRefs`, workload requirements and the selected site. Missing authorities, unresolved grants and ambiguous writers block the affected need. A mapping is never itself a grant.
5. Freeze the assignment, selected authority and member evidence, actual binding generations, resolved mandates and effective arguments in the plan. Use the same assignment identity and incarnation through ordinary revisions. Retiring and later recreating that owner requires a new incarnation. Keep version changes distinct from identity changes.

| Requirement disposition | Allowed expansion |
|---|---|
| `read` | Obtain a bounded observation or an isolated, scoped use of an existing secret. Creating a credential needs a separately declared effect |
| `pinned` | Resolve an exact version of a certificate, vendor entry or artefact and verify permitted use. No acquisition of a replacement |
| `ensure` | Inspect the prior binding first. Satisfy the specified postcondition with a verified current value, a hold or a conditional change as the recipe requires. No generic permission to modify a source |

Resource-level sharing modes such as borrowing an installed profile or keeping a fixed interface address determine which needs are reachable. A condition such as `needs-managed-interface` is a registered predicate over the selected role and facts. Skip an inactive need. An unknown predicate leaves the plan incomplete. The compiler expands every implied operation with its scope, owner and required proof before asking for approval.

## Workload body

| Field | Contract |
|---|---|
| `identity` | Registry requirement, stable source key, child ID policy and optional imported identities. The assignment supplies incarnation and tenancy. |
| `addresses` | Map of logical slots to purpose, family, sharing scope, visibility and allocation disposition. Listeners name a slot. Two uses of one slot share an allocation only when their projected scopes agree. |
| `certificates` | Existing certificate pin or request with names, trust, usage and validity conditions. The assignment and selected estate recipe resolve the issuer, challenge and custody subject to any explicit constraints. Export a versioned material handle. |
| `services` | Optional named sets of listener and backend references with their own ID, inherited settings, caller dependencies and generation. Use stable keys. Cross-service uses refer to an export. |
| `listeners` | Stable service key, audience, exposure class, destination slot, port, transport, optional FQDN and publication policy (view, TTL, balancing, persistence), source classes, client-address requirement, TLS mode, profiles, policies, iRules, routes and logging. |
| `backends` | Scoped literals or endpoint requirement, selector, transport, port policy, balancing, session persistence, server TLS/trust, health and minimums, cardinality scope (site or deployment), remote-path eligibility, membership and drain policy. |
| `consumers` | Directed application dependency with caller, listener, required behaviour and optional externally supplied credential reference. Distinguish application behaviour from device configuration. |
| `components` | Escape to [typed application components](../application-schema.md#application-document) for module-specific kinds, content, slots, dimensions, controls, dependencies and claims. |
| `release` | Requested gates, order, minimum verified capacity, allowed mechanisms, failure policy, retention and rollback objectives. Estate limits can narrow these. |

Every listener has one effective action per request. A default forward, explicit rejection or redirect closes a route list. Keep ordered matching, host checks, path and query handling, action precedence and redirect status explicit. Reject redirect cycles, unbounded host reflection and conflicting listener matches within an overlapping destination, protocol, VLAN and source scope. Resolve wildcard and shared host routing with a qualified classifier. A dependency on host or path inspection requires visibility at the chosen tier.

`public` permits publication through the named public purpose. `private` requires a private network, positive caller policy, a private view if named, and a checked lack of public reachability. Verify translations and effective sources, including upstream SNAT. A missing private capability blocks the site. TLS pass-through means application endpoints own the TLS session. A listener, health monitor and independent end-to-end check can each require different evidence.

A workload can require WAF enforcement, an iRule and a logging path. The estate can choose the capable tier. It cannot drop a requirement to make placement feasible. The portable service pack expands the high-level fields into a service graph. Existing low-level component owners can enter at that graph through an explicit projection. Reject a high-level and a low-level declaration that independently own the same field.

### Service boundaries and reusable settings

The [Shop examples](examples/workloads.yaml) use flat maps with an identity per listener and backend. Keep the keys when introducing a named service to group them. The service can acquire its own parented ID and export access to selected children. Do not silently reparent a registry ID. For an existing deployment retain the old identity and add a relationship, or plan a recorded move if the issuer requires it.

```yaml
services:
  storefront:
    listeners: [web, redirect]
    backends: [website, assets]
    settings:
      - {select: {listener: web}, use: [shop-edge-settings]}
    dependsOn: [persistence.writer, persistence.cache]
  persistence:
    listeners: [database, cache]
    backends: [postgres-writer, redis]
    exports:
      writer: {listener: database, callers: [storefront]}
      cache: {listener: cache, callers: [storefront]}
```

This excerpt groups part of revision 3. `shop-edge-settings` is a workload-local selection. The dependencies express which consumer requires the service. They do not prove a network path. The estate must still supply an allowed source, address space and return path. Allow only one defining service per child. Multiple services can consume one exported listener or backend. Distinguish application runtime relationships from creation edges. Mutual calls may be valid. A cycle requiring both endpoints to be ready before either may be created needs an explicit preparation stage.

## Shared body and lifecycle

A shared definition has a `form`, a typed `content` or `components`, output types, compatible target constraints, supported representations, and a release policy. Its exports are the public interface. Separate the three forms.

| Form | What the consumer receives | Who can change the result |
|---|---|---|
| Value | An immutable typed value, such as a timeout, cipher selection or list of trusted networks | Consumer can use it in its own object within the export rules |
| Template | A typed constructor or fragments with named inputs and permitted overrides | Consumer owns the newly projected instance, subject to normal claims |
| Installed | A pinned reference to an actual policy, iRule, profile, data group, trust store or certificate deployment | The shared deployment owner controls it. Consumers borrow and verify it |

A value import needs content integrity and access permission. An installed import additionally requires `(owner, pin, authority, representation, native key, projection digest, lifecycle epoch, observed revision, required facets, expiry)`. For a group, retain the partition, ID, revision and member kind. Choose a lossless representation for each consumer. A string data group and a firewall address list are not interchangeable. Reject projections that drop required payload data.

1. The owner publishes an immutable revision. The host retains its content and any parent revisions. A draft can be previewed, never used as installed proof.
2. An assignment selects the authorities. Resolve dependencies recursively and analyse the effect on current, pending and retained consumers. Prefer parallel versions. If an in-place replacement affects another owner, require a coordinated plan and their authorisation.
3. Apply the [installation policy](shared-releases.md#on-demand-installation) at each selected authority. A missing on-demand installation adds the owner's work to the requesting plan. Verify the actual representation, content, parent identity, applied state, peer convergence and persistence required by that release. A path match alone is insufficient.
4. Register the consumer edge against an active epoch before the consumer can attach. If the required installation must come from outside this plan, return `NeedsDependency` with the exact request. Wait for the required [deployment outcome](planning.md#deployment-success-and-handover) and the exact installed reference.
5. The consumer changes its pin under its own review. Preserve old edges through doubt and rollback. Deleting the consumer does not delete the provider.
6. Transition `Active → Retiring` under the same exclusion used to attach. Block new edges. Recheck all live, pending, retained and external references. A gap blocks deletion. Verify absence before `Retired`. A cancelled retirement reopens with a new epoch.

For example, publishing Shop WAF definition 13 has no automatic effect on definition 12 consumers. The host can query affected assignments, plan installations, migrate consumers site by site and request retirement. A retained T2 rollback remains a consumer.

Keep the [definition revision, projection revision and verification evidence](shared-releases.md) separate. Installed imports select an exact projection by default. Explicit tracking is permitted only under a named transition policy. The pin on the import identifies the definition. Its resolved binding additionally stores the exact installation identity for each target, including the preceding release through migration.

An editor may offer a floating selection such as “follow the production channel”. Resolve the channel under the caller's grant to an exact pin and content digest during authoring or preparation. Preserve the selection alongside its resolution. All admitted plans, retries and recovery use the frozen resolution. A channel move can trigger a new candidate through the host. A withdrawn release prevents new uses according to its policy. Retain the old evidence and an explicit safe recovery path.

**Example of a policy-specific override.** A security team permits a child of a published parent to vary a particular URL setting. Check the target family, version, inheritance mode, entity key, selector and delegated field. Bind the exact parent. Create a separately owned child with the narrow change, keeping the previous child attached. Verify import, parent identity, applied state, effective exception, unchanged protection elsewhere and readiness on the intended peers. Only then change the attachment, verify served behaviour and retain the prior attachment for recovery. A successful import alone cannot release the old child. If no qualified child mechanism exists, stop or request a new owner revision. Generic overlay cannot manufacture a policy relationship.

## Two standard ways to compose settings

Both functions work on typed values for any registered kind. A customer can register another pure constructor with the same validation, dependency reporting and provenance rules.

**`bind(schema, inputs) → value`** fills named slots. Every required slot has exactly one value. Check the expected schema, cardinality, ownership of references and compatibility across slots. No implicit merging takes place.

**`overlay(schema, base, patches, permissions) → value`** applies explicitly ordered edits to the consumer's value. A patch names a field path, an operation, a value when needed and an optional expected prior value. Permit `set`, `clear`, `insert(key)`, `replace(key)` and `remove(key)` only where the schema defines them. Ordered lists require explicit sequence replacement or an anchored insertion with a unique anchor. Keyed collections declare the key. Sets use canonical equality. Reject implicit append, missing targets, duplicate inserts and two writers of the same field without an explicit overridable predecessor.

```yaml
flat:
  bind:
    schema: client-tls@1
    inputs:
      parent: {import: approved-client-profile}
      certKeys: {value: shop-cert-keys}
composed:
  bind:
    schema: client-tls@1
    inputs:
      settings: {import: tls-settings}
      ciphers: {import: cipher-selection}
      certKeys: {value: shop-cert-keys}
monitor:
  overlay:
    schema: https-monitor@1
    base: {import: health-defaults}
    patches:
      - {op: set, path: /path, expected: /health, value: /readyz}
```

For `flat`, if the installed profile already has the required certificate bindings, borrow it directly. Otherwise use it as the parent of a workload-owned profile where the target supports that relationship. Never edit the shared profile to change one application's keys. The composed form produces a workload-owned profile from the fragments. Check permitted ciphers, key usage, certificate coverage, key matching, chain, client authentication, default selection and SNI conflicts after composition. Treat key references as handles. Multiple certificates for one host require a qualified selection rule.

### Applying the same composition twice for TLS

| Fragment | Client to BIG-IP | BIG-IP to origin |
|---|---|---|
| Profile behaviour | Parent, authentication of clients, trust, session and connection options | Parent, peer verification, trusted issuers, session and connection options |
| Negotiation | Approved protocol, cipher, group, signature and application protocol constraints | Compatible origin negotiation policy with an independent version |
| Presented identity | Required service certificate and key versions, associated chains | Optional client identity when authenticating to an origin |
| Attachment | Listener, incoming name rules, default selection and permitted dynamic selectors | Backend, outgoing server name, verification name and route-specific choice |

These are independently resolvable inputs. An owner may publish several together. Trust for verifying a peer is independent of the key presented to that peer. The `ciphers` slot can reference a larger negotiation policy. Validate conflicts against settings inherited from a parent. If one native profile cannot represent different upstream names or trust policies, project distinct qualified profiles and an explicit selection mechanism, or reject that placement.

For Shop, check the selected identity for `shop.example.com` for each allowed client class and site. Exercise absent and unmatched names according to the declared default or refusal rule. For an iRule or policy that chooses a certificate dynamically, require the selector's approved revision, its possible identities and an adequate test set. An unbounded selector leaves coverage unknown. Probe the actual origin TLS path independently. Record the observed leaf, chain result, negotiated protocol, peer identity, vantage, route and time. A successful handshake serving an old leaf still fails the requested rotation. Retain the old material and attachment until the change is proved or recovered.

### Override order

1. Expand explicit schema defaults and the pinned base.
2. Apply the definition's declared composition in order. Resolve typed parameters from defaults and allowed assignment arguments.
3. Apply assignment patches only at declared overridable paths. A site-specific patch must match explicit dimensions and have a unique order among overlapping patches. A patch can narrow visibility or strengthen required health only when that field is delegated.
4. Intersect estate, tenant, ownership and pack constraints with the result. Mandatory policy is a check. A required field must be supplied through a declared input or deterministic default. A violation produces a diagnostic with both origins.
5. Validate again after placement and after any material late input. Emit the effective value and a field trace of base, edits, authority, rule and result.

For instance a base health monitor uses `/health`. The definition changes this to `/readyz`. An East assignment can select a five-second interval if delegated. It cannot clear a mandatory trust bundle. A patch based on an obsolete path or prior value conflicts. Existing approved objects retain their bindings through a change in defaults.

### Ordered overlay example

A customer can select ordered inheritance and whole-field replacement through a declared `overlay` policy. Each declaration states its target kind and permitted fields. Resolve bases left to right, then the named definition's own fields. Published definitions may depend only on pinned published bases. Local definitions may extend either form. Resolve shared selections at workload scope, then service, then attachment and finally explicit component fields. Reject cycles and cross-kind bases. The output is still subject to the assignment and estate checks above.

| Step | Input | Effective result |
|---|---|---|
| Published base | Idle timeout 60 seconds, protocols [A, B], optional label “base” | Three fields inherited |
| Workload selection | Replace protocols with [B] | Exactly [B]. No concatenation |
| Service selection | Remove the optional inherited label | The label is absent from desired fields. Clearing a field on an existing device still requires explicit management intent |
| Attachment | Timeout 30 seconds, reference approved profile by kind and path | Final timeout 30 and one read-only dependency subject to target proof |
| Estate | Maximum timeout 45 seconds, protocol B allowed | Pass with the origins of both timeout values visible |

Allow a later value to win only for a path declared replaceable by this mode. Record each discarded value and its origin in the redacted trace. Structured fields and lists replace as a unit unless a different typed operation is explicitly selected. This mode cannot turn a borrowed reference into an owned object, displace a mandatory security rule or bypass a conflict with another assignment.

## Estate body

The following sections describe information used when binding an estate. Publish the design separately from discovered facts and secured claims. A static file can package the three for convenience. They retain independent identities and lifetimes in the [scoped input vector](admission.md#scoped-input-vector). The [routed example](examples/four-tier.yaml) and [separate inventory and claims](examples/four-tier-snapshot.yaml) illustrate that split.

| Section | Contents and checks |
|---|---|
| Inventory | Site and population selectors, required identity fields, failure domains and capability constraints. Obtain the actual members, labels, revisions and gaps from the independent snapshot. A desired label cannot establish appliance state. |
| Network | Spaces, route domains, VLANs, ports, interfaces, prefixes, routes, translations, advertisements, DNS delegations and views. Map each provider's address scope explicitly. |
| Authorities | Configuration sharing by domain and folder, writer rule, sync method, serving mode, group constraints and access profile. Observe actual members, writer, traffic owner and epochs separately. |
| Placement | Selectors, role expansion, locality, replica counts, spread, exclusion, quotas, affinity, eligible paths, capacity accounting and tie-break rules. |
| Dependencies | Typed lookup requests, permitted path selection, deployment dependencies, owner delivery policy and joins across paths. The [resolved graph](planning.md#resolve-dependencies-from-the-estate) supplies execution order |
| Providers | Versioned operation bindings by purpose and scope, grants, capabilities, worker routes, trust and connection references. Bootstrap inputs must resolve before dependent targets exist. |
| Policy | Naming, ownership, assignment rights, release, approval, validation, retention, recovery, freshness, budgets and operation-specific fallbacks. |
| Assignment selection rules | Allowed owners, eligible roles, delegated overrides and accepted definition types. Store the assignments outside the estate to avoid circular pins. |

The estate maps the role of a business service to a traffic topology. A role can collapse onto an existing authority or expand across hundreds of units. Tiers have no built-in ordinal meaning. A group can synchronise one folder and have per-device configuration elsewhere. Treat a network route, an actual packet path, configuration sharing and failover as separate relationships.

The fourth body, [native onboarding](onboarding.md), uses this same estate. Its outputs are facts on which a later placement can depend. A device's inclusion in inventory alone never makes it eligible.

### Estate dependency rules

The estate describes what can serve a given exposure, who can assert each relationship and what constitutes a working service. A small installation may supply literal paths, group membership and a single observation source. A global estate can resolve the same types from an inventory, service registry, allocation ledger and release catalogue.

| Field under `spec.dependencies` | Resolution |
|---|---|
| `policy` | Typed delivery policy, inline or an immutable value import. Combine with the estate release settings and authenticated owner constraints. An assignment can strengthen required coverage within its grant |
| `lookups` | Optional named reads. Resolve `via` through the estate purpose map, check the operation and query only the declared population. Each answer has a source, scope, coverage, revision and expiry. `from` ranges over selected records, never arbitrary user text |
| `resolve` | Pin of a pure rule over the effective workload or other root, allowed paths, placement, resolved relationships and prior bindings. It selects the applicable routes and proposes typed dependency edges |
| `join` | Optional grouping of required deployment successes on an edge. `all-selected` spans the selected population. `by-relation` uses the named lookup to group it. The default is the actual dependency set of each consumer. Multiple matching barriers are cumulative |

Use the [stock path rule](library.md#dependency-recipes) when omitted. A single-role estate such as [the branch pair](examples/portable-roots.yaml) derives a direct path from its exposure mapping. Require explicit selection if several paths could match. A path can also be chosen by a typed lookup or a customer rule, within the estate's allowed roles, paths and trust boundaries. An unknown relationship never selects a shorter path by default.

Only the selected estate and authenticated owner policies can authorise grouping or on-demand installation. A returned label provides the group identity. It cannot grant an exception, name an arbitrary writer or remove a mandatory edge. A stricter continuity or release policy wins. See the [complete four-tier estate](examples/four-tier.yaml) and [resolved evidence example](examples/README.md#same-estate-different-lookup).

**Host interpretation.** The estate describes both configuration and operational intent. The SDK consumes the parts needed to render, place and deploy, including monitor definitions, desired replicas, typed references and declared native completion requirements. Each required producer deployment must succeed. A controller can use the same estate to select probe locations, rollout groups, service floors and release conditions. For example, `activation: verified-paths-only` is a request to the controller operating Shop. A deployment-only result cannot certify that request. When such a policy is mandatory for going live, the operator must use an orchestrator that implements it. A direct SDK invocation supplies configuration outcomes only.
