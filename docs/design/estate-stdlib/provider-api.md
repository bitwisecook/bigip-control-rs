# The provider API customers implement

[Design index](README.md) · [Domain records](records.md) · [Operation reference](interfaces.md) · [Stock providers and examples](library.md)

Start with the smallest useful interface. A team with a service directory needs **one function** to supply pool members. A business that allocates its own IDs needs lookup, issue and inspection. Neither needs to implement an estate, a scheduler, a device driver or the entire operation inventory.

## Three things to publish

| Artefact | Qualification target | Example |
|---|---|---|
| Interface | Typed request, outcome, scope, guarantees, errors and conformance cases | `EndpointSource.resolve` |
| Stock implementation | Installable provider that works against a supported source after configuration | EC2, DNS, NetBox, Consul or Kubernetes |
| Worked example | Replaceable customer policy assembled from those interfaces | Use AWS members in one site, Consul in another, then admit only members reachable through a private routing domain |

Every shape below must be implementable from scratch in [every binding](bindings.md), including inspection, protected worker operations and custom schemas. A product integration has no privileged planner path. Switching a stock implementation for customer code should leave the consuming definition, placement logic, approval and failure semantics unchanged. A new customer-specific operation is needed only if an existing contract cannot express the result or its guarantees.

## Four shapes for an author

| Shape | Smallest author-facing form | Lifecycle |
|---|---|---|
| `Read<Q,T>` | `read(call, query) → Reading<T>` | Bounded observation with source identity and coverage |
| `Hold<S,V>` | `ensure(call, operation, slot, spec) → Held<V>` and `inspect` | Durable right or allocated value. Register release, renewal and a distinct commit only when meaningful. A non-recyclable issued ID may support only retirement |
| `Change<K,D>` | `apply(call, operation, key, expected, delta) → ChangeResult` and `inspect` | Attributed conditional change to an existing authority |
| `Rule<I,O>` | `evaluate(input) → Decision<O>` | Pure, bounded result and reasons over declared values |

These are authoring shapes. The operation directory describes domain vocabulary, optional features and planner internals. A provider author implements a selected shape. For a lookup-only source implement just `Read`. A certificate order can share the recovery pattern of `Hold` while retaining issuer-specific pending, validation and revocation semantics. Identity issuance has different retirement rules from IPAM. A generic method cannot imply that revoking a certificate or recycling a number is safe.

```text
Reading<T> = (result: T | AbsentProof | Ambiguous | Unknown,
              coverage = Partial, revision?, validUntil?, sourceRefs?, gaps?)
Held<V> = (operationRef, recordRef?, value?, state, owner, epoch?, validUntil?, proofRef?)
ChangeResult = (operationRef, delivery, state, newRevision?, proofRef?)
```

The registry checks the call and fills the question ID, generation, canonical input digest, binding pin, requested scope, authenticated producer, observation window and deadlines. The reader supplies the source's actual revision, visibility, omissions and validity. A binding can cap coverage and validity. It cannot certify facts omitted by the reader. Store each fact once. A reader returns `Reading<EndpointSet>`. Members and exclusions belong to `EndpointSet`. Coverage, revision and expiry belong to the reading and become evidence after validation. Reject duplicates in the payload. An empty result with default coverage remains partial.

Bind qualification evidence to the implementation and configuration digest, operation family, source version, access mode, tested guarantees, test-suite version and expiry. A provider's own claim is a request for a capability. Require matching conformance evidence for destructive uses, including ACL filtering and final-page failure. Every membership writer requires explicit per-change and cumulative removal limits. Default to zero automatic removals. Complete data cannot bypass those limits.

### One address lifecycle

Define `Hold<AddressSpec, IpAddress>` directly in the SDK. Generalise the [allocation state transitions](../../../crates/execution/src/allocation.rs) and their safety tests. Move the host and the stock allocators to that one interface. The slot is a stable business need. The operation is one authorised attempt to meet that need. Neither depends on a device name, language or process.

```text
Read<SlotQuery, Binding>.read        → Reading<Binding>
Read<SpaceQuery, Capacity>.read      → Reading<Capacity>
Rule<Candidates, Proposal>.evaluate  → Decision<Proposal>
Hold<AddressSpec, IpAddress>.ensure  → Held<IpAddress> | Problem
                            .inspect → Inspection<Held<IpAddress>>
```

