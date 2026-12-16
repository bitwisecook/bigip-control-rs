# BIG-IP API and driver coverage

[Language manuals](README.md) · [Management stack](../docs/guides/README.md) ·
[Rust API](../crates/bigip-control/docs/index.md) · [Binding protocol](protocol/docs/README.md) ·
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
| [api](../crates/bigip-device/src/api.rs) | iControl REST operations and the contracts for responses | Python can use it through a connected managed adaptor. |
| [appliance](../crates/bigip-device/src/appliance.rs) | Device identity, snapshot reads and checked operations | All native bindings give observations of managed objects. |
| [application](../crates/bigip-orchestrator/src/application.rs) | Blue/green and canary stages, and the state of a rollout | All bindings can plan stages. Python also supplies the fixture rollout. |
| [archive](../crates/bigip-device/src/archive.rs) | Read-only SCF, UCS and QKView | Python gives graph views. All bindings give observations from an archive. |
| [backup](../crates/bigip-device/src/backup.rs) | Saves the configuration of a device as a UCS archive on this computer | Only in Rust. |
| [declared](../crates/bigip-device/src/declared.rs) | Applications of the BIG-IP 21.1 Declarative API | All bindings can plan a change. All native bindings can also read the applications, check a plan and apply it. A write is possible only on 21.1.0.4, build 0.0.3. |
| [estate](../crates/bigip-orchestrator/src/estate.rs) | Topology, traffic allocation, virtual transactions and the journal interface | All native bindings can do a check and a rehearsal on an isolated fixture with the shared transaction. All except Ruby can do a preview with connected readers. Python, Go, Tcl, JavaScript and TypeScript can also do a preflight with connected writers. |
| [journal](../crates/bigip-journal/src/lib.rs) | Encrypted checkpoints, so that an interrupted transaction can continue | Only in Rust. |
| [lifecycle](../crates/bigip-model/src/lifecycle.rs) | Managed identity, observations, checked changes and fences | Plans use the identities and the observations. Python has a managed observation API. |
| [load](../crates/bigip-device/src/load.rs) | Linked objects from a device, with complete or partial coverage | Python and Go load linked objects and plan drafts. |
| [ltm](../crates/bigip-model/src/ltm.rs) | Which LTM fields are links, and to which kinds | The linked object API of Python and Go uses it. |
| [managed](../crates/bigip-device/src/managed.rs) | Observations that do not depend on a driver, monitor policies and connection reads | All bindings can parse a monitor policy. All native bindings give observations, and you select the driver. |
| [object](../docs/design/object-model.md) | Linked objects, views and drafts | Python and Go have native classes for these. |
| [objects](../crates/bigip-device/src/objects.rs) | The native create, read, update and delete route for each kind of object | Only in Rust. |
| [observe](../crates/bigip-model/src/observe.rs) | The interface through which a planner reads any source | Estate previews read sessions and archives through it. |
| [order](../crates/bigip-model/src/order.rs) | Changes a draft to steps that are each valid when they run | Python and Go return the ordered steps of a draft. |
| [profile](../crates/bigip-profiler/src/lib.rs) | Timing and connection statistics, log replay and bytecode with its source lines | All native bindings read rule timing and sample the two sides of live connections. All bindings decode saved timing responses. The binding protocol also has replay and bytecode disassembly. |
| [Report](../crates/bigip-model/src/report.rs) | An error and all its causes as one line | The error text of all bindings uses it. |
| [routes](../crates/bigip-device/src/routes.rs) | Catalogue of endpoints for each version, route binding and inspection | All native bindings can inspect the routes in the catalogue with GET, HEAD and OPTIONS. |
| [secret](../crates/bigip-secrets/src/lib.rs) | Tokens, resolvers, the map of an agent, and the write of a secret | All native bindings have the same resolvers in their own language, and a driver and an adaptor that use them. A browser has the tokens and the map. |
| [ssh](../crates/bigip-device/src/ssh.rs) | SSH and SFTP carrier | All native bindings can select the SSH carrier for reads. |
| [tls](../crates/bigip-device/src/tls.rs) | Certificates, SSL profiles and ciphers, from a device or an archive | Only in Rust. |
| [transport](../crates/bigip-device/src/transport.rs) | HTTPS transport, credentials and delivery status | The REST connection options of each native binding select the HTTPS transport. Each native binding also accepts a REST driver that you write. |

