# Interfaces, records and extensions

[Design index](README.md) · [Provider catalogue](library.md) · [Language contracts](bindings.md)

A **contract** describes a question or operation. A **provider** implements some operations. A **binding** selects the provider allowed to answer for a purpose and scope. A **recipe** connects operations with typed inputs, dependencies and checks. A recipe has no permissions of its own.

The [provider API](provider-api.md#four-shapes-for-an-author) has four shapes. Execution distinguishes the following steps for admission, observation and recovery. A `Rule` is pure. A `Read` is observational. `Hold` and `Change` require effect admission and each supplies its own inspection operation. The registry handles envelopes, journals and permits. A domain does not add another dispatch protocol.

## Execution semantics

| Kind | Inputs | Permitted outcome | Example |
|---|---|---|---|
| Pure | Immutable declared arguments, rule version | Deterministic value or typed rejection, with trace | Resolve a name, choose a unit, compose a profile |
| Read | Call context, scoped request, consistency requirement | Evidence, absence, gap or problem | Find a site, look up an IP, enumerate pool members |
| Effect | Admitted work, operation ID, expected state, grant | Receipt, refusal or uncertain delivery | Reserve an address, register an ID, change an RRset |
| Inspect | Read grant, original operation identity and correlation evidence | Attributed state of that effect, or unresolved | Reopen a timed-out reservation, inspect a CA order |

Some reads have privileged side effects in a vendor system. Issuing a credential, generating key material or acquiring a lease is an effect even if a vendor calls it a read. Secret material resolution for an already pinned version uses an isolated worker interface. Ordinary answers never contain that material.

### Descriptor and routing

```text
Family = namespace / family @ major
OperationType = (Family, verb)     displayed as namespace / family . verb @ major
Contract = (type, schemaDigest, kind, inputSchema, outputSchema,
            allowedConsumerKinds, scopeKeys, sensitivity, requiredProofs,
            effectFootprint?, inspectType?, inverseType?, limits)
Implementation = (id, version, implementationDigest, configDigest,
                  supportedContracts, guarantees, limits, routes)
ProviderBinding = (bindingId, revision, purpose, authorityId, sourceIncarnation,
                   scopeRule, operationSet, implementationRef, route,
                   credentialRef?, trustRef?, accessPolicy, consistencyPolicy)
Need = (root, path, localAlias, purpose, contract, typedArgs,
        requiredGuarantees, requiredScope, evidencePolicy)
```

For example `std/endpoints.resolve@1` means `resolve` in family `std/endpoints@1`. The family version governs the typed methods, their semantics and the conformance suite. During design `@1` identifies a proposed family within the current trial. Require an exact schema digest and declared capabilities. We can replace the whole trial at once. After a public contract is established, a breaking change gets a distinct family identity. That does not require supporting multiple versions concurrently. `op-701` identifies one admitted effect. Short names in tables omit `std/` and `@1`. A provider ID is local to the estate. An authority ID identifies the underlying system and scope. Multiple read clients may reach the same authority.

1. Validate the requirement against the subject kind, contract and declared parameters. Derive the requested scope from the assignment and placement. An input may narrow it.
2. Select by purpose, operation and explicit estate routing rule. Resolve hierarchy by named delegation. Overlapping rules with different owners require an explicit partition or precedence for reads. For effects require a unique writer for the conflict domain or proved shared exclusion.
3. Intersect host, tenant, owner, operation, worker and provider permissions. Never silently widen a request or call a more privileged provider. Report reduced coverage.
4. Require the selected schema digest, feature set and guarantee profile. Pin the binding revision, implementation, configuration, source identity, policy and resolver evidence. Reject unsupported features before any side effect.
5. Use the approved route and credentials of the worker. A definition cannot specify an arbitrary network endpoint, command, credential or worker. A provider replacement must preserve record identity and recover outstanding effects, or pass through an explicit migration.

Inventory and identity have an initial bootstrap scope, usually the estate and tenant. A later question can depend on a discovered site. If choosing a provider already needs the answer to that same question, report the dependency cycle and both paths.

### Questions, answers and observations

```text
Call = (authenticatedPrincipal, tenant, scope, correlation, deadline,
        cancellation, remainingItems, remainingBytes)
Question<T> = (questionId, generation, type, bindingRef, subject, input: T,
               inputDigest, snapshotRef?, requiredCoverage, maxAge?, deadline)
Answer<T> = (questionId, generation, inputDigest, bindingRef, outcome, evidence)
Outcome<T> = Found(T) | Absent(proof) | Partial(T?, gaps)
           | Ambiguous(candidates) | Unknown(reason) | Failed(Problem)
Evidence = (sourceRefs, revisions, observationWindow, validUntil?,
            requestedScope, provenScope, facets, consistency, gaps,
            projectionDigest, evidenceRef, producer)
Page<T> = (snapshotRef, items, coverage, continuation?, expiry)
```

A complete collection with zero elements is `Found([])`. An absent named record requires scoped proof. An access denial is a problem. A timeout, partial page or filtered view cannot prove absence. A point read can be current without proving an entire collection. Revisions belong to their source and incarnation. A digest over an eventually consistent scan records the scan's contents and never upgrades its consistency.

Group calls by binding, authorised view, exact query, revision and consistency policy. Preserve per-item outcomes. A cursor binds the query, snapshot and caller scope. Restart an expired scan, never splice pages from incompatible snapshots. Bound items, bytes, pages, expansion depth, outstanding work and deadline. Exceeding a limit yields incomplete coverage or a typed limit error.

A pure planning pass can yield `NeedsInputs(continuation, questions)`. The host resolves them independently, in batches if possible, and supplies answers to a new pass. The continuation is an immutable reference to root pins, policy, snapshot, current graph, unresolved question IDs and budget. A changed input starts a new generation. Accept identical duplicates, reject conflicting duplicates, quarantine unsolicited or obsolete answers. Store enough information for replay without the original callback. The host may supply all observations up front.

### Effects and inspection

```text
Effect<T> = (operationId, type, bindingRef, subjectKey, intentDigest, args: T,
             preconditions, approvedFootprint, planRef, stepId,
             authorityEpoch, claimRefs, permitRef, deadline)
Receipt<T> = (operationId, attemptId, bindingRef, delivery, outcome,
              externalRecordRef?, externalOperationRef?, epoch?, value: T?,
              revision?, expiry?, proofRef?, problem?)
Delivery = NotSent | PossiblySent | Answered
Outcome = Pending | Applied | Refused | ProvedNoEffect | Conflict | Unknown
Inspection<T> = (originalOperationRef, observationRef, receipt: Receipt<T>)
```

Use the same outcomes for an initial response, inspection and every executor. `Pending` means an identified attempt can still complete. `Applied` requires proof attributed to the effect. `Refused` records an explicit rejection. It does not resolve an earlier ambiguous send. `ProvedNoEffect` requires positive evidence that no effect occurred or can still complete. `Conflict` records incompatible evidence or an invalid precondition. `Unknown` protects the scope while attribution is missing. A provider's “absent” response on an eventually consistent lookup alone maps to `Unknown`. `Delivery` states what is known about sending, independently of the outcome.

Record the provider's domain state separately, for example `Held`, `Committed` or `Released`. `Applied` means the provider operation took effect. The SDK advances on successful completion of the declared deployment unit. A controller can evaluate service activation separately. Work identity, worker incarnation, grant, attempt, submission permit and result delivery follow the [execution protocol](../execution-contracts.md#work-identity-and-wire-protocol). A local timeout is independent of delivery certainty. A matching address alone cannot establish attribution. Each inverse, renewal, commit and release has its own effect identity and links to the original.

## Public operation inventory

This is a dictionary of typed domain requests. It is not a list of SDK traits. Each row assigns data and execution semantics to one of the four provider shapes. In particular, `identity.ensure`, `capacity.ensure`, `keys.prepare` and `certificates.order` select `Hold.ensure` with different typed specifications. A key, certificate or permanent ID has a domain-specific state and retirement policy. Acquiring one does not confer authority to revoke or recycle it. `dns.change`, `identity.link_alias` and other conditional changes select `Change.apply`. Inspection remains on the original registration. Host publication, journal transactions, delivery and device execution appear for end-to-end tracing. A source provider never has to implement the host's runtime.

These are contract families. A user implements the subset they advertise. The compiler checks the complete reachable operation set, including inspection and compensation, before approval. In the tables `R` means read, `P` pure, `E` effect and `I` inspect. Every effect family exposes `inspect(operationId, correlations) → Inspection` with its own correlation rules. A provider that cannot prove a result returns `Unknown`. An estate may permit explicitly reviewed manual settlement with independent proof. See the [domain record definitions](records.md) for request and result fields.

### Inputs, relationships and projections

| Kind | Operation | Request → result |
|---|---|---|
| R | `source.fetch / list` | Intent key and revision, or scoped cursor → record, tombstone or page with provenance |
| R | `inventory.snapshot / query / edges` | Scope and freshness, then predicate and projection or bounded traversal → snapshot, typed items and relationships |
| R | `dependencies.lookup` | [DependencyLookup](records.md#dependency-resolution) → scoped relationship page. Optional customer reader for a relationship that an existing inventory operation cannot supply |
| P | `dependencies.resolve` | Effective demands, permitted paths, placement and recorded answers → dependency proposal, further typed questions or refusal |
| P | `dependencies.checks` (host recipe) | Optional service tests from the resolved graph and a host policy. The controller consumes the recommendation outside SDK advancement |
| R | `inventory.affected / changes_since` | Previous snapshot and changed identities or predicate domains → affected assignments, deltas or gap |
| R | `inventory.get / coverage` | Exact qualified object key or bounded domain, snapshot and facets → row, evidence of absence or explicit gap. See [inventory contracts](inventory.md) |
| R | `views.start / page / resolve_link / resume` | [Authorised view](inventory.md#scoped-views-and-links), purpose, pin and cursor → scoped rows, evidence and replay position or invalidation. The host owns live subscriptions |
| E | `inventory.stage / publish / discard` | Producer grant, generation, manifest and conditions → staging or visibility receipt. Optional host-owned publication interface |
| R | `vendor.coverage / list / get / describe / affected` | Product scope, versioned reference and requested information → coverage, entries, explanation or dependent uses |
| P | `vendor.resolve / match / effective / compare` | Pinned [vendor entries](vendor-catalogue.md), target facts and constraints → compatible selections, observed matches, inheritance trace or differences |
| R | `catalogue.get / consumers` | Pin and export, or projection and epoch → immutable definition or graph of live, pending and retained users |
| P | `catalogue.project` | Definition, representation, target facts and pack → native projection, digest and obligations |
| R | `projections.resolve` | [Exact pin or tracking policy](shared-releases.md), target and consumer → exact installed revision, epoch, proof or gap |
| P | `projections.compare / verify` | Immutable projection pins, scoped evidence, consumers and policy → impact, proof requirements or attestation |
| E | `projections.promote` | Verified owner release, expected head and consumer version, decision → conditional publication receipt |
| E | `catalogue.publish / begin_retire / finish_retire` | Pin, content or proof, expected lifecycle version → new owner-controlled state |
| E | `relationships.attach / detach` | Consumer, target, epoch, expected edge version and evidence → conditional edge receipt |
| R | `artefacts.describe / open` | Immutable content pin, media type, limits and grant → metadata or protected stream verified by digest |
| E | `artefacts.put / retain / release` | Content or reference, owner, expected roots and retention proof → immutable reference or retention receipt |
| R | `bindings.get / reverse / dependants` | Logical key, source key, native key or selector domain → typed versioned bindings or scoped page |
| E | `bindings.transition` | Expected revisions, related keys, new state, evidence and operation ID → conditional commit or conflict |

`bindings.transition` describes a logical store transaction. When the deployment store holds these records, it joins the existing conditional ledger commit. When a separate service owns a relationship, use an admitted external effect and await proof before a dependent permit.

### Identity, capacity and network

| Kind | Operation | Request → result |
|---|---|---|
| P | `identity.normalise / recognise` | Namespace policy, raw identifier or observed native evidence → canonical candidate key or ranked matches with reasons |
| R | `identity.lookup / resolve_alias / children` | Subject key, canonical ID, scoped alias or parent ID → identity, ambiguity or page |
| E | `identity.ensure / link_alias / unlink_alias / retire` | Subject, expected alias or registry state, parent, constraints and proof → stable identity or link revision |
| P | `naming.render / check` | Logical component, root, estate, placement, existing bindings, projected keys and observed namespace → proposal or collision |
| R | `capacity.lookup / availability / candidates` | Slot or resource scope, units, family, purpose, constraints and snapshot → existing record, usable range or bounded candidates |
| P | `capacity.propose` | Candidate evidence, prior assignments and demand → proposal with preconditions and rejected alternatives |
| E | `capacity.ensure / renew / commit / release` | Proposal or held record, expected owner, epoch, duration and proof → authoritative allocation state |
| R | `endpoints.resolve` | Typed selector, site, network, family, protocol, port policy and scope → endpoint set and provenance |
| P | `endpoints.combine / diff` | Sets, merge rules, accepted baseline and safety constraints → canonical members, additions, changes, drains and blockers |
| R | `dns.resolve / read_rrset` | Resolver view and vantage, or authoritative zone, view, owner and type → scoped answer with TTL or versioned RRset |
| E | `dns.change` | Owned RRset or exact owned records, baseline, desired delta, TTL and prerequisites → change receipt |
| R | `network.observe / route / translate` | Topology slice or flow and vantage → path, translations, route and advertisement evidence |
| E | `network.publish / withdraw` (future) | Prefix, peers, policy, expected advertisement and gate proof → attributed change. Initial scope consumes external evidence only. |

IPAM is the address profile of `capacity`. Use the same `Hold` registration for every IPAM writer. A read-only address inventory can provide candidates without registering reservation methods. A pure route calculation over already supplied evidence is a placement function. A live routing observation is a read. A route change needs its own writer.

### Certificates, secrets, time and operations

| Kind | Operation | Request → result |
|---|---|---|
| R | `certificates.lookup / describe` | Pin or binding, names, use and issuer scope → version, chain facts, key handle, validity and fingerprint |
| E | `keys.prepare / retire` | Custody policy, algorithms, subject and authorised consumers → handle, public key evidence and CSR reference, or retirement proof |
| E | `certificates.order / challenge / finalise / revoke` | CSR, issuer policy, order or challenge reference and expected state → order, challenge requirements, issued version or revocation status |
| I | `certificates.inspect` | Operation, account, order and request evidence → attributed status with next required action |
| R | `secrets.describe` | Logical key, purpose and version constraint → opaque version and allowed uses |
| R | `secrets.resolve` | Worker grant, exact version, recipient and use → process-local protected handle only |
| E | `secrets.issue / renew / revoke` | Lease policy or lease identity, expected epoch and duration → protected lease reference or disposition |
| R | `time.sample` | Source, vantage and uncertainty bound → UTC reading, uncertainty and provenance |
| P | `time.qualify` | Supplied samples, evidence and policy → trusted interval, remaining validity or refusal |
| R | `device.observe / qualify` | Existing adaptor request, projection, identity and build → facets, supported mechanisms and limits |
| R | `verify.probe / audit.compare` | Expected path or projection and scope → attributed evidence or discrepancies. Use pure comparison when observations are supplied. |
| E | `deployment.apply / compensate` | Approved device unit or delegated bundle, baseline and scope → [correlated deployment outcome](planning.md#deployment-success-and-handover) and available outputs |
| E | `projection.write / remove` | Authorised source record, owned paths, prior revision and origin → conditional external update and readback |
| P | `policy.evaluate / placement.rank / compose.bind / compose.overlay` | Typed input records and policy revision → decision, explanation, dependencies and effective values |
| P | `capability.evaluate / placement.propose` | Typed candidate inputs and constraints → support or proposed cohort. Host draws enter as recorded inputs subject to [validation](admission.md) |
| P | `delivery.route` | Opaque work reference and permitted dispatch keys → route hint. Host dispatch occurs only on committed work |
| P | `continuity.affected / evaluate / recheck` (host recipe) | Controller-owned capacity accounting and [rollout decision](continuity.md). No call is required to credit deployment success |
| E | `continuity.claim / settle` | Conditional service transition with expected versions, charges and proofs → ledger receipt. Host-only operation, normally inside the common store commit |

The host supplies approval (`assignment.authorise`), plan storage, input acceptance, work delivery, clock, evidence custody and telemetry through the existing ports. These are separate from functions a workload may invoke. A deployment cannot authorise itself, forge a clock, mark its own probe passed or direct a write through a read contract. Route hints, continuity reservations, scope enforcement, verified joins, exact comparisons and writer permits belong to the planner or host boundary. A user rule cannot weaken them.

## Adding an operation

A customer can replace `std/endpoints.resolve@1` for a purpose without changing consumers. If the result has new meaning, register a new type. For example, an organisation sources a maintenance window by business service.

```yaml
contract: corp.example/windows.lookup@1
schemaDigest: reviewed-window-schema-digest
kind: read
consumers: [workload, shared, onboarding, estate]
scopeKeys: [tenant, environment, site]
input: {service: CanonicalId, site: SiteId, changeClass: ChangeClass}
output: {windowId: OpaqueId, opens: Instant, closes: Instant, owner: PrincipalRef}
constraints: [opens-before-closes, site-in-call-scope]
sensitivity: internal
coverage: exact-subject
```

1. Publish the descriptor with input/output schemas, semantic version, constraints and fixtures. Register a named handler in the host's provider registry. Definitions name the contract through a requirement.
2. Map a purpose such as `approved-window` to a calendar authority for each site. A host may implement it with its own API client, a supplied record or a scoped remote worker.
3. A workload, a shared rollout and a maintenance baseline can use the answer in a gate. The host supplies time evidence. Preflight checks the actual window before effects. The library never sleeps until it opens.
4. For a customer-defined effect such as reserving a maintenance slot, declare a distinct effect with a conflict key, expected state, inspection correlation, compensation or irreversibility, redaction and qualification tests. A read extension cannot emit arbitrary steps.
5. To introduce a new device kind or a new interpretation of a typed value, add a reviewed [module pack](../application-schema.md#module-packs). The contract registry alone cannot create a device writer.

### Failure contract

Use the existing `Problem` classes with stable namespaced codes. Include the operation and subject, definition path, redacted scope, source, delivery certainty, retry advice, evidence references and blocked descendants. A rejection includes the competing origins where permitted. Never branch on vendor text.

| Proposed code | Meaning | Caller action |
|---|---|---|
| `estate.binding.ambiguous` | More than one eligible authority | Fix the assignment or delegation |
| `estate.coverage.partial` | The required scope was not proved | Refresh the missing slice, preserve current state |
| `estate.capacity.exhausted` | A complete usable scope has insufficient unclaimed units | Supply capacity or review another placement |
| `estate.effect.uncertain` | An admitted effect may have happened | Inspect the recorded operation |
| `estate.identity.conflict` | Source, alias or incarnation disagrees | Inspect ownership and propose a mapping repair |
| `estate.output.stale` | The producer or freshness predicate no longer qualifies | Requalify or preview a successor |
| `estate.dependency.unverified` | A required installed projection lacks proof | Ask the owner for a verified projection |
| `estate.contract.unsupported` | Missing method, schema or guarantee | Replace or qualify the provider, or narrow the request |
| `estate.consistency.mismatch` | Observed behaviour differs from a required effective setting or relation | Identify target, expected and actual facet. Reconcile under current authority |
| `estate.consistency.unproved` | Required coverage, member, freshness or comparison proof is missing | Refresh the exact scope or report the unsupported obligation |
| `estate.intent.superseded` | A newer accepted desired head displaced this run | Inspect unsettled effects and replan against actual state |
| `estate.dependency.failed` | An exact producer deployment definitively failed | Explain the producer, affected consumers and retained state. Never dispatch the consumer |
