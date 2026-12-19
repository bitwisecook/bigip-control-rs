# The work that is left

State on 2026-12-19. The [design](design/layers.md) is the specification, and [the order of the work](design/layers.md#order-of-the-work) gives the steps. This page records which steps are done and which work is open. Update it when a step changes state.

## Done

Each of these steps passes the test in its "Done when" cell, on fixtures and, where the step asks, on a lab device. The lab evidence is in the private evidence store.

- The vertical slice.
- Steps 1 to 9 and step 11.
- Steps 12a to 12k.

## Started, not finished

### Connections and drivers

[Connections and drivers](design/layers.md#connections-and-drivers) replace profiles. `Adaptor.open` takes the drivers of each authority, and `Providers.credentials` gives each password at login.

| Part | State |
|---|---|
| Rust core, blocking facade, C ABI, C++ and Python | Done. Tests pass. |
| Go and Swift | Done. Tests pass. |
| Java, Kotlin, JS and TS, Ruby, Tcl | Done. Tests pass, and the pages name the new API. In Ruby, an empty list of drivers raises `ArgumentError`, not `bigip.adaptor.drivers`. Check the Tcl manual against the new commands. |

When a binding is done, remove its old names: `Profile`, the user's `RestDriver` (now `Exchange`) and the profile tests.

### No custom formatters or parsers

Generated code goes through the formatter of each language, at the versions in `bindings/generator/formatters.toml`. Text in a standard format goes through a library. Configuration text and tmsh `show` output go through `bigip_conf_tree::tmsh`.

Done:

- The generator formatters, and the HTML of the manuals through `html.parser`.
- The packet readers of bigip-conf, the catalogue cells, the SHA-256 and the archive URIs.
- The tmsh `show` reader in bigip-conf-tree, and its use for statistics, versions and activations in the adaptor.
- In the adaptor and the drivers, part of the move to `bigip_conf_tree::tmsh`, `form_urlencoded`, `percent-encoding`, `httparse`, `httpdate`, `http`, `csv` and `cookie`. The commit says which sites moved.

Open:

- The `.env` readers of the bindings. Before each one moves, make sure that its library does not expand `$NAME` in a value.
- `strip-ansi-escapes` in place of the hand filter, after `bigip-device` goes.
- `toml_lite` in `redact.rs` of bigip-conf. Another session has edits in that file.
- The hand JSON in bigip-conf (`serde_json`).
- The Markdown regexes of `tools/check-links.py`. A Markdown parser for Python needs a new dependency.

Kept on purpose:

- The estate endpoint (`crates/estate/src/address.rs`). It reads a BIG-IP route domain, as in `10.0.0.1%2:80`. `http::uri::Authority` and `SocketAddr` do not read route domains.
- The `.env` reader of `bigip-secrets`. `dotenvy` 0.15 always expands `$NAME` from the process environment, so a secret that contains `$` would change, and a value could read other variables of the process.

### Step 13. Hosts

- Done: the Terraform schema and the Ansible options come from the catalogue. The schema test of the provider passes.
- The Ansible collection opens the device with a connection and its own exchange. Its unit tests and the playbook of the five kinds pass on fixtures.
- Open: the provider runtime over the Go binding (read, preview, import), and the lab tests that drop the connection during a Terraform apply and an Ansible task.
- The two host repositories have no remote yet.

## Open

### Retire the old API

- The names in [What goes away](design/layers.md#what-goes-away) and in [the bindings](design/async-calls.md#what-changes-in-the-bindings-now), with no alias: the Tcl `_deprecated` and `older_names_warn` shims, `legacy_code` in the protocol, the client, managed and interface names, the old `bigip_control::archive::ArchiveDriver`, and the Python `IControlRest`, `TMSH` and `SCF`.
- Delete `bigip-device` and `bigip-model`. Give the protocol its operations by layer.

### Replacements in the core

- The statistics facet.
- The estate transaction in the async facade and the C ABI.
- An offline `draft.preview()`.
- Files and backups on `Device`.
- Routes.
- The Declarative API in the bindings.
- Homes for `Report`, `ObjectId`, `ReadFailure` and `CooperativeFence`.

### Design work that needs the owner

- The baseline branch.
- The network items of the estate, and the decision functions.
- Engines split by layer.
- The workload layer.
- The Declarative API codec moves to `adaptor/src/codec`.

### Milestones and f5q-rs

- [Milestones](design/layers.md#milestones) 1 to 7, each with its contract change, code, tests that repeat, and an evidence record for each new live guarantee.
- Step 10, f5q-rs, last, as a separate migration.

## Questions for the owner

- The generated Java uses the AOSP style of google-java-format, with an indent of 4, as the hand-written Java does. The plain Google style has an indent of 2.
- One load that fails asks the credentials function once for each login of its retries, so 3 times on a fixture. Is that the intended behaviour?
- In Go, a connection keeps the first credentials function that it gets. A second adaptor with other credentials on the same connection still uses the first function.
- `tools/check-links.py` needs a Markdown parser, for example `markdown-it-py`. Is the new dependency approved?

## Checks

```bash
cargo clippy --offline -q --workspace --all-features --all-targets -- -D warnings
```

```bash
timeout 2400 cargo test --offline -q --workspace --all-features --no-fail-fast
```

```bash
cargo build --offline -q -p bigip-control-bridge -p bigip-control-c && BIGIP_TCLSH=/opt/homebrew/bin/tclsh bash bindings/tests/test-bindings.sh c cpp go swift java kotlin js ts ruby tcl
```

```bash
python3 tools/check-layers.py && python3 tools/check-links.py && python3 tools/check-errors.py
```
