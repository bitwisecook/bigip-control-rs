# Design of the BIG-IP control workspace

This page is the entry to the design. The [language manuals](../../bindings/README.md) describe the functions that are available.

[Layers](layers.md) · [Public API](api/README.md) · [Object model](object-model.md) · [Native types](native-types.md) · [Application schema](application-schema.md) · [Policies, iRules and data](policy-content.md) · [Shared catalogue and bindings](shared-catalogue.md) · [Naming and ownership](naming.md) · [Estate definition](estate-definition.md) · [Secrets](secrets.md) · [Estate and application planning](planning.md) · [Reconciliation and host API](reconciliation.md) · [Execution contracts](execution-contracts.md) · [Retries and errors](errors.md) · [Async calls](async-calls.md) · [TypeScript binding](typescript.md)

See the [estate standard library implementation plan](estate-stdlib/implementation.md) and its [CARS decision order](estate-stdlib/cars.md) for the proposed portable definitions, in-process deployment, controller boundary and test programme. Those pages describe future work.

A platform team can use the project in three ways:

- Put the planner into its own program.
- Run a deployment in one process.
- Send work to workers that are near each BIG-IP.

All three use the same desired objects, stage rules and verification criteria. The host selects how to start the orchestrator, keep progress, send work and get credentials.

The managed drivers read BIG-IP configuration. Checked changes and releases run against fixtures. A live change is possible only through a backend that is qualified for that operation and for its inverse.

The [public API design](api/README.md) gives the shared records, signatures and examples. For direct access to one device, start with the [appliance adaptor](api/adaptor.md).

## Choose a boundary for your host

Use the object model or planner for local inspection. Use the adaptor for a device read. Put a checked operation through execution when the caller must track device effects. Add estate orchestration for dependencies across authorities.

<a id="workspace-flow-diagram"></a>

<!-- diagram: linked control-layers -->

![The host can read through the adaptor or send a checked estate plan through execution.](../guides/control-layers.svg)

