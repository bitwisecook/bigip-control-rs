# BIG-IP browser WebAssembly

[API and driver coverage](../rendered/coverage.md)

Build the offline API with the Rust Wasm target and matching wasm-bindgen CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --manifest-path wrapper/wasm/Cargo.toml --target wasm32-unknown-unknown --locked --release --target-dir /tmp/bigip-wasm-build
wasm-bindgen --target web --out-dir dist /tmp/bigip-wasm-build/wasm32-unknown-unknown/release/tcl_bigip_bindings_wasm.wasm
```

Set `CC_wasm32_unknown_unknown` to the pinned wasi-sdk clang if required.
When using the package produced by `make bundle`, initialise the generated
module and pass its invoke export to the browser client. Install the Wasm
package tarball from the bundle with `npm install /path/to/wasm-package.tgz`,
then use this module as your browser bundler's entry point.

<!-- example: source wrapper/examples/wasm/endpoint.mjs -->

The browser client exposes in-memory endpoint parsing, monitor policies,
estate fixtures, rollout plans and profiling. It requires no appliance
credentials.

The module uses the [shared operation table](../README.md#requests-and-responses).
It runs on in-memory data. Build API documentation with
`cargo doc --manifest-path wrapper/wasm/Cargo.toml --target wasm32-unknown-unknown --no-deps`.

## Driver availability

Read `client.driverCapabilities` after initialising the browser module.
The archive driver accepts saved configuration bytes in read-only mode.
Direct iControl REST requests and remote tmsh commands require a native
host. Connected iRule timing and connection-table sampling also require
a native host. The browser decodes saved rule timing responses and runs
estate operations on caller-supplied fixtures.

Use the following module as an entry point in your browser bundler.
It renders the driver availability on the page.

<!-- example: source wrapper/examples/wasm/drivers.mjs -->

## Preview a REST request target

Use `client.restRequestTarget` with a v21 template, unescaped path keys
and optional query values. The package embeds a compact list of templates.
Use this module as your browser bundler's entry point to display the
encoded request target without opening a connection.

<!-- example: source wrapper/examples/wasm/rest-target.mjs -->

## Decode a saved timing response

Use this module as your browser bundler's entry point. Select the
[sample rule stats JSON](../examples/rule-timing.json) or supply a saved stats
body for the rule path in the script. `parseRuleTiming` takes the original
text and returns event counters as `bigint` values, with `null` for missing
counters. The file is decoded in the browser.

<!-- example: source wrapper/examples/wasm/timing.mjs -->

## Read a topology snapshot

This example accepts a browser `File` containing an SCF, UCS or QKView and
the explicit format string `scf`, `ucs` or `qkview`. UCS bytes must
already be decrypted. The reader indexes the snapshot once, then exposes
the same linked virtual servers, pools, monitors, iRules, DNS pools and
Wide IPs as the other bindings. The example copies the result values and
releases the WebAssembly reader before returning them. In the snapshot, an
explicit `members { }` block gives an empty list. An omitted or ambiguous
member block leaves membership unknown, even when the pool itself exists.

### Virtual server configuration

The archive example calls `VirtualServer.readConfiguration()` to read the
listener, optional default pool and ordered iRule links at one revision.
It reads the pool configuration separately and reports its own revision.
An incomplete virtual projection raises a projection error.

### Members and revision

The pool's `readConfiguration()` returns `members`, `monitorPolicy` and the
snapshot `revision` together. A member always retains its configured name.
The endpoint is `null` if the archive leaves its address unresolved.

### Monitor policy

`monitorPolicy` exposes the configured mode, quorum and qualified monitor
paths. If the archive cannot establish membership or policy,
`readConfiguration()` throws a `ProjectionError`.

### Monitor timing

For each monitor referenced by the pool, `readTiming()` returns the
configured interval and timeout in seconds and the snapshot revision.
The read raises `ProjectionError` when a field is unavailable or outside
JavaScript's exact integer range.

<!-- example: source wrapper/examples/wasm/archive.mjs -->

Save the module as `archive.mjs` and use this page as the bundler's entry point.
The shipped `archive-objects.scf` example uses `/Tenant/App/checkout`.

```html
<!doctype html>
<label>Archive <input id="snapshot" type="file"></label>
<label>Format
  <select id="format">
    <option value="scf">SCF</option>
    <option value="ucs">UCS</option>
    <option value="qkview">QKView</option>
  </select>
</label>
<pre id="result"></pre>
<script type="module">
  import { readVirtualServer } from "./archive.mjs";
  const input = document.querySelector("#snapshot");
  const format = document.querySelector("#format");
  const result = document.querySelector("#result");
  input.addEventListener("change", async () => {
    if (!input.files.length) return;
    try {
      const fields = await readVirtualServer(input.files[0], format.value);
      result.textContent = JSON.stringify(fields, null, 2);
    } catch (error) {
      result.textContent = error.message;
    }
  });
</script>
```

## API reference

- [Module initialisation](#big-ip-browser-webassembly)
- [invoke](../rendered/wasm/invoke.md)
- [Operations and error codes](../rendered/protocol/README.md)
