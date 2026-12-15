# BIG-IP API and driver coverage

[Language manuals](README.md) · [Management stack](../docs/guides/README.md) ·
[Rust API](../crates/bigip-control/docs/index.md) · [Binding protocol](protocol/docs/README.md) ·
[Estate previews and rehearsals](../docs/guides/estate-deployment.md)

A route or tmsh topic has three separate coverage levels. The driver can
identify and address it. The adaptor qualifies its response, types and
supported operations for the selected build and credentials. A language
binding then exposes that managed contract with native values. Check the
level you need before using an endpoint in an estate plan.

## Rust module reference

| Rust module | Role | Available through other bindings |
| --- | --- | --- |
| [api](../crates/bigip-device/src/api.rs) | Native iControl REST and response contracts | Python can use it through a connected managed adaptor. |
| [appliance](../crates/bigip-device/src/appliance.rs) | Device identity, snapshot reads and checked operations | Python, Go and Tcl expose managed object observations. |
| [application](../crates/bigip-orchestrator/src/application.rs) | Blue/green, canary and rollout state | All bindings can plan stages. Python also exposes the fixture rollout. |
| [archive](../crates/bigip-device/src/archive.rs) | Read-only SCF, UCS and QKView | Python exposes graph views. Python, Go and Tcl support archive-backed observations. |
| [estate](../crates/bigip-orchestrator/src/estate.rs) | Topology, traffic allocation, virtual transactions and the journal interface | Python, Go and Tcl can check and deploy an isolated fixture through the shared transaction, and preview or preflight connected writers. |
| [journal](../crates/bigip-journal/src/lib.rs) | Encrypted checkpoints, so that an interrupted transaction can resume | Rust-specific. |
| [lifecycle](../crates/bigip-model/src/lifecycle.rs) | Managed identity, observations, checked mutations and fencing | Planning exchanges identities and observations. Python has a managed observation API. |
| [load](../crates/bigip-device/src/load.rs) | Linked objects read from a device, with complete or partial coverage | Python and Go load linked objects and plan drafts. |
| [ltm](../crates/bigip-model/src/ltm.rs) | Which LTM fields are links, and to which kinds | Used inside the linked object API of Python and Go. |
| [managed](../crates/bigip-device/src/managed.rs) | Backend-neutral observations, monitor policies and connection reads | All bindings can parse a monitor policy. Python, Go and Tcl expose observations with selectable drivers. |
| [object](../docs/design/object-model.md) | Linked objects, views and drafts | Python and Go have their own native classes for these. |
| [objects](../crates/bigip-device/src/objects.rs) | Object kind to native CRUD route mapping | Rust-specific. |
| [observe](../crates/bigip-model/src/observe.rs) | The interface through which a planner reads any source | Estate previews read sessions and archives through it. |
| [order](../crates/bigip-model/src/order.rs) | Turns a draft into steps that are each valid when they run | Python and Go return the ordered steps of a draft. |
| [profile](../crates/bigip-profiler/src/lib.rs) | Timing and connection statistics, log replay and source-mapped bytecode | All native bindings read rule timing from a connected appliance. All native bindings sample both legs of live connections. All bindings decode saved timing responses. The binding protocol also supports capture replay and bytecode disassembly. |
| [routes](../crates/bigip-device/src/routes.rs) | Versioned endpoint catalogue, route binding and inspection | Rust, Tcl, Go and Python can inspect catalogued routes using GET, HEAD and OPTIONS. |
| [ssh](../crates/bigip-device/src/ssh.rs) | SSH and SFTP carrier | Python, Go and Tcl can select the SSH read carrier. |
| [transport](../crates/bigip-device/src/transport.rs) | HTTPS transport, credentials and delivery status | Python's REST connection options select the HTTPS transport. |

The [binding protocol](protocol/src/lib.rs) is a separate package above these modules. Its portable offline operations are available in every binding. Native hosts can also observe through live drivers.

## Driver coverage

