# BIG-IP control libraries

`bigip-control` is a Rust library for reading BIG-IP devices and planning
changes to them. It provides the native iControl REST transport and v21 route
catalogue, managed reads, tmsh adapters, connection statistics, profiling,
linked objects and drafts, estate transactions and application rollout planning.
The `ssh` feature adds the native SSH and SFTP carrier.

| Folder | Contents |
| --- | --- |
| [`crates`](crates) | Rust packages. Import `bigip-control`, or one of the [smaller packages](docs/design/workspace.md#target-directories-and-dependency-direction) that it re-exports. |
| [`bindings`](bindings/README.md) | Wrappers for C, C++, Go, Java, JavaScript, TypeScript, Python, Ruby, Tcl and WebAssembly. Each has its own source, tests, examples and manual. |
| [`catalogue`](catalogue/README.md) | Endpoint and field data that generates code and manuals |
| [`fixtures`](fixtures/README.md) | Test data used by every language |
| [`docs`](docs/guides/README.md) | Guides and [design](docs/design/workspace.md) |
| [`tools`](tools) | Packaging and manual builders |

The object model, the configuration parser and the UCS, SCF and QKView reader
come from [bigip-conf-tree-rs](https://github.com/bitwisecook/bigip-conf-tree-rs).
Run `bash tools/sync-bigip-conf-tree-rs.sh` to prepare its pinned sibling
checkout. [tcl-lsp](https://github.com/bitwisecook/tcl-lsp) provides the
compiler used by the profiler and the Tcl primitives used by the parser.

Run `cargo test --workspace --all-features --locked` for offline tests.
By default, the native REST transport blocks live configuration writes. A REST
client in Rust can [permit changes](docs/guides/rest-protocol.md#permit-changes).

The [proposed workspace design](docs/design/workspace.md) covers the
multi-module application schema, naming and adoption of existing objects,
estate and release planning, driver and transport boundaries, and the contracts
for external hosts, queues, stores and workers.
Start with the [public API proposal](docs/design/api/README.md) for standalone
[appliance access](docs/design/api/adapter.md), [intent and planning](docs/design/api/intent.md),
[independent configuration audits](docs/design/api/audit.md), [execution hosts](docs/design/api/runtime.md)
and [secrets and telemetry](docs/design/api/operations.md).

## Read configuration with tmsh

`managed::TmshDriver` reads virtual servers, pools, iRules, and TCP monitors.
Open a `managed::ReadSession` with `ReadConnection::Ssh` and the `ssh` feature, or
use `ReadConnection::Rest { tmsh: true, .. }` to run the same reads through
the iControl REST driver over HTTPS.

The `tmsh_topology` example takes `BIGIP_HOST`, `BIGIP_USERNAME`, and
`BIGIP_PASSWORD` for either transport. For SSH, also set `BIGIP_KNOWN_HOSTS`
to your known-hosts file. For iControl REST, use an account authorised for
`/mgmt/tm/util/bash`.

```sh
BIGIP_TMSH_TRANSPORT=ssh cargo run -p bigip-control --features ssh --example tmsh_topology -- /Common/checkout
BIGIP_TMSH_TRANSPORT=rest cargo run -p bigip-control --example tmsh_topology -- /Common/checkout
```

The libraries in this repository use the [MIT licence](LICENSE). The
pinned Tcl dependencies are distributed under their own licences.
See the [tcl-lsp licence](https://github.com/bitwisecook/tcl-lsp/blob/6bf8b9079231beea1c0cc0eca2de1bcfe1e994dd/LICENSE)
for its AGPL-3.0-or-later terms.

## Get the language wrappers

Run `make tools` to discover available builders, `make bundle` to build the
supported packages on your laptop, or `make bundle-all` to require every
package. Run `make docs` to render the manuals locally.

[Build and install packages](docs/build-wrappers.md) ·
[Language wrappers and manuals](bindings/README.md) ·
[GitHub Actions downloads](https://github.com/bitwisecook/bigip-control-rs/actions/workflows/packages.yml)
