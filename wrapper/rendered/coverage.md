# BIG-IP API and driver coverage

[Language manuals](../README.md) · [Management stack](../layers/README.md) ·
[Rust API](rust.md) · [Binding protocol](protocol/README.md) ·
[Estate previews and rehearsals](../layers/estate-deployment.md)

A route or tmsh topic has three separate coverage levels. The driver can
identify and address it. The adaptor qualifies its response, types and
supported operations for the selected build and credentials. A language
binding then exposes that managed contract with native values. Check the
level you need before using an endpoint in an estate plan.

## Rust module reference

| Rust module | Role | Available through other bindings |
| --- | --- | --- |
| [api](../../rust/tcl-bigip-rest/src/api.rs) | Native iControl REST and response contracts | Python can use it through a connected managed adaptor. |
| [appliance](../../rust/tcl-bigip-rest/src/appliance.rs) | Device identity, snapshot reads and checked operations | Python, Go and Tcl expose managed object observations. |
| [application](../../rust/tcl-bigip-rest/src/application.rs) | Blue/green, canary and rollout state | All bindings can plan stages. Python also exposes the fixture rollout. |
| [archive](../../rust/tcl-bigip-rest/src/archive.rs) | Read-only SCF, UCS and QKView | Python exposes graph views. Python, Go and Tcl support archive-backed observations. |
| [bindings](../../rust/tcl-bigip-rest/src/bindings.rs) | Versioned protocol | The portable offline operations are available in every binding. Native hosts can also observe through live drivers. |
| [estate](../../rust/tcl-bigip-rest/src/estate.rs) | Topology, traffic allocation, virtual transactions and journalling | Python, Go and Tcl can preview with drivers and rehearse the shared transaction, including compensation. |
| [lifecycle](../../rust/tcl-bigip-rest/src/lifecycle.rs) | Managed identity, observations, checked mutations and fencing | Planning exchanges identities and observations. Python has a managed observation API. |
| [managed](../../rust/tcl-bigip-rest/src/managed.rs) | Backend-neutral observations, monitor policies and connection reads | All bindings can parse a monitor policy. Python, Go and Tcl expose observations with selectable drivers. |
| [objects](../../rust/tcl-bigip-rest/src/objects.rs) | Object kind to native CRUD route mapping | Rust-specific. |
| [profile](../../rust/tcl-bigip-rest/src/profile.rs) | Timing and connection statistics, log replay and source-mapped bytecode | All bindings can replay captures and disassemble bytecode. Native timing and connection statistics are Rust-specific. |
| [routes](../../rust/tcl-bigip-rest/src/routes.rs) | Versioned endpoint catalogue, route binding and inspection | The [catalogue](../../rust/tcl-bigip-rest/data/v21-routes.json) is readable as JSON. Rust, Tcl, Go and Python can inspect catalogued routes using GET, HEAD and OPTIONS. |
| [ssh](../../rust/tcl-bigip-rest/src/ssh.rs) | SSH and SFTP carrier | Python, Go and Tcl can select the SSH read carrier. |
| [transport](../../rust/tcl-bigip-rest/src/transport.rs) | HTTPS transport, credentials and delivery evidence | Python's REST connection options select the HTTPS transport. |

## Driver coverage

| Driver | Native surface | Managed coverage |
| --- | --- | --- |
| iControl REST | [V21 catalogue](../../rust/tcl-bigip-rest/data/v21-routes.json), with GET, HEAD and OPTIONS inspection | General reads with an explicit decoder for object, collection, document or statistics results. Managed observation covers rule source, virtual destination, pool links and rule attachments, pool monitor policy, and TCP monitor interval and timeout. The new REST projections have scripted response tests. |
| tmsh | `list ltm rule`, `list ltm pool`, `list ltm virtual` and `list ltm monitor tcp` through SSH | Rule source, virtual destination, pool links and rule attachments, pool members and monitor policy, and TCP monitor fields where the returned configuration can establish them. |
| SCF, UCS and QKView | Configuration sources extracted from a snapshot | The same managed projection contract for supported objects. A missing object or field may be unknown when snapshot coverage is incomplete. |

Catalogue discovery and OPTIONS describe advertised routes. Qualified response
shapes, typed projections, roles, and managed mutations require evidence for
each supported combination. The
[tmsh evidence catalogue](https://github.com/bitwisecook/bigip-catalog/tree/main/bindings/bigip/tmsh)
contains the broader command reference. [Driver architecture](../layers/managed-appliance.md)

## Native values

- **Rust** uses the typed BIG-IP model, addresses, object paths, and
  lifecycle values in the managed interfaces. Protocol escape hatches use
  native response documents.
- **Python** provides graph links, typed endpoint properties with
  `ipaddress`, and an [adaptor](python/adaptor.md) with native driver
  options, managed identities, observation states and typed destinations.
- **Go** provides typed requests and results for all five offline
  operations. Large counters are native `uint64` values. Kind-specific
  configuration payloads use `json.RawMessage`. [Go API](go.md)
- **TypeScript** has typed requests and results for all five offline
  operations. Convert decimal profiler counters to `bigint` for arithmetic.
  [TypeScript declarations](../js/index.d.mts)
- **Tcl** provides named commands with native dictionary and list
  inputs and results for all five offline operations. Object-kind-specific
  values can be supplied as JSON fragments. [Tcl API](tcl.md#typed-operations)
- **C, C++, Java, JavaScript, Ruby and WebAssembly** have a versioned
  request interface. Their manuals document the protocol and its value shapes.
  They currently use strings or JSON representations for managed objects.

## Completing coverage

Use the versioned route or topic inventory to check driver entry points.
Qualify common fields and operations in the Rust adaptor, then test each
language's native inputs, return values and documented examples against the
same recorded fixtures. A backend can report an unsupported or unqualified
operation without changing the caller's managed API.
