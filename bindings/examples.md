# BIG-IP SDK examples by layer and language

These programs call this repository's SDK. They share a checkout application
fixture with east and west sites, plus a saved iRule trace and bytecode listing.
All examples run offline with live writes disabled.

| Layer | Native example | Shared binding example |
| --- | --- | --- |
| Transport | Send a recorded GET and inspect the HTTP exchange in [Rust](#rust). | |
| iControl REST protocol | Decode that exchange into a snapshot with an attachment list and generation in [Rust](#rust). | |
| Managed appliance | Read a virtual over recorded REST and tmsh, fetch connection stats, and parse a pool monitor quorum in [Rust](#rust). | `01-monitor` parses `min 1 of { /Common/tcp /Common/https }`. |
| Archive and object model | Compare a live-shaped read to an SCF observation in [Rust](#rust). Resolve a virtual's typed IP and pool links in [Python](#python). | |
| Object lifecycle | Plan a checked attachment change and derive its cooperative fence in [Rust](#rust). | |
| Estate | Build and preview the dependency-ordered plan in [Rust](#rust). | `02-estate` previews the checkout estate against supplied observations. |
| Traffic and application | Apply an east canary, reject west promotion and verify east returns to its canary allocation in [Rust](#rust) and [Python](#python). | `03-release` returns the two-site canary and promotion plans with traffic weights. |
| Profiling and diagnostics | Read captured iRule timing counters and inspect replayed stacks and disassembly in [Rust](#rust). | `04-replay` counts replayed records. `05-disassemble` returns instructions, jump targets and recorded source ranges. |
| Error handling | Inspect a rejected promotion and check that compensation has no pending work in [Rust](#rust) and [Python](#python). | `06-rejected` exposes the structured error for an invalid monitor quorum. |

Every language below runs the shared cases through its own binding. The
native Rust example and the Python typed example also exercise the interfaces
listed above. Direct SSH, HTTPS, job collection and live stats APIs are
documented in the [managed appliance manual](../docs/guides/managed-appliance.md).
Profiler records give counts and order. Use separate timing measurements
for durations. See the [protocol results and error reference](protocol/docs/README.md)
for response shapes.

## Estate and application examples

- [Tcl estate definitions, live preview and release plans](tcl/docs/reference/estate-deployment.md)
- [Go estate preview, rollback and release plans](go/docs/estate-deployment.md)
- [Python estate preview, rollback and release plans](python/docs/estate-deployment.md)

## Set up the examples

Run the following from the repository root. The process bindings find
`bigip-control-bridge` on `PATH`. Python, Tcl and the browser use their in-process runtimes.

```sh
bash tools/sync-bigip-conf-tree-rs.sh
cargo build --locked --bin bigip-control-bridge
export PATH="${CARGO_TARGET_DIR:-$PWD/target}/debug:$PATH"
```

Use one request path for a single operation, or the glob below for the full
sequence. Each client emits a JSON envelope for each request. On rejection,
the envelope has `error.code` and `error.message`.

## Rust

The [native example](../crates/bigip-control/examples/layers.rs) starts
with a recorded `Transport`, constructs `Api` and `Appliance`, reads the
same virtual through a fixture `TmshTransport` and an `ArchiveDriver`, and
plans a `CheckedChange`. It reads connection and rule timing statistics
from the captured REST responses. It then runs `Plan::preview`, rehearses
`Rollout::advance` with an in-memory backend and journal, and imports iRule
replay and disassembly data. Rust programs do not need the requests that the
wrappers send. The [protocol example](protocol/examples/requests.rs) sends them
anyway, to compare with another language.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
cargo run --locked --manifest-path Cargo.toml -p bigip-control --example layers
cargo run --locked --manifest-path Cargo.toml -p bigip-control-protocol --example requests -- "$requests_dir"/*.json
```

<!-- example: source crates/bigip-control/examples/layers.rs -->

<!-- example: source bindings/protocol/examples/requests.rs -->

## Python

In an active virtual environment with maturin installed, run the
[Python example](python/examples/layers.py). It calls `bigip_control.invoke` for
the shared requests. In typed mode it uses `Graph.from_archive`,
`graph.pool_links` and `FixtureRollout.apply`. The fixture confirms
500 basis points go to green in east after the canary, and west remains
all-blue after the failed promotion. A separate successful rehearsal
verifies that both sites reach 100% green.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
maturin develop --manifest-path bindings/python/Cargo.toml
python bindings/python/examples/layers.py "$requests_dir"/*.json
python bindings/python/examples/layers.py --typed
```

<!-- example: source bindings/python/examples/layers.py -->

## Go

The [Go example](go/examples/main.go) calls `Client.Invoke` under a context deadline
and uses `errors.As` to inspect `*bigip.APIError`.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
(cd bindings/go/examples && go run . "$requests_dir"/*.json)
```

<!-- example: source bindings/go/examples/main.go -->

## C (C11)

The [C example](c/examples/layers.c) calls `bigip_invoke`, checks its return status
and releases the output buffer.

```sh
requests_dir=$(mktemp -d)
build_examples=$(mktemp -d)
trap 'rm -rf "$requests_dir" "$build_examples"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
cc -std=c11 -c bindings/c/bigip.c -o "$build_examples/bigip.o"
cc -std=c11 bindings/c/examples/layers.c "$build_examples/bigip.o" -o "$build_examples/c-layers"
"$build_examples/c-layers" "$requests_dir"/*.json
```

<!-- example: source bindings/c/examples/layers.c -->

## C++ (C++17)

The [C++ example](cpp/examples/layers.cpp) calls `bigip::invoke` and handles a
process error via the C++ API. The command builds the C transport before linking.

```sh
requests_dir=$(mktemp -d)
build_examples=$(mktemp -d)
trap 'rm -rf "$requests_dir" "$build_examples"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
cc -std=c11 -c bindings/c/bigip.c -o "$build_examples/bigip.o"
c++ -std=c++17 bindings/cpp/examples/layers.cpp "$build_examples/bigip.o" -o "$build_examples/cpp-layers"
"$build_examples/cpp-layers" "$requests_dir"/*.json
```

<!-- example: source bindings/cpp/examples/layers.cpp -->

## Tcl

The [Tcl example](tcl/examples/layers.tcl) loads the native `bigip::binding` package
and passes each existing JSON request to its in-process protocol method.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
make tcl
tclsh9.0 bindings/tcl/examples/layers.tcl "$requests_dir"/*.json
```

<!-- example: source bindings/tcl/examples/layers.tcl -->

## Ruby

The [Ruby example](ruby/examples/layers.rb) calls `BigIP::Client#invoke` and catches
`BigIP::BindingError`.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
ruby bindings/ruby/examples/layers.rb "$requests_dir"/*.json
```

<!-- example: source bindings/ruby/examples/layers.rb -->

## Java

The [Java example](java/examples/BigipLayers.java) uses `Client.invoke` to send the
versioned requests and print each envelope.

```sh
requests_dir=$(mktemp -d)
build_examples=$(mktemp -d)
trap 'rm -rf "$requests_dir" "$build_examples"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
javac -d "$build_examples" bindings/java/src/io/github/bitwisecook/bigip/*.java bindings/java/examples/BigipLayers.java
java -cp "$build_examples" BigipLayers "$requests_dir"/*.json
```

<!-- example: source bindings/java/examples/BigipLayers.java -->

## JavaScript

The [Node.js example](js/examples/layers.mjs) invokes the operations and catches
`BindingError`.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
node bindings/js/examples/layers.mjs "$requests_dir"/*.json
```

<!-- example: source bindings/js/examples/layers.mjs -->

## TypeScript

The [TypeScript example](js/examples/layers.mts) dispatches through the typed
operation overloads and uses the typed error code. Run it with Node.js 26 or
a TypeScript runner that supports ES modules.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
node bindings/js/examples/layers.mts "$requests_dir"/*.json
```

<!-- example: source bindings/js/examples/layers.mts -->

## WebAssembly

Build the web bindings by following the [browser manual](wasm/README.md).
Serve the generated `dist` directory, [browser.mjs](wasm/examples/browser.mjs) and
the request files under the same HTTP origin, with the request files in
`requests/`. The helper accepts JSON text, a browser `File` or a fetched
`Response`.

```js
const { run } = await import("./browser.mjs");
const response = await run(await fetch("./requests/03-release.json"));
console.log(response.result);
```

<!-- example: source bindings/wasm/examples/browser.mjs -->