On a fresh slot, prove absence, obtain capacity evidence, admit an exact proposal and call `capacity.ensure` once. It may return an expiring hold or an immediately durable right. On a later run, resolve the binding and inspect it. Do not send an ensure to find out what happened. Only the hold profile can add `renew`, `commit` or `release` for the same record and expected epoch. Each is an admitted transition with its own operation ID. The [single journal](reservations.md) records the value, rights, generation, inspection correlation and dependencies through retirement.

### Registry and execution envelopes

Register a `Read`, `Hold`, `Change` or `Rule` directly. A domain name such as `EndpointSource.resolve` selects a typed operation in that registry. There is no additional provider interface to implement. The registry puts a reading in an answer, an admitted change or acquisition in an effect, and a delivery result in a receipt. It binds inspection to the original operation. See the [envelopes](interfaces.md) and [domain records](records.md).

```text
Registry.describe(contractType)                             → Contract
Registry.register(descriptor, implementation, handlers)     → Registration | Problem
Registry.bind(purpose, scope, registration, policy)           → ProviderBinding | Problem
Registry.select(need, suppliedBindings, grants)               → Selected | Problem
```

An implementation supplies the handlers once at the host boundary. Only the binding's ID and pinned metadata travel with the plan. A reader can be a single function. `read_many` is an optional batching optimisation with exactly one outcome per input. An effect implementation must describe inspection even if it can only return `Unknown`. Admission checks whether that guarantee suffices. Pure rules can be evaluated by the host and their inputs and answers saved like other questions. They cannot acquire permits.

A provider emits typed **facts or effects**. It cannot change a different object, grant itself extra scope, select a new writer or directly attach a pool to a virtual server. A consumer projects a result into a declared input slot. The core validates its shape and the domain-specific safety rules at that boundary.

## Small domain interfaces

The customer can also implement [capability evaluation, placement selection and delivery routing](admission.md). The common validator checks every proposed target. Evidence joins, material comparisons, ownership and execution admission stay invariant across replacements.

