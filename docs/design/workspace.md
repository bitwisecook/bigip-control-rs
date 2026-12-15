# BIG-IP control workspace design

**Proposed design · December 2026** · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and wrappers](shared-catalogue.md) · [Naming and ownership](naming.md) · [Estate and application planning](planning.md) · [Reconciliation and host API](reconciliation.md) · [Execution contracts](execution-contracts.md)

A platform team can embed the planner, run a deployment in one process, or route work to separate workers near each BIG-IP. All three use the same desired objects, stage rules and verification criteria. The host chooses how to wake up the orchestrator, persist progress, deliver work and obtain credentials.

This proposal describes a target Cargo workspace. The [folders](#target-directories-and-dependency-direction) and the first packages are in place. The [next section](#where-todays-code-goes) lists what each still has to change. Nothing depends on the earlier layout, so there are no compatibility layers. Current native access supports managed reads. Checked mutation and release execution use fixtures. Moving source files grants no additional device capabilities. Live provisioning requires a separately qualified backend for each operation and its inverse.

See the [public API design](api/README.md) for shared records, signatures and examples. Start with the [appliance adaptor](api/adapter.md) for direct access.

## Choosing an integration point

| What the operator wants to change | Smallest extension |
|---|---|
| Which BIG-IP modules an application uses, or a house-style building block | [Application document or composite kind](application-schema.md) |
| Object names, folders, labels, ownership or existing objects | [Naming and ownership policy](naming.md) |
| Device roles, peer programming, placement, environments or phase ordering | [Inventory and policy bundle](planning.md#configuration-axes) |
| The contents of a policy, iRule or data group | [Structured content, code and tables](policy-content.md) |
| A new module, resource kind, profile type or policy language | [Module pack](application-schema.md#module-packs) |
| What a wrapper can read or link to | [Object model](object-model.md), [shared catalogue](shared-catalogue.md) and [native types](native-types.md) |
| Support for a new BIG-IP version | [Pack update](application-schema.md#following-big-ip-as-it-changes) |
| A placement algorithm, or how traffic shifts | [Expression, process or Rust extension](planning.md#writing-an-extension) |
| Deployment through AS3, iApps, Terraform or another tool | [Deployer](planning.md#bundles) |
| A protocol, command carrier, or a particular device's access method | [Driver or transport registration](#registration-and-capability-selection) |
| Periodic, offline or event-driven compliance | [Independent audit](api/audit.md) with optional repair proposals |
| Supplied secrets, access policies, structured logging, OpenTelemetry or history | [Per-instance host providers](api/operations.md) |
| Local execution, queue or database | [Execution adapter](execution-contracts.md#adapter-implementation-guide) |
| Separate orchestrator and site agents, with Kafka, RabbitMQ, Resque or ZeroMQ | [Agent protocol and feedback](execution-contracts.md#separate-orchestrator-and-agent-processes) |
| Kubernetes, OpenTofu, Terraform, Ansible or a portal | [External host](reconciliation.md#external-controller-integration) |

## Composition

```mermaid
flowchart TD
  H["Host · CLI, service or external controller"] --> R["Orchestrator · reconcile"]
  R -->|"load and conditionally commit"| S["Execution store"]
  S -->|"push"| P["Outbox relay"]
  W -->|"optional poll and claim"| S
  P --> D["Dispatcher · direct or customer queue"]
  D --> W["Worker · one authority"]
  W -->|"claim, receipt and result"| S
  W --> M["Appliance adaptor and pack bindings"]
  U["Script or external tool"] --> M
  C["Read-only collector"] --> M
  C --> F["Audit comparator"]
  E["Expected projections"] --> F
  F --> J["Compliance history"]
  F -. repair proposal .-> H
  M --> A["Archive driver"]
  M --> T["tmsh driver"]
  M --> I["iControl REST driver"]
  T -->|"SSH adapter"| X["SSH transport"]
  T -->|"typed REST adapter"| I
  I --> Y["HTTPS transport"]
```

Arrows show calls and data flow. The host can use the supplied runner to handle the store and relay. [Direct and polling workers](api/runtime.md#deliver-work-in-either-direction) can bypass the relay. The diagram shows one worker, which can run in the caller's process. An external controller owns its resource watches, reconciliation queue and status updates. Its scheduling queue and the optional device work queue have independent lifetimes.

| Deployment | State | Work delivery | Process boundary |
|---|---|---|---|
| Offline plan or preview | Input documents and supplied observations | None | Browser, CLI or binding |
| Independent audit | Supplied expectations and observations, optional history | Direct, pushed or fetched records | Collector, comparator and compliance consumers can scale separately |
| Fixture rehearsal | In-memory store | Direct | One process, disposable state |
| Restartable local service | Encrypted local store on a supported filesystem | Direct | One writer process with restart recovery |
| Replicated controller | Shared store with conditional commits and authority claims | Direct or customer dispatcher | Multiple reconcilers, bounded worker concurrency |
| Distributed estate | Shared store accessed through narrow worker and relay interfaces | Customer queue | Separate worker pools by authority or network zone |

A host can change one column at a time subject to the store's coordination guarantees. Switching delivery requires draining or invalidating old deliveries against the same work ledger. Moving stores requires a single cutover with the old writers stopped, all outstanding claims and identities preserved, and a verified import before resuming.

## Target directories and dependency direction

```text
crates/
  bigip-model/          field meanings and the safe order of steps
  bigip-device/         REST, SSH, tmsh and archive drivers
  bigip-profiler/       timing and connection samples
  bigip-orchestrator/   estate and application planning
  bigip-journal/        encrypted local store
  bigip-control/        the one package that Rust users import
bindings/
  protocol/             requests and replies shared by the wrappers
  bridge/               the helper program
  c/ cpp/ go/ java/ js/ python/ ruby/ tcl/ wasm/
catalogue/              field data that generates code and manuals
fixtures/               test data used by every language
docs/                   guides and design
tools/                  packaging and manual builders
```

Each package under `crates/` has the name of its folder. Rust users import `bigip_control`, which re-exports the others. Each language folder holds that wrapper's source, tests, examples and manual. Files that more than one language uses go in `fixtures/` or `bindings/tests/`.

The object model, configuration parser and archive reader are packages in `bigip-conf-tree-rs`: [`bigip-object`](object-model.md#where-it-lives), `bigip-conf-tree` and `bigip-archive`. This repository needs no other sibling checkout.

Create a package only for a heavy dependency, a portability boundary or an interface that others implement. Use modules and features for everything else.

| Package | Owns | Depends on |
|---|---|---|
| `bigip-model` | Re-exports the [object model](object-model.md) from `bigip-object`. Shared validation of single-authority change invariants, logical IDs, native keys, labels, application document, module pack interface, observations, checked forward and inverse changes, the [order of steps](object-model.md#the-order-of-steps) within one authority, fences, plan and work records | `bigip-object` |
| `bigip-adapter` | Public `Appliance`, driver binding interfaces, registry and optional checked worker backend. No concrete driver dependency. | model, optional execution |
| `bigip-packs` | LTM, GTM, APM, AFM, Advanced WAF and PEM packs, plus the generic catalogue pack. Each is a feature. A `worker` feature adds the matching device adapters. An `irule-analysis` feature adds the Tcl code analyser. | model, optional adapter and device |
| `bigip-audit` | Read-only scheduling, partitioning, comparison, aggregation, drift policy and compliance interfaces. Uses shared observation and projection records. | model |
| `bigip-orchestrator` | Schema expansion, naming, ownership, estate and release planning, remediation planning, bounded decision function and runner | model, execution |
| `bigip-execution` | Checked single-authority executor, store, dispatch, worker and deployer interfaces, wire protocol, worker entry point, in-memory store, direct dispatcher, fixture backend and conformance suite | model |
| `bigip-device` | tmsh and iControl REST drivers, the archive driver over `bigip-archive`, HTTPS and SSH transports, sessions and route catalogue, each behind a feature | model, optional profiler |
| `bigip-journal` | Unix encrypted store and atomic claims | execution |
| `bigip-profiler` | Timing and connection samples, statistics decoding, replay, disassembly and attribution | model |
| `bigip-control` | Public re-exports, feature bundles, examples and cross-package tests | Selected packages above |
| `bindings/protocol` | Language-neutral requests and replies, used by the bridge and by every wrapper that runs in-process | `bigip-control` |

Four packages in this table, `bigip-packs`, `bigip-adapter`, `bigip-execution` and `bigip-audit`, do not exist yet. Add each one with its first code. Until then:

- `bigip-orchestrator` also holds the transaction, the journal interface and the fixture backend that will move to `bigip-execution`. `bigip-journal` therefore depends on `bigip-orchestrator`.
- `bigip-device` always includes `bigip-profiler`, and `bigip-control` always includes every package. SSH is the only optional feature. Add the others with the packs.
- `bigip-orchestrator` uses three value types from `bigip-conf-tree`, which brings in the Tcl compiler. Those types move to `bigip-object`.

`catalogue/` holds the public pack data. The catalogue compiler, which can also read [private packs](shared-catalogue.md#public-and-private-packs), and the generators for JSON Schema, Rust, wrappers and reference pages are build tools. They are not a runtime dependency.

The diagram leaves out the `bigip-` prefix.

```mermaid
flowchart BT
  audit --> model
  execution --> model
  orchestrator --> model
  orchestrator --> execution
  profiler --> model
  device --> model
  adapter --> model
  adapter -.-> execution
  device -.-> profiler
  packs --> model
  packs -. worker .-> device
  packs -. worker .-> adapter
  journal --> execution
  control -.-> orchestrator
  control -.-> adapter
  control -.-> audit
  control --> packs
  control -.-> device
  control -.-> journal
  protocol["bindings/protocol"] --> control
```

Dotted arrows are optional features. The catalogue's compiled output ships inside `bigip-packs`, where `describe` reads it. The orchestrator takes packs from a registry and has no dependency on `bigip-packs`, so the supplied packs and a customer's use one interface. A planning host can omit every transport, the Tcl compiler, the journal engine and the bindings. A remote device worker depends on `bigip-execution`, `bigip-adapter`, its drivers and the packs it serves. An appliance-only build omits `bigip-orchestrator`, `bigip-execution` and `bigip-journal`.

Execution uses a protocol-independent worker outcome. The optional worker backend in `bigip-adapter` maps normalised operations and classified diagnostics into that outcome.

### Where today's code goes

The original crate is split into the packages above. This table lists what each part still has to become. Paths are relative to `crates/`. Destinations leave out the `bigip-` prefix. Move tests with the implementation they exercise.

| Source today | Change still to make |
|---|---|
| `bigip-model/src/lifecycle.rs`, `lifecycle/fence.rs` | Replace the closed `Kind` enum and `ObjectId` with open kinds from the [object model](object-model.md) and [native keys](naming.md#identity). Give the fence digest a new version and take its name and folder from the authority's settings. |
| `bigip-model/src/observe.rs` | Grow `ObservationSource` into the [designed interface](api/README.md#signature-conventions), with scans, deadlines and provenance. |
| `bigip-orchestrator/src/application.rs`, `application/rollout.rs`, `estate/plan.rs`, `estate/allocation.rs`, `estate/retirement.rs` | Rewrite for the [service graph](planning.md#composable-plan-shapes). Remove `Manifest`, `Site`, `Ingress`, `Release` and `AuthorityKind`. Keep the dependency ordering, allocation and retirement checks. |
| `bigip-orchestrator/src/estate/coordinator.rs`, `estate/router.rs`, `estate/fixture.rs` | Keep the transition logic. Move interfaces, direct dispatch and fixtures to `execution`. |
| `bigip-journal/src/lib.rs` | Give it a new checkpoint schema. Depend on `execution`. |
| `bigip-device/src/managed.rs`, `managed/monitors.rs`, projections in `archive.rs` and `managed/rest.rs`, kind table in `objects.rs` | Move the appliance API to `adapter`. Move field projections, property names and monitor policy to the LTM and GTM packs. Keep the native driver traits. Every kind uses the pack's normalisation. |
| `bigip-device/src/archive.rs`, `managed/tmsh.rs` | Make tmsh decoding available to browser builds, as archive decoding is. |
| `bigip-device/src/api.rs`, `response.rs`, `routes.rs`, `appliance.rs`, `transport.rs`, `ssh.rs` | Keep byte exchange, BIG-IP login and typed operations in separate modules. Make the portable catalogue its own feature. |
| `bigip-profiler/src/` | Make replay and bytecode optional features. |
| `../bindings/protocol/src/` | Introduce protocol version 2. |

Dependency rules apply to tests and features too. Put tests requiring both a concrete store and an orchestrator in the integration suite. A trait implementation lives with the trait or the concrete type.

## Driver and transport contracts

The signatures below describe behaviour and data ownership. Names are proposed. A transport invocation has a finite deadline, byte limits and cancellation context. Long-running hosts can await operations and place existing synchronous drivers on a bounded blocking pool. A synchronous facade may drive that pool from outside an async runtime. The decision function performs no blocking work.

| Interface | Request | Result and invariants |
|---|---|---|
| `HttpExchange.send` | One prepared origin-relative request, headers, byte body and limits | Status, repeated headers and bounded body or a delivery error. Send once, pin origin, verify TLS by default, disable redirects and reject conflicting authority or authentication headers. |
| `SshSession.exec` / `download` | Bound endpoint, verified trust policy, command or remote artefact path, limits | Distinct stdout, stderr, exit status, completion, or bounded byte stream with delivery error. The caller interprets command success. Preserve trust-store failures and host-key changes. |
| `TmshTransport.list` | Opaque validated `TmshList` for one fully qualified object, or one kind within a folder | Complete bounded UTF-8 output or a classified error. Preserve the existing 8 MiB read limit, command failure and missing-status checks. |
| `ReadDriver.discover` | Bound writer, folder or whole authority, kinds and cursor | Paged native keys with references and coverage. An unread folder or kind is reported as a gap, never as absence. |
| `ReadDriver.observe` | Bound writer, native key, non-empty typed projection | Observation plus provenance or a structured error. Validate partition, writer, kind, requested identity, completeness and projection aliases. Retain the difference between an omitted field and an explicit empty collection. |
| Optional read capabilities | Endpoint inspection, rule timing, connection sample, snapshot retrieval | Each capability has a typed request and result. Unsupported operations fail explicitly. Archive provenance includes source and coverage. Live samples carry verified device identity. |
| `SessionFactory.open` | Driver choice, compatible connection settings, credential reference, trust and timeout policy | Session with writer identity and advertised read capabilities. Close releases owned resources. Managed REST sessions revoke their own tokens. Caller-owned tokens retain caller ownership. |

**REST over HTTPS.** The REST driver defines an opaque prepared request with private constructors for ordinary reads, managed authentication and validated utility reads. It owns login, refresh, revocation, response envelopes, API classification, same-origin page validation and bounded retry decisions. The HTTPS implementation consumes this interface with only the exchange feature enabled. It enforces method and request-purpose policy at the native boundary. A raw POST remains refused, even if its body matches a supported utility read. A custom HTTP carrier receives the same prepared request interface. Fixture permissions stay isolated from native sessions.

**tmsh over REST or SSH.** A list constructor accepts only kinds for which a module pack declares a tmsh component, and canonical matching paths. The first set is virtuals, pools, iRules and TCP monitors. The two adapters consume the same validated request. SSH runs it through an exec channel and checks complete output, stderr and exit status. REST uses the existing iControl REST driver, its authenticated HTTPS session, the typed utility POST and the exit-status trailer. For one object the tmsh driver requires exactly one matching, fully parsed stanza on a present result. For a collection it checks every stanza, scope and completion evidence before reporting coverage. It uses the shared projection code, including pool membership and monitor semantics. Transport choice stays explicit. A fallback policy may switch on a confirmed connection failure before sending. Denials and uncertain delivery retain the original failure.

**Read evidence.** `Unknown`, confirmed absence, versioned absence and present observations keep distinct meanings. Preserve the object revision, owner, restoration evidence, source, writer, device build and warning fields where available. A digest of tmsh output identifies a read. A cooperative write needs a qualified device revision or absence epoch. A snapshot can inform preview. Historical evidence cannot qualify a live submit.

**Diagnostics.** Preserve `NotSent`, `MaybeDelivered` and `Answered` separately from the semantic result. Keep the original API status, classification, operation and safe evidence reference through each adapter. Restrict retries to the layer owning the operation. Count them against one deadline. Credentials resolve in the worker's trust domain. Store sensitive configuration and before-images in protected storage. Public errors, status, queue messages and tracing use IDs and sanitised reason codes.

### Registration and capability selection

The host builds a registry of named factories. Configuration references registered IDs. Registration accepts an interface kind, stable provider ID, implementation and schema versions, supported inputs, output types, feature requirements and a settings validator. Duplicate registrations and unknown settings are errors. Resolve each profile to an immutable binding revision. A configuration reload affects new plans. Re-evaluate revoked access before the next operation even on older plans.

| Replaceable interface | Responsibility and compatibility check |
|---|---|
| `TransportFactory` | Open a bounded exchange for a named endpoint and trust profile. Advertise the carrier interface, such as HTTP exchange or SSH session. |
| `DriverFactory` | Accept a compatible carrier or an offline source. Advertise typed operations and device dialects. A tmsh carrier can itself use a registered REST session. Reject recursive provider references. |
| `ResourceAdapter` | Map a versioned resource kind and fields to driver operations. Supply normalisation, identity checks, coverage rules, comparison and prerequisite extraction for planning. Supply actual readback and operation qualification at the worker. |
| `SessionFactory` | Resolve the approved binding into a scoped managed session, including explicit fallback policy, connection lifetime, cancellation and credential rotation. |

For example, one group can use REST for timing, tmsh over SSH for selected configuration reads and an external observer for route readiness. A second group can select tmsh over iControl REST and a site-specific adapter for a different object schema. Both produce the same managed fields only where their adapters attest equivalent semantics. Keep different evidence sources distinct. Require a consistency check before combining readings from different revisions.

Resolve each operation against the intersection of registered capabilities, target build and provisioning, authorised scope, verified session identity and local policy. A capability record includes operation, kind, schema, field coverage, direction, evidence source and expiry. Return the chosen provider chain and diagnostics for rejected candidates. A plan records the required capabilities. The worker confirms them again on the selected target. A read-capable fallback cannot inherit write, ownership or restoration claims from another provider.

Place the neutral resource schema, module pack interface and comparison contract in `bigip-model`. Packs provide the comparison rules. The [adaptor](api/adapter.md#binding-a-driver) composes them with a bound reader. Split each extension into a portable planning component and a worker component where needed. Both agree on schema and comparison version. This keeps the planner independent of transport implementations. Map any newly supported protocol to a new driver package. The initial native iControl REST carrier is HTTPS.

Keep [operational providers](api/operations.md) injectable per host. The initial local facade accepts supplied credentials and an optional structured event callback. Metrics and tracing can default to no-op. No broker, vault client, logging framework or telemetry SDK is required in the core packages.

## Order of work

There are no forwarding packages, old module paths, legacy manifest frontend or journal import. Change the model first, then update its consumers.

1. **Model and packs.** Save the current projections, error classes, route data and tmsh and archive fixtures as test inputs. Build `bigip-model` with the shapes, parts and link settings, then the LTM, GTM and generic catalogue packs. Define the [catalogue format](shared-catalogue.md#sources) first and generate the profile and monitor families from it. Generate linked Rust, Python and Tcl classes for virtuals, pools and self IPs, and follow them from an archive, REST and tmsh. Describe one access policy, LTM policy, PEM policy, iRule and data group as test data before fixing the pack interface. Results that describe device behaviour must stay the same. Results that describe the old manifest can change.
2. **Devices and standalone adaptor.** Bind the drivers in `bigip-device` through `bigip-adapter` and add discovery. Run the [equivalence cases](api/adapter.md#equivalence-cases) without an orchestrator. Test REST-only, SSH-enabled, archive-only and offline WebAssembly builds.
3. **Naming and adoption.** Deliver discovery, recognition and adoption reports against archives and live reads. This needs no write access and can be tried on real estates early.
4. **Planner and audit.** Run the [independent audit](api/audit.md) on supplied projections and observations with a fake clock. Implement the application schema, naming, estate and release planning. Rewrite the checkout examples as application documents, including one that uses all five modules.
5. **Consumers.** Generate the remaining wrappers, bindings, manuals and coverage inventory from the catalogue. Remove the handwritten field lists and classes. Update the examples, build scripts and CI for the new model. Pause their CI jobs during steps 1 to 4, and restore every job here.
6. **Durable local execution.** Build the encrypted single-writer journal, direct dispatcher and recovery path. Rehearse a virtual, pool, members and monitor from discovery through adoption, a staged rollout and rollback with fixture authorities. Pass the [restart checks](execution-contracts.md#local-restart-and-recovery) with the actual journal and fresh processes before enabling any live mutation.
7. **First live write.** Change one field on an adopted pool, on one qualified device version, using the durable store. Prove the fence, lost-response inspection, restart and verified restoration before adding another operation.
8. **More modules and steps.** Add policy apply, group operations and bundles. Qualify APM, AFM, Advanced WAF and PEM separately. For each, start by attaching an existing policy, then deploy documents, then edit structured content.
9. **Distributed execution.** Add shared stores and remote worker support. Exercise external broker adapters with the same conformance suite used for direct delivery.

The execution wire version, checkpoint schema, binding protocol, module packs and Cargo packages are versioned independently. From the first published version, each needs an upgrade path. Maintain the pinned configuration dependencies and their licence boundaries. A change to a queue adapter must be testable with the public contracts alone.

## Acceptance criteria

Exercise [reference consumers and scale experiments](api/conformance.md) with public interfaces and fixture authorities.

- Cargo metadata shows an acyclic crate graph. A minimal orchestrator build pulls in no network client, broker, Kubernetes SDK, Tcl compiler or database engine. A REST-only program builds without SSH. Browser code uses only portable dependencies.
- One application document describes a service using LTM, GTM, APM, AFM and Advanced WAF. Removing any module's components leaves a valid document. Adding a module needs a pack and no change to `bigip-model` or `bigip-orchestrator`.
- An access policy, LTM policy, PEM policy, iRule and data group each survive a read, conversion and render with no difference or loss. Unknown content is reported and kept.
- Reading an object from a newer BIG-IP version preserves fields, profile types and policy actions that the pack doesn't know. Report [observable, understood and manageable coverage](shared-catalogue.md#coverage-by-operation) separately. A pack update can expose a field for management only where the adapter already has the required qualification.
- The [naming and adoption scenarios](naming.md#acceptance-scenarios) pass. An estate can be adopted and then changed without renaming an object.
- A naming rule, composite kind, process extension and module pack can each be supplied from outside this repository.
- SSH and HTTPS loopbacks yield identical topology projections for every tmsh component a pack declares. Raw mutations, malformed command status, mismatched identities, partial output, missing pages and unsupported routes retain their failures.
- Attempting a live change with a disposable store fails before submission. A direct worker recovers the original run after process death from the local journal, inspecting any uncertain effect before another write.
- An auditor can compare records offline with only `bigip-model` and `bigip-audit`. A disconnected audit or an unverified persistence observation cannot issue work. Repair proposals require fresh validation.
- A downstream project can implement a store, dispatcher or worker using public interfaces. The same release passes the [execution conformance scenarios](execution-contracts.md#conformance-suite) under direct and queued delivery. An external host can drive a listener-only reconciliation using the [controller integration contract](reconciliation.md#external-controller-integration).
- Every wrapper and its documentation covers the new model before the first published version.
- From a virtual server, every wrapper can reach a pool member's address, a firewall rule, an access policy agent and a WAF policy by following typed links. The address is accepted by that language's own network library. A link that cannot be followed names itself and the reason.
- Every wrapper can create an object with a typed spec, and edit, rename and delete objects in a draft. The same draft gives the same application document in each language. An object of the wrong kind or from another view is rejected.
- Adding a field to a pack updates the JSON Schema, Rust types, wrappers and manuals with no other handwritten change.
