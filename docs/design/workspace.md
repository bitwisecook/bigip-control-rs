# BIG-IP control workspace design

**Proposed design · December 2026** · [Estate and application planning](planning.md) · [Reconciliation and host API](reconciliation.md) · [Execution contracts](execution-contracts.md)

A platform team can embed the planner, run a deployment in one process, or route work to separate workers near each BIG-IP. All three use the same desired objects, stage rules and verification criteria. The host chooses how to wake up the orchestrator, persist progress, deliver work and obtain credentials.

This proposal describes a target Cargo workspace. The implementation at baseline `d19626a` lives in `rust/tcl-bigip-rest`. Current native access supports managed reads. Checked mutation and release execution use fixtures. Moving source files grants no additional device capabilities. Live provisioning requires a separately qualified backend for each operation and its inverse.

## Choosing an integration point

| What the operator wants to change | Smallest extension |
|---|---|
| Device roles, peer programming, placement, environments or phase ordering | [Inventory and policy bundle](planning.md#configuration-axes) |
| A resource kind, a placement algorithm, or how traffic shifts | [Resource adapter, estate or release planner extension](planning.md#rules-and-planner-extensions) |
| A protocol, command carrier, or a particular device's access method | [Driver or transport registration](#registration-and-capability-selection) |
| Local execution, queue or database | [Execution adapter](execution-contracts.md#adapter-implementation-guide) |
| Separate orchestrator and site agents, with Resque, RabbitMQ or ZeroMQ | [Agent protocol and feedback](execution-contracts.md#separate-orchestrator-and-agent-processes) |
| Kubernetes, OpenTofu, Terraform, Ansible or a portal | [External host](reconciliation.md#external-controller-integration) |

## Composition

```mermaid
flowchart TD
  H["Host · CLI, service or external controller"] --> R["Orchestrator · reconcile"]
  R -->|"load and conditionally commit"| S["Execution store"]
  S -->|"committed work"| P["Outbox relay"]
  P --> D["Dispatcher · direct or customer queue"]
  D --> W["Worker · one authority"]
  W -->|"claim, receipt and result"| S
  W --> M["Managed appliance"]
  M --> A["Archive driver"]
  M --> T["tmsh driver"]
  M --> I["iControl REST driver"]
  T -->|"SSH adapter"| X["SSH transport"]
  T -->|"typed REST adapter"| I
  I --> Y["HTTPS transport"]
```

Arrows show calls and data flow. The host can use the supplied runner to handle the store and relay. The diagram shows one worker, which can run in the caller's process. An external controller owns its resource watches, reconciliation queue and status updates. Its scheduling queue and the optional device work queue have independent lifetimes.

| Deployment | State | Work delivery | Process boundary |
|---|---|---|---|
| Offline plan or preview | Input documents and supplied observations | None | Browser, CLI or binding |
| Fixture rehearsal | In-memory store | Direct | One process, disposable state |
| Restartable local service | Encrypted local store on a supported filesystem | Direct | One writer process with restart recovery |
| Replicated controller | Shared store with conditional commits and authority claims | Direct or customer dispatcher | Multiple reconcilers, bounded worker concurrency |
| Distributed estate | Shared store accessed through narrow worker and relay interfaces | Customer queue | Separate worker pools by authority or network zone |

A host can change one column at a time subject to the store's coordination guarantees. Switching delivery requires draining or invalidating old deliveries against the same work ledger. Moving stores requires a single cutover with the old writers stopped, all outstanding claims and identities preserved, and a verified import before resuming.

## Target directories and dependency direction

Each row names a Cargo package under `rust/`. Package names use the prefix `bigip-` and the directory name, except `bigip-control` itself. Consumers normally import `bigip_control`. The table lists direct internal dependencies by directory. Optional edges apply only to the enabled capabilities. External model, parser and archive IO dependencies stay in their existing repositories.

| Directory | Owns | Depends on |
|---|---|---|
| `object-lifecycle` | Object identity, observations, checked forward and inverse changes, fence identity, receipt ordering | — |
| `driver-contracts` | Device identity, managed read projections, capabilities, delivery and read diagnostics, validated tmsh read requests and their carrier trait | object-lifecycle |
| `execution-contracts` | Authority identity, work and results, store, dispatch and worker interfaces, compatibility rules | object-lifecycle |
| `orchestrator` | Estate plans, application releases, gates, recovery, retirement, bounded decision function and runner | object-lifecycle, execution-contracts |
| `execution-local` | Direct dispatcher, authority router, in-memory store, fixture backend and rehearsal harness | execution-contracts, object-lifecycle, orchestrator |
| `estate-journal` | Unix encrypted store, checkpoint codec migration and atomic claims for estate and application runs | execution-contracts |
| `profiler` | Timing and connection samples, statistics decoding, replay, disassembly and attribution | driver-contracts |
| `driver-archive` | Snapshot extraction, inventory, provenance, coverage and read projections | driver-contracts, object-lifecycle |
| `driver-tmsh` | Request selection, exact stanza decoding, revision digest and projection | driver-contracts, object-lifecycle |
| `driver-icontrolrest` | REST protocol, route catalogue and encoding, sessions, appliance operations, REST projections, typed tmsh adapter and HTTP exchange trait | driver-contracts, object-lifecycle, optional profiler |
| `transport-https` | Origin-bound HTTP exchanges over TLS and connection limits | driver-icontrolrest (exchange interface only) |
| `transport-ssh` | Host trust, authentication, SSH exec and SFTP channels | — |
| `managed-appliance` | Driver selection, SSH tmsh adapter, session assembly, typed LTM readers, worker integration | driver-contracts, object-lifecycle, optional driver-archive, driver-tmsh, driver-icontrolrest, transport-https, transport-ssh, profiler and execution-contracts |
| `binding-protocol` | Versioned language-neutral operations, request decoding and response mapping | orchestrator, execution-local, driver-contracts, object-lifecycle, profiler, driver-icontrolrest catalogue, optional managed-appliance |
| `bigip-control` | Public re-exports, feature bundles, compatibility adapters, examples and cross-package tests | Selected packages above |

Keep the core contracts small. Share `ObjectId`, `Observation` and the lifecycle operations across driver and execution contracts. Execution uses a protocol-independent worker outcome. The managed worker adapter maps driver diagnostics into that outcome. A remote worker can depend on the execution contracts and its chosen driver alone. A planning host can omit every transport, the Tcl compiler, the journal engine and the bindings.

### Where today's code goes

Paths in this table are relative to the current crate's `src/`. Move tests with the implementation they exercise. Keep the scripted end-to-end appliance cases and language fixtures at the public entry point.

| Source | Destination and split |
|---|---|
| `lifecycle.rs`, `lifecycle/fence.rs` | `object-lifecycle`. Compare neutral transaction and order evidence here. Convert REST queue receipts in the REST adapter. Preserve the existing fence digest inputs byte for byte. |
| `managed.rs`, `managed/monitors.rs`, shared parts of `archive.rs` | `driver-contracts` owns the read trait, projection names, monitor policy, and common configuration projection helpers. Keep parser-dependent helpers in an optional module shared by archive and tmsh. |
| `archive.rs` | `driver-archive` owns the snapshot reader. Move estate preview conversion to the composition layer. |
| `managed/tmsh.rs`, `managed/tmsh/rest.rs` | `driver-tmsh` consumes the carrier trait. `driver-icontrolrest` implements it for its own API and appliance types. The validated list type belongs to `driver-contracts`. |
| `api.rs`, `response.rs`, `routes.rs`, `route_path.rs`, `objects.rs`, `appliance.rs`, `appliance/`, `managed/rest.rs` | `driver-icontrolrest`. Move the v21 catalogue, its build script and compact offline path index together. Expose a portable catalogue feature for the bindings. |
| `transport.rs`, `managed/native.rs` | Move TLS client and byte exchange to `transport-https`, BIG-IP login and error interpretation to `driver-icontrolrest`, and the default client factory to `managed-appliance`. |
| `ssh.rs`, SSH carrier in `managed/session.rs` | Keep generic channels and host verification in `transport-ssh`. Assemble typed list and snapshot save/download operations in `managed-appliance`. |
| `managed/session.rs`, `managed/ltm.rs`, `managed/connections.rs` | `managed-appliance` exposes typed reads and session construction. Keep raw REST statistics decoding with profiler statistics. |
| `profile.rs`, `profile/` | `profiler` with lightweight statistics and optional replay/bytecode features. Move `DeviceIdentity` down to driver contracts. |
| `estate/{plan,allocation,retirement}.rs`, `application.rs`, `application/rollout.rs` | `orchestrator/src/estate/` and `orchestrator/src/application/`. Move live observation helpers out of the planner. |
| `estate/coordinator.rs`, `estate/router.rs`, `estate/fixture.rs`, `estate/journal.rs` | Decision logic and versioned checkpoint contents in `orchestrator`, ports in `execution-contracts`, direct workers and fixtures in `execution-local`, storage in `estate-journal`. |
| `bindings.rs`, `bindings/`, `lib.rs` | Protocol dispatch in `binding-protocol`, native operations behind features. Public assembly in `bigip-control`. Language-specific packaging stays under `wrapper/`. |

Dependency rules apply to tests and features too. Put tests requiring both a concrete store and an orchestrator in the integration suite. A trait implementation lives with the trait or the concrete type. Use a local adapter struct when composing two external types. Preserve inherent methods on the owning type or provide a compatibility wrapper where a re-export cannot preserve method lookup.

## Driver and transport contracts

The signatures below describe behaviour and data ownership. Names are proposed. A transport invocation has a finite deadline, byte limits and cancellation context. Long-running hosts can await operations and place existing synchronous drivers on a bounded blocking pool. A synchronous facade may drive that pool from outside an async runtime. The decision function performs no blocking work.

| Interface | Request | Result and invariants |
|---|---|---|
| `HttpExchange.send` | One prepared origin-relative request, headers, byte body and limits | Status, repeated headers and bounded body or a delivery error. Send once, pin origin, verify TLS by default, disable redirects and reject conflicting authority or authentication headers. |
| `SshSession.exec` / `download` | Bound endpoint, verified trust policy, command or remote artefact path, limits | Distinct stdout, stderr, exit status, completion, or bounded byte stream with delivery error. The caller interprets command success. Preserve trust-store failures and host-key changes. |
| `TmshTransport.list` | Opaque validated `TmshList` for one fully qualified object | Complete bounded UTF-8 output or a classified error. Preserve the existing 8 MiB read limit, command failure and missing-status checks. |
| `ReadDriver.observe` | Bound writer, object ID, non-empty typed projection | Observation plus provenance or a structured error. Validate partition, writer, kind, requested identity, completeness and projection aliases. Retain the difference between an omitted field and an explicit empty collection. |
| Optional read capabilities | Endpoint inspection, rule timing, connection sample, snapshot retrieval | Each capability has a typed request and result. Unsupported operations fail explicitly. Archive provenance includes source and coverage. Live samples carry verified device identity. |
| `SessionFactory.open` | Driver choice, compatible connection settings, credential reference, trust and timeout policy | Session with writer identity and advertised read capabilities. Close releases owned resources. Managed REST sessions revoke their own tokens. Caller-owned tokens retain caller ownership. |

**REST over HTTPS.** The REST driver defines an opaque prepared request with private constructors for ordinary reads, managed authentication and validated utility reads. It owns login, refresh, revocation, response envelopes, API classification, same-origin page validation and bounded retry decisions. The HTTPS implementation consumes this interface with only the exchange feature enabled. It enforces method and request-purpose policy at the native boundary. A raw POST remains refused, even if its body matches a supported utility read. A custom HTTP carrier receives the same prepared request interface. Fixture permissions stay isolated from native sessions.

**tmsh over REST or SSH.** A list constructor accepts only the supported virtual, pool, iRule and TCP monitor kinds and canonical matching paths. The two adapters consume the same validated request. SSH runs it through an exec channel and checks complete output, stderr and exit status. REST uses the existing iControl REST driver, its authenticated HTTPS session, the typed utility POST and the exit-status trailer. The tmsh driver requires exactly one matching, fully parsed stanza. It uses the shared projection code, including pool membership and monitor semantics. Transport choice stays explicit. A fallback policy may switch on a confirmed connection failure before sending. Denials and uncertain delivery retain the original failure.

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

Place the neutral resource schema and canonical comparison interface in `object-lifecycle`. Split each extension into a portable planning component and a worker component where needed. Both agree on schema and comparison version. This keeps the planner independent of transport implementations. Map any newly supported protocol to a new driver package. The initial native iControl REST carrier is HTTPS.

## Compatibility and migration

1. **Capture behaviour.** Freeze representative Rust consumers, JSON requests and error shapes, object projections, route data, saved journal bytes and both tmsh fixtures. Record the existing public API and wrapper coverage inventory. Take compatibility fixtures from the pre-move build.
2. **Introduce the public entry point.** Create `rust/bigip-control` and keep `tcl-bigip-rest` as a temporary forwarding package with the existing crate name, features, module paths, examples and test targets used by CI. Move consumers incrementally. The forwarding package depends only on the new facade. Keep a single definition of every shared type.
3. **Extract leaf contracts and drivers.** Move model-facing code first, then the driver and transport pairs. Split session construction from decoding. Test REST-only, SSH-enabled, archive-only and offline WebAssembly builds. Keep the existing binding input shapes, including `Rest { tmsh: true }` and `Ssh`.
4. **Extract planning and execution.** Keep the existing DNS manifest validator and fixture outcomes. Introduce the listener-only intent separately. Implement the bounded reducer, local runner, store contracts and recovery tests before allowing remote dispatch. Route legacy blocking entry points through the same transitions. Preserve the side-effect-free check path.
5. **Migrate durable state.** Obtain exclusive access to the old store, validate the key, claims, manifest and exact plan against the old codec, and import into a new versioned namespace atomically. Preserve before-images, step modes, unresolved intent, allocation baselines and authority claims. Classify old submitting or compensating states as needing readback. Missing release metadata requires an exact supplied release and unique matching stage, otherwise resume the estate alone. Keep a recoverable original until verification. Prevent simultaneous old and new writers. Downgrade after new submissions requires reconciliation and an explicit compatible export.
6. **Move clients and tooling.** Update workspace paths, independent Python and Wasm manifests and lockfiles, native wrappers, bridge, build scripts, data paths, example includes, Makefile, CI selectors, coverage evidence, source links and documentation generators. Inventory re-exported items from their defining crates so moving code cannot silently shrink coverage. Preserve protocol v1 and existing language package names. Retire the forwarding package only after downstream consumers migrate and the compatibility window is announced.

The execution wire version, checkpoint schema, existing wrapper protocol, and Cargo package versions evolve independently. Maintain the pinned configuration dependencies and their licence boundaries. A change to a queue adapter must be testable with the public contracts alone.

## Acceptance criteria

- Cargo metadata shows an acyclic crate graph. A minimal orchestrator build pulls in no network client, broker, Kubernetes SDK, compiler or database engine. A REST-only program builds without SSH. Browser code uses only portable dependencies.
- Existing consumers compile through the compatibility package. Native and offline wrappers produce the same results and error shapes for the baseline corpus. Catalogue coverage and generated source links resolve after each move.
- SSH and HTTPS loopbacks yield identical topology projections for all four tmsh commands. Raw mutations, malformed command status, mismatched identities, partial output, missing pages and unsupported routes retain their failures.
- A downstream project can implement a store, dispatcher or worker using public interfaces. The same release passes the [execution conformance scenarios](execution-contracts.md#conformance-suite) under direct and queued delivery. An external host can drive a listener-only reconciliation using the [controller integration contract](reconciliation.md#external-controller-integration).