[Read a checkout listener](../../bindings/python/docs/layers.md) · [Use a distributed worker](api/runtime.md) · [Locate the Rust packages](workspace.md#directories-and-dependency-direction) · [Diagram source](../guides/control-layers.dot)

## Integration points

Select the smallest extension that does the work.

| What the operator wants to change | Smallest extension |
|---|---|
| The BIG-IP modules that an application uses, or a local building block | [Application document or composite kind](application-schema.md) |
| Object names, folders, labels, ownership or existing objects | [Naming and ownership policy](naming.md) |
| Device roles, peer programming, placement, environments or the sequence of phases | [Inventory and policy bundle](planning.md#configuration-axes) |
| The contents of a policy, iRule or data group | [Structured content, code and tables](policy-content.md) |
| A new module, resource kind, profile type or policy language | [Module pack](application-schema.md#module-packs) |
| What a binding can read or link to | [Object model](object-model.md), [shared catalogue](shared-catalogue.md) and [native types](native-types.md) |
| Support for a new BIG-IP version | [Pack update](application-schema.md#how-packs-follow-big-ip-changes) |
| A placement algorithm, or how traffic moves | [Expression, process or Rust extension](planning.md#how-to-write-an-extension) |
| Deployment through AS3, iApps, Terraform or another tool | [Deployer](planning.md#bundles) |
| A protocol, a command carrier or the access method of one device | [Driver or transport registration](#registration-and-capability-selection) |
| Periodic, offline or event-driven compliance | [Independent audit](api/audit.md) with optional repair proposals |
| Supplied secrets, access policies, structured logging, OpenTelemetry or history | [Host providers for each instance](api/operations.md) |
| Local execution, queue or database | [Execution adaptor](execution-contracts.md#how-to-implement-the-ports) |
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
  T -->|"SSH adaptor"| X["SSH transport"]
  T -->|"typed REST adaptor"| I
  I --> Y["HTTPS transport"]
```

The arrows show calls and data flow.

- The supplied runner can operate the store and the relay for the host.
- [Direct workers and workers that poll](api/runtime.md#work-delivery-in-either-direction) do not use the relay.
- The diagram shows one worker. That worker can run in the process of the caller.
- An external controller owns its resource watches, its reconciliation queue and its status updates. Its scheduling queue and the optional queue for device work are independent.

| Deployment | State | Work delivery | Process boundary |
|---|---|---|---|
| Offline plan or preview | Input documents and supplied observations | None | Browser, CLI or binding |
| Independent audit | Supplied expectations and observations, optional history | Direct, pushed or fetched records | Collector, comparator and compliance consumers scale separately |
| Fixture rehearsal | In-memory store | Direct | One process, disposable state |
| Local service that can restart | Encrypted local store on a supported file system | Direct | One writer process that recovers after a restart |
| Replicated controller | Shared store with conditional commits and authority claims | Direct or customer dispatcher | Many reconcilers, a limit on concurrent workers |
| Distributed estate | Shared store, which workers and relays reach through narrow interfaces | Customer queue | Separate worker pools for each authority or network zone |

A host can change one column at a time if the coordination guarantees of the store are sufficient.

- To change the delivery method, first drain or invalidate the old deliveries in the same work ledger.
- To move to a different store, do one cutover. Stop the old writers, keep all open claims and identities, and make sure that the import is correct. Then start again.

## Directories and dependency direction

The directory map shows the implemented workspace. The package table also records design boundaries, including the intended pack and audit separation. Check the [workspace manifest](../../Cargo.toml) for packages that are available in this checkout.

```text
crates/
  planner/              managed lifecycle and the safe order of steps
  adaptor/              appliance access, observation and codecs
  drivers/              native REST, tmsh, archive and statistics drivers
  transports/           HTTPS, SSH, shell and file carriers
  profiler/            timing and connection samples
  estate/              devices, traffic, placement and rules
  application/         application documents, packs and expansion
  orchestrator/        estates, releases and retirement
  execution/           checked execution, claims and store contracts
  journal/             encrypted local store
  secrets/             resolvers for protected values
  control/             public Rust facade
bindings/
  protocol/             requests and replies shared by the bindings
  c/ cpp/ go/ java/ js/ python/ ruby/ tcl/ wasm/
catalogue/              field data that generates code and manuals
fixtures/               test data used by every language
docs/                   guides and design
tools/                  packaging and manual builders
```

Each library package uses its layer's name with a `bigip-` prefix. Driver and transport packages also carry their implementation name. Rust users import `bigip_control`, which exports the other packages again. Each language folder holds the source, tests, examples and manual of one binding. Files that more than one language uses are in `fixtures/` or `bindings/tests/`.

The object model and the configuration parser are packages in `bigip-conf-tree-rs`: [`bigip-object`](object-model.md#where-it-lives) and `bigip-conf-tree`. The archive reader, `bigip-archive`, is in `bigip-archive-rs`.

A package exists only for one of these reasons: it isolates a large dependency, it is a portability boundary, or other people implement its interface. Modules and features are sufficient for everything else.

| Package | Owns | Depends on |
|---|---|---|
| `bigip-planner` | Managed lifecycle records, checked changes, and the [order of steps](object-model.md#the-order-of-steps) in one authority. | `bigip-object`, `bigip-call` |
| `bigip-adaptor` | Device operation codecs, driver binding, views and projections. | object, planner, drivers, transports |
| Pack separation (design) | The LTM, GTM, APM, AFM, Advanced WAF and PEM packs, and the generic catalogue pack. Each pack is a feature. The `worker` feature adds the device adaptors. The `irule-analysis` feature adds the analyser for Tcl code. | object, optional adaptor and device |
| Independent audit (design) | Read-only interfaces to schedule, partition, compare and aggregate, and for drift policy and compliance. It uses the shared records for observations and projections. | object |
| `bigip-estate` | The [estate definition](estate-definition.md): its items, the snapshot, placement, publication, trace, rules and the Tcl text. It starts no connection and has no other package of the project below it, so a report can use it alone. | none |
| `bigip-application` | Application documents, packs, expansion, naming and ownership | object, estate |
| `bigip-orchestrator` | Planners for estates, releases and retirement, and coordination across authorities | adaptor, object, planner, estate |
| `bigip-execution` | The checked executor for one authority. The interfaces for the store, dispatcher, worker and deployer. The wire protocol, the entry point for workers, the in-memory store, the direct dispatcher, the fixture backend and the conformance suite. | adaptor, call, object, planner |
| `bigip-driver-*` | Native operations and decoding, including the REST route catalogue and archive opening. | Call, transport, configuration and archive readers as needed |
| `bigip-transport-*` | Exchange and carrier implementations. | Transport interfaces and call context |
| `bigip-journal` | The encrypted store and atomic claims, on Unix | execution |
| `bigip-secrets` | The [value of a secret](secrets.md#types), and the resolvers that get it for a driver. It is separate so that the packages that plan cannot hold a value. | call |
| `bigip-profiler` | Timing and connection samples, statistics decoders, replay, disassembly and attribution | call |
| `bigip-control` | Public exports, sets of features, and examples | The packages above that the user selects |
| `bindings/protocol` | Requests and replies that do not depend on a language. In-process bindings use them for the raw protocol entry. | `bigip-control` |

`bigip-execution` owns the transaction and store contracts. The journal
implements the store contract. The orchestrator coordinates checked execution
across devices. The control facade enables SSH with its `ssh` feature and
groups the generated Rust model by catalogue feature.

`catalogue/` holds the public data of the packs. The catalogue compiler can also read [private packs](shared-catalogue.md#public-and-private-packs). The compiler and the generators for JSON Schema, Rust, bindings and reference pages are build tools. They are not dependencies at run time.

The diagram does not show the `bigip-` prefix.

```mermaid
flowchart BT
  transports --> call_api["call"]
  drivers --> transports
  adaptor --> drivers
  adaptor --> planner
  execution --> adaptor
  journal --> execution
  orchestrator --> journal
  orchestrator --> execution
  orchestrator --> estate
  control --> orchestrator
  control --> adaptor
  control --> drivers
  control --> transports
  protocol["bindings/protocol"] --> control
```

- The compiled output of the catalogue is a file that `bigip-object` loads, and `describe` reads it there.
- The orchestrator gets packs from a registry and does not depend on a pack. Thus the supplied packs and the packs of a customer use one interface.
- A host that only plans can omit every transport, the Tcl compiler, the journal engine and the bindings.
- A remote device worker depends on `bigip-execution`, `bigip-adaptor`, its drivers and its packs.
- A build for one appliance omits `bigip-orchestrator`, `bigip-execution` and `bigip-journal`.

The outcome of a worker does not depend on a protocol. The optional worker backend in `bigip-adaptor` maps normalised operations and classified diagnostics to that outcome.

The dependency rules also apply to tests and features. A trait implementation is in the package of the trait or in the package of the concrete type.

### Design guarantees

- The package graph has no cycles. A minimal build of the orchestrator has no network client, broker, Kubernetes SDK, Tcl compiler or database engine.
- A program that uses only REST builds without SSH. Browser code uses only portable dependencies.
- One application document can describe a service that uses LTM, GTM, APM, AFM and Advanced WAF. The document stays valid if you remove the components of one module.
- A new module must have a pack. It does not change `bigip-object` or `bigip-orchestrator`.
- A policy, an iRule and a data group keep all their content through a read, a conversion and a render. Unknown content is reported and kept.
- A pack keeps the fields, profile types and policy actions that it does not know. It reports [observable, understood and manageable coverage](shared-catalogue.md#coverage-by-operation) separately.
- You can adopt an estate and then change it, and no object gets a new name.
- You can supply a naming rule, a composite kind, a process extension or a module pack from a different repository.
- The REST and SSH carriers give the same projection for every tmsh component that a pack declares.
- A live change that uses a disposable store fails before it is sent.
- An auditor can compare records offline with only `bigip-object` and `bigip-audit`. An audit cannot send work, and a repair proposal must have a new validation.
- A store, dispatcher or worker in a different project uses only public interfaces. The result of a release is the same with direct delivery and with a queue.
- Every binding gives the same objects, links and drafts. An object of the wrong kind or from a different view is rejected.
- A new field in a pack changes the JSON Schema, the Rust types, the bindings and the manuals through the generators.

The wire version, the checkpoint schema, the binding protocol, the module packs and the Cargo packages each have their own version.

## Driver and transport contracts

The [transport layers](layers.md#transports-under-each-driver) define the HTTP, tmsh and shell carriers.

The signatures below describe behaviour and the ownership of data. Each transport call has a deadline, byte limits and a context for cancellation.

- A host that runs for a long time can await operations, and can put synchronous drivers on a blocking pool with a limit.
- A synchronous facade can drive that pool from outside an async runtime.
- The decision function does not block.

| Interface | Request | Result and invariants |
|---|---|---|
| `HttpExchange.send` | One prepared request relative to the origin, headers, byte body and limits | Status, repeated headers and bounded body, or a delivery error. Send once, pin the origin, examine TLS by default and disable redirects. Reject authority or authentication headers that conflict. |
| `SshSession.exec` / `download` | Bound endpoint, verified trust policy, command or remote artefact path, limits | Separate stdout, stderr, exit status and completion, or a bounded byte stream with a delivery error. The caller decides if the command was successful. Keep failures of the trust store and changes of the host key. |
| `TmshReadCarrier::read_tmsh` | Commands prepared by a typed tmsh query | Complete output and exit status or a transport error. The query checks the reply before projecting the fields. |
| `ReadDriver.discover` | Bound writer, folder or full authority, kinds and cursor | Pages of native keys with references and coverage. A folder or kind that was not read is a gap, and never proof that an object is absent. |
| `ReadDriver.observe` | Bound writer, native key, typed projection that is not empty | Observation with provenance, or a structured error. Validate the partition, writer, kind, requested identity, completeness and projection aliases. Keep the difference between an omitted field and an explicit empty collection. |
| Optional read capabilities | Endpoint inspection, rule timing, connection sample, snapshot download | Each capability has a typed request and result. An unsupported operation gives an explicit error. Archive provenance includes the source and the coverage. Live samples include the verified device identity. |
| `SessionFactory.open` | Driver selection, compatible connection settings, credential reference, trust and timeout policy | Session with the identity of the writer and its read capabilities. Close releases the owned resources. A managed REST session revokes its own token. A token from the caller stays the property of the caller. |

**REST over HTTPS.** The REST driver defines an opaque prepared request. Its private constructors are for usual reads, managed authentication and validated utility reads. The driver owns login, refresh, revocation, response envelopes, API classification, validation of pages from the same origin, and bounded decisions to retry.

The HTTPS implementation uses this interface with only the exchange feature. It applies the policy for method and purpose at the native boundary. It refuses a raw POST, even if the body is the same as a supported utility read. A custom HTTP carrier gets the same prepared request. Fixture permissions do not apply to native sessions.

**tmsh over REST or SSH.** For a managed read, a list constructor accepts only canonical paths and the kinds for which a pack declares a tmsh component. A `Query` accepts any component, and gives text and entries, not a managed observation. The two adaptors use the same validated requests. A change goes through a different interface, `ChangeTransport`, which only a `Writer` uses.

- SSH runs the request through an exec channel. If the login shell is tmsh, it sends the request as the exec command, not as input, as the [login shells](layers.md#login-shells) say. It examines the complete output, stderr and exit status.
- REST uses the iControl REST driver, its authenticated HTTPS session, the typed utility POST and the trailer that gives the exit status.

For one object, a present result must have exactly one stanza that matches and parses fully. For a collection, the tmsh driver examines every stanza, the scope and the proof of completion before it reports coverage. It uses the shared projection code, which includes pool membership and monitor rules. The host selects the transport explicitly. A policy can select a second transport only after a confirmed connection failure before the request was sent. A denied request and an uncertain delivery keep their first failure.

**Read evidence.** `Unknown`, confirmed absence, versioned absence and present observations have different meanings. Keep the object revision, owner, restoration evidence, source, writer, device build and warning fields where they are available.

- A digest of tmsh output identifies a read.
- A cooperative write must have a qualified device revision or an absence epoch.
- A snapshot can give information for a preview. It cannot qualify a live change.

**Diagnostics.** Keep `NotSent`, `MaybeDelivered` and `Answered` separate from the semantic result. Keep the first API status, classification, operation and safe evidence reference through each adaptor. Only the layer that owns the operation can retry it, and all tries use one deadline.

Credentials resolve in the trust domain of the worker. Put sensitive configuration and before-images in protected storage. Public errors, status, queue messages and traces use IDs and sanitised reason codes.

### Registration and capability selection

The host builds a registry of named factories, and the configuration refers to the registered IDs. A registration contains:

- the kind of interface and a stable provider ID
- the versions of the implementation and the schema
- the supported inputs, the output types and the necessary features
- a validator for the settings

Duplicate registrations and unknown settings are errors. Resolve each profile to an immutable binding revision. A new configuration applies only to new plans. Before each operation, examine revoked access again, also for older plans.

| Replaceable interface | Responsibility and compatibility check |
|---|---|
| `TransportFactory` | Opens a bounded exchange for a named endpoint and trust profile. It declares the carrier interface, such as HTTP exchange or SSH session. |
| `DriverFactory` | Accepts a compatible carrier or an offline source. It declares typed operations and device dialects. A tmsh carrier can use a registered REST session. Reject recursive provider references. |
| Resource semantics and codecs | The [roles of the adaptor](api/adaptor.md#one-meaning-for-each-field) map a versioned resource kind and its fields to semantic operations: normalisation, identity rules, coverage rules, comparison and the list of prerequisites. A [codec](api/adaptor.md#how-to-bind-a-driver) maps them to driver operations, and at the worker it supplies the actual readback and the qualification of the operation. |
| `SessionFactory` | Resolves the approved binding to a scoped managed session. The binding includes the explicit policy for a second transport, the connection lifetime, cancellation and credential rotation. |

For example, one device group can use three sources:

- REST for timing
- tmsh over SSH for some configuration reads
- an external observer for route readiness

A second group can use tmsh over iControl REST and a local adaptor for a different object schema. Both groups give the same managed fields only where their adaptors attest the same meaning. Keep different sources of evidence separate. Before you combine readings from different revisions, do a consistency check.

An operation is possible only if each of these supports it:

- the registry
- the target build and its provisioned modules
- the authorised scope
- the verified identity of the session
- the local policy

A capability record includes the operation, kind, schema, field coverage, direction, evidence source and expiry. Return the selected provider chain, and a diagnostic for each rejected candidate. A plan records the necessary capabilities, and the worker confirms them again on the selected target. A second provider that can read does not inherit claims for write, ownership or restoration.

`bigip-object` holds the catalogue and neutral resource schema. The [adaptor](api/adaptor.md#how-to-bind-a-driver) binds a reader and projects observations. The planner uses those observations to check and order changes.

Divide an extension into a portable part for planning and a part for the worker. Both parts use the same schema and comparison version. Thus the planner does not depend on a transport. A new protocol has its own driver package. The native iControl REST carrier is HTTPS.

Each host supplies its own [operational providers](api/operations.md). The local facade accepts supplied credentials and an optional callback for structured events. Metrics and traces are optional. The core packages do not depend on a broker, vault client, logging framework or telemetry SDK.
