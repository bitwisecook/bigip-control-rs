# BIG-IP language bindings

[Build and install the binding packages](../docs/build-bindings.md) ·
[API and driver coverage](coverage.md) ·
[Architecture diagrams and timelines](../docs/guides/README.md#find-a-diagram-by-task) ·
[Architecture and design](../docs/design/layers.md) ·
[Device onboarding](../docs/design/device-onboarding.md) ·
[Project plan](../docs/plan.md)

These clients share version 1 of the offline BIG-IP API.

- Rust, Python, Ruby, Tcl, JavaScript and TypeScript run the operations in their own
  process. The typed API of C, C++ and Java also runs in process.
- The browser runs them in WebAssembly.
- Go, and the raw clients of C, C++ and Java, start
  `bigip-control-bridge binding`. This program reads one UTF-8 JSON request from
  stdin and writes one JSON response.
  [Build the bridge](../docs/build-bindings.md#build-from-source) for these clients.
- With a driver that you write, Go runs the operations on a device in its own process,
  with a [native module](../docs/build-bindings.md#native-modules-for-your-own-driver).

Start with the [SDK examples by layer and language](examples.md), which you can
run. Each manual links to its public reference. The
[native documentation builds](../docs/native-tools.md) page gives the tools for
each language.
Use the [shared workflow guide](../docs/guides/binding-workflows.md) to find the
design, diagram and example inputs behind each language manual.
Find [error handling and recovery for your language](../docs/design/errors.md#error-handling-by-language).

Open your guide for setup, then choose the saved listener or checkout exercise.
These exercises use saved configuration and local fixtures. Use the
[device onboarding checks](../docs/design/device-onboarding.md#check-the-local-configuration-gate)
and [checkout readiness checks](../docs/design/checkout-workload.md#preview-and-prepare)
before planning a connected run.

| Language | Manual | Documentation source | Examples | Getting Started |
| --- | --- | --- | --- | --- |
| Rust | [Rust binding](../crates/control/docs/index.md) | [Rustdoc](../crates/control/src/lib.rs) | [Example](examples.md#rust) | [Guide](../crates/control/docs/getting-started.md) · [Saved listener](../crates/control/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](../crates/control/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| Python | [Python binding](python/docs/api/index.rst) | [Sphinx](https://github.com/bitwisecook/bigip-control-rs/blob/main/bindings/python/docs/api/index.rst) | [Example](examples.md#python) | [Guide](python/docs/getting-started.md) · [Saved listener](python/docs/getting-started.md#read-a-listener-and-check-its-tls-reference) · [Checkout rehearsal](python/docs/getting-started.md#rehearse-an-application-across-ltm-and-dns) |
| Go | [Go binding](go/doc.go) | [Package documentation](https://github.com/bitwisecook/bigip-control-rs/blob/main/bindings/go/doc.go) | [Example](examples.md#go) | [Guide](go/docs/getting-started.md) · [Saved listener](go/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](go/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| C | [C binding](c/docs/index.md) | [Doxygen](c/manual.dox) | [Example](examples.md#c-c11) | [Guide](c/docs/getting-started.md) · [Saved listener](c/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](c/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| C++ | [C++ binding](cpp/docs/index.md) | [Doxygen](cpp/manual.dox) | [Example](examples.md#c-c17) | [Guide](cpp/docs/getting-started.md) · [Saved listener](cpp/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](cpp/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| Tcl | [Tcl binding](tcl/bigip.man) | [doctools](https://github.com/bitwisecook/bigip-control-rs/blob/main/bindings/tcl/bigip.man) | [Example](examples.md#tcl) | [Guide](tcl/docs/getting-started.md) · [Saved listener](tcl/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](tcl/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| Ruby | [Ruby binding](ruby/docs/index.md) | [RDoc](ruby/README.rdoc) | [Example](examples.md#ruby) | [Guide](ruby/docs/getting-started.md) · [Saved listener](ruby/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](ruby/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| Java | [Java binding](java/docs/index.md) | [Javadoc](java/src/io/github/bitwisecook/bigip/package-info.java) | [Example](examples.md#java) | [Guide](java/docs/getting-started.md) · [Saved listener](java/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](java/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| JavaScript | [Node.js guide](js/README.md) | | [Example](examples.md#javascript) | [Guide](js/docs/getting-started.md) · [Saved listener](js/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](js/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| TypeScript | [TypeScript guide](js/typescript.md) | [TypeScript source](js/index.mts) | [Example](examples.md#typescript) | [Guide](js/docs/getting-started.md) · [Saved listener](js/docs/getting-started.md#read-a-saved-listener-and-tls-association) · [Checkout rehearsal](js/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| WebAssembly | [Browser manual](wasm/README.md) | | [Example](examples.md#webassembly) | [Guide](wasm/docs/getting-started.md) · [Saved listener](wasm/docs/getting-started.md#read-a-saved-listener-and-its-pool) · [Checkout rehearsal](wasm/docs/getting-started.md#rehearse-checkout-publication-and-rollback) |
| Swift | [Swift binding](swift/README.md) | | [Consumer](swift/Examples/Consumer/Sources/Consumer/main.swift) | [Guide](../docs/guides/swift-kotlin-getting-started.md) · [Saved listener](../docs/guides/swift-kotlin-getting-started.md#follow-the-listeners-tls-configuration) · [Checkout plan](../docs/guides/swift-kotlin-getting-started.md#plan-a-deployment-across-ha-and-dns) |
| Kotlin | [Kotlin binding](kotlin/README.md) | | [Test](kotlin/test/adaptor/AdaptorTest.kt) | [Guide](../docs/guides/swift-kotlin-getting-started.md) · [Saved listener](../docs/guides/swift-kotlin-getting-started.md#follow-the-listeners-tls-configuration) · [Checkout plan](../docs/guides/swift-kotlin-getting-started.md#plan-a-deployment-across-ha-and-dns) |

## Management stack

The [layer manuals](../docs/guides/README.md) describe each layer, from the
transport to host integration. Each layer links to its reference, its examples
and its limits.

For the documentation from F5, refer to the [F5 iControl REST reference](https://clouddocs.f5.com/api/icontrol-rest/)
and the [F5 tmsh reference](https://clouddocs.f5.com/cli/tmsh-reference/latest/).
The [REST catalogue](../reference/tcl/rest/index.html) links to method examples and resource properties.

## Requests and responses

The [protocol reference](protocol/docs/README.md) gives the input, the result
and the errors of each operation.

| Operation | Use |
| --- | --- |
| [monitor_policy](protocol/docs/monitor-policy.md) | Interpret a native monitor expression. |
| [estate_preview](protocol/docs/estate-preview.md) | Compare an estate manifest with observed configuration. |
| [application_plan](protocol/docs/application-plan.md) | Plan blue/green or canary stages and the traffic for each stage. |
| [profile_replay](protocol/docs/profile-replay.md) | Replay recorded profiler data and count the stacks. |
| [profile_disassemble](protocol/docs/profile-disassemble.md) | Decode instructions, the targets of branches and source ranges. |
| [profile_timing_decode](protocol/docs/profile-timing.md) | Decode saved counters for event timing. |
| [declared_plan](protocol/docs/declared.md) | Compare two declarations of one application. |
| [declared_compare](protocol/docs/declared.md) | Compare a declaration with a saved response. |
| [declared_rehearse](protocol/docs/declared.md#rehearse-a-change) | Run a declared change on a device in memory. |
| [estate_secrets](protocol/docs/secrets.md) | List the secrets that each agent must supply, and find the source of each one. |
| [tmsh_read](protocol/docs/tmsh.md#read-a-component) | Read any component of tmsh. |
| [tmsh_change](protocol/docs/tmsh.md#change-a-device) | Change a device with any verb of tmsh. |
| [profile_timing_sample](protocol/docs/profile-timing.md#sample-connected-timing) | Read event timing, and make sure that the device is the correct one. |

Examples of input are the [estate fixture](../fixtures/estate/checkout-estate.json)
and the [release fixture](../fixtures/estate/checkout-two-site-release.json).
Disassembly accepts the same document as `f5-query profile disassemble`.
Counters are decimal strings, because JSON numbers cannot hold large counts.

The bridge runs only the operations that need no device. A connected operation runs
in the native library, on a driver of the program.

## Rust dependency source

The bindings use the Rust management API in this repository, which depends on
`bigip-conf-tree-rs`. Run `bash tools/sync-bigip-conf-tree-rs.sh` from the
repository root. The script gets the [correct revision](../bigip-conf-tree-rs.rev)
and puts it in a folder beside this repository.
