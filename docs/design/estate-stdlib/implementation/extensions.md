# Build and qualify one extension at a time

[Plan](../implementation.md) · [Operation inventory](../interfaces.md#public-operation-inventory) · [Shapes](../provider-api.md) · [Record types](../records.md) · [Stock catalogue](../library.md#what-to-ship)

The first pair runs on local and supplied implementations. Add a source by satisfying an existing operation before inventing a new one. The registry describes a capability. A provider proves it. A recipe chooses registered operations. Only the device pack can turn a requirement into device configuration.

## Build one provider

1. Pick one operation from the inventory. Identify its authoritative fields, request and result records, owner, conflict domain, consistency and visibility requirements, permitted consumers, maximum cost and supported lifecycle. Write a descriptor with an explicit version. Leave unimplemented capabilities absent.
2. Write fixtures with the client removed. Inject exact request scope, clock, pages, source generations, failures and permissions. Specify the result, admissible coverage, attempted calls, redaction and excluded members before writing the handler.
3. Implement one of the four shapes below with an injected client. No access to planner internals, undeclared authority or hidden global cache. Return domain records and source evidence. The SDK binds them to the question, checks policy and records provenance.
4. Bind the instance by purpose to a permitted route. Demonstrate a direct invocation, an assignment-based use and substitution with the stock implementation disabled. Registry validation must be identical for customer code and bundled providers.
5. For a mutation, replay a process crash immediately before and after each accepted effect. Prove inspection works after restart and provider upgrade. If the underlying API lacks a required guarantee, expose a narrower supported operation or require an explicit qualified authority. Do not emulate conditional create with a read followed by an unconditional write.
6. Publish the exact support tuple and evidence. Run the common tests again after a schema, credential model, vendor version, source scope or guarantee change.

| Shape | Implement | Required rejection |
|---|---|---|
| `Read<Q,T>` | Correlated query, scoped value or typed absence, revision, validity, exclusions and complete or partial coverage | Missing page or hidden rows cannot become authoritative empty |
| `Rule<I,O>` | Pure deterministic output or declared further questions, field dependencies and bounded work | Clock, environment, network and undeclared mutations unavailable |
| `Hold<S,V>` | Stable slot, exact prior lookup, ensure and inspect. Advertise renew, commit, release or retirement separately | A new run ID cannot obtain a second right for an unresolved slot |
| `Change<K,D>` | Conditional delta, ownership scope, expected state, operation identity, inspect and recovery limitations | Lost reply cannot trigger a new operation based only on apparent absence |

Reuse the [typed operation protocol](../interfaces.md#effects-and-inspection). A new customer domain follows [adding an operation](../interfaces.md#adding-an-operation). Require typed consumers and schema registration before dispatch. For a private contract show it in a workload, shared export, estate and onboarding definition, including a denied call from an ungranted route.

## Delivery batches

Implement each cell as independently testable operations. A batch groups related fixtures. It does not imply support for an entire product. Start with the narrow trial behind fixtures, then separately qualify the vendor adapter. All vendor calls below are proposed proof obligations, subject to the selected source's actual guarantees.

| Batch | Stock implementation or recipe | Acceptance and fault injection |
|---|---|---|
| Local | Literal, versioned file, scoped snapshot, manual HA pair, local time, imported identity, fixed address, exclusive local range, conditional local ID and alias registry | Run the pair with stock network clients disabled and fake targets. Restart with zero available addresses. Same IDs, names and VIP, zero new allocations |
| Inventory | NetBox sites, racks, devices, interfaces, VLANs, VRFs, prefixes and service records. Captured, saved and running inventory by scope | Compare two visibility grants, clipped final page, reused display name, missing link, stale capture and changed device generation. No adoption by name |
| Catalogue | Vendor profiles, policy types and built-in resources with release, build, module, platform and provenance | Distinguish shipped, inherited, local, modified and unknown. Compare effective behaviour across a rolling upgrade. Refuse an unsupported parent |
| Identity and IPAM | Local issuer, external parent and child issuer, lookup both ways, mappings, deterministic naming, NetBox address selection and qualified acquisition | Race the last address and the same alias. Reopen after lost response. Prove conflict scope, inspectability and exclusion with the original identity. A reader alone never claims allocator rights |
| Directory I | DNS A, AAAA and SRV, AWS target groups, Consul Health and Kubernetes EndpointSlices | Exercise the [source-specific rules](../library.md#endpoint-sources), including incomplete DNS family, target type mismatch, ACL filtering and expired list generation. Suppress automatic deletion on uncertainty |
| Directory II | EC2 by ID, name or selector, Cloud Map, NetBox, Docker and supplied service directory | Resolve account, region, network, component, service port and identity independently. Two matching names require explicit multiplicity. Do not fold overlapping private spaces together |
| DNS | Read and compare owned RRsets, conditional RFC 2136 operation, service and challenge authorities, site-private views, BIG-IP DNS projection | Foreign records survive. TXT cleanup removes only the owned value. GTM waits for virtuals. An uncertain update uses authoritative inspection before any retry |
| Certificate and key | Imported chain, CSR exchange, ACME with Let's Encrypt and private CA presets, OpenBao PKI, trust bundles and customer CA interface | Check names, validity, key correspondence, issuer identity and use rights. Resume an order and challenge by identity. No duplicate issuance, blanket TXT delete or private key in a plan |
| Secrets and time | Worker handles, OpenBao KV v2, version checks, lease inspection, supplied UTC and clock quality, monotonic budgets, NTP readiness | Wrong version, inaccessible secret, expired lease or unacceptable skew holds the affected operation. Verify no material appears in a trace or callback error |
| Estate and device | Pair, standalone, GTM, spread, typed feedback and path policies. Baseline, HA, sharing, monitor, TLS, WAF and native comparison recipes | Rename roles without changing dependencies. Exercise hidden writes, independently programmed peers, priority fallback and static T3 with zero Shop writes |
| Controller examples | Placement bids, broker routing, service checks, maintenance, drift, coordinated renewals and impact analysis | Run the same SDK corpus with these examples removed. Test host holds independently. A later source event starts a new bounded invocation |

An enterprise allocation gateway, service discovery daemon, bespoke CMDB, organisation-specific ID service and certificate broker are examples of consumers or replacements. The SDK need not run those services. The [recipe cards](../examples/provider-recipes.md) and [authority mapping](../identity.md) show how to implement them at the boundary.

### Keeping sources of truth aligned

Persist each value with one authoritative source, generation, immutable external key and field mapping. Separate the authoritative binding from any derived aliases, tags, caches or mirrors. If a mirror update fails, record the missing projection. Reapply just that conditional projection after inspection. If the customer declared a mapping mandatory for use, keep the corresponding consumer closed until the mapping exists. Never allocate a replacement ID to repair a mirror.

Example for an AWS pool. The ID issuer owns the service ID. The estate owns the site-to-account mapping. AWS owns observed membership. The workload owns service port and intent. The BIG-IP owns actual native state. The accepted graph retains each selector, including previously absent matches. A later daemon can call the bounded update API with a fresh complete answer. A partial answer leaves the old pool intact. No daemon is bundled.

## Binding delivery

The binding must support an independently written customer integration in **every supported language**. The common Rust stock provider is optional. Each binding includes native editable examples and a native test harness. A binding that only configures the Rust stock provider is incomplete. See the [per-language matrix](../bindings.md#per-language-delivery) for additional runtime tests.

1. Generate or hand-bind the same typed descriptors, request, evidence, problem, effect, cursor, driver and consistency-report records. Advertise the trial schema fingerprint. Fail before effects on incompatible input. Keep the public model independent of private wire layouts.
2. Support registration through an owned handler or a bounded question and answer loop. Provide native cancellation, deadline and lifecycle management. No invocation under a planner or journal lock. A disposed handler rejects new work while previously submitted operations keep an inspection route.
3. Disable stock vendor code. From an empty customer package implement a paged reader, a custom pure naming rule, an allocator with inspection and a conditional writer with inspection. Exercise all four via the public binding. Verify denied scope, stale generation and a lost acknowledgement after process restart.
4. Begin in Rust, resume in Python, then reverse direction. Repeat for each binding against the common records. Compare canonical logical results and ordered effects. Keep implementation provenance distinct. Test copied and borrowed lifetimes and late callbacks in that runtime.
5. Qualify Go, C, C++, Tcl, Ruby, Java, Kotlin, JavaScript, TypeScript, Swift and browser WebAssembly independently. JavaScript and TypeScript each need usable authoring examples. Browser code uses a trusted execution boundary for protected operations. Count privileged host-backed execution separately. Do not transfer a device key to a page.

For each operation record language, package revision, target, vendor version, implementation source, independent authoring result, fixture result, live qualification, limits and inspection support. Report each unsupported cell. Passing Rust and Python does not certify the other languages.
