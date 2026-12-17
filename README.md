# BIG-IP control libraries

`bigip-control` is a Rust library that reads BIG-IP devices and plans changes to
them. It supplies:

- an iControl REST transport with a catalogue of the v21 routes
- managed reads through iControl REST, tmsh, and SCF, UCS or QKView archives
- linked objects and drafts
- statistics for rules and connections, and profile analysis
- estate transactions and release plans for applications
- plans and checks for applications of the BIG-IP 21.1 Declarative API

The `ssh` feature adds an SSH and SFTP carrier.

| Folder | Contents |
| --- | --- |
| [`crates`](crates) | Rust packages. Import `bigip-control`, or one of the [smaller packages](docs/design/workspace.md#directories-and-dependency-direction) that it exports. |
| [`bindings`](bindings/README.md) | Bindings for C, C++, Go, Java, JavaScript, TypeScript, Python, Ruby, Tcl and WebAssembly. Each binding has its own source, tests, examples and manual. |
| [`catalogue`](catalogue/README.md) | Endpoint and field data that generates code and manuals |
| [`fixtures`](fixtures/README.md) | Test data that every language uses |
| [`docs`](docs/guides/README.md) | Guides and [design](docs/design/workspace.md) |
| [`tools`](tools) | Programs that build the packages and the manuals |

The object model, the configuration parser and the archive reader come from
[bigip-conf-tree-rs](https://github.com/bitwisecook/bigip-conf-tree-rs). To get
the correct revision beside this repository, run
`bash tools/sync-bigip-conf-tree-rs.sh`. The
[tcl-lsp](https://github.com/bitwisecook/tcl-lsp) repository supplies the compiler
for the profiler and the Tcl functions for the parser.

**By default, the library only reads. The REST transport blocks every write, and
a read session has no function that changes a device. In Rust, a
[REST client can permit changes](docs/guides/rest-protocol.md#permit-changes).**

## Read configuration with tmsh

`managed::TmshDriver` gives typed reads of virtual servers, pools, iRules and TCP
monitors. In Rust, `ReadSession::tmsh` also reads any other tmsh component, and a
`Writer` sends changes.
[Use any tmsh component](docs/guides/managed-appliance.md#use-any-tmsh-component)

- For SSH, build with the `ssh` feature and open a `managed::ReadSession` with
  an `SshConnection`.
- For HTTPS, use a `RestConnection` with `tmsh: true`. The iControl REST driver
  then runs the same reads.

The `tmsh_topology` example reads `BIGIP_HOST`, `BIGIP_USERNAME` and
`BIGIP_PASSWORD` from the environment.

- For SSH, also set `BIGIP_KNOWN_HOSTS` to the path of your known-hosts file.
- For iControl REST, use an account that can use `/mgmt/tm/util/bash`.

```sh
BIGIP_TMSH_TRANSPORT=ssh cargo run -p bigip-control --features ssh --example tmsh_topology -- /Common/checkout
BIGIP_TMSH_TRANSPORT=rest cargo run -p bigip-control --example tmsh_topology -- /Common/checkout
```

## Get the language bindings

| Command | Result |
| --- | --- |
| `make tools` | Shows which builders are available on your computer |
| `make bundle` | Builds the packages that your computer supports |
| `make bundle-all` | Builds every package, and stops if a builder is missing |
| `make docs` | Renders the manuals |

[Build and install packages](docs/build-bindings.md) ·
[Language bindings and manuals](bindings/README.md) ·
[Package downloads](https://github.com/bitwisecook/bigip-control-rs/actions/workflows/packages.yml)

## Design

The [design](docs/design/workspace.md) shows how the packages, drivers,
transports, planners and hosts connect. Start with these pages:

- [Public API](docs/design/api/README.md): the interfaces and their records
- [Appliance adaptor](docs/design/api/adapter.md): access to one device
- [Intent and planning](docs/design/api/intent.md): from a source of truth to a plan
- [Independent audits](docs/design/api/audit.md): how to compare a device with its expected configuration
- [Execution hosts](docs/design/api/runtime.md): how to run the work in your own system
- [Secrets and telemetry](docs/design/api/operations.md): how to supply credentials and get events

## Licence

The libraries in this repository use the [MIT licence](LICENSE). The Tcl
dependencies have their own licences. Refer to the
[tcl-lsp licence](https://github.com/bitwisecook/tcl-lsp/blob/6bf8b9079231beea1c0cc0eca2de1bcfe1e994dd/LICENSE)
for its AGPL-3.0-or-later terms.
