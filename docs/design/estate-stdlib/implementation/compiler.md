# Compile a portable definition into a checked graph

[Plan](../implementation.md) · [CARS](../cars.md) · [Definitions](../definitions.md) · [Runtime](execution.md)

The compiler consumes immutable values. It cannot reach a device, filesystem, network, clock or provider directly. The surrounding session resolves questions and supplies observations. Every pass returns a typed result, source locations and reasons. A read-only session can stop at any unresolved question.

## Input and equality rules

1. Load a bounded sequence of records with an explicit document role. Use the existing [definition envelopes](../definitions.md#common-record) and example forms. Assignments, mandates, snapshots and claim sets have their own shapes. Do not treat an assignment as a fifth root kind. Parse multi-document YAML with duplicate detection before building an ordinary map. Reject arbitrary tags, implicit executable strings, merge keys, cyclic expansion, multiple interpretations and unknown executable fields.
2. Require explicit types. Use UTF-8 strings for opaque IDs and revisions. Use bounded integers for counts and port numbers. Quoted digits stay strings. Represent decimals and wide integers losslessly according to the field schema. No silent narrowing through floating point. Require an explicit time origin, units and expiry rules. Distinguish omission, null where allowed, a clear operation and an unknown result.
3. Build the registry by domain, kind, ID and revision. Reject competing contents. Bind every short pin, operation and reference under the assigned domain and grants. Resolve named purpose routes through approved estate defaults and delegated maps. An unclaimed mapping, conflicting override or missing issuer is a diagnostic. Check the [four provider shapes](../provider-api.md#four-shapes-for-an-author).
4. Validate the fully reachable graph, including transitive exports in templates, named functions and generated prerequisites. Reject cycles with the complete typed reference path. Preserve file, document index, source path, pin and effective owner for each derived field. Keep a second path for a conflicting writer.
5. Freeze a schema fingerprint per trial. Canonicalise only after validation. For the initial corpus encode declared records as compact UTF-8 JSON with object keys sorted by unsigned UTF-8 bytes, no insignificant whitespace, literal non-ASCII, escaped quote and backslash, and lowercase `\u00xx` control escapes. Use decimal integers without a redundant sign or leading zero. Reject non-finite numbers, duplicate canonical keys and invalid Unicode. Distinguish typed strings from numbers. Normalise only schema-declared values such as network addresses. Keep input strings verbatim elsewhere.
6. Treat a sequence as ordered unless its schema declares a set or keyed map. Sort a set by canonical element bytes and reject duplicates. For keyed collections check unique typed keys before sorting. Preserve policy rules, override sequence and priority order. Use the same canonicalisation in every binding. Pass digests through the SDK's common routine. For the trial use SHA-256 over the canonical array `[domainTag, schemaFingerprint, value]` and lowercase hexadecimal output. Never include secret bytes. Use stable protected version references.

Keep distinct identities for source content, effective material, approved plan and a submission attempt. A newer observation timestamp changes the evidence record. It cannot rename the object. The plan covers the [input vector](../admission.md#scoped-input-vector), selected obligations, rule and pack pins, normalised desired graph, effect scope, recovery and authority decisions. Exclude presentation labels, invocation timings and worker placement unless they affect a declared input. A redacted display is never used for equality.

## Passes and stop conditions

| Pass | Output consumed by the next pass | Required adverse case |
|---|---|---|
| Resolve | Pinned root, estate, assignment, subject scope, owner and permitted policy intersection | Valid YAML with the wrong owner fails before a provider call |
| Compose | Typed values, borrowed exports, derived instances, ordered overrides and immutable source map | Two writers of a locked TLS property show both paths |
| Discover | Required facts, selector populations, coverage, active conditional needs and cost bounds | An unknown condition requests evidence. It cannot skip an allocator |
| Place | Candidate authority and member sets, conflict domains, routing evidence and rejected alternatives | A custom proposer and a built-in proposer must reject the same ineligible peer |
| Expand | Concrete roles, shared owner assignments, target bindings, actual native dependencies and logical outputs | A missing T3 gateway cannot select direct automap |
| Seal | Complete population and placement claims, stable identities, input vector and expected output cardinalities | The supplied revision 9 claim fails for assignment 7 |
| Prepare | Approved external operations, unresolved material and resume links | A preview with no address shows a typed hole. No illustrative address is executable |
| Render | Effective intent, per-authority plan, member views, native footprint, obligations and rollback boundary | An unqualified representation prevents that effect |
| Admit | Immutable exact candidate and prerequisites for the [execution protocol](execution.md) | A new attachment or changed material invalidates the affected approval |

Repeat discovery, placement and expansion only while new typed requirements or distinct candidates appear. Key a question by operation, binding, identity, scope, query, required coverage and accepted revision window. Cache compatible reads per invocation. Never share across a visibility boundary. A repeated unanswered question returns a continuation. A repeated graph state without resolution reports the cycle or missing input. Charge every new branch to its budget. Exhaustion means incomplete search, distinct from a fully proved infeasible placement.

### Compose any settings

Bind parameters first, using a default only on absence. Freeze imported values. Apply the declared [bind or overlay](../definitions.md#two-standard-ways-to-compose-settings) operations in order, then explicitly authorised assignment overrides. Check schema, constraints, reference ownership and cross-field compatibility at the end and enforce locks at each edit. Policy can narrow the allowed set. An empty intersection blocks. Do not implicitly merge maps from different writers.

For TLS, test a flat approved parent with an attached certificate list and a separately assembled settings, cipher and identity list. Compare effective behaviour for each hostname, key family and default identity while retaining distinct native ownership and dependencies. A workload changing its certificate cannot mutate a borrowed profile. Derive a child if the pack can express it, otherwise reject. Repeat the same combinators with a monitor template and a policy to catch TLS-specific shortcuts.

### Placement, identities and provider results

- Start from the eligible population and actual relationship coverage. Distinguish a device incarnation from its display name, its configuration authority, its traffic owner and its writer. Retain all sync peers in the consistency set. A changed writer fences the attempt. A rebuilt member also changes the target generation.
- Resolve stable [subject and child keys](../identity.md#stable-identities) before naming. A proposal can use symbolic slots. Issuance is an admitted effect. Use exact lookup and the prior binding before requesting a new ID. Preserve opaque values, aliases, generations, reverse lookup and ownership. An ambiguous match never grants adoption.
- Supply the naming rule with the declared parts of the device, authority, assignment, estate, workload or other root, stable component and role. A sync-wide object must have one legal name on every member. A local object may vary. Detect truncation, case-folding and namespace collisions before admission. Reuse an existing binding by identity.
- Existing reservations are inspected before a new capacity check. Key address occupancy by actual address space, route domain, family and value, including infrastructure and floating addresses. Count distinct needs after merging explicit sharing slots. One VIP for ports 80 and 443 consumes one address. Check the last free unit conditionally. Record every retained right, including immediate permanent allocations.
- Every custom proposal passes the common checks. Apply [CARS](../cars.md#choosing-between-acceptable-executions) to feasible choices. A tie uses canonical authority and member keys. Enumeration, paging, task completion and map iteration order cannot choose a different winner.

## Construct the graph

Use three edge kinds. `RequiresSuccess` orders deployment units. `Consumes` names a typed producer output and the exact fields using it. `RequiresFact` references a scoped observation, approval or authority condition. A fact is never a successful deployment. Every output produced by a deployed unit also carries that unit's success dependency. Host service policy remains outside this graph.

```text
UnitKey = (assignmentPin, incarnation, owner, authority, targetGeneration,
           serviceOrExport, purpose, dimensions, representation)
Unit = (key, kind, required, predecessors, consumedOutputs, factRefs,
        outputSpecs, footprint, obligationRefs, recoveryPolicy)
Join = (consumerKey, rulePin, selectionRef, expectedUnitKeys,
        materialKeys, allowedEmptyReason?)
```

1. Expand explicit imports, workload-internal services, role paths, publication views and hidden native dependencies. Express edges from producer to consumer. The traffic path usually points in the opposite direction. A route required from an external owner is a fact with zero writes. DNS validation and service publication are separate purposes.
2. For each installed export, match owner, definition, export, selected authority, representation, material and generation. Apply the [owner policy](../shared-releases.md#on-demand-installation). Perform lookup before proposing a new installation. Coalesce only identical owner operations and retain every consumer edge. For a value or template follow nested imports, then materialise only its consumer-owned fields.
3. Compute the union of **all mandatory installed projections reachable from this workload assignment**. Include every selected target. A logical shared prerequisite joins these results and required verified reuses. Attach it to every workload-owned device operation and service publication, including staged or disabled objects and generated children. A proven empty closure satisfies this join. Unresolved membership cannot. This join is local state with no device operation.
4. Distinguish such configuration from a separately admitted preparation. Resolving and reserving IDs or addresses, issuing a certificate or writing its scoped validation TXT can be necessary inputs to a shared resource. Record them individually. No listener, route, pool, traffic advertisement or service DNS write can be disguised as preparation. A genuine creation cycle needs a redesigned scope or an independently approved bootstrap. Return the cycle.
5. Resolve joins from the selected population and the estate's rule. Keep the **deployment set** separate from the **local member set**. In the routed example the former can contain four T2 units while a T1 pool contains two same-site sockets per port. Never count response rows to derive the expected set. Bind each deployment identity once. Preserve logical uses of a coalesced operation.
6. Add mutual exclusion for overlapping footprints. Ordering alone cannot authorise an overlap. Split a batch, sync or tenant change crossing an unsatisfied prerequisite. Reject a carrier incapable of that split. Validate the final directed graph independently against every native reference and exposure. Report cycles with the edge source and field.
7. Emit deterministic ready sets. For the reference serial trace, choose authorised recovery and inspection of outstanding effects first, then prerequisite preparation, shared owner installs, private services, dependent listeners, ingress and publication within the ready set. Break ties by site, authority, export or component ID and unit key in canonical order. HTTP sorts before WAF in the pair trace by the export labels `profile` and `protection`. This tie-break never creates dependencies. Only edges decide eligibility.

### Join algorithm

```text
for each consumer with a fully resolved expected set:
    missing = expectedUnits minus exactAcceptedSuccesses
    if missing is nonempty: explain each missing producer and stop this consumer
    if a required fact is invalid: request refresh or report blocker
    match required output keys against exact selected producers
    reject missing, excess, stale, wrong-site and conflicting values
    group by the declared material key and compare to the approved set
    if a material input is new or changed: emit a successor candidate
    otherwise: expose the eligible reference once
```

Check absence, duplicates and range before set reduction. A retransmitted identical receipt is harmless. Distinct responses claiming the same slot require an explicit equivalence rule. Do not collapse different producers with the same IP into two units of capacity. For fixed endpoints a valid receipt confirms the existing edge. For a late value persist its origin, bind it into the new render and reapprove affected writes. A successful producer remains completed even when the consumer still needs an output. A late value by itself cannot prove a deployment succeeded.

## Render, qualify and explain

The BIG-IP pack consumes the resolved graph. It returns the native objects, effective fields and references, protected input handles, before-images, dependency and inverse operations, effect scope, qualified comparison rules and required evidence. Preserve [authority and device views](../planning.md#one-render-two-views) over that same result. Include the writer, each receiver, member-local effects, untouched objects and explicit reasons for a spare, baseline-only or externally administered device.

| Input | Required projection | Invariant to check |
|---|---|---|
| Onboarding | Verify, converge, bootstrap or replace the assigned physical members and common group baseline | A verification-only assignment has zero writes. A reset invalidates old generation proofs |
| Installed shared | Owner resources, exact projection pin, current installation record and attachment references | Workload changes never acquire owner rights |
| Web | Native address, monitor, nodes and pool, client and optional server TLS, HTTP profile, WAF bridge and eligible listener | Check effective parents, enforcement and actual references on both peers |
| Internal services | Private virtuals, restricted source sets, site views, correct fenced writer and end-to-end TLS mode | No private slot enters public service discovery |
| Ingress | One same-port pool per approved listener, transport policy, route and translation owner | Never merge ports, sites or control and application addresses |
| DNS | External owned RRset or authorised GTM server entries, monitored pool and wide IP | All published destinations have deployed virtuals and the matching view |

Before proposing a write run the [native and ownership checks](../integration.md#a-concrete-expansion) and compute the [exact footprint](../admission.md#exact-footprints-and-observable-results). Derive the [CARS obligations](../cars.md#evidence-contract) from the graph **before** accepting observations. A pack that drops a requested field, substitutes an unknown vendor default or cannot verify an active policy must emit a precise unsupported result. A successful preview is never a deployment receipt.
