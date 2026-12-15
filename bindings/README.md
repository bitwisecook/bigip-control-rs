# BIG-IP language bindings

[Build and install the wrapper packages](../docs/build-wrappers.md) ·
[API and driver coverage](coverage.md)

These clients share version 1 of the offline BIG-IP API. The native process
clients run `bigip-control-bridge binding`, which reads one UTF-8 JSON request from stdin
and writes one JSON response. [Build the bridge](../docs/build-wrappers.md#build-from-source) for the
process clients. Rust, Python and Tcl invoke the same operations in-process, and
the browser runs them in WebAssembly.

Start with the [runnable SDK examples by layer and language](examples.md).
Each manual links to its public reference, including individual objects and
member anchors where the binding exposes them. See the
[native documentation builds](../docs/native-tools.md) for the language tools.

| Language | Rendered manual | Documentation source | Runnable example |
| --- | --- | --- | --- |
| Rust | [Rust binding](../crates/bigip-control/docs/index.md) | [Rustdoc](../crates/bigip-control/src/bindings.rs) | [Example](examples.md#rust) |
| Python | [Python binding](python/docs/api/index.rst) | [Sphinx](https://github.com/bitwisecook/bigip-control-rs/blob/main/bindings/python/docs/api/index.rst) | [Example](examples.md#python) |
| Go | [Go binding](go/doc.go) | [Package documentation](https://github.com/bitwisecook/bigip-control-rs/blob/main/bindings/go/doc.go) | [Example](examples.md#go) |
| C | [C binding](c/docs/index.md) | [Doxygen](c/manual.dox) | [Example](examples.md#c-c11) |
| C++ | [C++ binding](cpp/docs/index.md) | [Doxygen](cpp/manual.dox) | [Example](examples.md#c-c17) |
| Tcl | [Tcl binding](tcl/bigip.man) | [doctools](https://github.com/bitwisecook/bigip-control-rs/blob/main/bindings/tcl/bigip.man) | [Example](examples.md#tcl) |
| Ruby | [Ruby binding](ruby/docs/index.md) | [RDoc](ruby/README.rdoc) | [Example](examples.md#ruby) |
| Java | [Java binding](java/docs/index.md) | [Javadoc](java/src/io/github/bitwisecook/bigip/package-info.java) | [Example](examples.md#java) |
| JavaScript | [Node.js guide](js/README.md) | | [Example](examples.md#javascript) |
| TypeScript | [TypeScript guide](js/typescript.md) | [TSDoc declarations](js/index.d.mts) | [Example](examples.md#typescript) |
| WebAssembly | [Browser manual](wasm/README.md) | | [Example](examples.md#webassembly) |

## Management stack

Read the [layer manuals](../docs/guides/README.md) for transport, REST, managed
appliance operations, the typed model and archives, object lifecycle,
estate orchestration, traffic allocation, profiling and host integration.
Each layer links to its reference, examples, and qualification limits.
Use the [F5 iControl REST reference](https://clouddocs.f5.com/api/icontrol-rest/)
and [F5 tmsh reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/)
for vendor documentation. The [REST catalogue](../reference/tcl/rest/index.html) links to method examples and resource properties.

## Requests and responses

The [protocol reference](protocol/docs/README.md) gives the input,
result and error contract for each operation.

| Operation | Use |
| --- | --- |
| [monitor_policy](protocol/docs/monitor-policy.md) | Interpret a native monitor expression. |
| [estate_preview](protocol/docs/estate-preview.md) | Compare an estate manifest to observed configuration. |
| [application_plan](protocol/docs/application-plan.md) | Plan blue/green or canary stages and their traffic allocations. |
| [profile_replay](protocol/docs/profile-replay.md) | Replay captured profiler records and count stacks. |
| [profile_disassemble](protocol/docs/profile-disassemble.md) | Decode instructions, branch targets and source ranges. |
| [profile_timing_decode](protocol/docs/profile-timing.md) | Decode saved event timing counters. |
| [profile_timing_sample](protocol/docs/profile-timing.md#sample-connected-timing) | Read event timing and verify the appliance identity. |

See the [estate fixture](../fixtures/estate/checkout-estate.json)
and [release fixture](../fixtures/estate/checkout-two-site-release.json).
Disassembly accepts the same document as `f5-query profile disassemble`.
Counters use decimal strings to preserve large counts in JSON.

Saved data can be decoded offline. Connected reads use the native managed
API. Python also provides a typed graph and fixture rollout. The standalone
bridge takes connection options per request.


## Rust dependency source

The wrappers use the Rust management API in this repository.
Run `bash tools/sync-bigip-conf-tree-rs.sh` from the repository root to fetch
the [configuration revision](../bigip-conf-tree-rs.rev) and its configuration tree.
Native Git checks out those dependencies as siblings of this checkout.