The [binding protocol](protocol/src/lib.rs) is a separate package that uses these modules. Its offline operations are available in every binding. Native hosts can also observe through live drivers.

## Driver coverage

| Driver | Native surface | Managed coverage |
| --- | --- | --- |
| iControl REST | V21 catalogue with GET, HEAD and OPTIONS inspection | General reads, with an explicit decoder for an object, a collection, a document or statistics. A managed observation of a rule gives its source. For a virtual server, it gives the destination, pool link and rules. For a pool, it gives all pages of members and the monitor policy. For a TCP monitor, it gives the interval and timeout. |
| tmsh | `list ltm rule`, `list ltm pool`, `list ltm virtual` and `list ltm monitor tcp`, through SSH or iControl REST | The same fields as iControl REST. A field is available only if the returned configuration can prove it. |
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
- **Python** has graph links, typed endpoint properties with `ipaddress`, and an
  [adaptor](python/docs/adaptor.md). The adaptor gives driver options, managed
  identities, observation states and typed destinations.
- **Go** has typed requests and results for all five offline operations. Managed
  objects give linked pools, monitors and named members, with `netip.Addr`
  values for endpoints. Typed desired configurations make estate objects. Large
  counters use `uint64`. [Go API](go/docs/index.md)
- **TypeScript** has typed requests and results for all five offline operations.
  Convert a decimal counter from the profiler to `bigint` before you calculate
  with it. [TypeScript declarations](js/index.d.mts)
- **Tcl** has TclOO drivers and clients, which use a C extension and the shared
  Rust library. The adaptor returns linked TclOO objects. Estate, release and
  profile results are TclOO records. Collections are Tcl lists of handles, and
  dictionaries with names as keys. [Tcl API](tcl/docs/index.md)
- **C and C++** use the Rust parser for destinations. C returns the bytes of an
  address and a tag for the address family. C++ puts these in variants and
  optionals that own their data. [C API](c/docs/index.md) · [C++ API](cpp/docs/index.md)
- **Java** gives typed destinations as records. An IP address is an
  `InetAddress`, a name is an FQDN variant, and the folder, route domain and port
  are optional. Results from an archive own their strings, numbers, lists and
  fields, so they stay valid after you close the reader. [Java API](java/docs/index.md)
- **Ruby** has `IPAddr` endpoints, and linked managed objects with the SSH and
  archive drivers. It also has monitor policies, estate fixture results and
  preflight checks. [Ruby API](ruby/docs/index.md)
- **JavaScript** has classes for managed objects, archives, estates, releases,
  timing, replay and REST routes. [JavaScript API](js/README.md)
- **WebAssembly** has typed functions for destinations, monitor policies and
  archives. [WebAssembly API](wasm/README.md)

## Native binding entry points