| Driver | Native surface | Managed coverage |
| --- | --- | --- |
| iControl REST | V21 catalogue with GET, HEAD and OPTIONS inspection | General reads with an explicit decoder for object, collection, document or statistics results. Managed observation covers rule source, virtual destination, pool links and rule attachments, paged pool membership, pool monitor policy, and TCP monitor interval and timeout. The REST projections have scripted response tests. C, C++ and Java preserve status, repeated headers and bytes in loopback HTTPS tests. |
| tmsh | `list ltm rule`, `list ltm pool`, `list ltm virtual` and `list ltm monitor tcp` through SSH | Rule source, virtual destination, pool links and rule attachments, pool members and monitor policy, and TCP monitor fields where the returned configuration can establish them. Rust, Python, Go, Tcl, C, C++, Java, Ruby, JavaScript and TypeScript exercise all four commands over loopback SSH. |
| SCF, UCS and QKView | Configuration sources extracted from a snapshot | The same managed projection contract for supported objects. A missing object or field may be unknown when snapshot coverage is incomplete. |

The fixtures for all ten native SDKs read the same virtual server, pool, TCP
monitor and iRule through the REST tmsh carrier on loopback HTTPS. The native
manuals index the public tmsh topic catalogue and mark topics outside these
four managed reads as reference only.
The fixture checks the four exact read commands and the decoded topology.

Catalogue discovery and OPTIONS describe advertised routes. Qualified response
shapes, typed projections, roles and managed mutations depend on the target
release, provisioned modules and credentials.

iControl REST can return pool membership and monitor policy in one managed
observation. The adaptor rechecks the pool generation and policy after
reading the member pages. If either changed, the result is unknown. A
combined observation is read-only and carries no restore guarantee. All ten
native bindings exercise the members, policy mode, quorum, qualified monitor
paths and combined revision through a loopback HTTPS fixture. The browser
binding exercises the same result with SCF, UCS and QKView snapshots.

For tmsh and configuration archives, the managed adaptor returns an empty
pool member list when the configuration explicitly includes `members { }`.
Omitted or ambiguous member blocks remain unknown. A named member can have
an unresolved address.

[tmsh command reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/) ·
[Driver architecture](../docs/guides/managed-appliance.md)

### Catalogue requests over HTTPS

The Management wrappers workflow runs every catalogued GET, HEAD and OPTIONS
against a loopback HTTPS fixture using the Rust, C, C++, Java, Python, Tcl,
Go, Ruby, JavaScript and TypeScript SDKs. The browser package exercises
request-target encoding offline.
The fixture checks the verb, encoded path and query, authentication, returned
status, repeated headers and exact body bytes. Each SDK and runtime emits a
list of verified inventory keys in the workflow's `rest-https-coverage` artefact.
The bridge-backed SDKs run the audit in parallel on separate loopback ports,
with every catalogue case assigned to exactly one fixture client.

To rerun the Python audit from the checkout with the SDK installed:

```sh
python3 bindings/tests/test_rest_catalogue_https.py --out python-https.json -- \
  python3 bindings/python/tests/rest_catalogue_https.py
```

Pass each report to `tools/wrapper_coverage.py` or
`tools/build-wrapper-docs.py` with `--rest-https-requests`. The inventory
gate rejects missing, extra or duplicate request keys within each report.
The workflow also checks the runtime matrix before uploading the report set.
To audit an extracted `rest-https-coverage` artefact:

```bash
reports=()
for report in rest-https-coverage/*.json; do
  reports+=(--rest-https-requests "$report")
done
python3 tools/wrapper_coverage.py --require-rest-https-matrix "${reports[@]}"
```

The matrix identifies each required runtime. Other reports appear as
supplemental results. HTTPS reports verify
request and response handling with synthetic responses. The per-object
adaptor and workflow tests cover managed semantics separately.

## Completeness gate

Run `make coverage-goal REST_HTTPS_REPORTS="$(echo rest-https-coverage/*.json)"`
to check the native coverage register against the compiled Rust API and driver
catalogues, along with the required HTTPS reports. A covered item has a native
reference, an example and a fixture test. An unavailable driver operation
has a documented reason and a fixture test for that behaviour. An availability
record may name a whole driver family or specific inventory keys for one language.
The gate fails while any item lacks either record. Catalogue-only entries
remain gaps unless backed by an explicit record. The inventory table reports
covered, unavailable and unrecorded items for each language and API family.

## Read-only archive references