The right column lists the smallest useful operation set for the stated use. Optional capabilities are negotiated separately. Method names are local views of the operation IDs in the [inventory](interfaces.md#public-operation-inventory).

| A customer wants to supply | Public interface | Minimum implementation |
|---|---|---|
| An already known value | `Supplied<T>` | A typed record with evidence, no callback |
| Site or device facts | `InventorySource<Item>` | `query(scope, selector, projection, cursor) → Page<Item>` against an identified snapshot. Supply `snapshot` when the caller has none |
| Site groups, ingress relationships or routing dependencies | `Read<DependencyLookup, RelationshipSet>` | Read a scoped [relationship set](records.md#dependency-resolution) from the customer's authority when existing inventory edges are insufficient |
| Deployment order | `Rule<DependencyInput, DependencyProposal>` | Use [estate rules](definitions.md#estate-dependency-rules) to select producers, dependencies and joins. Completing those deployments satisfies the SDK |
| Service checks in a controller | Optional `Rule<CheckInput, CheckProposal>` | Propose tests from the same graph for a higher-level host. A deployment-only user need not register this rule or a test service |
| A captured inventory | [`InventorySource<Item>`](inventory.md) | Same query contract with origin, time and coverage. Add `get` for direct lookup. Expose publication only to an authorised producer |
| Vendor-provided objects | [`VendorSource`](vendor-catalogue.md) | `coverage(scope, kinds, facets)` and `get(key, bundle)` for exact lookup. Add `list` and `describe` for discovery. Pure functions compare observed objects and explain inherited fields |
| A workload, shared or estate document | `DefinitionSource<K>` | `fetch(key, revision) → Definition<K>` with immutable content identity |
| A content object | `ArtefactSource` | `describe(pin) → Descriptor` and `open(pin, grant) → VerifiedStream` if bytes are required |
| Existing addresses or units | `AllocationLookup<U>` | `lookup(slot or recordRef) → Allocation<U>` |
| A new address or other scarce unit | `Hold<Spec,U>` with scoped readers | Lookup and availability reads, `ensure` and `inspect`. Register commit, release and renewal as supported by its lifecycle |
| Existing external IDs | `IdentitySource` | `lookup(subject or canonicalId) → Identity` |
| New IDs | `IdentityIssuer` | Lookup, `ensure(subject, parent?, formatPolicy)` and `inspect(operation)` |
| ID mappings | `AliasSource` or `AliasWriter` | `resolve_alias(scopedAlias)` or conditional `link_alias / unlink_alias` and inspection |
| Native names | `NameRule` | `render(NameRequest) → NameProposal`. Existing-binding and collision checks stay in the planner |
| Members from any directory | `EndpointSource<S>` | `resolve(EndpointQuery<S>) → EndpointSet` |
| DNS records | `Resolver`, `DnsReader` or `DnsWriter` | `resolve(question)`, `read_rrset(key)` or checked `change(delta)` with inspection |
| Existing TLS material | `CertificateSource` | `lookup(request) → CertificateDescriptor` |
| A certificate issuer | `CertificateIssuer` | `order(request)` and `inspect(operation)`. Add challenge and finalisation only when needed |
| Pinned secret material | `SecretSource` | `describe(reference)` and a separately granted, local-only `resolve(use)` |
| Current time or readiness | `TimeSource` or `EvidenceSource<T>` | `sample(scope) → TimeSample` or `probe(expectation) → Evidence<T>` |
| A business decision | `Rule<I,O>` | One bounded function of named typed inputs, returning a decision and explanation |

Keep optional interfaces separate. Reading a certificate does not oblige the implementer to issue one. A supplier of sites need not know IPAM. A customer who knows every answer can populate a snapshot directly. In each case require the same scope, provenance and evidence as a provider-supplied answer.

### What gets bound where

| Place | Consumer example | Who chooses the implementation |
|---|---|---|
| Estate | Discover production sites in the bootstrap scope | Host registry and the estate's bootstrap binding |
| Onboarding | Resolve management time sources and an interface address for each selected device | Estate maps to site inventory and the relevant address authority |
| Shared definition | Build a permitted source group from the corporate directory | Estate maps the group owner's directory purpose. Owner publishes the projected group |
| Workload | Resolve website targets | Estate maps the application's endpoint purpose by site |
| Planner recipe | Assemble an ingress pool from verified producers | Estate declares the join rule. Bind deployed endpoint values and receipts. The host decides whether to probe |

## Worked substitution with one reader

The [Shop definition](examples/workloads.yaml) selects the business service. Its [mandate](examples/mandates.yaml) maps that selector to EC2 tags in both sites. The following alternative changes the West provider to Consul. Issue the corresponding new assignment and scoped mapping before planning. The workload stays unchanged.

```yaml
requires:
  origins: {contract: "std/endpoints@1", purpose: application-origins, disposition: read}
spec:
  backends:
    website:
      source: origins
      selector: {schema: service-key@1, namespace: commerce, id: shop-web}
      protocol: https
      port: 8443
```

The estate can supply a typed mapping rule followed by any compatible stock reader, or a customer reader that understands `service-key@1` directly.

```yaml
purpose: application-origins
contract: "std/endpoints.resolve@1"
routes:
  - scope: {site: east}
    selectorMap: service-to-ec2-tags@2
    provider: ec2
  - scope: {site: west}
    selectorMap: service-to-consul@1
    provider: consul-west
```

A mapping receives the service ID, authorised site and pinned directory. It yields the provider's typed selector and provenance. The estate adds the allowed account, region and VPC or Consul datacentre and namespace. A mapping cannot override those constraints. A concrete EC2 identifier has no automatic meaning in Consul. Reject an incompatible selector instead of interpreting its text as another type.

**Customer replacement.** Register `company.directory@4` with `resolve` for `service-key@1`. Change only the East route to select it and remove the EC2 mapping. The question and answer below show the domain fields inside their envelopes.

```yaml
question:
  type: "std/endpoints.resolve@1"
  purpose: application-origins
  selector: {schema: service-key@1, namespace: commerce, id: shop-web}
  scope: {tenant: commerce, environment: production, site: east, space: east-default}
  family: ipv4
  transport: tcp
  portPolicy: {fixed: 8443}
  expectedCardinality: many
answer:
  outcome: found
  members:
    - {sourceEntity: machine-51, incarnation: "4", address: 10.42.1.21, port: 8443, transport: tcp, space: east-default, site: east, health: unknown, lifecycle: active}
    - {sourceEntity: machine-52, incarnation: "1", address: 10.42.1.22, port: 8443, transport: tcp, space: east-default, site: east, health: unknown, lifecycle: active}
  evidence:
    source: company-directory
    revision: east-217
    coverage: complete-for-requested-scope
    consistency: pinned
    observedAt: "2027-01-01T10:00:00Z"
    validUntil: "2027-01-01T10:01:00Z"
```

The function author needs to validate the selector, make one bounded directory query or page walk, map rows to endpoint identities, and return coverage. If an ACL hides some rows, the result must be partial. If the directory is offline, report unavailability. Unknown health requests separate verification. The planner handles minimums, deduplication, reachability, diffs and device rendering. The customer's daemon decides when to ask again.

### One reader in two bindings

These signatures and return values specify the design. They are illustrative and omit implementation. The registered directory client is injected when the reader is constructed. Both hosts grant a scoped read. Neither the application nor the provider chooses the authenticated producer.

| Boundary | Rust shape | Python shape |
|---|---|---|
| Input | `&Call` and `&EndpointQuery<ServiceKey>` | `call: Call` and `query: EndpointQuery[ServiceKey]` |
| Author method | `read(&self, call, query)` | `read(self, call, query)` |
| Successful return | `Reading<EndpointSet>` | `Reading[EndpointSet]` |
| Typed failure | `Err(Problem)` | Raise the binding's `Problem` with the same code and paths |
| Registration | A value implementing `Read` | Any object satisfying the corresponding `Read` protocol |

For both implementations, request the single authorised view with its supplied revision and deadline. Walk the pages under one revision, map each address to the requested family, space, site, stable source ID and port, then state any exclusions. Report incomplete coverage if visibility, pagination or revision consistency is uncertain. Return the small value below for a successful two-member result. The SDK supplies the outer fields shown above.

```yaml
result:
  members:
    - {sourceEntity: machine-51, incarnation: "4", space: east-default, site: east, address: 10.42.1.21, port: 8443, transport: tcp, health: unknown, lifecycle: active}
    - {sourceEntity: machine-52, incarnation: "1", space: east-default, site: east, address: 10.42.1.22, port: 8443, transport: tcp, health: unknown, lifecycle: active}
  exclusions: []
revision: east-217
coverage: complete-for-requested-scope
validUntil: "2027-01-01T10:01:00Z"
```

Repeat with an ACL filtering the second member. Emit only the visible member, mark partial and report the gap without disclosing the hidden identity. A reader omitting coverage has the same conservative outcome. The accepted answer cannot justify a removal. The qualification trial should compare the domain value, scope and decision in each language, allowing for different producer identities. Working source examples belong to that trial.

## Worked custom allocator

A customer owns a service-ID registry. It supplies `lookup`, `ensure` and `inspect`. The planner only needs this conversation.

| Request | Expected result |
|---|---|
| `lookup(subject=commerce/shop#1)` | Proved absent in issuer `corp`, namespace `services` |
| `ensure(subject=commerce/shop#1, operation=i-41, expected=absent)` | Issued `svc-048` with a stable record reference |
| `ensure(parent=svc-048, child=listener/web#1, operation=i-42, expected=absent)` | Reply lost |
| `inspect(i-42)` | Same parent and child, issued `svc-901` with proof |
| `lookup(parent=svc-048, child=listener/web#1)` in a new session | Same `svc-901`. No issuance call |

An organisation may keep its own ID syntax and never expose its registry's internal data model. Other systems map through the [alias and binding ports](identity.md). The operation and slot rules are reusable for other forms of allocation, with domain-specific rights and expiry.

## When to add something new

1. **Only the source differs.** Implement an existing operation, provide its declared selector types and run its conformance cases.
2. **Only the local policy differs.** Add a named pure mapping, composition or selection rule. Keep the existing source reader.
3. **Several existing operations must cooperate.** Write a recipe with explicit dependencies, failure policy, authority and verified outputs. A recipe must not hide an external write inside a reader.
4. **The fact or effect has genuinely new semantics.** Register a versioned customer operation with a typed result, such as a [maintenance window](interfaces.md#adding-an-operation). Supply an explicit consumer for the new value.
5. **The native device meaning changes.** Use the [device pack boundary](device-boundary.md). Only BIG-IP is in the initial device scope.