| Versioned operation | Tcl | Go | Python |
| --- | --- | --- | --- |
| `endpoint_parse` | `Endpoint` | `ParseEndpoint` | `Endpoint.parse` |
| `application_plan` | `Application plan` | `Client.PlanApplication` | `application.plan` |
| `estate_preview` | `Estate preview` | `Client.PreviewEstate` | `estate.preview` |
| `estate_preview_drivers` | `Estate preview_with_drivers` | `Client.PreviewEstateWithDrivers` | `estate.preview_with_drivers` |
| `estate_check_deployment` | `Estate check_deployment` | `Client.CheckDeployment` | `estate.check_deployment` |
| `estate_deploy` | `Estate deploy` | `Client.Deploy` | `estate.deploy` |
| `estate_check_fixture` | `Estate check_deployment` with a `FixtureBackend` | `Client.CheckDeployment` with a `FixtureBackend` | `estate.check_deployment` with a `FixtureBackend` |
| `estate_deploy_fixture` | `Estate deploy` with a `FixtureBackend` | `Client.Deploy` with a `FixtureBackend` | `estate.deploy` with a `FixtureBackend` |
| `estate_rehearse` | `Estate rehearse` | `Client.RehearseEstate` | `estate.rehearse` |
| `managed_observe` | `Adaptor observe` | `Client.Observe` | `Adaptor.observe` and managed object properties |
| `object_view` | Not available | `Adaptor.Load` | `Adaptor.load` |
| `object_draft` | Not available | `View.Draft` and the changes on `Draft` | `View.draft` and the changes on `Draft` |
| `monitor_policy` | `Adaptor parse_monitor_policy` | `Client.ParseMonitorPolicy` | `adaptor.parse_monitor_policy` |
| `profile_replay` | `Profiler replay` | `Client.ReplayProfile` | `profile.replay` |
| `profile_disassemble` | `Profiler disassemble` | `Client.DisassembleProfile` | `profile.disassemble` |
| `profile_timing_decode` | `Profiler parse_timing` | `Client.ParseRuleTiming` | `profile.parse_timing` |
| `profile_timing_sample` | `Rule sample_timing` | `Rule.SampleTiming` | `ManagedRule.sample_timing` through the native session |
| `connection_sample` | `Adaptor sample_connections` | `Adaptor.SampleConnections` | `Adaptor.sample_connections` through the native session |
| `declared_plan` | `Application plan_declared` | `Client.PlanDeclared` | `declared.plan` |
| `declared_applications` | `Adaptor declared_applications` | `Adaptor.DeclaredApplications` | `Adaptor.declared_applications` through the native session |
| `declared_application` | `Adaptor declared_application` | `Adaptor.DeclaredApplication` | `Adaptor.declared_application` through the native session |
| `declared_check` | `Adaptor check_declared` | `Adaptor.CheckDeclared` | `Adaptor.check_declared` through the native session |
| `declared_apply` | `Adaptor apply_declared` | `Adaptor.ApplyDeclared` | `Adaptor.apply_declared` |
| `declared_compare` | `Application compare_declared` | `Client.CompareDeclared` | `declared.compare` |
| `declared_rehearse` | `Application rehearse_declared` | `Client.RehearseDeclared` | `declared.rehearse` |
| `secret_map` | `SecretMap` | `Client.ParseSecretMap` | `SecretMap.loads` |
| `secret_lookup` | `SecretMap lookup` | `SecretMap.Lookup` | `SecretMap.lookup` |
| `secret_write` | `Adaptor write_secret` | `Adaptor.WriteSecret` | `Adaptor.write_secret` |
| `tmsh_read` | `Adaptor tmsh` | `Adaptor.Tmsh` | `Adaptor.tmsh` |
| `tmsh_change` | `Adaptor tmsh_run`, `tmsh_transaction`, `tmsh_merge` and `tmsh_edit` | `Adaptor.TmshWriter` | `tmsh.Writer` |
| `estate_secrets` | `Estate secrets` | `Client.EstateSecrets` | `estate.secrets` |
| `rest_bind` | `RestCatalogue request_target` | `Client.RESTRequestTarget` | `rest.request_target` |
| `rest_inspect` | `Adaptor route` with `get/head/options` | `Client.InspectREST` | `Adaptor.rest[route].get/head/options` and `estate.inspect_rest` |

The table gives the shared binding protocol. Some functions are available only
in the Rust API:

- recovery from the durable journal
- custom workers
- lifecycle and retirement functions
- artefact operations

The Python object reference shows which kinds have qualified properties and which
kinds have only an identity. A preflight on a connected device reports each
qualification that the writer does not have. Use the fixture target to run the
apply and compensation paths.