Each language manual indexes SCF, UCS and QKView and links to every
covered field. The examples open a saved snapshot, follow links between
objects and show the values the driver can establish. The coverage audit
checks that the individual archive references render.

## Offline REST request targets

The offline request-target fixtures check every v21 route template across the
language bindings, including browser WebAssembly. They compare each SDK's
output against an independently encoded path, including non-ASCII names and
route domains.
This result measures address encoding. HTTP methods, response contracts and
managed projections have their own coverage records.
[Fixture runner](tests/test_rest_catalogue.py)

## Native values

- **Rust** uses the typed BIG-IP model, addresses, object paths, and
  lifecycle values in the managed interfaces. Protocol escape hatches use
  native response documents.
- **Python** provides graph links, typed endpoint properties with
  `ipaddress`, and an [adaptor](python/docs/adaptor.md) with native driver
  options, managed identities, observation states and typed destinations.
- **Go** provides typed requests and results for all five offline
  operations. Bound managed objects expose linked pools, monitors and
  named members with `netip.Addr` endpoint values. Typed desired
  configurations compose estate objects. Large counters use `uint64`.
  [Go API](go/docs/index.md)
- **TypeScript** has typed requests and results for all five offline
  operations. Convert decimal profiler counters to `bigint` for arithmetic.
  [TypeScript declarations](js/index.d.mts)
- **Tcl** uses TclOO drivers and clients backed by a C extension and the
  shared Rust library. The adaptor returns linked TclOO objects, and estate,
  release and profiling results compose TclOO records. Collections use Tcl
  lists of handles and dictionaries keyed by names. [Tcl API](tcl/docs/index.md)
- **C and C++** expose the native Rust destination parser. C returns binary
  address bytes and a tagged address family. C++ wraps these in owned variants
  and optionals. [C API](c/docs/index.md) · [C++ API](cpp/docs/index.md)
- **Java** exposes typed destinations as records with `InetAddress` for IP
  literals, an FQDN variant for names, and optional folder, route domain, and
  port values. Its archive projections own their strings, unsigned numbers,
  lists and fields after the reader closes. [Java API](java/docs/index.md)
- **Ruby** uses `IPAddr` endpoints and linked managed objects with the SSH
  and archive drivers. It also exposes monitor policies, estate fixture
  results and preflight checks. [Ruby API](ruby/docs/index.md)
- **JavaScript and WebAssembly** have typed-value entry points for destinations
  and monitor policies. [JavaScript API](js/README.md) · [WebAssembly API](wasm/README.md)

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
| `object_view` | Not available yet | `Adaptor.Load` | `Adaptor.load` |
| `object_draft` | Not available yet | `View.Draft` and the changes on `Draft` | `View.draft` and the changes on `Draft` |
| `monitor_policy` | `Adaptor parse_monitor_policy` | `Client.ParseMonitorPolicy` | `adaptor.parse_monitor_policy` |
| `profile_replay` | `Profiler replay` | `Client.ReplayProfile` | `profile.replay` |
| `profile_disassemble` | `Profiler disassemble` | `Client.DisassembleProfile` | `profile.disassemble` |
| `profile_timing_decode` | `Profiler parse_timing` | `Client.ParseRuleTiming` | `profile.parse_timing` |
| `profile_timing_sample` | `Rule sample_timing` | `Rule.SampleTiming` | `ManagedRule.sample_timing` through the native session |
| `connection_sample` | `Adaptor sample_connections` | `Adaptor.SampleConnections` | `Adaptor.sample_connections` through the native session |
| `rest_bind` | `RestCatalogue request_target` | `Client.RESTRequestTarget` | `rest.request_target` |
| `rest_inspect` | `Adaptor route` with `get/head/options` | `Client.InspectREST` | `Adaptor.rest[route].get/head/options` and `estate.inspect_rest` |

The table covers the shared binding protocol. The Rust API also exposes
durable journal recovery, custom workers, connection statistics,
lifecycle and retirement primitives, and artefact operations. Those
surfaces still need native binding APIs. The Python object reference
distinguishes qualified properties from identity-only kinds. Connected
deployment preflight reports missing writer qualifications and the
fixture target exercises the apply and compensation paths.
