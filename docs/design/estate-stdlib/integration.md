# How this proposal fits the current SDK

[Design index](README.md) · [Device boundary](device-boundary.md) · [Planning passes](planning.md) · [Worked Shop plans](shop.md)

Follow the [source-level task sequence](implementation/tasks.md#repository-map). In particular, isolate the existing coordinator's whole-plan rollback from the owner stages and preserve the [CARS evidence](cars.md#evidence-contract) when replacing native completion checks.

This chapter maps the proposed interfaces onto the public sources at the base of this change. A linked function identifies an existing entry point. Sections labelled **Proposed** describe design work. An existing type, parser, fixture or preview does not qualify a live effect. Check the [agent acceptance criteria](../agent-sdk-acceptance.md) separately.

## What a host should be able to reuse

A host may keep its editor, registry, broker, certificate controller and change ledger. Bind the facts and proofs these systems hold to the same typed operations as the stock providers. A user can invoke one reader directly. A supplied placement still passes through admission.

**The existing SDK is design evidence.** Change the public API, native representation, storage layout, bindings and callers together wherever that produces a simpler contract. Implement one model. No draft-one importer, old parser fallback, compatibility adapter, parallel callback hierarchy or on-disk upgrade path is a prerequisite. Reuse qualified platform knowledge, tests and safety properties independently of the signatures that expose them today.

| Replaceable boundary | Target design | Check before including it in a pilot |
|---|---|---|
| Native version 1 documents and scalar-only late inputs | Typed definitions, independent assignments and a typed graph with scalar, collection and evidence slots | A sealed pair of T2 endpoints renders both T1 pools without string interpolation |
| String-based estate callback arguments and per-domain handler shapes | One typed registry with `Read`, `Hold`, `Change` and `Rule` | The same rule can consume a supplied reading or an authorised reader result with identical scope |
| Per-source allocation entry points | One slot-based `Hold` lifecycle and a single durable journal | A second session inspects the first operation and cannot send a second acquire |
| Direct host choices of writer, queue or physical target | A recorded proposal plus invariant SDK checks and fenced delivery | A substituted target or unqualified worker cannot inherit an approval |
| Binding-specific trial formats | One canonical value model and corpus for each trial revision | Regenerate every binding and fixture together. Reject stale schema fingerprints at ingestion |

A schema mismatch returns the expected and actual fingerprints and the affected input path. It admits no effects. For a synthetic run with no external state, rebuild fixtures and replan. For a run that did send work, finish or reconcile it under its pinned trial before replacing the deployment. Audit records remain attributable to their original trial. No inferred success, release or automated replay follows from replacing software.

| Current surface | Proposed connection | Must remain true |
|---|---|---|
| [Estate calls](../../../crates/estate/src/call.rs) and [placement](../../../crates/estate/src/snapshot/place/mod.rs) | Bind a registered function version and typed arguments, collect missing evidence outside placement | Same snapshot and answers give the same decision |
| [Application document](../../../crates/application/src/native.rs) | Lower every root to a single typed graph of owners, components and dependencies | A high-level service and an explicitly owned component cannot claim the same field |
| [Native naming](../../../crates/application/src/native/naming.rs) | Give the policy the selected unit, stable logical IDs, scoped estate inputs and prior bindings | No object acquires management rights from its name |
| [Association resolver](../../../crates/application/src/association.rs) | Supply attributed read models of registry, aliases and observed objects | Multiple definite associations are legitimate. An ambiguous match stays ambiguous |
| [Projected inventory](../../../crates/adaptor/src/inventory/refresh.rs) | Preserve collection evidence in a pinned source view | A refresh of one projection cannot refresh another by implication |
| [Allocation provider and journal](../../../crates/execution/src/allocation.rs) | Add lookup by durable need and connect verified results to later plan inputs | Reopen the same operation after an uncertain submission |
| [Placed plan](../../../crates/orchestrator/src/estate/placed.rs) | Render a concrete manifest for an accepted placement and run the existing estate checks | Selected LTM and DNS authorities cannot be redirected by the manifest |
| [Traffic allocation](../../../crates/orchestrator/src/estate/allocation.rs) | Use the verified serving set as input to traffic changes | A traffic weight gives no claim to a scarce address or capacity unit |
| [Baseline planning](../../../crates/planner/src/baseline.rs) and [onboarding](../device-onboarding.md) | Generate qualified operations for the assigned targets | Reading an existing device, admitting a device and delegating writes are separate decisions |

## Calling a customer function

Today a named estate call serialises a `$call` and optional `with` string arguments. The point that invokes it supplies the typed input. A Rust host can register a local function. A hosted function registered with `Functions::hosted` can yield questions through `Error::Asks`. A question holds the call, point and input. An answer carries that question and a value.

**Proposed registry.** Resolve the name against a versioned registry under the estate revision. Map the point to the permitted input and result schemas. For example, an estate author can choose a local name `prefer-site` with argument `east`. The placement point supplies the candidate and constraints. The registry maps the call to an approved pure ranking rule. Changing the customer rule creates a new implementation pin even when the friendly name stays the same.

1. Publish a descriptor with the accepted points, argument parser, operation class, schema pair, limits and implementation identity. Support a small ordered decision table, a customer program bound in the calling language or a host-supplied answer. A document does not grant permission to execute arbitrary embedded code.
2. On expansion validate each use, resolve optional defaults and reject effects at a decision point. A reader needed by a rule becomes an explicit input dependency. For example retrieve the device's site before applying the ranking rule. A candidate search cannot reserve capacity as a side effect of ranking it.
3. On a missing answer emit one question in the [typed envelope](interfaces.md#questions-answers-and-observations). Scope the answer key by definition path, point, normalised arguments and input, provider and policy pins, caller view, placement context and evidence generation. Validate the returned value against the point. Keep the original question for replay.
4. Save the selected candidates, reasons, rule version, accepted results and source revisions. Replaying a review never executes a changed customer program. A rerun against new inputs creates a new review if its protected contents change.

A user can replace just the site reader or just the ranker. A deployment needing non-deterministic selection can accept a host's recorded draw under an explicit eligibility rule. The planner verifies uniqueness, scope, capability, capacity and spread before accepting it.

## From application definition to physical objects

The existing `Document::expand` expands registered packs. `names` takes a schema, site placement, policy, verified facts and existing bindings. The current `NameRequest` already includes logical ID, component, kind, application, owner, role, authority, folder, dimensions, labels and facts. `with_names` applies bindings. `artefacts` and `with_artefacts` allow the caller to supply verified content. `compile_sites` produces workloads for a site placement.

**Proposed front end.** After resolving [definitions](definitions.md), expand owned components and borrowed requirements separately. Record the owner and stable service slot on each instance. Resolve prior bindings before proposing names. Expose a declared read-only subset of the device, estate and root to [customer naming](identity.md). A member-local object can use the member's stable identity. A synchronised virtual uses its configuration authority and cannot change name on failover. If the policy cannot produce one name valid on the whole group, reject the placement.

The current [input resolver](../../../crates/application/src/native/inputs.rs) accepts deferred scalar text, numbers and booleans. A T2 handoff is a set of typed records. Do not flatten the set to an interpolated string. Make typed collections first-class inputs. Resolve and seal the collection with its per-element provenance before rendering the concrete table. Represent deployment dependencies separately from output binding. Keep service readiness in the controller.

```text
Deferred<T> = (port, schema, producers, scope, key?, cardinality,
               completenessRule, orderRule, acceptancePredicate)
Resolved<T> = (port, producerGeneration, acceptedValue, elementEvidence,
               rejectedElements, coverage, validUntil, dependencies)
```

Join by declared site and service, validate one identity per element, then construct the native member keys using the mapped address space, address and port. Reject unequal values with one key. Preserve multiple contributing edges for a permitted identical value. A missing producer, an incomplete deployment and a complete empty set have distinct outcomes. Replace only the declared entries in a partially owned table. Generation, exact accepted rows and exclusions become part of the proof. A change to a material member requires a new downstream preview.

### A concrete expansion

Take [Shop revision 1](examples/workloads.yaml) in the single-site GTM estate. This is a proposed ownership and dependency view following the existing [checkout mapping](../checkout-workload.md#object-mapping). Paths for new subordinate objects below are illustrative results of the estate naming policy. Use the actual observed keys for every borrowed object.

| Authority and owner | Native object or edge | Required input and responsibility |
|---|---|---|
| East edge, platform | `ltm/profile/http` parent `/Common/http` and released child for `platform/http@4` | Qualify parent against observed build, verify effective child fields. Workload borrows only the installation |
| East edge, security | `asm/policy` installation for `commerce/shop-waf@12` | Verify approved content, blocking mode, applied state, peer state and owner epoch |
| East edge, Shop | `ltm/virtual-address` for `203.0.113.40` | Bind the address slot, traffic group and advertisement policy. Track all listener edges before retirement |
| East edge, Shop | `ltm/monitor/http` at `/Commerce/east-edge-be-011-ready` | GET for `/readyz` with specified host and status predicate where supported |
| East edge, Shop | `ltm/pool` at `/Commerce/east-edge-be-011-website` | Use the website backend ID `be-011`. Bind the monitor and two member entries `192.0.2.21:8080` and `192.0.2.22:8080`. Resolve node names and ownership independently |
| East edge, qualified custody and Shop | Certificate, chain and key references, then `ltm/profile/client-ssl` at `/Commerce/east-edge-svc-901-client` | Attach the approved identity for `shop.example.com` with the effective settings. Verify role, key match, chain and selection. Preserve custody boundaries |
| East edge, Shop | LTM policy rule and virtual attachment for the WAF bridge | Resolve the exact WAF policy and required web security profile. Manage only authorised entries. Borrowed bridges require proof of both entries |
| East edge, Shop | `ltm/virtual` at `/Commerce/east-edge-svc-901-web` | Address `203.0.113.40:443`, TCP, restricted ingress, HTTP and client TLS, WAF bridge, pool and return policy. Verify peer convergence and effective configuration. The host can probe the service |
| DNS group, authorised server owner | `gtm/server/virtual-servers` entry for the East service | Bind parent server and entry to the verified listener and approved destination. A borrowed server requires an explicit right to manage an entry or a verified existing entry |
| DNS group, publication owner | `gtm/pool/a` and its member | Bind the server entry, monitor eligibility and availability policy. Preserve other owners' server entries |
| DNS group, publication owner | `gtm/wideip/a` for `shop.example.com` | Publish only with proven delegation, answer pool and observed eligibility. Read back the served answer independently |

[Native tables](../../../crates/application/src/native/tables.rs) and [bridges](../../../crates/application/src/native/bridges.rs) already model specific relationships. The WAF bridge goes through an LTM policy rule and requires the appropriate web security profile, including `/Common/websecurity` for the existing path. The GTM bridge connects a pool entry through a server virtual entry. A named relationship is insufficient for either. If a target lacks a qualified representation, return a precise capability gap before scheduling any dependent work.

Produce the before-image, desired owned fields, entry keys, prerequisites, proposed operation, verification, inverse or recovery boundary and reasons for each object. Produce a separate physical view per member. One group write can result in several peer verification obligations. For the pair-only estate replace the last three rows with an external record change. In the global estate move HTTP, WAF and TLS to each chosen T2 and feed [deployed endpoint values](planning.md#t2-selection-and-t1-pool-construction) into T1. Keep the website definition unchanged.

`Plan::for_placement` accepts a rendered manifest, snapshot, placement and observations. It validates the application and supplies placement authorities. For its estate rule check an unobserved object can be treated as existing. This convention does not prove presence or absence for a change. Retain the explicit observed coverage, ownership, prerequisites and qualification checks before admission.

## Existing identity and reservation paths

[Application association](../../../crates/application/src/association.rs) has `WorkloadId { provider, name }`, workload and object lookups, synchronous and asynchronous resolvers, observations and an index. Preserve the source revision, complete or partial scope and individual matched or ambiguous results. Project the primary registry ID to this public identity through a reversible namespace mapping. If a provider cannot represent all namespaces losslessly, keep a separate mapping keyed by issuer, tenant, incarnation and source generation. Resolve a child to its parent and service edge. Issuance, alias changes, adoption and release require their own permissions and operations. A reverse lookup never creates an identity.

[Execution allocation](../../../crates/execution/src/allocation.rs) already separates candidates, reservation, inspection, renewal, commitment and release. Generalise these states into `Hold`. Use exact operation and source identities for inspection. Replace the old provider interface as a unit with its callers.

| Existing concept | Meaning in this design |
|---|---|
| `Proposal.id` | Stable allocation need derived from the [slot](reservations.md#slot-and-conflict-domain). The same need survives a new run ID |
| `request_id` and `id_for(request_id)` | One admitted reservation request and its durable journal key. Reuse for the same reservation after interruption |
| `Allocation.operation` and epoch | The provider-side reservation correlation and its current version. Later lifecycle calls use the held allocation |
| `Record` and `Allocations::check` | Reopen by journal key, inspect the provider and validate the current allocation before reuse |
| `Tentative` and `Committed` | A held value subject to expiry, or an allocation retained until release. Verify the proposed value and all applicable rights |
| `Refused`, `Released`, `Expired` and `Unknown` | Distinct outcomes. A time limit or missing reply alone cannot permit a replacement |
| `drained` and release proof | Preserve existing drain, unused and retention checks. Add the consumer and rollback edges from all participating owners |

**Proposed journal.** Keep a conditional reverse index from stable slot and generation to source binding, journal key and external record. This can be a view of the same durable journal. Make a missing relationship recoverable through a scoped authoritative lookup where available. A new process looking up `Shop/public/East` reopens its previous reservation even if the current plan has a new run ID. It calls `check` or equivalent inspection. Each renewal, commit and release has its own command receipt and expected version while retaining the original reservation correlation. No second reservation engine is needed. Extend the [allocation tests](../../../crates/execution/tests/allocation.rs) with cross-session, missing-index and provider-version cases.

## Keep engine boundaries observable

### Deployment outcomes

Map native results into the [proposed deployment contract](planning.md#deployment-success-and-handover) at the boundary of the **declared unit**. These mappings illustrate the proposal. The existing engine types keep their own meaning.

| Engine result | Proposed treatment |
|---|---|
| [Adaptor outcome](../../../crates/adaptor/src/port.rs) `Committed` with matching attempt and readback | Credit that committed work. Return success when all required effects of the unit have completed |
| `Satisfied` | After identity, ownership and desired-state checks, reuse the deployment. Preserve that this run made no change |
| `InDoubt`, a lost race or a refusal | Inspect uncertainty or report the conflict or failure. No successful edge from that attempt |
| [AS3 result](../../../crates/application/src/as3/deployment.rs) | A finished task must cover every required tenant. Distinguish `Success` and `NoChange` from failure, cancellation or a task still running |

The SDK reports the operation result and any material outputs. It does not convert an application test into an engine outcome. A controller that observes failed HTTPS after a successful AS3 deployment can hold the next call without replaying the tenant declaration.

| Form | What the plan needs to retain |
|---|---|
| Native | Concrete object and entry ownership, claim scope, qualified transactions, save, sync, activation and verification |
| AS3 | Tenant boundary, reviewed declaration, protected inputs, dry-run evidence, opaque current lock key and distinct submission attempt ID. The [deployment request](../../../crates/application/src/as3/deployment.rs) takes both. A body digest cannot replace the lock key. A stale key requires a new read and decision |
| Built-in Declarative API | Engine-specific supported schema, affected domain, observed revision, response and independent realised-object checks |
| Classic iApps, iApps LX and FAST | Template or package identity, execution scope, versioned parameter schema, generated-object boundary and engine-specific proof. Require explicit qualification for each form |
| Device Onboarding or another bootstrap mechanism | Independently assigned onboarding scope, authority and verified postconditions. A native onboarding definition stays portable across allowed mechanisms |

An engine that owns a tenant or application can own generated objects transitively. Block overlapping native edits even when their immediate object keys differ. Track declared input, realised configuration and served behaviour separately. Retain effect-specific inspection after cancellation, including when a device may have accepted work without returning a reply. See [external backends](../external-backends.md) and [execution timelines](../execution-timelines.md).

## Implementation order

Use the [task list](implementation/tasks.md) and [five implementation gates](review.md#implementation-gates) for the SDK and reference host together. Begin with scoped reads on a pair, then prove native effects and durable allocation, the four-tier transition, controlled concurrency at scale and native coexistence with a tenant engine. Run the [binding pilot](bindings.md#first-qualification-milestone) through this sequence. Broaden stock integrations only after the stable contracts have survived actual recovery tests. Publish the evidence per operation and language.
