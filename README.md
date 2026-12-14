# BIG-IP Rust management libraries

- `tcl-bigip-rest` provides the native iControl REST transport and v21 route
  catalog, managed reads, tmsh adapters, connection statistics, profiling,
  object lifecycle, estate transactions and application rollout planning.
  The `ssh` feature adds the native SSH and SFTP carrier.
The configuration model and UCS, SCF and QKView input libraries come from
[bigip-conf-rs](https://github.com/bitwisecook/bigip-conf-rs).
Run `bash scripts/dev/sync-bigip-conf-rs.sh` to prepare its pinned sibling
checkout. [tcl-lsp](https://github.com/bitwisecook/tcl-lsp) provides the
compiler used by the profiler and the Tcl primitives used by the parser.

Run `cargo test --workspace --all-features --locked` for offline tests.
The native REST transport blocks live configuration writes.

The libraries in this repository use the [MIT licence](LICENSE). The
pinned Tcl dependencies are distributed under their own licences.
See the [tcl-lsp licence](https://github.com/bitwisecook/tcl-lsp/blob/6bf8b9079231beea1c0cc0eca2de1bcfe1e994dd/LICENSE)
for its AGPL-3.0-or-later terms.

## Get the language wrappers

Run `make tools` to discover available builders, `make bundle` to build the
supported packages on your laptop, or `make bundle-all` to require every
package. Run `make docs` to render the manuals locally.

[Build and install packages](docs/build-wrappers.md) ·
[Language wrappers and manuals](wrapper/README.md) ·
[GitHub Actions downloads](https://github.com/bitwisecook/bigip-control-rs/actions/workflows/packages.yml)
