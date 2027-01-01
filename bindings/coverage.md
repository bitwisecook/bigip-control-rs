# BIG-IP API and driver coverage

[Language manuals](README.md) · [Management stack](../docs/guides/README.md) ·
[Rust API](../crates/control/docs/index.md) · [Binding protocol](protocol/docs/README.md) ·
[Estate previews and rehearsals](../docs/guides/estate-deployment.md)

A route or a tmsh topic has three levels of coverage:

1. The **driver** can identify the endpoint and make its address.
2. The **adaptor** qualifies the response, the types and the operations for one
   build and one set of credentials.
3. The **binding** gives the result to your program as native values.

Before you use an endpoint in an estate plan, make sure that it has the level
that you use.

## Rust module reference

| Rust name | Role | Available through other bindings |
| --- | --- | --- |
| [access](../crates/adaptor/src/access.rs) | The roles of an account, and what they let it see and change | Rust, Python, Go, Java, Kotlin, Swift, Ruby, C++ and C. |
| [allocation](../crates/execution/src/allocation.rs) | Reservations of an external allocator, such as an address, with a commit and a release | Rust and Python. |
| [application](../crates/orchestrator/src/application.rs) | Blue/green and canary stages, and the state of a rollout | All bindings can plan stages. |
| [driver::archive](../crates/drivers/archive/src/lib.rs) | Read-only SCF, UCS and QKView | All bindings give observations from an archive. |
| [baseline](../crates/control/src/lib.rs) | Device readiness, onboarding, package inventory and baseline plans | Rust, C, Go, Node.js and Python expose checked operations. The preview of Declarative Onboarding and the result of its tasks are in Rust, C and Node.js. Ansible and Terraform expose onboarding entry points. |
| [blocking](../crates/control/src/blocking.rs) | Synchronous devices, views and checked transactions | Native SDKs use this facade for synchronous operations. |
| [clock](../crates/call/src/clock.rs) | Timestamps, deadlines and clock evidence | Checked plans and run records report clock evidence when available. |
| [credential](../crates/call/src/credential.rs) | Account credential callbacks and connection slots | Native SDKs expose credentials providers for checked connections. |
| [driver](../crates/control/src/lib.rs) | Native REST, tmsh, statistics and archive interfaces | Use the driver coverage table below to find each interface. |
| [field](../crates/adaptor/src/field.rs) | The value of a field, or the reason that the source gives none | Rust. The native bindings give the same errors. |
| [files](../crates/adaptor/src/files.rs) | Catalogue file areas and typed artefact operations | Native Rust devices expose the file transfer facet. |
| [inventory](../crates/adaptor/src/inventory.rs) | Projected pages and continuations over a pinned configuration observation | Rust assembles bounded REST captures into a shared snapshot for paged scans and relationship lookups. Native snapshot and continuation wrappers remain open. |
| [logs](../crates/adaptor/src/logs.rs) | Provisioned audit and LTM hints, bounded native line parsing and explicit stream gaps | Rust, C, C++, Go, Python and Node.js expose the reader. TypeScript declares the shared evidence types. Wasm decodes bytes supplied by a trusted host. |
| [application::declared](../crates/application/src/declared.rs) | Applications of the BIG-IP 21.1 Declarative API | All bindings can plan a change. All native bindings can also read the applications, check a plan and apply it. A write is possible only on 21.1.0.4, build 0.0.3. |
| [estate](../crates/orchestrator/src/estate.rs) | Topology, traffic allocation, virtual transactions and the journal interface | Swift, Kotlin and Ruby expose connected manifest previews. The parity inventory reports which bindings expose fixture rehearsal and which workflows have installed evidence. |
| [Estate transaction](../crates/control/src/blocking/estate.rs) | Durable stage prepare, decision, switch and recovery | Rust, the [C ABI](c/docs/index.md#coordinate-an-estate-stage) and Python expose stage transactions with optional DNS traffic paths. C++ and Go expose checked stages through the C ABI, including serving path definitions. Swift, Java and Kotlin expose checked stages for device participants. Swift also exposes DNS serving path declarations and preview evidence. Consult the parity inventory for runtime evidence and route limits. |
| [journal](../crates/journal/src/lib.rs) | Encrypted checkpoints, so that an interrupted transaction can continue | Only in Rust. |
| [estate::lifecycle](../crates/planner/src/lifecycle.rs) | Managed identity, observations, checked changes and fences | Plans use the identities and the observations. |
| [logout](../crates/drivers/rest/src/logout.rs) | A wait at the end of a program, until each closed REST session gave its login token back | Python does it at exit. Go has `native.LogOut`, and C has `bigip_logout_wait` and `bigip_logout_all`. In the other native bindings, the close of a connection gives the token back. |
| [managed](../crates/control/src/lib.rs) | Reads of managed fields and bounded projected REST collections | Rust, the [C ABI](c/docs/index.md#read-a-projected-rest-inventory), [C++](cpp/docs/read-a-snapshot.md#project-a-running-rest-collection), [Go](go/docs/read-a-snapshot.md#project-a-running-rest-collection), [Swift](swift/docs/core-workflow.md#project-a-running-rest-collection), [Java](java/docs/client.md#project-a-running-rest-collection), [Kotlin](kotlin/docs/core-workflow.md#project-a-running-rest-collection), [Python](python/docs/reference/adaptor/rest.md#project-a-running-rest-collection), [Node.js](js/typescript.md#project-a-running-rest-collection), [Ruby](ruby/docs/drivers.md#project-a-running-rest-collection) and [Tcl](tcl/docs/reference/libraries.md#project-a-running-rest-collection) expose bounded REST inventory. The browser package provides offline reads and planning, and currently requires a native host for live REST. |
| [model](../crates/control/src/model/mod.rs) | Typed keys and fields for BIG-IP objects | Native bindings use these types to read views and stage edits. |
| [LTM endpoint projection](../crates/adaptor/src/projection.rs) | Resolves pool member destinations from their address or linked node and their port | Shared by protocol views and drafts and the Rust object example. |
| [projection](../crates/adaptor/src/projection.rs) | Observations that do not depend on a driver, monitor policies and connection reads | All bindings can parse a monitor policy. All native bindings give observations, and you select the driver. |
| [Linked objects](../docs/design/object-model.md) | Linked objects, views and drafts | Python, Go and TypeScript have a class or type for each kind, with typed fields and links. |
| [ObservationSource](../crates/adaptor/src/projection.rs) | The interface through which a planner reads any source | Estate previews read sessions and archives through it. |
| [order](../crates/planner/src/order.rs) | Changes a draft to steps that are each valid when they run | Python and Go expose offline draft previews. |
| [profile](../crates/profiler/src/lib.rs) | Timing and connection statistics, log replay and bytecode with its source lines | All native bindings read rule timing and sample the two sides of live connections. All bindings decode saved timing responses. The binding protocol also has replay and bytecode disassembly. |
| [record](../crates/control/src/record.rs) | Shared types for evidence, identity and delivery in management records | Native SDKs project these records into language values. |
| [Report](../crates/call/src/report.rs) | An error and all its causes as one line | The error text of all bindings uses it. |
| [driver::rest::routes](../crates/drivers/rest/src/routes.rs) | v21 endpoint catalogue, route binding and inspection | All native bindings can inspect the routes in the catalogue with GET, HEAD and OPTIONS. |
| [secret](../crates/secrets/src/lib.rs) | Tokens, resolvers and agent maps | All native bindings have the same resolvers in their own language, and a driver and an adaptor that use them. A browser has the tokens and the map. |
| [stats](../crates/adaptor/src/stats.rs) | Statistics joined to objects in a configuration view, with diagnostics for rows that could not be joined or decoded | Rust, C, C++, Go, Java, Node.js JavaScript and TypeScript, Kotlin, Python, Ruby, Swift and Tcl expose the device statistics facet. WebAssembly joins saved tmstat segments to an offline view. |
| [status](../crates/adaptor/src/status.rs) | The state that a device gives for each object of a workload | Rust, C, Go and Python. |
| [transport::ssh](../crates/transports/ssh/src/lib.rs) | SSH and SFTP carrier | All native bindings can select the SSH carrier for reads. |
| [tls](../crates/adaptor/src/tls.rs) | Findings on certificates, SSL profiles and ciphers, from the view of a device or an archive | Rust, C, C++, Go, Python, Swift, Java, Kotlin, Ruby, Tcl, JavaScript, TypeScript and Wasm. |
| [transport](../crates/transports/core/src/lib.rs) | HTTPS transport, credentials and delivery status | The REST connection options of each native binding select the HTTPS transport. Each native binding also accepts a REST driver that you write. |
| [variable](../crates/adaptor/src/variable.rs) | A database variable in its own type, with its range, its default and its description | Rust and C. Node.js has `typedValue`, `typedDefault` and `permits` on `sys.Db`. The description is in Rust only. |

The [binding protocol](protocol/src/lib.rs) is a separate package that uses these modules. Its offline operations are available in every binding. Native hosts can also observe through live drivers.

## Driver coverage

| Driver | Native surface | Managed coverage |
| --- | --- | --- |
| iControl REST | V21 catalogue with GET, HEAD and OPTIONS inspection | General reads, with an explicit decoder for an object, a collection, a document or statistics. A managed observation of a rule gives its source. For a virtual server, it gives the destination, pool link and rules. For a pool, it gives all pages of members and the monitor policy. For a TCP monitor, it gives the interval and timeout. |
| tmsh | `list ltm rule`, `list ltm pool`, `list ltm virtual` and `list ltm monitor tcp`, through SSH or iControl REST | The same fields as iControl REST. A field is available only if the returned configuration can prove it. |
| tmctl | Statistics tables through an authorized shell | All native device facades can register tmctl in statistics driver order. |
| tmstat | Saved statistics segments merged in input order | Rust and WebAssembly join the merged rows to a configuration view. |
| SCF, UCS and QKView | Configuration sources from a snapshot | The same managed projection for supported objects. If the coverage of the snapshot is not complete, a missing object or field can be unknown. |

These four tmsh reads are the only ones that give managed objects. To read or change any
other component, use [`tmsh_read` and `tmsh_change`](protocol/docs/tmsh.md). They give the
text of tmsh and its settings, not managed objects. The manuals also list the other public
tmsh topics, and mark them as reference only.

The catalogue and OPTIONS describe the routes that a device declares. The
target release, its provisioned modules and the credentials control which
responses, roles and managed changes are available.

**Pool members and monitor policy over REST.** iControl REST can return the
members and the monitor policy of a pool in one observation. After it reads the
member pages, the adaptor reads the generation and the policy of the pool again.
If one of them changed, the result is unknown. This observation is read-only, and
you cannot use it to restore a pool.

**Pool members from text.** For tmsh and archives, the adaptor returns an empty
list of members only if the configuration includes `members { }`. If the member
block is missing or ambiguous, the result is unknown. A member with a name can
have an address that is not resolved.

[tmsh command reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/) ·
[Driver architecture](../docs/guides/managed-appliance.md)

## Native values

- **Rust** uses typed BIG-IP values, addresses, object paths and lifecycle
  values in the managed interfaces. For data without a type, the protocol
  functions return the native response document.
- **Python** has an [adaptor](python/docs/adaptor.md) with typed views and
  transactions, and `ipaddress` values for addresses. Each kind of the catalogue
  has a class with typed properties. A sync and an async form are available.
- **Go** has typed requests and results for all five offline operations. Loaded
  views give typed fields and linked objects, with `netip.Addr` values for
  addresses. Typed desired configurations make estate objects. Large
  counters use `uint64`. [Go API](go/docs/index.md)
- **TypeScript** has typed requests and results for all five offline operations.
  Convert a decimal counter from the profiler to `bigint` before you calculate
  with it. [TypeScript source](js/index.mts)
- **Tcl** has TclOO drivers and clients, which use a C extension and the shared
  Rust library. A loaded view gives TclOO objects with a method for each field. Estate, release and
  profile results are TclOO records. Collections are Tcl lists of handles, and
  dictionaries with names as keys. [Tcl API](tcl/docs/index.md)
- **C and C++** use the Rust parser for destinations. C returns the bytes of an
  address and a tag for the address family. C++ puts these in variants and
  optionals that own their data. [C API](c/docs/index.md) · [C++ API](cpp/docs/index.md)
- **Java** gives typed destinations as records. An IP address is an
  `InetAddress`, a name is an FQDN variant, and the folder, route domain and port
  are optional. It has loaded views, a typed class of each kind and
  raw calls of the REST and tmsh drivers. A view stays valid after the adaptor closes. [Java API](java/docs/index.md)
- **Ruby** has `IPAddr` endpoints, and loaded views with the REST, tmsh and
  archive drivers. It also has monitor policies, estate fixture results and
  preflight checks. [Ruby API](ruby/docs/index.md)
- **JavaScript** has loaded views, typed classes of each kind, estates, releases,
  timing, replay and REST routes. [JavaScript API](js/README.md)
- **WebAssembly** has typed functions for destinations, monitor policies and
  archives. [WebAssembly API](wasm/README.md)

## Native binding entry points

The browser binding exposes the offline RRD decoder through `decodeRrdHistory`.

| Versioned operation | Tcl | Go | Python |
| --- | --- | --- | --- |
| `endpoint_parse` | `Endpoint` | `model.ParseEndpoint` | `Endpoint.parse` |
| `application_plan` | `Application plan` | `application.PlanApplication` | `application.plan` |
| `estate_preview` | `Estate preview` | `estate.PreviewEstate` | `estate.preview` |
| `estate_preview_drivers` | `Estate preview_with_drivers` | `native.Drivers.PreviewEstate` | `estate.preview_with_drivers` |
| `estate_check_fixture` | `Estate check_deployment` with a `FixtureBackend` | `estate.CheckDeployment` with a `FixtureBackend` | `estate.check_deployment` with a `FixtureBackend` |
| `estate_deploy_fixture` | `Estate deploy` with a `FixtureBackend` | `estate.Deploy` with a `FixtureBackend` | `estate.deploy` with a `FixtureBackend` |
| `estate_rehearse` | `Estate rehearse` | `estate.RehearseEstate` | `estate.rehearse` |
| `object_draft` | Not available | `View.Draft` and the changes on `Draft` | `View.draft` and the changes on `Draft` |
| `monitor_policy` | `MonitorPolicy parse` | `model.ParseMonitorPolicy` | `model.parse_monitor_policy` |
| `profile_replay` | `Profiler replay` | `profile.ReplayProfile` | `profile.replay` |
| `profile_disassemble` | `Profiler disassemble` | `profile.DisassembleProfile` | `profile.disassemble` |
| `profile_timing_decode` | `Profiler parse_timing` | `profile.ParseRuleTiming` | `profile.parse_timing` |
| `profile_timing_sample` | `RestDriver sample_timing` | `native.RestDriver.SampleRuleTiming` | `profile.sample_timing` |
| `rrd_history_decode` | — | — | — |
| `rrd_history` | `RestDriver rrd_history` | `native.RestDriver.RRDHistory` through the C ABI | `rest.rrd_history` through PyO3 |
| `connection_sample` | `RestDriver sample_connections` | `native.RestDriver.SampleConnections` | `profile.connections.sample_connections` |
| `connection_lookup` | No typed entry point yet | No typed entry point yet | `profile.connections.lookup_connections` |
| `declared_plan` | `Application plan_declared` | `declared.PlanDeclared` | `declared.plan` |
| `declared_applications` | `RestDriver declared_applications` | `native.RestDriver.DeclaredApplications` | `declared.applications` |
| `declared_application` | `RestDriver declared_application` | `native.RestDriver.DeclaredApplication` | `declared.application` |
| `declared_check` | `RestDriver check_declared` | `native.RestDriver.CheckDeclared` | `declared.check` |
| `declared_compare` | `Application compare_declared` | `declared.CompareDeclared` | `declared.compare` |
| `declared_rehearse` | `Application rehearse_declared` | `declared.RehearseDeclared` | `declared.rehearse` |
| `document_read` | `as3::parse` and the other engines | `as3.Parse` and the other engines | `document.as3.parse` and the other engines |
| `secret_map` | `SecretMap` | `secret.ParseSecretMap` | `SecretMap.loads` |
| `secret_lookup` | `SecretMap lookup` | `SecretMap.Lookup` | `SecretMap.lookup` |
| `tmsh_read` | `TmshDriver read` | `native.TmshDriver.Read` | `tmsh.read` |
| `tmsh_tcp_connection` | `TmshDriver tcp_connection` | `native.TmshDriver` exact, owner-checked and listener reads through the C ABI | `adaptor.tcp` through PyO3 |
| `tmsh_tcp_receipt` | — | — | — |
| `tmsh_tls_listener_receipt` | `TmshDriver observe_tls_listener` | — | — |
| `tcp_evidence_review` | — | — | — |
| `tcp_evidence_verify` | — | — | — |
| `tls_listener_review` | — | — | — |
| `tls_listener_verify` | — | — | — |
| `tls_handshake_prepare` | — | — | — |
| `tls_handshake_review` | — | — | — |
| `tls_handshake_verify` | — | — | — |
| `http_probe_review` | — | — | — |
| `http_probe_verify` | — | — | — |
| `tls_verify_rollout` | `Adaptor verify_tls_rollout` | `native.VerifyTLSRollout` through the C ABI | `tls_rollout.verify_rollout` through PyO3 |
| `tmsh_change` | `TmshWriter` | `native.TmshWriter` | `tmsh.Writer` |
| `estate_secrets` | `Estate secrets` | `estate.EstateSecrets` | `estate.secrets` |
| `rest_bind` | `RestCatalogue request_target` | `rest.RESTRequestTarget` | `rest.request_target` |
| `rest_inspect` | `RestDriver route` with `get/head/options` | `native.RestDriver.Inspect` | `rest.Route` with `get/head/options` |
| `rest_inventory` | `RestDriver.inventory` | `native.RestDriver.Inventory` through the C ABI | `rest.inventory` through PyO3 |

A dash means that language has no wrapper for the exact protocol operation.
JavaScript uses the TCP receipt operations for review and verification of
connection evidence and the TLS listener operations for listener attribution.
The Node TLS handshake capture prepares the reviewed policy before opening
the connection and verifies the returned receipt. The browser HTTP probe
API reviews and verifies observations from a caller-supplied host. See the
[JavaScript driver and transport reference](js/README.md).

The table gives the shared binding protocol. For the layered Go SDK, use
`native.Open`, `Adaptor.Device` and `Device.Load`. A loaded view owns its
observations and their field evidence. The checked write path uses
`Device.Transaction` and the run APIs, including lookup by request ID in a
durable journal. See the [Go adaptor reference](go/docs/reference/adaptor/native.md).

Some core functions are available only in the Rust API:

- custom workers
- lifecycle and retirement functions
- artefact operations

A preflight on a connected device reports each qualification that the writer does
not have. Use the fixture target to run the apply and compensation paths.
