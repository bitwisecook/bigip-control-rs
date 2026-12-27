# Inspect a saved topology in the browser

Use the browser WebAssembly archive driver to load the bytes of a saved
SCF, UCS or QKView. The archive input stays in the browser. The driver
reads the supplied bytes as evidence from that snapshot.

[Browser manual](../README.md) · [Browser API](../../../wasm-api/index.html)
· [Archive formats](../../../docs/guides/model-and-archives.md#archive-formats-and-provenance)
· [Observation](../../../docs/glossary.rst#term-Observation)

## Load one listener and keep its evidence

Initialise the Wasm module once. The complete program constructs
`NativeDrivers`, adds the bytes, and opens an adaptor. Then `loadView`
reads the selected objects synchronously from those bytes. The browser
helper `loadedView` converts them to JavaScript values. Free the native
handles after the helper has returned.

<a id="detach-the-observation"></a>

<!-- example-links: dynamic-browser-archive -->

```javascript
const key = device.key("ltm/virtual", "/Tenant/App/checkout");
const native = device.loadView(null, [key], '["default-pool.monitor","rules"]', false);
try {
  const saved = loadedView(native);
  console.log(saved.values()[0]?.presence);
} finally {
  native.free();
}
```

[loadedView](../../../wasm-api/functions/loadedView.html)
· [ObservedObject](../../../wasm-api/interfaces/ObservedObject.html)

A field can contain a known value, be unset, or lack enough evidence.
Check its state before using its value. An empty pool can be present
with zero members. A request for an absent object is a distinct case.

<a id="browser-archive-observation-diagram"></a>

<!-- diagram: linked observation-flow -->

![The browser reads archive bytes into a view of observations. The view records the evidence supplied by that file.](../../../docs/guides/observation-flow.svg)

## Follow saved certificate and key links

Use the [saved TLS exercise](getting-started.md#read-a-saved-client-tls-association)
to inspect one listener in the shared UCS. Its load follows
`profiles.cert-key-chain.cert` and `profiles.cert-key-chain.key`. The
copied [view](../../../wasm-api/interfaces/View.html) resolves the exact
client SSL association after the native view is released. The report
contains the configured names and observed certificate serial. It
carries no private key bytes.

```javascript
import { readTlsAssociation } from "./archive.mjs";

const { associations } = await readTlsAssociation(file, "/Shop/checkout");
console.log(associations[0].serialNumber); // 4A0FC301
```

This excerpt uses the selected UCS as a browser `File`. Run the
[complete page](../examples/adaptor/archive.html) with the local package
[setup](getting-started.md#serve-the-examples-locally). The archive evidence
does not establish a key match or a live TLS handshake.

## Run the complete browser example

Install the Wasm package and use the
[HTML entry](../examples/adaptor/archive.html) with the
[complete module](../examples/adaptor/archive.mjs) in your browser bundler.
Select `fixtures/archive-objects.scf`. The page shows the checkout
listener, pool members, monitor timings, iRules and DNS objects. The
listener is `2001:db8::10%0.443` and the backend is
`/Tenant/App/backend`.

Run the [ABI check](../test/adaptor/archive.mjs) with the installed package
if you need a command-line check of the same example:

```sh
node bindings/wasm/test/adaptor/archive.mjs \
  "file://$PWD/node_modules/bigip-control-wasm/index.js" \
  "file://$PWD/node_modules/bigip-control-wasm/browser.mjs" \
  "file://$PWD/bindings/wasm/examples/adaptor/archive.mjs" \
  scf fixtures/archive-objects.scf
```

It checks invalid formats, encoding and passphrase errors, a known empty
pool and confirmed absence. The output includes `tcp 5 16` and
`no rules` for the second listener.

[Archive reference](../../../reference/wasm/archive/index.html)
· [Inspect and recover a fixture run](checked-execution.md)
