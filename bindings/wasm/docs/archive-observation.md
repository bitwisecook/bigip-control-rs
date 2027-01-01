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

## Page through a retained view

A browser archive view can pin a local inventory query and page through it with
no further source reads. For from-scratch archive setup, see the complete
browser example below.

```javascript
import { inventoryRows } from "bigip-control-wasm/browser";

// Go through the pools of the partition, 50 at a time.
const scan = nativeView.scan("ltm/pool", "Tenant", JSON.stringify(["description"]));
try {
  const page = scan.page(50);
  try {
    for (const pool of inventoryRows(page)) console.log(pool.key.name);
    // The cursor is there only if there are more pools.
    const cursor = page.next();
    if (cursor !== undefined) {
      try {
        const more = scan.continuePage(50, cursor);
        try {
          for (const pool of inventoryRows(more)) console.log(pool.key.name);
        } finally { more.free(); }
      } finally { cursor.free(); }
    }
  } finally { page.free(); }
} finally { scan.free(); }
```

Omit the field projection to keep all loaded fields. Pass the JSON text
`"[]"` for identity and provenance only. A scan can outlive the view that
created it, and copied rows remain usable after the page is freed.
`scan.hasCoverage` reflects the source's coverage independently of whether
`page.next()` is undefined. A cursor can only continue its original scan,
even when two scans share a revision.

This API works on views already held in browser memory. A live device inventory
still requires a native host or an approved service that supplies device evidence.

## Join projected REST evidence from a native host

A native SDK host can export the document from a bounded REST read. The Node
`RestDriver.inventoryDocument(request)` method takes the same projection as
`inventory(request)`. Keep one document per collection and partition. Retain the
member, version, build, capture time and tagged observations together.

Import the selected document texts into the browser's WASM package:

```javascript
import { NativeProjectedSnapshot } from "bigip-control-wasm";
import { inventoryLink, loadedView } from "bigip-control-wasm/browser";

// Make one snapshot from two saved documents.
const snapshot = NativeProjectedSnapshot.fromDocuments([virtualDocument, poolDocument]);
try {
  const view = loadedView(snapshot);
  const listener = view.keys().find(key => key.name === "/Common/checkout");
  if (listener !== undefined) {
    // Follow the link from the virtual server to its pool.
    const link = inventoryLink(snapshot, listener, "default-pool");
    if (link.reason === "resolved") console.log(link.observation.key.name);
  }
} finally {
  snapshot.free();
}
```

The snapshot refuses mixed authorities, members or builds and duplicate object
keys. A target outside the capture remains unresolved. It reports the oldest input
capture time and preserves each object's generation. Captures can describe
observations made at different times. Use documents from a host you trust.
The browser validates their format and combines them locally. Device access and
authentication stay with the native host.

## Search the pinned observations

Use the same local search on a retained archive view or on imported REST
evidence. The search compares only observed objects and fields. Each criterion
must match.

```javascript
import { inventoryRows, searchInventory } from "bigip-control-wasm/browser";

// Find the virtual servers with almost this name, and with this address in route domain 42.
const search = searchInventory(snapshot, {
  kind: "ltm/virtual",
  criteria: [
    { type: "name", text: "chekout", maxEdits: 1 },
    { type: "address", field: "destination", ip: "192.0.2.1",
      routeDomain: { mode: "exact", id: 42 } },
  ],
  fields: ["destination", "default-pool"],
});
try {
  // Show the names of the first 50.
  const page = search.page(50);
  try {
    for (const listener of inventoryRows(page)) console.log(listener.key.name);
  } finally { page.free(); }
} finally { search.free(); }
```

Searches match a name substring without case sensitivity and can optionally
allow edits. Use a slash to search the full path. Field criteria can compare a
typed value, match text or an opaque value, or distinguish explicit null and
unset. IP searches match address and endpoint values, including values in lists.
An unqualified address is preserved as written. Lookups that search across route
domains can return multiple distinct object identities for the same IP.

Search pages use the same local continuation API as scans. Even an exhausted
search can have incomplete evidence. Check coverage when displaying an empty
result.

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
