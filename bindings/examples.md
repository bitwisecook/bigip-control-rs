# BIG-IP SDK examples by layer and language

These programs use the SDK in this repository. They share one fixture: a checkout
application with an east site and a west site, an iRule trace and a bytecode
listing. All the examples run offline, and they cannot write to a device.

| Layer | Native example | Shared binding example |
| --- | --- | --- |
| Transport | Send a recorded GET and examine the HTTP exchange in [Rust](#rust). | |
| iControl REST protocol | Decode that exchange to a snapshot with a list of attachments and a generation in [Rust](#rust). | |
| Managed appliance | Read a virtual server from recorded REST and tmsh, get connection statistics, and parse the monitor quorum of a pool in [Rust](#rust). | `01-monitor` parses `min 1 of { /Common/tcp /Common/https }`. |
| Archive and object model | Compare a REST read with an observation from an SCF in [Rust](#rust). Resolve the typed IP address and the pool links of a virtual server in [Python](#python). | |
| Object lifecycle | Plan a checked change of an attachment and calculate its cooperative fence in [Rust](#rust). | |
| Estate | Build a plan in the order of its dependencies and preview it in [Rust](#rust). | `02-estate` compares the checkout estate with supplied observations. |
| Traffic and application | Apply a canary in east and reject the promotion in west. East then returns to its canary allocation. This example is in [Rust](#rust) and [Python](#python). | `03-release` returns the canary and promotion plans for two sites, with traffic weights. |
| Profiling and diagnostics | Read recorded counters for iRule timing, and examine replayed stacks and disassembly in [Rust](#rust). | `04-replay` counts the replayed records. `05-disassemble` returns instructions, the targets of jumps and source ranges. |
| Error handling | Examine a rejected promotion and make sure that compensation is complete in [Rust](#rust) and [Python](#python). | `06-rejected` returns the structured error for an invalid monitor quorum. |

Every language below runs the shared cases through its own binding. The
[managed appliance manual](../docs/guides/managed-appliance.md) describes SSH,
HTTPS, the collection of jobs and live statistics. The
[protocol reference](protocol/docs/README.md) gives the form of each response and
error.

Profiler records give counts and order. They do not give durations. To measure a
duration, use the timing functions.

## Estate and application examples

- [Tcl estate definitions, live preview and release plans](tcl/docs/reference/estate-deployment.md)
- [Go estate preview, rollback and release plans](go/docs/estate-deployment.md)
- [Python estate preview, rollback and release plans](python/docs/estate-deployment.md)

## Set up the examples

Run these commands from the repository root. Install the matching SDK from the
[bindings bundle](../docs/build-bindings.md#install-from-a-bundle). Set
`BIGIP_SDK` to the absolute path of the extracted C SDK. For the Java
example, set `BIGIP_JAVA_JAR` to the JAR and `BIGIP_JAVA_NATIVE` to the
directory containing the JNI library. To run the Rust examples from source,
run `make setup` first. The [Node.js guide](js/README.md) shows how to
build its native module.

Give one request path to run one operation, or use the pattern in the commands
below to run all of them. Each client writes one JSON envelope for each request.
If a request is rejected, the envelope has `error.code` and `error.message`.

## Rust

The [native example](../crates/control/examples/layers.rs) does these
operations:

- It makes an `Api` and an `Appliance` from a recorded `Transport`.
- It reads the same virtual server through a fixture `TmshTransport` and an
  `ArchiveDriver`.
- It plans a `CheckedChange`.
- It reads connection and rule timing statistics from recorded REST responses.
- It runs `Plan::preview`, and then `Rollout::advance` with a backend and a
  journal in memory.
- It reads iRule replay and disassembly data.

A Rust program calls these functions directly, so it does not use the requests of
the bindings. To compare Rust with a different language, use the
[protocol example](protocol/examples/requests.rs), which sends the same requests.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
cargo run --locked --manifest-path Cargo.toml -p bigip-control --example layers
cargo run --locked --manifest-path Cargo.toml -p bigip-control-protocol --example requests -- "$requests_dir"/*.json
```

<!-- example: source crates/control/examples/layers.rs -->

<!-- example: source bindings/protocol/examples/requests.rs -->

## Python

Install maturin in an active virtual environment, and then run the
[Python example](python/examples/layers.py). It calls `bigip_control.invoke` for
the shared requests. In typed mode it reads a snapshot into a typed view. Then it
commits a canary with `estate.transaction` on simulated devices, and reverts it with
`outcome.revert`.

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

The [Go example](go/examples/main.go) calls `Client.Invoke` with a context that has
a deadline. It uses `errors.As` to get the `*bigip.APIError`.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
(cd bindings/go/examples && CGO_LDFLAGS="-L$BIGIP_SDK/lib" go run . "$requests_dir"/*.json)
```

<!-- example: source bindings/go/examples/main.go -->

## C (C11)

The [C example](c/examples/layers.c) calls `bigip_invoke`, examines the status that
it returns, and releases the output buffer.

```sh
requests_dir=$(mktemp -d)
build_examples=$(mktemp -d)
trap 'rm -rf "$requests_dir" "$build_examples"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
cc -std=c11 -I"$BIGIP_SDK/include" bindings/c/examples/layers.c \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o "$build_examples/c-layers"
"$build_examples/c-layers" "$requests_dir"/*.json
```

<!-- example: source bindings/c/examples/layers.c -->

## C++ (C++17)

The [C++ example](cpp/examples/layers.cpp) calls `bigip::invoke` and handles a
failure to return a reply. The C and C++ commands use the Linux linker options.
See the [C SDK install instructions](../docs/build-bindings.md#install-from-a-bundle)
for macOS.

```sh
requests_dir=$(mktemp -d)
build_examples=$(mktemp -d)
trap 'rm -rf "$requests_dir" "$build_examples"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
c++ -std=c++17 -I"$BIGIP_SDK/include" bindings/cpp/examples/layers.cpp \
  "$BIGIP_SDK/lib/libbigip-control.a" -lpthread -ldl -lm -o "$build_examples/cpp-layers"
"$build_examples/cpp-layers" "$requests_dir"/*.json
```

<!-- example: source bindings/cpp/examples/layers.cpp -->

## Tcl

The [Tcl example](tcl/examples/layers.tcl) loads the native `bigip::binding` package
and gives each JSON request to its protocol method in the same process.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
make tcl
tclsh9.0 bindings/tcl/examples/layers.tcl "$requests_dir"/*.json
```

<!-- example: source bindings/tcl/examples/layers.tcl -->

## Ruby

The [Ruby example](ruby/examples/layers.rb) calls `BigIP.invoke` and catches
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
requests, and prints each envelope.

```sh
requests_dir=$(mktemp -d)
build_examples=$(mktemp -d)
trap 'rm -rf "$requests_dir" "$build_examples"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
javac --release 21 -cp "$BIGIP_JAVA_JAR" -d "$build_examples" bindings/java/examples/BigipLayers.java
java --enable-native-access=ALL-UNNAMED -Djava.library.path="$BIGIP_JAVA_NATIVE" \
  -cp "$BIGIP_JAVA_JAR:$build_examples" BigipLayers "$requests_dir"/*.json
```

<!-- example: source bindings/java/examples/BigipLayers.java -->

## JavaScript

The [Node.js example](js/examples/layers.mjs) answers each request with `respond`. A
refusal is an answer too.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
node bindings/js/examples/layers.mjs "$requests_dir"/*.json
```

<!-- example: source bindings/js/examples/layers.mjs -->

## TypeScript

The [TypeScript example](js/examples/layers.mts) calls the typed overload of each
operation. Node.js runs it without a build from version 22.18.

```sh
requests_dir=$(mktemp -d)
trap 'rm -rf "$requests_dir"' EXIT
python3 bindings/tests/prepare.py "$requests_dir"
node bindings/js/examples/layers.mts "$requests_dir"/*.json
```

<!-- example: source bindings/js/examples/layers.mts -->

## WebAssembly

1. Build the web bindings. The [browser manual](wasm/README.md) gives the
   procedure.
2. Put the generated `dist` directory, [browser.mjs](wasm/examples/browser.mjs)
   and the request files on one HTTP origin. Put the request files in `requests/`.
3. Call `run` with JSON text, a browser `File` or a `Response`.

```js
const { run } = await import("./browser.mjs");
const response = await run(await fetch("./requests/03-release.json"));
console.log(response.result);
```

<!-- example: source bindings/wasm/examples/browser.mjs -->
