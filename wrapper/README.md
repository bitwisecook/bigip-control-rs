# BIG-IP language bindings

[Build and install the wrapper packages](../docs/build-wrappers.md) ·
[API and driver coverage](rendered/coverage.md)

These clients share version 1 of the offline BIG-IP API. The native process
clients run `bigip-control-bridge binding`, which reads one UTF-8 JSON request from stdin
and writes one JSON response. [Build the bridge](../docs/build-wrappers.md#build-from-source) for the
process clients. Rust, Python and Tcl invoke the same operations in-process, and
the browser runs them in WebAssembly.

Start with the [runnable SDK examples by layer and language](examples/README.md).
Each manual links to its public reference, including individual objects and
member anchors where the binding exposes them. See the
[native documentation builds](rendered/native-tools.md) for the language tools.

| Language | Rendered manual | Documentation source | Runnable example |
| --- | --- | --- | --- |
| Rust | [Rust binding](rendered/rust.md) | [Rustdoc](../rust/tcl-bigip-rest/src/bindings.rs) | [Example](examples/README.md#rust) |
| Python | [Python binding](python/docs/index.rst) | [Sphinx](https://github.com/bitwisecook/bigip-control-rs/blob/main/wrapper/python/docs/index.rst) | [Example](examples/README.md#python) |
| Go | [Go binding](go/doc.go) | [Package documentation](https://github.com/bitwisecook/bigip-control-rs/blob/main/wrapper/go/doc.go) | [Example](examples/README.md#go) |
| C | [C binding](rendered/c.md) | [Doxygen](c/manual.dox) | [Example](examples/README.md#c-c11) |
| C++ | [C++ binding](rendered/cpp.md) | [Doxygen](cpp/manual.dox) | [Example](examples/README.md#c-c17) |
| Tcl | [Tcl binding](tcl/bigip.man) | [doctools](https://github.com/bitwisecook/bigip-control-rs/blob/main/wrapper/tcl/bigip.man) | [Example](examples/README.md#tcl) |
| Ruby | [Ruby binding](rendered/ruby.md) | [RDoc](ruby/README.rdoc) | [Example](examples/README.md#ruby) |
| Java | [Java binding](rendered/java.md) | [Javadoc](java/src/org/tcllsp/bigip/package-info.java) | [Example](examples/README.md#java) |
| JavaScript | [Node.js guide](js/README.md) | | [Example](examples/README.md#javascript) |
| TypeScript | [TypeScript guide](js/typescript.md) | [TSDoc declarations](js/index.d.mts) | [Example](examples/README.md#typescript) |
| WebAssembly | [Browser manual](wasm/README.md) | | [Example](examples/README.md#webassembly) |

## Management stack

Read the [layer manuals](layers/README.md) for transport, REST, managed
appliance operations, the typed model and archives, object lifecycle,
estate orchestration, traffic allocation, profiling and host integration.
Each layer links to its reference, examples, and qualification limits.
Use the [F5 iControl REST reference](https://clouddocs.f5.com/api/icontrol-rest/)
and [F5 tmsh reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/)
for vendor documentation. The [REST catalogue](rendered/tcl-reference/rest/index.html) links to method examples and resource properties.

## Requests and responses

The [protocol reference](rendered/protocol/README.md) gives the input,
result and error contract for each operation.

| Operation | Use |
| --- | --- |
| [monitor_policy](rendered/protocol/monitor-policy.md) | Interpret a native monitor expression. |
| [estate_preview](rendered/protocol/estate-preview.md) | Compare an estate manifest to observed configuration. |
| [application_plan](rendered/protocol/application-plan.md) | Plan blue/green or canary stages and their traffic allocations. |
| [profile_replay](rendered/protocol/profile-replay.md) | Replay captured profiler records and count stacks. |
| [profile_disassemble](rendered/protocol/profile-disassemble.md) | Decode instructions, branch targets and source ranges. |
| [profile_timing_decode](rendered/protocol/profile-timing.md) | Decode saved event timing counters. |
| [profile_timing_sample](rendered/protocol/profile-timing.md#sample-connected-timing) | Read event timing and verify the appliance identity. |

See the [estate fixture](../docs/design/f5/examples/checkout-estate.json)
and [release fixture](../docs/design/f5/examples/checkout-two-site-release.json).
Disassembly accepts the same document as `f5-query profile disassemble`.
Counters use decimal strings to preserve large counts in JSON.

Saved data can be decoded offline. Connected reads use the native managed
API. Python also provides a typed graph and fixture rollout. The standalone
bridge takes connection options per request.


## Rust dependency source

The wrappers use the Rust management API in this repository.
Run `bash scripts/dev/sync-bigip-conf-rs.sh` from the repository root to fetch
the [configuration revision](../bigip-conf-rs.rev) and its configuration tree.
Native Git checks out those dependencies as siblings of this checkout.
